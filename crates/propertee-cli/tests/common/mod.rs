//! Shared helpers for the `propertee2` integration tests: temp dirs, running the command under
//! test with piped stdin, golden cases, a framed DAP client, and fake debugger frames.
//!
//! The command under test is the freshly built binary. Set `PROPERTEE2_CMD` to run the same tests
//! against another implementation — e.g.
//! `PROPERTEE2_CMD="java -jar ../propertee2-java/dist/propertee2.jar" cargo test -p propertee-cli -- --include-ignored`
//! — the differential check that the stored expectations are the Java reference's behaviour
//! (tests of intentional Rust-side differences skip themselves then, see [`is_reference`]).
#![allow(dead_code)]

use propertee_core::interp::{BreakReason, DebugCallSite, DebugFrame, DebugReturn, EvalError};
use propertee_core::value::{json, Obj, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---- temp dirs -------------------------------------------------------------------------------

/// A fresh directory under the system temp dir, by its canonical path (so paths the command
/// resolves — module source ids, module roots — read the same as the ones the test passes).
pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "propertee-cli-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir { path: std::fs::canonicalize(&dir).unwrap() }
    }

    pub fn str(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    pub fn file(&self, rel: &str) -> String {
        self.path.join(rel).to_string_lossy().into_owned()
    }

    pub fn write(&self, rel: &str, content: impl AsRef<[u8]>) {
        let p = self.path.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, content).unwrap();
    }

    /// `{DIR}` → this directory.
    pub fn fill(&self, s: &str) -> String {
        s.replace("{DIR}", &self.str())
    }

    /// This directory → `{DIR}`.
    pub fn mask(&self, s: &str) -> String {
        s.replace(&self.str(), "{DIR}")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

// ---- the command under test -----------------------------------------------------------------

/// True when the tests run against `PROPERTEE2_CMD` (the reference) instead of this build.
pub fn is_reference() -> bool {
    std::env::var("PROPERTEE2_CMD").is_ok_and(|c| !c.trim().is_empty())
}

/// The command under test, ready for arguments.
pub fn command() -> Command {
    match std::env::var("PROPERTEE2_CMD") {
        Ok(cmd) if !cmd.trim().is_empty() => {
            let mut parts = cmd.split_whitespace();
            let mut c = Command::new(parts.next().unwrap());
            c.args(parts);
            c
        }
        _ => Command::new(env!("CARGO_BIN_EXE_propertee2")),
    }
}

/// The last line `--dap` has in the usage text, after which this build's `--lsp` lines go.
pub const DAP_USAGE_LAST_LINE: &str = "                       --show-shell and --show-result apply to that script\n";

/// The usage text's lines for `--lsp`, this build's own option (the Java CLI has no language
/// server).
pub const LSP_USAGE_LINES: &str = concat!(
    "  --lsp                Language Server Protocol server on stdio (for editors:\n",
    "                       diagnostics, semantic tokens, completion, signature\n",
    "                       help, hover, go to definition, formatting). Imports\n",
    "                       resolve from --module-root, else from each document's\n",
    "                       directory\n",
);

/// Against the reference ([`is_reference`]), `text` with the jar's usage text made this build's:
/// the `--lsp` lines after `--dap`'s. Otherwise `text` as it is.
pub fn with_our_usage(text: &str) -> String {
    if is_reference() {
        with_our_usage_always(text)
    } else {
        text.to_string()
    }
}

/// [`with_our_usage`] whatever the command under test.
pub fn with_our_usage_always(text: &str) -> String {
    text.replace(DAP_USAGE_LAST_LINE, &format!("{DAP_USAGE_LAST_LINE}{LSP_USAGE_LINES}"))
}

/// What a finished run left.
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// How long one command may run before the test kills it.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(60);

/// Run the command in `cwd` with `args`, feeding `stdin` then closing it.
pub fn run(cwd: &Path, args: &[String], stdin: &[u8]) -> Run {
    run_env(cwd, args, stdin, &[])
}

/// [`run`] with extra environment variables.
pub fn run_env(cwd: &Path, args: &[String], stdin: &[u8], env: &[(&str, &str)]) -> Run {
    let args: Vec<std::ffi::OsString> = args.iter().map(std::ffi::OsString::from).collect();
    run_os(cwd, &args, stdin, env)
}

/// [`run`] with raw argument bytes (not necessarily UTF-8).
#[cfg(unix)]
pub fn run_bytes(cwd: &Path, args: &[&[u8]], stdin: &[u8]) -> Run {
    use std::os::unix::ffi::OsStrExt;
    let args: Vec<std::ffi::OsString> = args.iter().map(|a| std::ffi::OsStr::from_bytes(a).to_os_string()).collect();
    run_os(cwd, &args, stdin, &[])
}

/// [`run_env`] with OS-string arguments.
pub fn run_os(cwd: &Path, args: &[std::ffi::OsString], stdin: &[u8], env: &[(&str, &str)]) -> Run {
    let mut cmd = command();
    cmd.args(args).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.env_remove("PROPERTEE_STACK_MB");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn the command under test");
    let mut input = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = input.write_all(&data);
    });
    let out = collect(child.stdout.take().unwrap());
    let err = collect(child.stderr.take().unwrap());
    let code = wait(&mut child, RUN_TIMEOUT);
    let _ = writer.join();
    // the jar has no --lsp: its usage text is given this build's lines (`with_our_usage`)
    Run { code, stdout: with_our_usage(&text(out)), stderr: with_our_usage(&text(err)) }
}

