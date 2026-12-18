//! `propertee2 --dap`: a Debug Adapter Protocol server over stdio (Java `cli/Dap`, 0.24.0) — the
//! bridge that gives the VS Code extension real breakpoints and stepping. VS Code spawns this
//! process per debug session (`DebugAdapterExecutable(command, [...commandArgs, "--dap"])`) and
//! speaks DAP to it directly; the launch configuration (`program`, `props`, `args`, `noDebug`,
//! `moduleRoot`) arrives in the `launch` request.
//!
//! Threading (Java's Query/Resume pattern): the calling thread reads framed requests; the script
//! runs on its own thread (inside `Session::eval`, on the engine's dedicated big-stack thread),
//! whose [`DebugHandler`] blocks on a command channel at each break — holding the baton, so the
//! whole run is frozen (all-stop). The paused frame is only valid on the thread running the
//! script, so every frame access (stack, variables, evaluate) is shipped to it as a query closure
//! and answered through a reply channel (5 s timeout, like Java's `CompletableFuture.get`);
//! resume commands end the break, arming a step first when asked.
//!
//! Kept minimal by design (as Java): the main thread plus the currently paused `multi` worker are
//! exposed, flat variables (values as JSON, [`crate::repl::show`]; in display form until Java
//! 0.58.0), breakpoints verified optimistically, no `pause` request; `disconnect`/`terminate` end
//! the process (a still-running script dies with it). `noDebug` runs without a handler:
//! breakpoints and `debug` statements are no-ops.
//!
//! `--show-shell` and `--show-result` (Java 0.58.0, [`DapOptions`]) come from the command line the
//! server was started with, not from the launch request — an IDE keeps them among the runtime's
//! arguments, where its plain run finds them too. With the first, what `SHELL` commands print
//! goes out as `stderr` output events while they run, where script mode writes it to stderr;
//! with the second, the script's result follows its output as one more `stdout` line, as in
//! script mode.
//!
//! The engine session is built on the script thread when the run starts (Java builds it at
//! `launch`; nothing about it is observable before the run). Until then this side keeps the
//! session's breakpoint sets itself (a shadow registry); once the run starts the script thread
//! hands back the live sets for mid-run `setBreakpoints` — the entry's and the shadowed modules'
//! at once, then, after reading the program, those of every module it imports (resolved up
//! front, so a breakpoint first set in a module mid-run still reaches it). No file is read
//! before the first hand-back, so a program read that blocks never holds up a request.

use crate::console::{io_message, lock};
use crate::dap_wire::{as_list, as_map, echo_field, int_or_zero, obj, FrameError, FrameReader, Wire};
use crate::file_module_resolver::FileModuleResolver;
use crate::repl::show;
use crate::script::{self, ResultLine};
use crate::{java, wiring};
use propertee_core::host::default::jstring::decode_lossy;
use propertee_core::host::default::read_string;
use propertee_core::interp::{
    BreakReason, BreakReply, Breakpoints, DebugCommand, DebugFrame, DebugHandler, EvalError, Sink, ThreadEnd,
    ThreadInfo, ThreadObserver,
};
use propertee_core::module::{ModuleRequest, ModuleResolver};
use propertee_core::parser;
use propertee_core::task::{SimpleTaskRunner, TaskRunner};
use propertee_core::value::{format, Obj, Value};
use propertee_core::{EngineError, Session, TeeError};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How long a frame query waits for the paused run (Java: `result.get(5, SECONDS)`).
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(5);

/// The `pause` request's failure message.
pub const PAUSE_UNSUPPORTED: &str =
    "pause is not supported — a ProperTee run breaks at debug statements, breakpoints, and steps";

/// The `launch` failure when no program is given.
pub const NO_PROGRAM: &str = "No \"program\" set in the launch configuration.";

// ---- the engine seam ------------------------------------------------------------------------

/// What a run needs to build its session (Java `openSession`'s engine wiring).
#[derive(Clone)]
pub struct SessionConfig {
    /// The launch `program`, as given.
    pub program_path: String,
    /// The entry's source id: [`java::canonical_source_id`] of the program.
    pub source_id: String,
    /// The launch `props` (the session's built-in properties).
    pub props: Obj,
    /// The launch `args` (`_ARGS`).
    pub args: Vec<String>,
    /// Imports, from the launch `moduleRoot` (default: the program's directory).
    pub resolver: Arc<FileModuleResolver>,
    /// The server's SHELL runner (shut down when the server ends).
    pub task_runner: Arc<SimpleTaskRunner>,
    /// Who is told of the run's threads: what sends the progress events to a client that
    /// reports progress (Rust only), else no one.
    pub thread_observer: Option<Arc<dyn ThreadObserver>>,
}

/// The session operations the server uses (Java `Engine.Session`).
pub trait DapSession {
    /// [`Session::set_debug_handler`]: attach the server's handler.
    fn set_debug_handler(&mut self, handler: Box<dyn DebugHandler>);
    /// [`Session::debug_breakpoints`]: the entry's live breakpoint lines.
    fn debug_breakpoints(&self) -> Breakpoints;
    /// [`Session::debug_breakpoints_for`]: an imported source's live breakpoint lines.
    fn debug_breakpoints_for(&self, source_id: &str) -> Breakpoints;
    /// [`Session::eval`]: run the program.
    fn eval(&mut self, source: &str) -> Result<Option<Value>, EngineError>;
    /// [`Session::result`]: the program's result (`--show-result`).
    fn result(&self) -> Result<Value, TeeError>;
}

impl DapSession for Session {
    fn set_debug_handler(&mut self, handler: Box<dyn DebugHandler>) {
        Session::set_debug_handler(self, Some(handler));
    }

    fn debug_breakpoints(&self) -> Breakpoints {
        Session::debug_breakpoints(self)
    }

    fn debug_breakpoints_for(&self, source_id: &str) -> Breakpoints {
        Session::debug_breakpoints_for(self, source_id)
    }

