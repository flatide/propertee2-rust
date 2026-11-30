//! The lightweight in-memory runner for CLI/standalone use (Java `task/SimpleTaskRunner`):
//! `/bin/sh -c <command>`, drainer threads into byte-accurate rolling tails capped at 1 MiB per
//! stream, no persistence.
//!
//! Process setup matches Java's `ProcessBuilder` use: the inherited environment plus the
//! request's additions (names with `=`/NUL and values with NUL are rejected with Java's
//! `Invalid environment variable …` messages), the working directory, and stdin a pipe that stays
//! open (never written) until the process ends — a command reading stdin waits, as under Java.
//! `merge_error_to_stdout` (Java `redirectErrorStream(true)`) hands the child one pipe as both
//! stdout and stderr (`std::io::pipe`), so the interleaving and even the shell's own syntax
//! errors land in the single stream exactly as in Java. A launch failure is a task that is not
//! alive, exit code -1, with Java's `Cannot run program "/bin/sh" …` message as its stderr.
//!
//! Waiting: Java's `Process.waitFor()` is a blocking reaper; std offers only `Child::wait`
//! (which needs exclusive access while a kill may be pending), so the untimed wait polls
//! `try_wait` with a short back-off (1 → 20 ms) and is woken early when the output pipes close.
//! The timed wait keeps Java's 50 ms sleep-then-check loop.
//!
//! Given a stream ([`SimpleTaskRunner::with_live`], Java 0.48.0), the runner also writes every
//! task's output there as it arrives — what the CLI's `--show-shell` shows on the terminal — in
//! whole lines; what a task returns is captured as before.
//!
//! A kill ([`TaskRunner::kill_task`], and [`TaskRunner::shutdown`] for every live task) ends the
//! command with what it started (Java `destroyTree`, spec v0.39.0's jar): `sh -c "a; b"` runs `a`
//! as a child of the shell, which a kill of the shell alone left running. The process tree below
//! the shell is read first (`/proc` on Linux, `ps` elsewhere — a few tens of milliseconds on
//! macOS), then SIGKILL goes to what it started and to the shell in one `kill` of `/bin/sh` (std
//! signals only its own children), microseconds apart, in Java's order, while the runner holds the
//! shell unreaped so its pid is still its own. A shell that started nothing is killed directly. A
//! process started after the reading, or one that left the tree, is not reached (Java's snapshot
//! misses them too); a pid read is signalled without the start-time check Java makes.

use super::{Task, TaskObservation, TaskRequest, TaskRunner, TaskStatus};
use crate::host::default::jstring::decode_lossy;
use crate::host::default::nio::strerror;
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Java `SimpleTaskRunner.MAX_OUTPUT_BYTES` (1 MiB per stream).
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

/// Java `LiveLines.MAX_PENDING`: a line longer than this goes out in pieces.
const MAX_PENDING: usize = 64 * 1024;

/// The stream a runner passes its tasks' output on to, with Java's `liveLock`: one batch of lines
/// at a time, whichever the task.
type Live = Arc<Mutex<Box<dyn Write + Send>>>;

/// Serializes process launches (see [`SimpleTaskRunner::launch`]).
static LAUNCH: Mutex<()> = Mutex::new(());

fn now_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

/// Lock ignoring poisoning (a panicking drainer must not wedge the runner).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Java `BoundedOutputBuffer`: a byte-accurate rolling tail; once full, the oldest bytes are
/// evicted and new output is retained.
struct BoundedOutputBuffer {
    capacity: usize,
    bytes: Mutex<VecDeque<u8>>,
}

impl BoundedOutputBuffer {
    fn new(capacity: usize) -> BoundedOutputBuffer {
        BoundedOutputBuffer { capacity, bytes: Mutex::new(VecDeque::new()) }
    }

    fn append(&self, source: &[u8]) {
        if source.is_empty() {
            return;
        }
        let mut bytes = lock(&self.bytes);
        if source.len() >= self.capacity {
            bytes.clear();
            bytes.extend(&source[source.len() - self.capacity..]);
            return;
        }
        let overflow = (bytes.len() + source.len()).saturating_sub(self.capacity);
        bytes.drain(..overflow);
        bytes.extend(source);
    }

    fn append_text(&self, text: &str) {
        self.append(text.as_bytes());
    }