fn collect(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.read_to_end(&mut buf);
        buf
    })
}

fn text(h: std::thread::JoinHandle<Vec<u8>>) -> String {
    String::from_utf8_lossy(&h.join().unwrap_or_default()).into_owned()
}

/// Wait for the child (killing it after `limit`); the exit code, or -1 when killed by a signal.
pub fn wait(child: &mut Child, limit: Duration) -> i32 {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code().unwrap_or(-1),
            Ok(None) if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the command did not finish within {limit:?}");
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => panic!("wait: {e}"),
        }
    }
}

// ---- golden cases ---------------------------------------------------------------------------

/// One scenario captured from the Java reference (`{DIR}` = the scenario's temp dir).
pub struct Case {
    pub files: &'static [(&'static str, &'static str)],
    pub args: &'static [&'static str],
    pub stdin: &'static str,
    /// The working directory, relative to the scenario dir.
    pub cwd: &'static str,
    pub code: i32,
    pub stdout: &'static str,
    pub stderr: &'static str,
}

impl Case {
    pub const EMPTY: Case = Case { files: &[], args: &[], stdin: "", cwd: ".", code: 0, stdout: "", stderr: "" };

    /// Run the scenario and compare exit code, stdout and stderr byte for byte.
    pub fn check(&self, name: &str) {
        self.check_with(name, &[]);
    }

    /// [`Case::check`] with extra binary files.
    pub fn check_with(&self, name: &str, binary: &[(&str, &[u8])]) {
        let dir = TempDir::new(name);
        for (rel, content) in self.files {
            dir.write(rel, content);
        }
        for (rel, content) in binary {
            dir.write(rel, content);
        }
        let cwd = dir.path.join(self.cwd);
        std::fs::create_dir_all(&cwd).unwrap();
        let args: Vec<String> = self.args.iter().map(|a| dir.fill(a)).collect();
        let r = run(&cwd, &args, dir.fill(self.stdin).as_bytes());
        let got = (r.code, dir.mask(&r.stdout), dir.mask(&r.stderr));
        let want = (self.code, self.stdout.to_string(), self.stderr.to_string());
        assert_eq!(got, want, "scenario {name}: (exit code, stdout, stderr) differ");
    }
}

// ---- DAP client -----------------------------------------------------------------------------

/// A framed DAP client driving `propertee2 --dap` over pipes (the VS Code wire).
pub struct DapClient {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Option<String>>,
    stderr: Option<std::thread::JoinHandle<Vec<u8>>>,
    /// Every message body received so far, in order.
    pub received: Vec<String>,
}

/// How long [`DapClient::until`] waits for a message.
pub const DAP_TIMEOUT: Duration = Duration::from_secs(20);

impl DapClient {
    pub fn spawn(cwd: &Path) -> DapClient {
        DapClient::spawn_env(cwd, &[])
    }

    /// [`DapClient::spawn`] with extra environment variables.
    pub fn spawn_env(cwd: &Path, env: &[(&str, &str)]) -> DapClient {
        DapClient::spawn_with(cwd, &[], env)
    }