    fn eval(&mut self, source: &str) -> Result<Option<Value>, EngineError> {
        Session::eval(self, source)
    }

    fn result(&self) -> Result<Value, TeeError> {
        Session::result(self)
    }
}

/// Builds sessions; called on the script thread.
pub trait DapBackend: Send + Sync {
    /// A session for `config` whose output goes to `out` and `err`. A failure the script's
    /// `onerror` handler follows is reported on `out` before the handler runs, as the line
    /// `Runtime error: <report>` (spec v0.37.0); the run then fails with
    /// [`EngineError::Handled`], which the server does not print again.
    fn open_session(&self, config: &SessionConfig, out: Sink, err: Sink) -> Box<dyn DapSession>;
}

/// The real backend: `Engine` + `Session` wired like Java's `openSession`.
pub struct EngineBackend;

impl DapBackend for EngineBackend {
    fn open_session(&self, config: &SessionConfig, out: Sink, err: Sink) -> Box<dyn DapSession> {
        let mut engine =
            wiring::engine(config.task_runner.clone(), config.args.clone(), &config.source_id, config.resolver.clone());
        engine.set_thread_observer(config.thread_observer.clone());
        // Java: `setFailureReporter(e -> output("stdout", "Runtime error: " + e.positioned() + "\n"))`
        // — the event `out` sends for that line, so the reporter writes through the same sink.
        let out = Arc::new(Mutex::new(out));
        let reported = out.clone();
        engine.set_failure_reporter(Some(Arc::new(move |e: &TeeError| {
            (lock(&reported))(&format!("Runtime error: {}", e.positioned()));
        })));
        Box::new(engine.session(&config.props, Box::new(move |line: &str| (lock(&out))(line)), err))
    }
}

// ---- shared state ---------------------------------------------------------------------------

/// Java's volatile `paused` / `pausedThreadId` / `pausedThreadName`.
struct Paused {
    paused: AtomicBool,
    /// DAP ids are 1-based: core main id 0 maps to 1, worker N to N + 1.
    thread_id: AtomicI32,
    thread_name: Mutex<String>,
}

impl Paused {
    fn new() -> Paused {
        Paused { paused: AtomicBool::new(false), thread_id: AtomicI32::new(1), thread_name: Mutex::new("main".to_string()) }
    }

    fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
}

/// How a resume command continues the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resume {
    Continue,
    Next,
    StepIn,
    StepOut,
}

type Job = Box<dyn FnOnce(&mut dyn DebugFrame) + Send>;

/// Java `Dap.Cmd`: a resume, or a query to run against the paused frame.
enum Cmd {
    Resume(Resume),
    Query(Job),
}

/// The session's breakpoint sets as the request side reaches them.
enum Registry {
    /// No session yet (Java `session == null`): `setBreakpoints` is stashed.
    None,
    /// Launched, run not started: the session's sets, kept here until the run builds it.
    Shadow(ShadowSets),
    /// Run started: the live sets, once the script thread has published them.
    Live(Arc<LiveSlot>),
}

#[derive(Clone, Default)]
struct ShadowSets {
    main: BTreeSet<u32>,
    modules: Vec<(String, BTreeSet<u32>)>,
}

impl ShadowSets {
    fn module(&mut self, id: &str) -> &mut BTreeSet<u32> {
        let i = match self.modules.iter().position(|(k, _)| k == id) {
            Some(i) => i,
            None => {
                self.modules.push((id.to_string(), BTreeSet::new()));
                self.modules.len() - 1
            }
        };
        &mut self.modules[i].1
    }
}

/// The live sets handed back by the script thread.
struct LiveSets {
    main: Breakpoints,
    modules: HashMap<String, Breakpoints>,
}

enum LiveState {
    Waiting,
    Ready(LiveSets),
    /// No debugger in this run (`noDebug`) or the run is gone: breakpoints have no effect.
    Unavailable,
}

struct LiveSlot {
    state: Mutex<LiveState>,
    ready: Condvar,
}

impl LiveSlot {
    fn new() -> LiveSlot {
        LiveSlot { state: Mutex::new(LiveState::Waiting), ready: Condvar::new() }
    }

    fn publish(&self, state: LiveState) {
        *lock(&self.state) = state;
        self.ready.notify_all();
    }

    /// Make the session's sets of the modules the run imports the ones `setBreakpoints` edits
    /// (Java's `debugBreakpoints(sourceId)` is get-or-create on the live session). A set the
    /// request side created for one of them before the imports were known hands over its lines.
    fn adopt_modules(&self, ids: Vec<String>, live_for: impl Fn(&str) -> Breakpoints) {
        let mut state = lock(&self.state);
        let LiveState::Ready(live) = &mut *state else { return };
        for id in ids {
            let set = live_for(&id);
            match live.modules.entry(id) {
                Entry::Occupied(mut held) => {
                    if !Arc::ptr_eq(held.get(), &set) {
                        let lines = lock(held.get()).clone();
                        *lock(&set) = lines;
                        held.insert(set);
                    }
                }
                Entry::Vacant(slot) => {
                    slot.insert(set);
                }
            }
        }
    }
}

/// Marks the slot unavailable if the script thread dies before publishing.
struct PublishGuard(Arc<LiveSlot>);

impl Drop for PublishGuard {
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        if matches!(*state, LiveState::Waiting) {
            *state = LiveState::Unavailable;
            self.0.ready.notify_all();
        }
    }
}

fn replace_lines(set: &mut BTreeSet<u32>, lines: &[i32]) {
    set.clear();
    set.extend(lines.iter().filter_map(|&l| u32::try_from(l).ok()));
}

// ---- the server -----------------------------------------------------------------------------