    /// The tail as UTF-8, skipping leading continuation bytes so the visible tail never starts
    /// with a replacement character solely because of the cap.
    fn snapshot(&self) -> String {
        let bytes = lock(&self.bytes);
        let (a, b) = bytes.as_slices();
        let mut ordered = Vec::with_capacity(bytes.len());
        ordered.extend_from_slice(a);
        ordered.extend_from_slice(b);
        drop(bytes);
        let offset = ordered.iter().take_while(|b| (**b & 0xC0) == 0x80).count();
        decode_lossy(&ordered[offset..])
    }
}

/// Drainer completion flags plus a generation counter that wakes untimed waiters.
#[derive(Default)]
struct Events {
    stdout_done: bool,
    stderr_done: bool,
    generation: u64,
}

#[derive(Default)]
struct Signal {
    events: Mutex<Events>,
    cv: Condvar,
}

#[derive(Clone, Copy)]
enum Stream {
    Stdout,
    Stderr,
}

impl Signal {
    fn finish(&self, which: Stream) {
        let mut e = lock(&self.events);
        match which {
            Stream::Stdout => e.stdout_done = true,
            Stream::Stderr => e.stderr_done = true,
        }
        e.generation += 1;
        self.cv.notify_all();
    }

    /// Java `joinQuietly(drainer, ms)`.
    fn join(&self, which: Stream, timeout: Duration) {
        let done = |e: &Events| match which {
            Stream::Stdout => e.stdout_done,
            Stream::Stderr => e.stderr_done,
        };
        let guard = lock(&self.events);
        let _ = self.cv.wait_timeout_while(guard, timeout, |e| !done(e));
    }

    fn generation(&self) -> u64 {
        lock(&self.events).generation
    }

    /// Sleep until a drainer finishes (generation changes) or `timeout` passes.
    fn wait_change(&self, seen: u64, timeout: Duration) {
        let guard = lock(&self.events);
        let _ = self.cv.wait_timeout_while(guard, timeout, |e| e.generation == seen);
    }
}

/// The mutable process part of Java's `TaskState`.
struct Proc {
    /// Java `state.process` (`None` after a launch failure or `releaseTask`).
    child: Option<Child>,
    /// Kept open (and unwritten) until the process ends, like Java's process stdin.
    stdin: Option<ChildStdin>,
    exit_code: Option<i32>,
    alive: bool,
}

/// Java `SimpleTaskRunner.TaskState`.
struct TaskState {
    task_id: String,
    run_id: Option<String>,
    thread_id: Option<i32>,
    thread_name: Option<String>,
    command: String,
    start_time: i64,
    pid: i32,
    stdout: Arc<BoundedOutputBuffer>,
    stderr: Arc<BoundedOutputBuffer>,
    signal: Arc<Signal>,
    proc: Mutex<Proc>,
}

/// Java's exit value: the status code, or `0x80 + signal` for a signalled process.
fn exit_value(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return 0x80 + sig;
        }
    }
    -1
}

/// Java `destroyTree`: SIGKILL to the processes below the task's shell, then to the shell (see the
/// module docs). The tree is read while the shell lives: once it has died, its children belong to
/// another parent and can no longer be found from it.
fn destroy_tree(state: &TaskState) {
    let Some(pid) = lock(&state.proc).child.as_ref().map(Child::id) else { return };
    let mut pids = descendants(pid);
    let mut p = lock(&state.proc);
    if !p.alive {
        return; // reaped meanwhile: its pid may be another process's now (Java: nothing to kill)
    }
    let Some(child) = p.child.as_mut() else { return };
    // `proc` is held: the shell cannot be reaped, so `pid` stays its own until the kill is done
    pids.push(pid);
    if pids.len() == 1 || !kill_all(&pids) {
        let _ = child.kill(); // destroyForcibly(): SIGKILL
    }
}

/// The processes below `root` in the process tree, read once (Java `ProcessHandle.descendants()`).
fn descendants(root: u32) -> Vec<u32> {
    let table = process_table();
    let mut found: Vec<u32> = Vec::new();
    let mut parents = vec![root];
    while let Some(parent) = parents.pop() {
        for &(pid, ppid) in &table {
            if ppid == parent && pid != root && !found.contains(&pid) {
                found.push(pid);
                parents.push(pid);
            }
        }
    }
    found
}