    /// A server started as `propertee2 <options...> --dap` (Java 0.58.0: `--show-shell` and
    /// `--show-result` come from the command line).
    pub fn spawn_options(cwd: &Path, options: &[&str]) -> DapClient {
        DapClient::spawn_with(cwd, options, &[])
    }

    fn spawn_with(cwd: &Path, options: &[&str], env: &[(&str, &str)]) -> DapClient {
        let mut cmd = command();
        cmd.args(options);
        cmd.arg("--dap").current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd.env_remove("PROPERTEE_STACK_MB");
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("spawn the command under test");
        let stdin = child.stdin.take();
        let mut out = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || loop {
            match read_frame(&mut out) {
                Some(body) => {
                    if tx.send(Some(body)).is_err() {
                        return;
                    }
                }
                None => {
                    let _ = tx.send(None);
                    return;
                }
            }
        });
        let stderr = Some(collect(child.stderr.take().unwrap()));
        DapClient { child, stdin, rx, stderr, received: Vec::new() }
    }

    /// Send one framed request body.
    pub fn send(&mut self, body: &str) {
        let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        frame.extend_from_slice(body.as_bytes());
        self.raw(&frame);
    }

    /// Send raw bytes.
    pub fn raw(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        stdin.write_all(bytes).unwrap();
        stdin.flush().unwrap();
    }

    /// Read messages (recording them) until one has every given `key: "value"` string field.
    pub fn until(&mut self, fields: &[(&str, &str)]) {
        loop {
            match self.rx.recv_timeout(DAP_TIMEOUT) {
                Ok(Some(body)) => {
                    let hit = matches_fields(&body, fields);
                    self.received.push(body);
                    if hit {
                        return;
                    }
                }
                Ok(None) => panic!("the server closed its output before {fields:?}; received {:#?}", self.received),
                Err(RecvTimeoutError::Timeout) => panic!("no {fields:?} within {DAP_TIMEOUT:?}; received {:#?}", self.received),
                Err(RecvTimeoutError::Disconnected) => panic!("reader gone"),
            }
        }
    }

    /// The text of every `output` event of `category` received so far, concatenated.
    pub fn outputs(&self, category: &str) -> String {
        let mut text = String::new();
        for body in &self.received {
            if let Ok(Value::Object(ref m)) = json::parse(body) {
                if !matches!(m.get("event").as_ref(), Some(Value::Str(e)) if &**e == "output") {
                    continue;
                }
                if let Some(Value::Object(b)) = m.get("body").as_ref() {
                    if matches!(b.get("category").as_ref(), Some(Value::Str(c)) if &**c == category) {
                        if let Some(Value::Str(o)) = b.get("output").as_ref() {
                            text.push_str(o);
                        }
                    }
                }
            }
        }
        text
    }

    /// The `output` events received so far, in order: `(category, output)`.
    pub fn output_events(&self) -> Vec<(String, String)> {
        let mut events = Vec::new();
        for body in &self.received {
            let Ok(Value::Object(ref m)) = json::parse(body) else { continue };
            if !matches!(m.get("event").as_ref(), Some(Value::Str(e)) if &**e == "output") {
                continue;
            }
            if let Some(Value::Object(b)) = m.get("body").as_ref() {
                if let (Some(Value::Str(c)), Some(Value::Str(o))) = (b.get("category").as_ref(), b.get("output").as_ref()) {
                    events.push((c.to_string(), o.to_string()));
                }
            }
        }
        events
    }

    /// The `exitCode` of the `exited` event received so far, if one came.
    pub fn exit_code_event(&self) -> Option<i64> {
        self.received.iter().find_map(|body| {
            let Ok(Value::Object(ref m)) = json::parse(body) else { return None };
            if !matches!(m.get("event").as_ref(), Some(Value::Str(e)) if &**e == "exited") {
                return None;
            }
            match m.get("body").as_ref() {
                Some(Value::Object(b)) => match b.get("exitCode").as_ref() {
                    Some(Value::Int(code)) => Some(*code),
                    _ => None,
                },
                _ => None,
            }
        })
    }

    /// Close the server's stdin (end of input).
    pub fn close(&mut self) {
        self.stdin = None;
    }

    /// Wait for the server to exit, then record whatever it still wrote; its exit code.
    pub fn wait_exit(&mut self) -> i32 {
        let code = wait(&mut self.child, DAP_TIMEOUT);
        while let Ok(Some(body)) = self.rx.recv_timeout(DAP_TIMEOUT) {
            self.received.push(body);
        }
        code
    }

    /// The server's stderr (call after it exited).
    pub fn stderr(&mut self) -> String {
        self.stdin = None;
        match self.stderr.take() {
            Some(h) => String::from_utf8_lossy(&h.join().unwrap_or_default()).into_owned(),
            None => String::new(),
        }
    }

    /// Compare the received bodies with `expected` (`{DIR}` masked), byte for byte.
    ///
    /// Against the reference ([`is_reference`]) one race is normalized away first: Java resumes
    /// the script before it writes the `continue`/`next`/`stepIn`/`stepOut` response, so the run's
    /// next events may overtake it (and take lower `seq` numbers). This server always answers
    /// first — one of those orders.
    pub fn assert_received(&self, dir: &TempDir, expected: &[&str]) {
        let got: Vec<String> = self.received.iter().map(|b| dir.mask(b)).collect();
        let want: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        if is_reference() {
            assert_same_messages(&normalize_resume_race(&got), &normalize_resume_race(&want));
        } else {
            assert_same_messages(&got, &want);
        }
    }
}