/// The options the server takes from its command line (Java 0.58.0: `propertee2 [--show-shell]
/// [--show-result] --dap`), not from the launch request.
#[derive(Clone, Copy, Debug, Default)]
pub struct DapOptions {
    /// `--show-shell`: what SHELL commands print goes out as `stderr` output events while they run.
    pub show_shell: bool,
    /// `--show-result`: the script's result follows its output as one more `stdout` line — the
    /// line script mode prints; after a failure, the value an `onerror` handler returned.
    pub show_result: bool,
}

/// Java `Dap.ShellOutput` (0.58.0): where `--show-shell` sends what SHELL commands print. The
/// runner writes whole lines and flushes, and each flush becomes a `stderr` output event. The
/// bytes are the commands', read as UTF-8 as Java's `new String(bytes, UTF_8)` reads them; a
/// character a long line was cut inside waits for its other bytes.
struct ShellOutput {
    wire: Arc<Wire>,
    pending: Vec<u8>,
}

impl Write for ShellOutput {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let end = complete_utf8(&self.pending);
        if end > 0 {
            let text = decode_lossy(&self.pending[..end]);
            self.pending.drain(..end);
            output(&self.wire, "stderr", &text);
        }
        Ok(())
    }
}

/// How much of `bytes` [`ShellOutput`] passes on: all of it, but for a UTF-8 character still
/// missing bytes at the end — one whose lead byte is within the last three (Java's look-back).
fn complete_utf8(bytes: &[u8]) -> usize {
    let len = bytes.len();
    for i in (len.saturating_sub(3)..len).rev() {
        let b = bytes[i];
        if b & 0xC0 == 0x80 {
            continue; // a continuation byte: look further back
        }
        let needed = if b >= 0xF0 {
            4
        } else if b >= 0xE0 {
            3
        } else if b >= 0xC0 {
            2
        } else {
            1
        };
        return if i + needed > len { i } else { len };
    }
    len
}

/// The progress events of a run whose client reports progress (`supportsProgressReporting` in
/// `initialize`; Rust only, R-DAP-6). Each thread that calls `PROGRESS` has a progress of its own,
/// `thread-<DAP thread id>`: its first call starts it (`progressStart`, titled with the thread's
/// key in its block's result collection, `main` for the main thread), a later call that changes
/// the message updates it (`progressUpdate`), and it ends when the thread ends (`progressEnd`) —
/// the main thread's, and any other still open, when the script ends. The message is the value
/// as `PRINT` writes it (the observer's own copy, so a `FILE_LINES` array read for it is read
/// only there). Events go out on the script thread, in order with its output.
struct DapProgress {
    wire: Arc<Wire>,
    state: Mutex<ProgressState>,
}

#[derive(Default)]
struct ProgressState {
    /// The key of each announced worker that has not ended, by core thread id.
    keys: HashMap<i32, String>,
    /// The last message sent for each thread whose progress is open, by core thread id.
    open: BTreeMap<i32, String>,
}

impl DapProgress {
    fn new(wire: Arc<Wire>) -> DapProgress {
        DapProgress { wire, state: Mutex::new(ProgressState::default()) }
    }

    /// The progress id of core thread `id` (DAP thread ids are 1-based: the main thread is 1).
    fn progress_id(id: i32) -> Value {
        Value::string(format!("thread-{}", id.saturating_add(1)))
    }

    /// The script has ended: every progress still open ends, the main thread's included.
    fn finish(&self) {
        let open = std::mem::take(&mut lock(&self.state).open);
        for id in open.into_keys() {
            event(&self.wire, "progressEnd", obj([("progressId", DapProgress::progress_id(id))]));
        }
    }
}

impl ThreadObserver for DapProgress {
    fn created(&self, thread: &ThreadInfo) {
        lock(&self.state).keys.insert(thread.id, thread.key.clone());
    }

    fn ended(&self, id: i32, _: &ThreadEnd) {
        let mut state = lock(&self.state);
        state.keys.remove(&id);
        if state.open.remove(&id).is_some() {
            event(&self.wire, "progressEnd", obj([("progressId", DapProgress::progress_id(id))]));
        }
    }

    fn progress(&self, id: i32, value: &Value) {
        let message = format::display(value).unwrap_or_else(|e| e.message);
        let mut state = lock(&self.state);
        match state.open.get_mut(&id) {
            None => {
                let title = match state.keys.get(&id) {
                    Some(key) => key.clone(),
                    None => "main".to_string(),
                };
                state.open.insert(id, message.clone());
                event(
                    &self.wire,
                    "progressStart",
                    obj([
                        ("progressId", DapProgress::progress_id(id)),
                        ("title", Value::string(title)),
                        ("message", Value::string(message)),
                    ]),
                );
            }
            Some(last) if *last != message => {
                last.clone_from(&message);
                event(
                    &self.wire,
                    "progressUpdate",
                    obj([("progressId", DapProgress::progress_id(id)), ("message", Value::string(message))]),
                );
            }
            Some(_) => {} // the same message again: nothing new to show
        }
    }
}

/// The DAP server (Java `cli/Dap`).
pub struct Dap {
    wire: Arc<Wire>,
    backend: Arc<dyn DapBackend>,
    task_runner: Arc<SimpleTaskRunner>,
    show_result: bool,
    stack_size: usize,
    paused: Arc<Paused>,
    cmds: Sender<Cmd>,
    cmd_rx: Arc<Mutex<Receiver<Cmd>>>,
    query_timeout: Duration,
    launch_args: Obj,
    program_path: Option<String>,
    /// The session configuration of the last successful launch.
    launch: Option<(SessionConfig, bool)>,
    /// Java `pendingBreakpoints` (a `LinkedHashMap` with nullable keys).
    pending: Vec<(Option<String>, Vec<i32>)>,
    registry: Registry,
    launched: bool,
    configured: bool,
    started: bool,
    exit_after_reply: bool,
    /// The client reports progress (`supportsProgressReporting` in `initialize`).
    progress_reporting: bool,
    /// The progress events of the launched run, when the client reports progress.
    progress: Option<Arc<DapProgress>>,
}