/// Every process as `(pid, parent pid)`, from `/proc` (empty if it cannot be read).
#[cfg(any(target_os = "linux", target_os = "android"))]
fn process_table() -> Vec<(u32, u32)> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    dir.filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // `pid (name) state ppid …`: the name may hold spaces and parentheses
            let rest = stat.get(stat.rfind(')')? + 1..)?;
            Some((pid, rest.split_whitespace().nth(1)?.parse().ok()?))
        })
        .collect()
}

/// Every process as `(pid, parent pid)`, from `ps -A -o pid= -o ppid=` (empty if it cannot run).
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn process_table() -> Vec<(u32, u32)> {
    let mut command = Command::new("/bin/ps");
    command.args(["-A", "-o", "pid=", "-o", "ppid="]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let spawned = {
        let _launching = lock(&LAUNCH); // see `launch`: no task may inherit this pipe's write end
        command.spawn()
    };
    let Ok(output) = spawned.and_then(Child::wait_with_output) else { return Vec::new() };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
        })
        .collect()
}

/// SIGKILL to each of `pids`, in order, through one `kill` of `/bin/sh` (one that has ended
/// meanwhile is skipped). False when that shell could not run.
fn kill_all(pids: &[u32]) -> bool {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg("kill -9 \"$@\" 2>/dev/null").arg("sh");
    command.args(pids.iter().map(u32::to_string)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let spawned = {
        let _launching = lock(&LAUNCH); // see `launch`
        command.spawn()
    };
    match spawned {
        Ok(mut killer) => killer.wait().is_ok(),
        Err(_) => false,
    }
}

/// Reap a released/abandoned child in the background (Java's process reaper does this), keeping
/// its stdin open until it ends.
fn reap_later(mut child: Child, stdin: Option<ChildStdin>) {
    let _ = thread::Builder::new().name("task-reaper".to_string()).spawn(move || {
        let _ = child.wait();
        drop(stdin);
    });
}

/// Java `ProcessBuilder.start()`'s failure message when the exec fails (macOS JDK 25). When
/// resources run out before the exec (descriptor exhaustion), the JDK's spawn helper reports its
/// own texts instead, which vary from run to run; this text is kept (a documented deviation).
fn launch_error(err: &io::Error, cwd: Option<&str>) -> String {
    let dir = match cwd {
        Some(d) => format!(" (in directory \"{d}\")"),
        None => String::new(),
    };
    let detail = match err.raw_os_error() {
        Some(code) => format!("Exec failed, error: {code} ({}) ", strerror(code)),
        None => err.to_string(),
    };
    format!("Cannot run program \"/bin/sh\"{dir}: {detail}")
}

/// Java `SimpleTaskRunner.LiveLines`: one stream's output on its way to the live stream — whole
/// lines are passed on, the rest waits. Of each read, everything up to its last line break goes
/// out at once; what follows waits for its line break, or goes out as a piece once [`MAX_PENDING`]
/// bytes wait (a line that long does not wait for its end). At the end of the stream, what is left
/// is its last line and gets a line break — also when its earlier pieces have gone out and nothing
/// is left. When the live stream cannot be written to, this stream's output is no longer passed on
/// (it is still captured).
struct LiveLines {
    live: Live,
    pending: Vec<u8>,
    /// A piece of a long line went out, and its end has not.
    line_open: bool,
    failed: bool,
}

impl LiveLines {
    fn new(live: Live) -> LiveLines {
        LiveLines { live, pending: Vec::new(), line_open: false, failed: false }
    }

    fn write(&mut self, source: &[u8]) {
        if self.failed {
            return;
        }
        let after_last_line = source.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        self.pending.extend_from_slice(&source[..after_last_line]);
        if after_last_line > 0 {
            self.flush();
            self.line_open = false;
        }
        self.pending.extend_from_slice(&source[after_last_line..]);
        if self.pending.len() >= MAX_PENDING {
            self.flush();
            self.line_open = true;
        }
    }

    /// The stream ended: what is left is its last line.
    fn end(&mut self) {
        if self.failed || (self.pending.is_empty() && !self.line_open) {
            return;
        }
        self.pending.push(b'\n');
        self.flush();
    }

    fn flush(&mut self) {
        let written = {
            let mut live = lock(&self.live);
            live.write_all(&self.pending).and_then(|()| live.flush())
        };
        if written.is_err() {
            self.failed = true;
        }
        self.pending.clear();
    }
}

fn start_drainer(
    mut source: impl Read + Send + 'static,
    buf: Arc<BoundedOutputBuffer>,
    signal: Arc<Signal>,
    which: Stream,
    name: String,
    live: Option<Live>,
) -> io::Result<()> {
    thread::Builder::new().name(name).spawn(move || {
        let mut shown = live.map(LiveLines::new);
        let mut tmp = [0u8; 4096];
        loop {
            match source.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => {
                    buf.append(&tmp[..n]);
                    if let Some(shown) = shown.as_mut() {
                        shown.write(&tmp[..n]);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break, // stream closed
            }
        }
        if let Some(shown) = shown.as_mut() {
            shown.end();
        }
        signal.finish(which);
    })?;
    Ok(())
}

/// Java `SimpleTaskRunner`.
pub struct SimpleTaskRunner {
    tasks: Mutex<HashMap<String, Arc<TaskState>>>,
    next_id: AtomicI32,
    /// `None`: output is captured only.
    live: Option<Live>,
}

impl SimpleTaskRunner {
    /// A runner with no tasks yet (its ids start at `task-1`).
    pub fn new() -> SimpleTaskRunner {
        SimpleTaskRunner { tasks: Mutex::new(HashMap::new()), next_id: AtomicI32::new(0), live: None }
    }

    /// A runner that also writes every task's output — stdout and stderr, as the task's bytes — to
    /// `live` while the task runs (Java `new SimpleTaskRunner(OutputStream live)`, 0.48.0; the
    /// CLI's `--show-shell`). What a task returns is unchanged: the output is captured as before.
    /// It goes out in whole lines, so the lines of tasks running at the same time (in a `multi`
    /// block) follow one another instead of mixing; a last line without a line break gets one. A
    /// line longer than 64 KiB goes out in pieces. When a write to `live` fails, that stream of the
    /// task (its stdout or its stderr; one stream when the request merges them, as `SHELL` does) is
    /// no longer passed on, and is still captured.
    pub fn with_live(live: impl Write + Send + 'static) -> SimpleTaskRunner {
        let live: Box<dyn Write + Send> = Box::new(live);
        SimpleTaskRunner { tasks: Mutex::new(HashMap::new()), next_id: AtomicI32::new(0), live: Some(Arc::new(Mutex::new(live))) }
    }

    fn state(&self, task_id: &str) -> Option<Arc<TaskState>> {
        lock(&self.tasks).get(task_id).cloned()
    }

    /// `process.isAlive()` / `exitValue()` under the lock: true when this call saw the exit.
    fn poll_exit(state: &TaskState) -> bool {
        let mut p = lock(&state.proc);
        if !p.alive {
            return false;
        }
        let Some(child) = p.child.as_mut() else { return false };
        match child.try_wait() {
            Ok(Some(status)) => {
                p.exit_code = Some(exit_value(status));
                p.alive = false;
                p.stdin = None;
                true
            }
            _ => false,
        }
    }

    /// Java `checkProcess`: on exit, wait briefly for the drainers to read the remaining output.
    fn check_process(state: &TaskState) {
        if Self::poll_exit(state) {
            state.signal.join(Stream::Stdout, Duration::from_millis(500));
            state.signal.join(Stream::Stderr, Duration::from_millis(500));
        }
    }

    fn is_alive(state: &TaskState) -> bool {
        lock(&state.proc).alive
    }

    /// Java `toTask`.
    fn to_task(state: &TaskState) -> Task {
        Self::check_process(state);
        let (alive, exit_code) = {
            let p = lock(&state.proc);
            (p.alive, p.exit_code)
        };
        Task {
            task_id: state.task_id.clone(),
            run_id: state.run_id.clone(),
            thread_id: state.thread_id,
            thread_name: state.thread_name.clone(),
            command: state.command.clone(),
            pid: state.pid,
            alive,
            exit_code,
            start_time: state.start_time,
            status: Some(if alive {
                TaskStatus::Running
            } else if exit_code == Some(0) {
                TaskStatus::Completed
            } else {
                TaskStatus::Failed
            }),
            ..Task::default()
        }
    }

    /// Java `readOutput`.
    fn read_output(state: &TaskState, stderr: bool) -> String {
        Self::check_process(state);
        if stderr {
            state.stderr.snapshot()
        } else {
            state.stdout.snapshot()
        }
    }

    fn combined(state: &TaskState) -> String {
        let out = Self::read_output(state, false);
        let err = Self::read_output(state, true);
        if err.is_empty() {
            return out;
        }
        if out.is_empty() {
            return err;
        }
        format!("{out}\n{err}")
    }

    /// `pb.start()` with drainers.
    fn launch(&self, request: &TaskRequest, state: &TaskState) -> Result<(Child, Option<ChildStdin>), LaunchError> {
        if request.command.contains('\0') {
            // Checked by ProcessBuilder.start before the wrapped launch.
            return Err(LaunchError::Io("invalid null character in command".to_string()));
        }
        // `new File(cwd)` normalizes the path (repeated and trailing slashes) for chdir and the message.
        let cwd = request.cwd.as_deref().map(|d| crate::host::default::nio::normalize(d).unwrap_or_else(|_| d.to_string()));
        let io_err = |e: io::Error| LaunchError::Io(launch_error(&e, cwd.as_deref()));
        let merged = request.merge_error_to_stdout;
        // One launch at a time, from the first pipe to the parent's last write end: where pipes
        // get their close-on-exec flag only after creation (macOS), a concurrent launch could
        // otherwise inherit this task's output write end and hold its output open (the drainer
        // then sees end-of-file only when that other process exits).
        let launching = lock(&LAUNCH);
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(&request.command).stdin(Stdio::piped());
        if let Some(cwd) = &cwd {
            command.current_dir(cwd);
        }
        for (k, v) in &request.env {
            command.env(k, v);
        }
        let merged_reader = if merged {
            let (reader, writer) = io::pipe().map_err(io_err)?;
            let writer2 = writer.try_clone().map_err(io_err)?;
            command.stdout(writer).stderr(writer2);
            Some(reader)
        } else {
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            None
        };
        let spawned = command.spawn();
        drop(command); // close the parent's copies of the merged pipe's write end
        drop(launching);
        let mut child = spawned.map_err(io_err)?;
        let stdin = child.stdin.take();
        let id = &state.task_id;
        let started = match merged_reader {
            Some(reader) => {
                state.signal.finish(Stream::Stderr); // no stderr drainer (Java: null)
                start_drainer(reader, state.stdout.clone(), state.signal.clone(), Stream::Stdout, format!("drain-stdout-{id}"), self.live.clone())
            }
            None => {
                let out = child.stdout.take();
                let err = child.stderr.take();
                let mut result = Ok(());
                match out {
                    Some(out) => {
                        result = start_drainer(
                            out,
                            state.stdout.clone(),
                            state.signal.clone(),
                            Stream::Stdout,
                            format!("drain-stdout-{id}"),
                            self.live.clone(),
                        )
                    }
                    None => state.signal.finish(Stream::Stdout),
                }
                if result.is_ok() {
                    match err {
                        Some(err) => {
                            result = start_drainer(
                                err,
                                state.stderr.clone(),
                                state.signal.clone(),
                                Stream::Stderr,
                                format!("drain-stderr-{id}"),
                                self.live.clone(),
                            )
                        }
                        None => state.signal.finish(Stream::Stderr),
                    }
                }
                result
            }
        };
        if let Err(e) = started {
            // Java's Thread.start() failing is an Error; do not leave the process behind.
            let _ = child.kill();
            reap_later(child, stdin);
            return Err(LaunchError::Thread(format!("unable to create native thread: {e}")));
        }
        Ok((child, stdin))
    }
}

/// Why `launch` failed.
enum LaunchError {
    /// Java's `IOException` from `ProcessBuilder.start` (the task records it as stderr).
    Io(String),
    /// A drainer thread could not be started (an `Error` in Java: the call fails).
    Thread(String),
}

impl Default for SimpleTaskRunner {
    fn default() -> Self {
        SimpleTaskRunner::new()
    }
}

impl TaskRunner for SimpleTaskRunner {
    fn execute(&self, request: TaskRequest) -> Result<Task, String> {
        let task_id = format!("task-{}", self.next_id.fetch_add(1, Ordering::SeqCst).wrapping_add(1));
        // ProcessBuilder.environment().putAll(env): ProcessEnvironment's checks (unchecked
        // exceptions in Java, so the task is never registered).
        for (k, v) in &request.env {
            if k.contains('=') || k.contains('\0') {
                return Err(format!("Invalid environment variable name: \"{k}\""));
            }
            if v.contains('\0') {
                return Err(format!("Invalid environment variable value: \"{v}\""));
            }
        }
        let mut state = TaskState {
            task_id: task_id.clone(),
            run_id: request.run_id.clone(),
            thread_id: request.thread_id,
            thread_name: request.thread_name.clone(),
            command: request.command.clone(),
            start_time: now_ms(),
            pid: 0,
            stdout: Arc::new(BoundedOutputBuffer::new(MAX_OUTPUT_BYTES)),
            stderr: Arc::new(BoundedOutputBuffer::new(MAX_OUTPUT_BYTES)),
            signal: Arc::new(Signal::default()),
            proc: Mutex::new(Proc { child: None, stdin: None, exit_code: None, alive: true }),
        };
        match self.launch(&request, &state) {
            Ok((child, stdin)) => {
                let pid = child.id();
                state.pid = if pid <= i32::MAX as u32 { pid as i32 } else { 0 };
                let p = state.proc.get_mut().unwrap_or_else(|p| p.into_inner());
                p.child = Some(child);
                p.stdin = stdin;
            }
            Err(LaunchError::Thread(message)) => return Err(message),
            Err(LaunchError::Io(message)) => {
                let p = state.proc.get_mut().unwrap_or_else(|p| p.into_inner());
                p.alive = false;
                p.exit_code = Some(-1);
                state.signal.finish(Stream::Stdout);
                state.signal.finish(Stream::Stderr);
                state.stderr.append_text(&message);
            }
        }
        let state = Arc::new(state);
        lock(&self.tasks).insert(task_id, state.clone());
        Ok(Self::to_task(&state))
    }

    fn get_task(&self, task_id: &str) -> Result<Option<Task>, String> {
        Ok(self.state(task_id).map(|s| Self::to_task(&s)))
    }

    fn wait_for_completion(&self, task_id: &str, timeout_ms: i64) -> Result<Option<Task>, String> {
        let Some(state) = self.state(task_id) else { return Ok(None) };
        if lock(&state.proc).child.is_none() {
            return Ok(Some(Self::to_task(&state)));
        }
        if timeout_ms > 0 {
            // Java's `currentTimeMillis() + timeoutMs` wraps: a huge timeout returns at once.
            let deadline = now_ms().wrapping_add(timeout_ms);
            while Self::is_alive(&state) && now_ms() < deadline {
                thread::sleep(Duration::from_millis(50));
                Self::check_process(&state);
            }
        } else {
            // process.waitFor(): poll, woken early when an output pipe closes.
            let mut delay = Duration::from_millis(1);
            loop {
                let seen = state.signal.generation();
                if !Self::is_alive(&state) || lock(&state.proc).child.is_none() {
                    break;
                }
                if Self::poll_exit(&state) {
                    state.signal.join(Stream::Stdout, Duration::from_millis(500));
                    state.signal.join(Stream::Stderr, Duration::from_millis(500));
                    break;
                }
                state.signal.wait_change(seen, delay);
                delay = (delay * 2).min(Duration::from_millis(20));
            }
            Self::check_process(&state);
        }
        Ok(Some(Self::to_task(&state)))
    }

    /// Java `killTask` (`destroyTree`): SIGKILL to the task's `/bin/sh` and what it started (see
    /// the module docs).
    fn kill_task(&self, task_id: &str) -> Result<bool, String> {
        let Some(state) = self.state(task_id) else { return Ok(false) };
        {
            let p = lock(&state.proc);
            if !p.alive || p.child.is_none() {
                return Ok(false);
            }
        }
        destroy_tree(&state);
        Self::check_process(&state);
        Ok(true)
    }

    fn observe(&self, task_id: &str) -> Result<Option<TaskObservation>, String> {
        let Some(state) = self.state(task_id) else { return Ok(None) };
        Self::check_process(&state);
        let (alive, exit_code) = {
            let p = lock(&state.proc);
            (p.alive, p.exit_code)
        };
        let status = if alive {
            "running"
        } else if exit_code == Some(0) {
            "completed"
        } else {
            "failed"
        };
        Ok(Some(TaskObservation {
            task_id: task_id.to_string(),
            status: status.to_string(),
            alive,
            elapsed_ms: now_ms() - state.start_time,
            ..TaskObservation::default()
        }))
    }

    fn get_stdout(&self, task_id: &str) -> Result<String, String> {
        Ok(self.state(task_id).map(|s| Self::read_output(&s, false)).unwrap_or_default())
    }

    fn get_stderr(&self, task_id: &str) -> Result<String, String> {
        Ok(self.state(task_id).map(|s| Self::read_output(&s, true)).unwrap_or_default())
    }

    fn get_combined_output(&self, task_id: &str) -> Result<String, String> {
        Ok(self.state(task_id).map(|s| Self::combined(&s)).unwrap_or_default())
    }

    /// The in-memory buffers are already capped, so the full read is bounded; trim to the tail
    /// (never starting mid-sequence) if the caller wants less. `0` means everything.
    fn get_combined_output_tail(&self, task_id: &str, max_bytes: usize) -> Result<String, String> {
        let combined = self.get_combined_output(task_id)?;
        if max_bytes == 0 || combined.len() <= max_bytes {
            return Ok(combined);
        }
        let bytes = combined.as_bytes();
        let mut offset = bytes.len() - max_bytes;
        while offset < bytes.len() && (bytes[offset] & 0xC0) == 0x80 {
            offset += 1;
        }
        Ok(combined[offset..].to_string())
    }

    fn get_exit_code(&self, task_id: &str) -> Result<Option<i32>, String> {
        let Some(state) = self.state(task_id) else { return Ok(None) };
        Self::check_process(&state);
        let exit_code = lock(&state.proc).exit_code;
        Ok(exit_code)
    }

    fn release_task(&self, task_id: &str) {
        let Some(state) = lock(&self.tasks).remove(task_id) else { return };
        state.signal.join(Stream::Stdout, Duration::from_millis(100));
        state.signal.join(Stream::Stderr, Duration::from_millis(100));
        let mut p = lock(&state.proc);
        let child = p.child.take();
        let stdin = p.stdin.take();
        if let Some(child) = child {
            if p.alive {
                reap_later(child, stdin);
            }
        }
    }

    fn shutdown(&self) {
        let states: Vec<Arc<TaskState>> = lock(&self.tasks).drain().map(|(_, s)| s).collect();
        for state in &states {
            if lock(&state.proc).alive {
                destroy_tree(state);
            }
            state.signal.join(Stream::Stdout, Duration::from_millis(200));
            state.signal.join(Stream::Stderr, Duration::from_millis(200));
        }
        for state in states {
            let mut p = lock(&state.proc);
            let child = p.child.take();
            let stdin = p.stdin.take();
            if let (Some(child), true) = (child, p.alive) {
                reap_later(child, stdin);
            }
        }
    }
}

impl Drop for SimpleTaskRunner {
    /// Tasks still held when the runner goes away keep running (as in Java); their processes
    /// are reaped in the background so they do not linger as zombies.
    fn drop(&mut self) {
        let tasks = std::mem::take(self.tasks.get_mut().unwrap_or_else(|p| p.into_inner()));
        for (_, state) in tasks {
            let mut p = lock(&state.proc);
            let child = p.child.take();
            let stdin = p.stdin.take();
            if let (Some(child), true) = (child, p.alive) {
                reap_later(child, stdin);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_buffer_keeps_newest_bytes() {
        let b = BoundedOutputBuffer::new(8);
        b.append(b"abcdef");
        b.append(b"ghij");
        assert_eq!(b.snapshot(), "cdefghij");
        b.append(b"0123456789");
        assert_eq!(b.snapshot(), "23456789");
        b.append(b"");
        assert_eq!(b.snapshot(), "23456789");
    }

    #[test]
    fn snapshot_skips_a_cut_utf8_sequence() {
        let b = BoundedOutputBuffer::new(3);
        b.append("a€b".as_bytes()); // 61 E2 82 AC 62: the cap cuts into the euro sign
        assert_eq!(b.snapshot(), "b");
        let b = BoundedOutputBuffer::new(4);
        b.append("x€b".as_bytes());
        assert_eq!(b.snapshot(), "€b");
    }

    #[test]
    fn launch_error_text() {
        let e = io::Error::from_raw_os_error(2);
        assert_eq!(
            launch_error(&e, Some("/nope")),
            "Cannot run program \"/bin/sh\" (in directory \"/nope\"): Exec failed, error: 2 (No such file or directory) "
        );
    }
}