/// Drop the trailing `seq` and move each resume response before the events that overtook it.
fn normalize_resume_race(messages: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in messages {
        let body = match m.rfind(",\"seq\":") {
            Some(i) => format!("{}}}", &m[..i]),
            None => m.clone(),
        };
        let is_resume = ["continue", "next", "stepIn", "stepOut"]
            .iter()
            .any(|c| matches_fields(m, &[("type", "response"), ("command", c)]));
        let mut at = out.len();
        if is_resume {
            while at > 0 && matches_fields(&out[at - 1], &[("type", "event")]) {
                at -= 1;
            }
        }
        out.insert(at, body);
    }
    out
}

/// `assert_eq!` for message lists with a readable report (first difference, then both lists).
pub fn assert_same_messages(got: &[String], want: &[String]) {
    if got == want {
        return;
    }
    let first = got.iter().zip(want).position(|(a, b)| a != b).unwrap_or(got.len().min(want.len()));
    let mut report = format!("messages differ at #{first} (got {}, want {})\n", got.len(), want.len());
    report.push_str(&format!("  got : {}\n  want: {}\n--- got:\n", got.get(first).map_or("<none>", String::as_str), want.get(first).map_or("<none>", String::as_str)));
    for m in got {
        report.push_str(&format!("{m}\n"));
    }
    report.push_str("--- want:\n");
    for m in want {
        report.push_str(&format!("{m}\n"));
    }
    panic!("{report}");
}

impl Drop for DapClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Read one frame: headers (any case, CRLF or LF) then exactly `Content-Length` bytes.
pub fn read_frame(r: &mut impl Read) -> Option<String> {
    let mut length: Option<usize> = None;
    let mut line = Vec::new();
    loop {
        let mut b = [0u8; 1];
        if r.read(&mut b).ok()? == 0 {
            return None;
        }
        if b[0] == b'\n' {
            let header = String::from_utf8_lossy(&line).trim().to_string();
            line.clear();
            if header.is_empty() {
                break;
            }
            if header.to_ascii_lowercase().starts_with("content-length:") {
                length = header[15..].trim().parse().ok();
            }
        } else if b[0] != b'\r' {
            line.push(b[0]);
        }
    }
    let mut body = vec![0u8; length?];
    r.read_exact(&mut body).ok()?;
    Some(String::from_utf8(body).expect("UTF-8 body"))
}

/// Does the JSON object `body` carry every `key: "value"`?
pub fn matches_fields(body: &str, fields: &[(&str, &str)]) -> bool {
    match json::parse(body) {
        Ok(Value::Object(ref o)) => {
            fields.iter().all(|(k, v)| matches!(o.get(k).as_ref(), Some(Value::Str(s)) if &**s == *v))
        }
        _ => false,
    }
}

// ---- fake debugger frames -------------------------------------------------------------------