impl Dap {
    /// A server writing framed messages to `out`; `stack_size` is the script thread's stack.
    pub fn new(out: impl Write + Send + 'static, backend: Arc<dyn DapBackend>, stack_size: usize) -> Dap {
        Dap::with_options(out, backend, stack_size, DapOptions::default())
    }

    /// [`Dap::new`] for a server started as `propertee2 [--show-shell] [--show-result] --dap`.
    pub fn with_options(
        out: impl Write + Send + 'static,
        backend: Arc<dyn DapBackend>,
        stack_size: usize,
        options: DapOptions,
    ) -> Dap {
        let (cmds, cmd_rx) = mpsc::channel();
        let wire = Arc::new(Wire::new(out));
        let task_runner = if options.show_shell {
            SimpleTaskRunner::with_live(ShellOutput { wire: wire.clone(), pending: Vec::new() })
        } else {
            SimpleTaskRunner::new()
        };
        Dap {
            wire,
            backend,
            task_runner: Arc::new(task_runner),
            show_result: options.show_result,
            stack_size,
            paused: Arc::new(Paused::new()),
            cmds,
            cmd_rx: Arc::new(Mutex::new(cmd_rx)),
            query_timeout: QUERY_TIMEOUT,
            launch_args: Obj::new(),
            program_path: None,
            launch: None,
            pending: Vec::new(),
            registry: Registry::None,
            launched: false,
            configured: false,
            started: false,
            exit_after_reply: false,
            progress_reporting: false,
            progress: None,
        }
    }

    /// How long a frame query waits for the paused run ([`QUERY_TIMEOUT`] by default).
    pub fn set_query_timeout(&mut self, timeout: Duration) {
        self.query_timeout = timeout;
    }

    /// Java `Dap.run`: the read-dispatch loop. Returns at end of input or after a
    /// `disconnect`/`terminate` reply; `Err` is the message for `propertee2: --dap: <message>`
    /// (exit 1): the input failed or carried a frame Java cannot handle, or a request Java
    /// cannot answer (its `seq` or `command` holds a numeral too large to represent).
    pub fn run(mut self, input: impl BufRead) -> Result<(), String> {
        let mut reader = FrameReader::new(input);
        let result = loop {
            match reader.read_message() {
                Ok(Some(message)) => {
                    if matches!(message.get("type"), Some(Value::Str(t)) if &**t == "request") {
                        if let Some(why) = unanswerable(&message) {
                            break Err(why);
                        }
                        self.dispatch(&message);
                    }
                    if self.exit_after_reply {
                        break Ok(());
                    }
                }
                Ok(None) => break Ok(()),
                Err(FrameError::Io(e)) => break Err(io_message(&e)),
                Err(FrameError::Malformed(m)) => break Err(m),
            }
        };
        // The session is over: nothing more goes out (Java exits the process here), and a
        // paused run is quit rather than resumed once this server is dropped.
        self.wire.close();
        self.task_runner.shutdown();
        result
    }

    // ---- request dispatch ------------------------------------------------------------------

    fn dispatch(&mut self, request: &Obj) {
        let command = java::value_of(request.get("command"));
        let args = as_map(request.get("arguments"));
        if let Err(message) = self.handle(&command, request, &args) {
            self.respond(request, None, false, Some(message));
        }
    }

    /// One request; `Err(message)` = a failure response (Java's catch-all in `dispatch`).
    fn handle(&mut self, command: &str, request: &Obj, args: &Obj) -> Result<(), String> {
        match command {
            "initialize" => {
                // Rust only: a client that reports progress gets the threads' `PROGRESS`
                self.progress_reporting = matches!(args.get("supportsProgressReporting"), Some(Value::Bool(true)));
                self.ok(
                    request,
                    obj([
                        ("supportsConfigurationDoneRequest", Value::Bool(true)),
                        ("supportsEvaluateForHovers", Value::Bool(true)),
                        ("supportsTerminateRequest", Value::Bool(true)),
                    ]),
                );
                self.event("initialized", Obj::new());
            }
            "launch" => {
                self.launch_args = args.clone();
                self.program_path = match args.get("program") {
                    Some(Value::Str(p)) => Some(p.to_string()),
                    _ => None,
                };
                if self.program_path.is_none() {
                    self.respond(request, None, false, Some(NO_PROGRAM.to_string()));
                    return Ok(());
                }
                self.open_session()?;
                self.launched = true;
                self.ok(request, Obj::new());
                self.maybe_start();
            }
            "setBreakpoints" => {
                let source_path = match as_map(args.get("source")).get("path") {
                    Some(Value::Str(p)) => Some(java::canonical_source_id(p)?),
                    _ => self.program_path.clone(),
                };
                let lines: Vec<i32> = as_list(args.get("breakpoints"))
                    .iter()
                    .filter_map(|bp| match as_map(Some(bp)).get("line") {
                        Some(Value::Int(l)) => i32::try_from(*l).ok(), // Java `instanceof Integer`
                        _ => None,
                    })
                    .collect();
                self.set_breakpoints(source_path, &lines)?;
                let verified: Vec<Value> = lines
                    .iter()
                    .map(|&l| Value::object(obj([("verified", Value::Bool(true)), ("line", Value::from(l))])))
                    .collect();
                self.ok(request, obj([("breakpoints", Value::array(verified))]));
            }
            "setExceptionBreakpoints" | "setFunctionBreakpoints" => self.ok(request, Obj::new()),
            "configurationDone" => {
                self.configured = true;
                self.ok(request, Obj::new());
                self.maybe_start();
            }
            "threads" => {
                let threads = self.dap_threads();
                self.ok(request, obj([("threads", Value::array(threads))]));
            }
            "stackTrace" => {
                let requested = int_or_zero(args.get("threadId"));
                let frames = if self.paused.is_paused()
                    && (requested == 0 || requested == self.paused.thread_id.load(Ordering::SeqCst))
                {
                    let program = self.program_path.clone().unwrap_or_default();
                    self.query(move |f| build_stack(f, &program))?
                } else {
                    Vec::new()
                };
                let total = Value::from(i32::try_from(frames.len()).unwrap_or(i32::MAX));
                self.ok(request, obj([("stackFrames", Value::array(frames)), ("totalFrames", total)]));
            }
            "scopes" => {
                let scope = |name: &str, reference: i32| {
                    Value::object(obj([
                        ("name", Value::string(name)),
                        ("variablesReference", Value::from(reference)),
                        ("expensive", Value::Bool(false)),
                    ]))
                };
                self.ok(request, obj([("scopes", Value::array(vec![scope("Locals", 1001), scope("Globals", 1002)]))]));
            }
            "variables" => {
                let reference = int_or_zero(args.get("variablesReference"));
                let vars = if self.paused.is_paused() {
                    self.query(move |f| render_scope(f, reference))??
                } else {
                    Vec::new()
                };
                self.ok(request, obj([("variables", Value::array(vars))]));
            }
            "evaluate" => {
                if !self.paused.is_paused() {
                    self.respond(request, None, false, Some("not paused".to_string()));
                    return Ok(());
                }
                let expr = java::value_of(args.get("expression"));
                let evaluated = self.query(move |f| f.eval(&expr))?;
                let shown = match evaluated {
                    Ok(None) => Ok(String::new()),
                    Ok(Some(v)) => show(&v).map_err(|e| e.positioned()),
                    Err(EvalError::Syntax(e)) => Err(e.message),
                    Err(EvalError::Runtime(e)) => Err(e.positioned()),
                };
                match shown {
                    Ok(result) => self.ok(
                        request,
                        obj([("result", Value::string(result)), ("variablesReference", Value::Int(0))]),
                    ),
                    Err(message) => self.respond(request, None, false, Some(message)),
                }
            }
            // The response goes out before the script resumes — one of the orders Java's
            // resume-then-respond race produces, made deterministic.
            "continue" => {
                self.ok(request, obj([("allThreadsContinued", Value::Bool(true))]));
                self.resume(Resume::Continue);
            }
            "next" => {
                self.ok(request, Obj::new());
                self.resume(Resume::Next);
            }
            "stepIn" => {
                self.ok(request, Obj::new());
                self.resume(Resume::StepIn);
            }
            "stepOut" => {
                self.ok(request, Obj::new());
                self.resume(Resume::StepOut);
            }
            "pause" => self.respond(request, None, false, Some(PAUSE_UNSUPPORTED.to_string())),
            "disconnect" | "terminate" => {
                self.ok(request, Obj::new());
                self.exit_after_reply = true; // the process ends; a still-running script dies with it
            }
            _ => self.ok(request, Obj::new()),
        }
        Ok(())
    }

    // ---- session & script thread ---------------------------------------------------------

    /// Java `openSession`: the engine wiring of the launch (built when the run starts).
    fn open_session(&mut self) -> Result<(), String> {
        let program = self.program_path.clone().unwrap_or_default();
        let props = as_map(self.launch_args.get("props"));
        let args: Vec<String> = as_list(self.launch_args.get("args")).iter().map(|a| java::value_of(Some(a))).collect();
        if program.contains('\0') {
            return Err(format!("Nul character not allowed: {program}"));
        }
        let entry = java::absolute_normalized(Path::new(&program));
        let module_root: PathBuf = match self.launch_args.get("moduleRoot") {
            Some(Value::Str(root)) => {
                if root.contains('\0') {
                    return Err(format!("Nul character not allowed: {root}"));
                }
                PathBuf::from(&**root)
            }
            _ => java::parent_of(&entry),
        };
        let source_id = java::canonical_source_id(&program)?;
        let resolver = Arc::new(FileModuleResolver::new(&module_root)?);
        // Java builds the session here, and its constructor refuses a property holding Infinity
        // or NaN (spec v0.36.0) — from a launch request, a numeral too large to represent
        for (name, value) in props.iter() {
            if let Ok(Some(refused)) = format::host_non_finite(value, name) {
                return Err(refused);
            }
        }
        let no_debug = matches!(self.launch_args.get("noDebug"), Some(Value::Bool(true)));
        self.progress = self.progress_reporting.then(|| Arc::new(DapProgress::new(self.wire.clone())));
        let config = SessionConfig {
            program_path: program,
            source_id,
            props,
            args,
            resolver,
            task_runner: self.task_runner.clone(),
            thread_observer: self.progress.clone().map(|p| p as Arc<dyn ThreadObserver>),
        };
        self.launch = Some((config, no_debug));
        self.registry = Registry::Shadow(ShadowSets::default());
        if !no_debug {
            for (source_id, lines) in self.pending.clone() {
                self.set_breakpoints(source_id, &lines)?;
            }
        }
        Ok(())
    }

    /// Java `setBreakpoints(sourceId, lines)`: stash before a session exists, else replace the
    /// lines of the entry's set or of the module's.
    fn set_breakpoints(&mut self, source_id: Option<String>, lines: &[i32]) -> Result<(), String> {
        let source_id = match source_id {
            None => self.program_path.clone(),
            Some(id) => Some(java::canonical_source_id(&id)?),
        };
        if matches!(self.registry, Registry::None) {
            match self.pending.iter_mut().find(|(k, _)| *k == source_id) {
                Some(entry) => entry.1 = lines.to_vec(),
                None => self.pending.push((source_id, lines.to_vec())),
            }
            return Ok(());
        }
        let program_id = java::canonical_source_id(self.program_path.as_deref().unwrap_or_default())?;
        let id = source_id.unwrap_or_default();
        let is_entry = program_id == id;
        match &mut self.registry {
            Registry::None => {}
            Registry::Shadow(sets) => {
                let target = if is_entry { &mut sets.main } else { sets.module(&id) };
                replace_lines(target, lines);
            }
            Registry::Live(slot) => {
                let mut state = lock(&slot.state);
                while matches!(*state, LiveState::Waiting) {
                    state = slot.ready.wait(state).unwrap_or_else(|p| p.into_inner());
                }
                if let LiveState::Ready(live) = &mut *state {
                    let target = if is_entry {
                        live.main.clone()
                    } else {
                        // A source the run never imported gets a set nobody consults (as Java).
                        live.modules.entry(id).or_insert_with(|| Arc::new(Mutex::new(BTreeSet::new()))).clone()
                    };
                    replace_lines(&mut lock(&target), lines);
                }
            }
        }
        Ok(())
    }