/// What a [`FakeFrame`] answers to `eval`.
pub type EvalFn = Box<dyn FnMut(&str) -> Result<Option<Value>, EvalError> + Send>;

/// A paused frame for driving debugger front ends without the interpreter.
pub struct FakeFrame {
    pub reason: BreakReason,
    pub returns: Vec<DebugReturn>,
    pub thread_id: i32,
    pub thread_name: String,
    pub source_id: String,
    pub line: u32,
    pub column: u32,
    pub statement: String,
    /// The whole source the frame is paused in (`source_text`).
    pub text: String,
    pub call_stack: Vec<DebugCallSite>,
    pub locals: Obj,
    pub globals: Obj,
    /// Every source handed to `eval`, in order.
    pub evals: Arc<Mutex<Vec<String>>>,
    pub eval_fn: EvalFn,
}

impl FakeFrame {
    /// A main-thread frame at `line:column` of `<memory>`.
    pub fn at(reason: BreakReason, line: u32, column: u32, statement: &str) -> FakeFrame {
        FakeFrame {
            reason,
            returns: Vec::new(),
            thread_id: 0,
            thread_name: "main".to_string(),
            source_id: "<memory>".to_string(),
            line,
            column,
            statement: statement.to_string(),
            text: String::new(),
            call_stack: Vec::new(),
            locals: Obj::new(),
            globals: Obj::new(),
            evals: Arc::new(Mutex::new(Vec::new())),
            eval_fn: Box::new(|_| Ok(None)),
        }
    }

    pub fn eval_with(mut self, f: impl FnMut(&str) -> Result<Option<Value>, EvalError> + Send + 'static) -> FakeFrame {
        self.eval_fn = Box::new(f);
        self
    }

    pub fn worker(mut self, id: i32, name: &str) -> FakeFrame {
        self.thread_id = id;
        self.thread_name = name.to_string();
        self
    }

    pub fn source(mut self, id: &str) -> FakeFrame {
        self.source_id = id.to_string();
        self
    }

    /// The source text the frame is paused in.
    pub fn text(mut self, text: &str) -> FakeFrame {
        self.text = text.to_string();
        self
    }

    pub fn call(mut self, function: &str, source_id: &str, line: u32, column: u32) -> FakeFrame {
        self.call_stack.push(DebugCallSite { function: function.to_string(), source_id: source_id.to_string(), line, column });
        self
    }

    pub fn local(mut self, name: &str, v: Value) -> FakeFrame {
        self.locals.insert(name, v);
        self
    }

    pub fn global(mut self, name: &str, v: Value) -> FakeFrame {
        self.globals.insert(name, v);
        self
    }

    pub fn returned(mut self, function: &str, v: Value) -> FakeFrame {
        self.returns.push(DebugReturn { function: function.to_string(), value: v });
        self
    }
}

impl DebugFrame for FakeFrame {
    fn reason(&self) -> BreakReason {
        self.reason
    }
    fn returns(&self) -> &[DebugReturn] {
        &self.returns
    }
    fn thread_id(&self) -> i32 {
        self.thread_id
    }
    fn thread_name(&self) -> &str {
        &self.thread_name
    }
    fn source_id(&self) -> &str {
        &self.source_id
    }
    fn line(&self) -> u32 {
        self.line
    }
    fn column(&self) -> u32 {
        self.column
    }
    fn statement_text(&self) -> String {
        self.statement.clone()
    }
    fn source_text(&self) -> String {
        self.text.clone()
    }
    fn call_stack(&self) -> Vec<DebugCallSite> {
        self.call_stack.clone()
    }
    fn eval(&mut self, source: &str) -> Result<Option<Value>, EvalError> {
        self.evals.lock().unwrap().push(source.to_string());
        (self.eval_fn)(source)
    }
    fn locals(&self) -> Obj {
        self.locals.clone()
    }
    fn globals(&self) -> Obj {
        self.globals.clone()
    }
}

/// `Value::Int` shorthand.
pub fn int(i: i32) -> Value {
    Value::from(i)
}

/// `Value::Str` shorthand.
pub fn s(text: &str) -> Value {
    Value::string(text)
}

/// A JSON literal as a value.
pub fn j(text: &str) -> Value {
    json::parse(text).unwrap()
}