    /// Java `maybeStart`: run once both `launch` and `configurationDone` have arrived.
    fn maybe_start(&mut self) {
        if !self.launched || !self.configured || self.started {
            return;
        }
        let Some((config, no_debug)) = self.launch.clone() else { return };
        self.started = true;
        let shadow = match std::mem::replace(&mut self.registry, Registry::None) {
            Registry::Shadow(sets) => sets,
            _ => ShadowSets::default(),
        };
        let slot = Arc::new(LiveSlot::new());
        self.registry = Registry::Live(slot.clone());
        let run = ScriptRun {
            backend: self.backend.clone(),
            config,
            program_path: self.program_path.clone().unwrap_or_default(),
            no_debug,
            show_result: self.show_result,
            shadow,
            slot: slot.clone(),
            wire: self.wire.clone(),
            paused: self.paused.clone(),
            cmds: self.cmd_rx.clone(),
            progress: self.progress.clone(),
        };
        let spawned = std::thread::Builder::new()
            .name("propertee2-dap-script".to_string())
            .stack_size(self.stack_size)
            .spawn(move || run.run());
        if let Err(e) = spawned {
            slot.publish(LiveState::Unavailable);
            output(&self.wire, "stderr", &format!("propertee2: cannot start the script thread: {e}\n"));
            self.event("exited", obj([("exitCode", Value::Int(1))]));
            self.event("terminated", Obj::new());
        }
    }

    fn resume(&self, how: Resume) {
        let _ = self.cmds.send(Cmd::Resume(how));
    }

    /// Run `f` against the paused frame, on the thread running the script (Java `query`).
    fn query<T: Send + 'static>(&self, f: impl FnOnce(&mut dyn DebugFrame) -> T + Send + 'static) -> Result<T, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |frame: &mut dyn DebugFrame| {
            let _ = tx.send(f(frame));
        });
        let _ = self.cmds.send(Cmd::Query(job));
        rx.recv_timeout(self.query_timeout).map_err(|_| "TimeoutException".to_string())
    }

    fn dap_threads(&self) -> Vec<Value> {
        let thread = |id: i32, name: String| Value::object(obj([("id", Value::from(id)), ("name", Value::string(name))]));
        let mut threads = vec![thread(1, "main".to_string())];
        let id = self.paused.thread_id.load(Ordering::SeqCst);
        if self.paused.is_paused() && id != 1 {
            let name = lock(&self.paused.thread_name).clone();
            threads.push(thread(id, format!("{name} (worker {})", id - 1)));
        }
        threads
    }

    // ---- wire ----------------------------------------------------------------------------

    fn respond(&self, request: &Obj, body: Option<Obj>, success: bool, message: Option<String>) {
        let mut response = obj([
            ("type", Value::string("response")),
            ("request_seq", echo_field(request, "seq")),
            ("command", echo_field(request, "command")),
            ("success", Value::Bool(success)),
        ]);
        if let Some(message) = message {
            response.insert("message", Value::string(message));
        }
        if let Some(body) = body {
            response.insert("body", Value::object(body));
        }
        self.wire.send(response);
    }

    fn ok(&self, request: &Obj, body: Obj) {
        self.respond(request, Some(body), true, None);
    }

    fn event(&self, name: &str, body: Obj) {
        event(&self.wire, name, body);
    }
}

/// A request Java cannot answer: every response echoes the request's `seq` and `command`, and
/// one of them holding a numeral too large to represent — Infinity, which JSON has no form for —
/// makes Java die writing it (an uncaught `TeeFormat.NotJsonException`; its message is returned).
fn unanswerable(request: &Obj) -> Option<String> {
    let echoed = obj([("request_seq", echo_field(request, "seq")), ("command", echo_field(request, "command"))]);
    let found = format::first_non_finite(&Value::object(echoed), "response").ok().flatten()?;
    Some(format!("JSON cannot represent {}", found.number))
}

fn event(wire: &Wire, name: &str, body: Obj) {
    wire.send(obj([("type", Value::string("event")), ("event", Value::string(name)), ("body", Value::object(body))]));
}

fn output(wire: &Wire, category: &str, text: &str) {
    event(wire, "output", obj([("category", Value::string(category)), ("output", Value::string(text))]));
}

fn output_sink(wire: &Arc<Wire>, category: &'static str) -> Sink {
    let wire = wire.clone();
    Box::new(move |line: &str| output(&wire, category, &format!("{line}\n")))
}

// ---- the run (script thread) -----------------------------------------------------------------

/// Everything the script thread owns (Java `runScript` + the session built at launch).
struct ScriptRun {
    backend: Arc<dyn DapBackend>,
    config: SessionConfig,
    program_path: String,
    no_debug: bool,
    /// `--show-result`: the result line after the script's output.
    show_result: bool,
    shadow: ShadowSets,
    slot: Arc<LiveSlot>,
    wire: Arc<Wire>,
    paused: Arc<Paused>,
    cmds: Arc<Mutex<Receiver<Cmd>>>,
    /// The progress events, when the client reports progress: what is still open ends with the
    /// script.
    progress: Option<Arc<DapProgress>>,
}

impl ScriptRun {
    fn run(self) {
        let guard = PublishGuard(self.slot.clone());
        let (out, err) = (output_sink(&self.wire, "stdout"), output_sink(&self.wire, "stderr"));
        let mut session = self.backend.open_session(&self.config, out, err);
        // The live sets go to the request side before any file is read: a read that blocks (a
        // FIFO, a slow mount) must not hold up `setBreakpoints` (Java reads the program in
        // `runScript`, off its request thread).
        if self.no_debug {
            self.slot.publish(LiveState::Unavailable);
        } else {
            session.set_debug_handler(Box::new(DapHandler {
                wire: self.wire.clone(),
                paused: self.paused.clone(),
                cmds: self.cmds.clone(),
            }));
            let main = session.debug_breakpoints();
            *lock(&main) = self.shadow.main.clone();
            let mut modules: HashMap<String, Breakpoints> = HashMap::new();
            for (id, lines) in &self.shadow.modules {
                let set = session.debug_breakpoints_for(id);
                *lock(&set) = lines.clone();
                modules.insert(id.clone(), set);
            }
            self.slot.publish(LiveState::Ready(LiveSets { main, modules }));
        }
        drop(guard);
        let source = read_string(&self.program_path);
        if let (false, Ok(text)) = (self.no_debug, &source) {
            let imported = imported_source_ids(text, &self.config.source_id, &self.config.resolver);
            self.slot.adopt_modules(imported, |id| session.debug_breakpoints_for(id));
        }

        let mut exit_code = 0;
        match source {
            Err(e) => {
                output(&self.wire, "stderr", &format!("propertee2: cannot read {}: {e}\n", self.program_path));
                exit_code = 1;
            }
            Ok(text) => match session.eval(&text) {
                Ok(_) => {
                    if self.show_result {
                        // --show-result: the line script mode prints after the output
                        exit_code = self.result_line(session.result());
                    }
                }
                Err(EngineError::Syntax(e)) => {
                    output(&self.wire, "stderr", &format!("propertee2: {}: {}\n", self.program_path, e.message));
                    exit_code = 1;
                }
                // script runtime error: normal output, and exit 1 as in script mode (spec
                // v0.37.0); reported already when an `onerror` handler ran
                Err(EngineError::Runtime(e)) => {
                    output(&self.wire, "stdout", &format!("Runtime error: {}\n", e.positioned()));
                    exit_code = 1;
                }
                Err(EngineError::Handled { handler, .. }) => {
                    if self.show_result {
                        // a handler's value JSON cannot hold is refused as a run's result is
                        // (R-CLI-9; the jar's script thread dies of the uncaught exception)
                        self.result_line(Ok(handler.value()));
                    }
                    exit_code = 1;
                }
                // aborted from the debugger
                Err(EngineError::DebugQuit | EngineError::Aborted) => {}
            },
        }
        if let Some(progress) = &self.progress {
            progress.finish();
        }
        event(&self.wire, "exited", obj([("exitCode", Value::from(exit_code))]));
        event(&self.wire, "terminated", Obj::new());
    }

    /// `--show-result`: the line script mode prints for `result`, as an output event — the JSON
    /// on `stdout`; a result JSON cannot hold on `stderr`, and a result that cannot be read as the
    /// run's runtime error on `stdout` (Java's `catch (TeeError e)`). Returns the exit code.
    fn result_line(&self, result: Result<Value, TeeError>) -> i32 {
        match script::result_line(result) {
            ResultLine::Json(json) => {
                output(&self.wire, "stdout", &format!("{json}\n"));
                0
            }
            ResultLine::Problem(line) => {
                output(&self.wire, "stderr", &format!("{line}\n"));
                1
            }
            ResultLine::Error(e) => {
                output(&self.wire, "stdout", &format!("Runtime error: {}\n", e.positioned()));
                1
            }
        }
    }
}

/// The source ids of the modules `source` imports, resolved as the run will resolve them (an
/// import that does not resolve is skipped; the run reports it).
fn imported_source_ids(source: &str, source_id: &str, resolver: &FileModuleResolver) -> Vec<String> {
    let Ok(program) = parser::parse(source, source_id) else { return Vec::new() };
    program
        .imports
        .iter()
        .filter_map(|import| {
            let version = match &import.version {
                None => None,
                Some(v) => {
                    let canonical = v.digits.starts_with(|c: char| ('1'..='9').contains(&c));
                    Some(v.digits.parse::<i32>().ok().filter(|_| canonical)?)
                }
            };
            let request = ModuleRequest { module_id: import.module_id(), version };
            resolver.resolve(&request).ok().flatten().map(|s| s.source_id)
        })
        .collect()
}

/// The break, on the thread running the script (Java `onBreak`).
struct DapHandler {
    wire: Arc<Wire>,
    paused: Arc<Paused>,
    cmds: Arc<Mutex<Receiver<Cmd>>>,
}

impl DebugHandler for DapHandler {
    fn on_break(&mut self, frame: &mut dyn DebugFrame) -> BreakReply {
        let thread_id = frame.thread_id().saturating_add(1);
        self.paused.thread_id.store(thread_id, Ordering::SeqCst);
        *lock(&self.paused.thread_name) = frame.thread_name().to_string();
        self.paused.paused.store(true, Ordering::SeqCst);
        let reason = frame.reason();
        let description = match reason {
            BreakReason::DebugStatement => "debug statement".to_string(),
            _ => format!("paused: {}", frame.statement_text()),
        };
        event(
            &self.wire,
            "stopped",
            obj([
                ("reason", Value::string(if reason == BreakReason::Step { "step" } else { "breakpoint" })),
                ("description", Value::string(description)),
                ("threadId", Value::from(thread_id)),
                ("allThreadsStopped", Value::Bool(true)),
            ]),
        );
        let command = {
            let cmds = lock(&self.cmds);
            loop {
                match cmds.recv() {
                    Ok(Cmd::Query(job)) => job(frame),
                    Ok(Cmd::Resume(Resume::Next)) => break DebugCommand::StepOver,
                    Ok(Cmd::Resume(Resume::StepIn)) => break DebugCommand::StepInto,
                    Ok(Cmd::Resume(Resume::StepOut)) => break DebugCommand::StepOut,
                    Ok(Cmd::Resume(Resume::Continue)) => break DebugCommand::Continue,
                    // The server is gone (disconnect / end of input while paused): Java's paused
                    // thread never runs again; unwind without executing anything more.
                    Err(_) => break DebugCommand::Quit,
                }
            }
        };
        self.paused.paused.store(false, Ordering::SeqCst);
        BreakReply::Resume(command)
    }
}

/// Java `buildStack`: the paused statement, then each call site outward; frame names are the
/// function each frame is in (`main` at the bottom); columns are 1-based.
fn build_stack(frame: &mut dyn DebugFrame, program: &str) -> Vec<Value> {
    let stack = frame.call_stack(); // outermost first
    let current = stack.last().map_or("main", |c| c.function.as_str());
    let mut frames = vec![stack_frame(0, current, frame.source_id(), frame.line(), frame.column(), program)];
    for i in (0..stack.len()).rev() {
        let call = &stack[i];
        let name = if i == 0 { "main" } else { stack[i - 1].function.as_str() };
        frames.push(stack_frame(frames.len(), name, &call.source_id, call.line, call.column, program));
    }
    frames
}

fn stack_frame(id: usize, name: &str, source_id: &str, line: u32, column: u32, program: &str) -> Value {
    let path = if source_id.starts_with('<') { program } else { source_id };
    let int = |n: u64| Value::from(i32::try_from(n).unwrap_or(i32::MAX));
    Value::object(obj([
        ("id", int(id as u64)),
        ("name", Value::string(name)),
        ("line", int(u64::from(line))),
        ("column", int(u64::from(column) + 1)),
        ("source", Value::object(obj([("name", Value::string(java::file_name(path))), ("path", Value::string(path))]))),
    ]))
}

/// Java `renderScope`: Locals (any reference but 1002) lead with the `(return) f`
/// pseudo-variables of the returns the last step crossed; Globals (1002) are plain. Values are
/// JSON ([`show`], Java 0.58.0). `Err` is the message of a value that could not be shown.
fn render_scope(frame: &mut dyn DebugFrame, reference: i32) -> Result<Vec<Value>, String> {
    let var = |name: String, value: &Value| -> Result<Value, String> {
        let shown = show(value).map_err(|e| e.message)?;
        Ok(Value::object(obj([
            ("name", Value::string(name)),
            ("value", Value::string(shown)),
            ("variablesReference", Value::Int(0)),
        ])))
    };
    let mut out = Vec::new();
    if reference != 1002 {
        for ret in frame.returns() {
            out.push(var(format!("(return) {}", ret.function), &ret.value)?);
        }
    }
    let vars = if reference == 1002 { frame.globals() } else { frame.locals() };
    for (name, value) in vars.iter() {
        out.push(var(name.to_string(), value)?);
    }
    Ok(out)
}

/// `propertee2 [--show-shell] [--show-result] --dap` on the process's stdin/stdout with the real
/// engine. `Err` is the message for `propertee2: --dap: <message>` (exit 1).
pub fn serve_stdio(stack_size: usize, options: DapOptions) -> Result<(), String> {
    let dap = Dap::with_options(std::io::stdout(), Arc::new(EngineBackend), stack_size, options);
    dap.run(std::io::BufReader::new(std::io::stdin()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Java `ShellOutput.flush`'s look-back: a character whose lead byte is within the last three
    /// and whose bytes are not all there waits; anything else goes out, malformed bytes included
    /// (decoded as Java decodes them).
    #[test]
    fn a_character_still_missing_bytes_waits() {
        assert_eq!(complete_utf8(b""), 0);
        assert_eq!(complete_utf8(b"ab\n"), 3);
        assert_eq!(complete_utf8("a한".as_bytes()), 4);
        assert_eq!(complete_utf8(&"a한".as_bytes()[..3]), 1);
        assert_eq!(complete_utf8(&"a한".as_bytes()[..2]), 1);
        assert_eq!(complete_utf8("é".as_bytes()), 2);
        assert_eq!(complete_utf8(&"xé".as_bytes()[..2]), 1);
        assert_eq!(complete_utf8("😀".as_bytes()), 4);
        assert_eq!(complete_utf8(&"x😀".as_bytes()[..4]), 1);
        assert_eq!(complete_utf8(&"😀".as_bytes()[..1]), 0);
        // a lead byte that is not one, or one further back than three: nothing waits for it
        assert_eq!(complete_utf8(b"a\xff"), 1);
        assert_eq!(complete_utf8(b"a\xf0\x9f\x98\x80\x80"), 6);
        assert_eq!(complete_utf8(b"a\x80\x80\x80"), 4);
    }

    /// Each flush is one `stderr` output event of what is complete; the rest waits for the next.
    #[test]
    fn shell_output_flushes_complete_characters_as_events() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        struct Recorder(Arc<Mutex<Vec<u8>>>);
        impl Write for Recorder {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                lock(&self.0).extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let wire = Arc::new(Wire::new(Recorder(sent.clone())));
        let mut shell = ShellOutput { wire, pending: Vec::new() };
        let bytes = "한글\n".as_bytes();
        shell.write_all(&bytes[..4]).unwrap();
        shell.flush().unwrap();
        shell.write_all(&bytes[4..]).unwrap();
        shell.flush().unwrap();
        shell.flush().unwrap(); // nothing waits: no event
        let text = String::from_utf8(lock(&sent).clone()).unwrap();
        let outputs: Vec<&str> = text.match_indices(r#""output":""#).map(|(i, m)| &text[i + m.len()..]).collect();
        assert_eq!(outputs.len(), 2, "{text}");
        assert!(outputs[0].starts_with("한\""), "{text}");
        assert!(outputs[1].starts_with("글\\n\""), "{text}");
        assert!(text.contains(r#""category":"stderr""#));
    }
}
