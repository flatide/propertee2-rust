//! The DAP server in-process, against a fake engine backend whose "program" breaks into the
//! server's debug handler with fake frames — the whole protocol layer (framing, dispatch, the
//! Query/Resume threading, breakpoint plumbing, exit events) without the interpreter. Where the
//! fake reproduces the frames the real run produces, the expected messages are the Java
//! reference's transcripts byte for byte (see `dap.rs` for the same sessions end to end).

mod common;
use common::*;
use propertee_cli::dap::{Dap, DapBackend, DapSession, SessionConfig};
use propertee_core::interp::{BreakReason, BreakReply, Breakpoints, DebugCommand, DebugHandler, EvalError, Sink};
use propertee_core::parser;
use propertee_core::value::Value;
use propertee_core::{EngineError, HandlerOutcome, TeeError};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufReader, Write};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

// ---- the fake engine --------------------------------------------------------------------------

/// What the fake program can do while it "runs".
struct Run<'a> {
    session: &'a mut FakeSession,
}

impl Run<'_> {
    fn source_id(&self) -> String {
        self.session.config.source_id.clone()
    }

    fn out(&mut self, line: &str) {
        (self.session.out)(line);
    }

    fn err(&mut self, line: &str) {
        (self.session.err)(line);
    }

    /// Break with `frame` (`None` when no debugger is attached).
    fn brk(&mut self, mut frame: FakeFrame) -> Option<DebugCommand> {
        let handler = self.session.handler.as_mut()?;
        match handler.on_break(&mut frame) {
            BreakReply::Resume(cmd) => Some(cmd),
            BreakReply::Later(_) => panic!("the DAP handler answers synchronously"),
        }
    }

    /// Is `line` a breakpoint of the entry source?
    fn bp(&self, line: u32) -> bool {
        self.session.main.lock().unwrap().contains(&line)
    }

    /// Is `line` a breakpoint of module `source_id`?
    fn module_bp(&self, source_id: &str, line: u32) -> bool {
        self.session.modules.lock().unwrap().get(source_id).is_some_and(|s| s.lock().unwrap().contains(&line))
    }
}

type Program = Arc<dyn Fn(&mut Run, &str) -> Result<Option<Value>, EngineError> + Send + Sync>;

struct FakeSession {
    config: SessionConfig,
    program: Program,
    out: Sink,
    err: Sink,
    handler: Option<Box<dyn DebugHandler>>,
    main: Breakpoints,
    modules: Arc<Mutex<HashMap<String, Breakpoints>>>,
}

impl DapSession for FakeSession {
    fn set_debug_handler(&mut self, handler: Box<dyn DebugHandler>) {
        self.handler = Some(handler);
    }

    fn debug_breakpoints(&self) -> Breakpoints {
        self.main.clone()
    }

    fn debug_breakpoints_for(&self, source_id: &str) -> Breakpoints {
        self.modules.lock().unwrap().entry(source_id.to_string()).or_default().clone()
    }

    fn eval(&mut self, source: &str) -> Result<Option<Value>, EngineError> {
        let program = self.program.clone();
        program(&mut Run { session: self }, source)
    }

    fn result(&self) -> Result<Value, TeeError> {
        Ok(Value::empty_object())
    }
}

/// A backend recording every session configuration it was asked for.
struct FakeBackend {
    program: Program,
    configs: Arc<Mutex<Vec<SessionConfig>>>,
}

impl DapBackend for FakeBackend {
    fn open_session(&self, config: &SessionConfig, out: Sink, err: Sink) -> Box<dyn DapSession> {
        self.configs.lock().unwrap().push(config.clone());
        Box::new(FakeSession {
            config: config.clone(),
            program: self.program.clone(),
            out,
            err,
            handler: None,
            main: Arc::new(Mutex::new(BTreeSet::new())),
            modules: Arc::new(Mutex::new(HashMap::new())),
        })
    }
}

// ---- an in-process client ---------------------------------------------------------------------

struct Client {
    to_server: Option<std::io::PipeWriter>,
    rx: Receiver<Option<String>>,
    server: Option<JoinHandle<Result<(), String>>>,
    received: Vec<String>,
    configs: Arc<Mutex<Vec<SessionConfig>>>,
}

fn start(
    query_timeout: Option<Duration>,
    program: impl Fn(&mut Run, &str) -> Result<Option<Value>, EngineError> + Send + Sync + 'static,
) -> Client {
    let (server_in, to_server) = std::io::pipe().unwrap();
    let (mut from_server, server_out) = std::io::pipe().unwrap();
    let configs = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeBackend { program: Arc::new(program), configs: configs.clone() });
    let mut dap = Dap::new(server_out, backend, 8 << 20);
    if let Some(t) = query_timeout {
        dap.set_query_timeout(t);
    }
    let server = std::thread::spawn(move || dap.run(BufReader::new(server_in)));
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || loop {
        let frame = read_frame(&mut from_server);
        let end = frame.is_none();
        if tx.send(frame).is_err() || end {
            return;
        }
    });
    Client { to_server: Some(to_server), rx, server: Some(server), received: Vec::new(), configs }
}

impl Client {
    fn send(&mut self, dir: &TempDir, body: &str) {
        let body = dir.fill(body);
        let w = self.to_server.as_mut().unwrap();
        w.write_all(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.to_server.as_mut().unwrap().write_all(bytes).unwrap();
    }

    fn until(&mut self, fields: &[(&str, &str)]) {
        loop {
            match self.rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Some(body)) => {
                    let hit = matches_fields(&body, fields);
                    self.received.push(body);
                    if hit {
                        return;
                    }
                }
                other => panic!("waiting for {fields:?}: {other:?}; received {:#?}", self.received),
            }
        }
    }

    /// Close the server's input and wait for its loop to return.
    fn finish(&mut self) -> Result<(), String> {
        self.to_server = None;
        self.server.take().unwrap().join().unwrap()
    }

    fn assert_received(&self, dir: &TempDir, expected: &[&str]) {
        let got: Vec<String> = self.received.iter().map(|b| dir.mask(b)).collect();
        let want: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        assert_same_messages(&got, &want);
    }
}

const INIT: &str = r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#;
const INIT_RESPONSE: &str = r#"{"type":"response","request_seq":1,"command":"initialize","success":true,"body":{"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportsTerminateRequest":true},"seq":1}"#;
const INITIALIZED: &str = r#"{"type":"event","event":"initialized","body":{},"seq":2}"#;

fn not_defined_in_local_scope(name: &str) -> EvalError {
    EvalError::Runtime(TeeError::at(
        format!("Variable '{name}' is not defined in local scope. Use ::{name} to access the global variable."),
        1,
        0,
    ))
}

// ---- sessions ---------------------------------------------------------------------------------

/// Java `DapTest.breakpointHitExposesStackVariablesAndEvaluate` (the `bp.tee` session of `dap.rs`).
#[test]
fn breakpoint_hit_exposes_stack_variables_and_evaluate() {
    let dir = TempDir::new("fake-bp");
    dir.write("bp.tee", "function inner(n) do\n    x = n * 2\n    return x\nend\na = 1\nb = inner(a)\nPRINT(\"b:\", b)\n");
    let mut c = start(None, |run, _| {
        if run.bp(2) {
            let id = run.source_id();
            let frame = FakeFrame::at(BreakReason::Breakpoint, 2, 4, "x = n * 2")
                .source(&id)
                .call("inner", &id, 6, 4)
                .local("n", int(1))
                .global("a", int(1))
                .eval_with(|src| match src {
                    "n * 10" => Ok(Some(int(10))),
                    "nope" => Err(not_defined_in_local_scope("nope")),
                    "y = 5" => Ok(None),
                    "{}" => Ok(Some(j("{}"))),
                    other => parser::parse(other, "<memory>").map(|_| None).map_err(EvalError::Syntax),
                });
            assert_eq!(run.brk(frame), Some(DebugCommand::Continue));
        }
        run.out("b: 2");
        Ok(None)
    });
    c.send(&dir, r#"{"seq":1,"type":"request","command":"initialize","arguments":{"adapterID":"propertee"}}"#);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/bp.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/bp.tee"},"breakpoints":[{"line":2}]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"configurationDone","arguments":{}}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":5,"type":"request","command":"threads"}"#);
    c.until(&[("command", "threads")]);
    c.send(&dir, r#"{"seq":6,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#);
    c.until(&[("command", "stackTrace")]);
    c.send(&dir, r#"{"seq":7,"type":"request","command":"scopes","arguments":{"frameId":0}}"#);
    c.until(&[("command", "scopes")]);
    c.send(&dir, r#"{"seq":8,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":9,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":10,"type":"request","command":"evaluate","arguments":{"expression":"n * 10","context":"repl"}}"#);
    c.until(&[("command", "evaluate")]);
    c.send(&dir, r#"{"seq":11,"type":"request","command":"evaluate","arguments":{"expression":"nope","context":"hover"}}"#);
    c.until(&[("command", "evaluate")]);
    c.send(&dir, r#"{"seq":12,"type":"request","command":"evaluate","arguments":{"expression":"if then"}}"#);
    c.until(&[("command", "evaluate")]);
    c.send(&dir, r#"{"seq":13,"type":"request","command":"evaluate","arguments":{"expression":"y = 5"}}"#);
    c.until(&[("command", "evaluate")]);
    c.send(&dir, r#"{"seq":14,"type":"request","command":"evaluate","arguments":{"expression":"{}"}}"#);
    c.until(&[("command", "evaluate")]);
    c.send(&dir, r#"{"seq":15,"type":"request","command":"pause","arguments":{"threadId":1}}"#);
    c.until(&[("command", "pause")]);
    c.send(&dir, r#"{"seq":16,"type":"request","command":"continue","arguments":{"threadId":1}}"#);
    c.until(&[("event", "terminated")]);
    c.send(&dir, r#"{"seq":17,"type":"request","command":"disconnect","arguments":{}}"#);
    c.until(&[("command", "disconnect")]);
    assert_eq!(c.finish(), Ok(()));
    c.assert_received(
        &dir,
        &[
            INIT_RESPONSE,
            INITIALIZED,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: x = n * 2","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"inner","line":2,"column":5,"source":{"name":"bp.tee","path":"{DIR}/bp.tee"}},{"id":1,"name":"main","line":6,"column":5,"source":{"name":"bp.tee","path":"{DIR}/bp.tee"}}],"totalFrames":2},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"scopes","success":true,"body":{"scopes":[{"name":"Locals","variablesReference":1001,"expensive":false},{"name":"Globals","variablesReference":1002,"expensive":false}]},"seq":9}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[{"name":"n","value":"1","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"variables","success":true,"body":{"variables":[{"name":"a","value":"1","variablesReference":0}]},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"evaluate","success":true,"body":{"result":"10","variablesReference":0},"seq":12}"#,
            r#"{"type":"response","request_seq":11,"command":"evaluate","success":false,"message":"Runtime Error at line 1:1: Variable 'nope' is not defined in local scope. Use ::nope to access the global variable.","seq":13}"#,
            r#"{"type":"response","request_seq":12,"command":"evaluate","success":false,"message":"syntax error at 1:4 - mismatched input 'then' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}","seq":14}"#,
            r#"{"type":"response","request_seq":13,"command":"evaluate","success":true,"body":{"result":"","variablesReference":0},"seq":15}"#,
            r#"{"type":"response","request_seq":14,"command":"evaluate","success":true,"body":{"result":"{}","variablesReference":0},"seq":16}"#,
            r#"{"type":"response","request_seq":15,"command":"pause","success":false,"message":"pause is not supported — a ProperTee run breaks at debug statements, breakpoints, and steps","seq":17}"#,
            r#"{"type":"response","request_seq":16,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":18}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"b: 2\n"},"seq":19}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":20}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":21}"#,
            r#"{"type":"response","request_seq":17,"command":"disconnect","success":true,"body":{},"seq":22}"#,
        ],
    );
    // the session was wired like Java's openSession
    let configs = c.configs.lock().unwrap();
    assert_eq!(configs.len(), 1);
    assert_eq!(configs[0].program_path, dir.file("bp.tee"));
    assert_eq!(configs[0].source_id, dir.file("bp.tee"));
    assert_eq!(configs[0].resolver.root(), dir.path.as_path());
    assert!(configs[0].args.is_empty() && configs[0].props.is_empty());
}

/// The fake for `a = 1 / debug / a = a + 1 / PRINT(a)`: a `debug` stop, then a step stop.
fn debug_then_step(run: &mut Run, _: &str) -> Result<Option<Value>, EngineError> {
    let id = run.source_id();
    let first = run.brk(FakeFrame::at(BreakReason::DebugStatement, 2, 0, "debug").source(&id).global("a", int(1)));
    if first == Some(DebugCommand::Quit) {
        return Err(EngineError::DebugQuit);
    }
    if first == Some(DebugCommand::StepOver) {
        let second = run.brk(FakeFrame::at(BreakReason::Step, 3, 0, "a = a + 1").source(&id).global("a", int(1)));
        if second == Some(DebugCommand::Quit) {
            return Err(EngineError::DebugQuit);
        }
    }
    if run.bp(4) {
        run.brk(FakeFrame::at(BreakReason::Breakpoint, 4, 0, "PRINT(a)").source(&id).global("a", int(2)));
    }
    run.out("2");
    Ok(None)
}

/// Java `DapTest.debugStatementStopsAndNextSteps`.
#[test]
fn debug_statement_stops_and_next_steps() {
    let dir = TempDir::new("fake-dbg");
    dir.write("dbg.tee", "a = 1\ndebug\na = a + 1\nPRINT(a)\n");
    let mut c = start(None, debug_then_step);
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"next","arguments":{"threadId":1}}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":5,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#);
    c.until(&[("command", "stackTrace")]);
    c.send(&dir, r#"{"seq":6,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":7,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":8,"type":"request","command":"continue","arguments":{"threadId":1}}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    c.assert_received(
        &dir,
        &[
            INIT_RESPONSE,
            INITIALIZED,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"next","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: a = a + 1","threadId":1,"allThreadsStopped":true},"seq":7}"#,
            r#"{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":3,"column":1,"source":{"name":"dbg.tee","path":"{DIR}/dbg.tee"}}],"totalFrames":1},"seq":8}"#,
            r#"{"type":"response","request_seq":6,"command":"variables","success":true,"body":{"variables":[]},"seq":9}"#,
            r#"{"type":"response","request_seq":7,"command":"variables","success":true,"body":{"variables":[{"name":"a","value":"1","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":8,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":11}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"2\n"},"seq":12}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":13}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":14}"#,
        ],
    );
}

/// Java `DapTest.stepAcrossACallExposesTheReturnPseudoVariable`; Locals for any reference but 1002.
#[test]
fn step_across_a_call_exposes_the_return_pseudo_variable() {
    let dir = TempDir::new("fake-ret");
    dir.write("ret.tee", "function f() do\n    return 41\nend\ndebug\nx = f()\nPRINT(x + 1)\n");
    let mut c = start(None, |run, _| {
        let id = run.source_id();
        assert_eq!(run.brk(FakeFrame::at(BreakReason::DebugStatement, 4, 0, "debug").source(&id)), Some(DebugCommand::StepOver));
        assert_eq!(run.brk(FakeFrame::at(BreakReason::Step, 5, 0, "x = f()").source(&id)), Some(DebugCommand::StepOver));
        let at_print = FakeFrame::at(BreakReason::Step, 6, 0, "PRINT(x + 1)").source(&id).returned("f", int(41)).global("x", int(41));
        assert_eq!(run.brk(at_print), Some(DebugCommand::StepInto));
        run.out("42");
        Ok(None)
    });
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/ret.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"next","arguments":{"threadId":1}}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":5,"type":"request","command":"next","arguments":{"threadId":1}}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":6,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":7,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":8,"type":"request","command":"variables","arguments":{"variablesReference":7}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":9,"type":"request","command":"stepIn","arguments":{"threadId":1}}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    c.assert_received(
        &dir,
        &[
            INIT_RESPONSE,
            INITIALIZED,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"next","success":true,"body":{},"seq":6}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: x = f()","threadId":1,"allThreadsStopped":true},"seq":7}"#,
            r#"{"type":"response","request_seq":5,"command":"next","success":true,"body":{},"seq":8}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: PRINT(x + 1)","threadId":1,"allThreadsStopped":true},"seq":9}"#,
            r#"{"type":"response","request_seq":6,"command":"variables","success":true,"body":{"variables":[{"name":"(return) f","value":"41","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":7,"command":"variables","success":true,"body":{"variables":[{"name":"x","value":"41","variablesReference":0}]},"seq":11}"#,
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[{"name":"(return) f","value":"41","variablesReference":0}]},"seq":12}"#,
            r#"{"type":"response","request_seq":9,"command":"stepIn","success":true,"body":{},"seq":13}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"42\n"},"seq":14}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":15}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":16}"#,
        ],
    );
}

/// Java `DapTest.workerDebugStopExposesWorkerThreadAndMonitorDoesNotStop`: worker N is DAP thread
/// N + 1; a stack request for another thread is empty.
#[test]
fn worker_stop_exposes_the_worker_thread() {
    let dir = TempDir::new("fake-worker");
    dir.write("worker.tee", "function worker(n) do\n    debug\n    return n\nend\n");
    let mut c = start(None, |run, _| {
        let id = run.source_id();
        let frame = FakeFrame::at(BreakReason::DebugStatement, 2, 4, "debug").worker(1, "worker").source(&id).call("worker", &id, 6, 16).local("n", int(7));
        assert_eq!(run.brk(frame), Some(DebugCommand::Continue));
        run.out("7");
        Ok(None)
    });
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/worker.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"threads","arguments":{}}"#);
    c.until(&[("command", "threads")]);
    c.send(&dir, r#"{"seq":5,"type":"request","command":"stackTrace","arguments":{"threadId":2}}"#);
    c.until(&[("command", "stackTrace")]);
    c.send(&dir, r#"{"seq":6,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#);
    c.until(&[("command", "stackTrace")]);
    c.send(&dir, r#"{"seq":7,"type":"request","command":"stackTrace","arguments":{}}"#);
    c.until(&[("command", "stackTrace")]);
    c.send(&dir, r#"{"seq":8,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":9,"type":"request","command":"variables","arguments":{"variablesReference":1002}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":10,"type":"request","command":"continue","arguments":{"threadId":2}}"#);
    c.until(&[("event", "terminated")]);
    // after the run: back to the main thread only
    c.send(&dir, r#"{"seq":11,"type":"request","command":"threads"}"#);
    c.until(&[("command", "threads")]);
    assert_eq!(c.finish(), Ok(()));
    let frames = r#"[{"id":0,"name":"worker","line":2,"column":5,"source":{"name":"worker.tee","path":"{DIR}/worker.tee"}},{"id":1,"name":"main","line":6,"column":17,"source":{"name":"worker.tee","path":"{DIR}/worker.tee"}}]"#;
    c.assert_received(
        &dir,
        &[
            INIT_RESPONSE,
            INITIALIZED,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":2,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"response","request_seq":4,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"},{"id":2,"name":"worker (worker 1)"}]},"seq":6}"#,
            &format!(r#"{{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{{"stackFrames":{frames},"totalFrames":2}},"seq":7}}"#),
            r#"{"type":"response","request_seq":6,"command":"stackTrace","success":true,"body":{"stackFrames":[],"totalFrames":0},"seq":8}"#,
            &format!(r#"{{"type":"response","request_seq":7,"command":"stackTrace","success":true,"body":{{"stackFrames":{frames},"totalFrames":2}},"seq":9}}"#),
            r#"{"type":"response","request_seq":8,"command":"variables","success":true,"body":{"variables":[{"name":"n","value":"7","variablesReference":0}]},"seq":10}"#,
            r#"{"type":"response","request_seq":9,"command":"variables","success":true,"body":{"variables":[]},"seq":11}"#,
            r#"{"type":"response","request_seq":10,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":12}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"7\n"},"seq":13}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":14}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":15}"#,
            r#"{"type":"response","request_seq":11,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":16}"#,
        ],
    );
}

/// Java `DapTest.noDebugIgnoresBreakpointsAndDebugStatements`: no handler, no breakpoints.
#[test]
fn no_debug_runs_without_a_handler() {
    let dir = TempDir::new("fake-nodebug");
    dir.write("nodebug.tee", "debug\nx = 1\nPRINT(x)\n");
    let mut c = start(None, |run, _| {
        assert!(!run.bp(2), "noDebug applies no breakpoints");
        assert_eq!(run.brk(FakeFrame::at(BreakReason::DebugStatement, 1, 0, "debug")), None);
        run.out("1");
        Ok(None)
    });
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"noDebug":true,"program":"{DIR}/nodebug.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/nodebug.tee"},"breakpoints":[{"line":2}]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"configurationDone","arguments":{}}"#);
    c.until(&[("event", "terminated")]);
    // mid-run breakpoints of a noDebug run go nowhere (and do not block)
    c.send(&dir, r#"{"seq":5,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/nodebug.tee"},"breakpoints":[{"line":3}]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    assert_eq!(c.finish(), Ok(()));
    c.assert_received(
        &dir,
        &[
            INIT_RESPONSE,
            INITIALIZED,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"1\n"},"seq":6}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":7}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":8}"#,
            r#"{"type":"response","request_seq":5,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":3}]},"seq":9}"#,
        ],
    );
}

/// Java `DapTest.launchArgsBecomeARGS`: launch `args` (stringified like `String.valueOf`; an
/// integer beyond 32 bits is a `Long` since spec v0.33.0, not a `Double`), `props`, `moduleRoot`
/// reach the session.
#[test]
fn launch_configuration_reaches_the_session() {
    let dir = TempDir::new("fake-args");
    dir.write("a/args.tee", "PRINT(_ARGS)\n");
    std::fs::create_dir_all(dir.path.join("mods")).unwrap();
    let mut c = start(None, |run, source| {
        run.out(source.trim_end());
        Ok(None)
    });
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(
        &dir,
        r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/a/../a/args.tee","args":["alpha",42,1.5,true,null,2.0,1e21,{"k":[1,"s"],"m":{"z":null}},[],0.001,1e-4,12345678.9,1e7,-0.0,100000000000,3.0e-10],"props":{"width":100},"moduleRoot":"{DIR}/mods"}}"#,
    );
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"configurationDone","arguments":{}}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    assert!(c.received.iter().any(|m| m.contains(r#""output":"PRINT(_ARGS)\n""#)), "{:#?}", c.received);
    let configs = c.configs.lock().unwrap();
    let config = &configs[0];
    assert_eq!(
        config.args,
        vec![
            "alpha", "42", "1.5", "true", "null", "2.0", "1.0E21", "{k=[1, s], m={z=null}}", "[]", "0.001", "1.0E-4",
            "1.23456789E7", "1.0E7", "-0.0", "100000000000", "3.0E-10"
        ]
    );
    assert_eq!(config.props.get("width").and_then(Value::as_f64), Some(100.0));
    assert_eq!(config.program_path, dir.fill("{DIR}/a/../a/args.tee"));
    assert_eq!(config.source_id, dir.file("a/args.tee"));
    assert_eq!(config.resolver.root(), dir.path.join("mods").as_path());
}

fn run_outcome(program: impl Fn(&mut Run, &str) -> Result<Option<Value>, EngineError> + Send + Sync + 'static, file: Option<&str>) -> (TempDir, Vec<String>) {
    let dir = TempDir::new("fake-outcome");
    if let Some(content) = file {
        dir.write("p.tee", content);
    }
    let mut c = start(None, program);
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"configurationDone"}"#);
    c.until(&[("command", "configurationDone")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee"}}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    let received = c.received.iter().skip(4).map(|m| dir.mask(m)).collect();
    (dir, received)
}

/// Java `DapTest.runtimeErrorIsNormalOutputWithExitOne`: a runtime error is a stdout line and
/// exit code 1 (spec v0.37.0; the column counts from 1); a syntax error and an unreadable program
/// exit 1 with a stderr line.
#[test]
fn run_outcomes() {
    let (_, got) = run_outcome(|_, _| Err(EngineError::Runtime(TeeError::at("Division by zero", 1, 4))), Some("x = 1 / 0\n"));
    assert_eq!(
        got,
        vec![
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Runtime error: Runtime Error at line 1:5: Division by zero\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ]
    );
    // a failure the script's `onerror` handler followed: the session reported it on its out sink
    // before the handler ran, so the server prints nothing more — whichever way the handler
    // ended — and the exit code is 1
    for handler in [
        HandlerOutcome::Returned(int(99)),
        HandlerOutcome::Failed(TeeError::at("Variable 'nope' is not defined", 2, 8)),
        HandlerOutcome::Stopped,
    ] {
        let (_, got) = run_outcome(
            move |run, _| {
                run.out("before");
                run.out("Runtime error: Runtime Error at line 5:5: Division by zero");
                run.out("handler: Division by zero");
                Err(EngineError::Handled { error: TeeError::at("Division by zero", 5, 4), handler: handler.clone() })
            },
            Some("x\n"),
        );
        assert_eq!(
            got,
            vec![
                r#"{"type":"event","event":"output","body":{"category":"stdout","output":"before\n"},"seq":5}"#,
                r#"{"type":"event","event":"output","body":{"category":"stdout","output":"Runtime error: Runtime Error at line 5:5: Division by zero\n"},"seq":6}"#,
                r#"{"type":"event","event":"output","body":{"category":"stdout","output":"handler: Division by zero\n"},"seq":7}"#,
                r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":8}"#,
                r#"{"type":"event","event":"terminated","body":{},"seq":9}"#,
            ]
        );
    }
    let (_, got) = run_outcome(
        |_, source| parser::parse(source, "<memory>").map(|_| None).map_err(EngineError::Syntax),
        Some("PRINT(1)\nx = )\n"),
    );
    assert_eq!(
        got,
        vec![
            r#"{"type":"event","event":"output","body":{"category":"stderr","output":"propertee2: {DIR}/p.tee: syntax error at 2:5 - mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ]
    );
    let (_, got) = run_outcome(|_, _| panic!("an unreadable program never runs"), None);
    assert_eq!(
        got,
        vec![
            r#"{"type":"event","event":"output","body":{"category":"stderr","output":"propertee2: cannot read {DIR}/p.tee: {DIR}/p.tee\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":1},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ]
    );
    // diagnostics sinks: err → stderr category; a debugger quit ends quietly with exit 0
    let (_, got) = run_outcome(
        |run, _| {
            run.err("[THREAD ERROR] boom");
            Err(EngineError::DebugQuit)
        },
        Some("x\n"),
    );
    assert_eq!(
        got,
        vec![
            r#"{"type":"event","event":"output","body":{"category":"stderr","output":"[THREAD ERROR] boom\n"},"seq":5}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":6}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":7}"#,
        ]
    );
}

/// A resume sent while running waits in the queue and ends the next break at once; a
/// `setBreakpoints` before `launch` without a source applies to the program.
#[test]
fn stale_resume_and_pending_breakpoints_without_source() {
    let dir = TempDir::new("fake-stale");
    dir.write("dbg.tee", "a = 1\ndebug\na = a + 1\nPRINT(a)\n");
    let mut c = start(None, debug_then_step);
    c.send(&dir, r#"{"seq":1,"type":"request","command":"next"}"#);
    c.until(&[("command", "next")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"setBreakpoints","arguments":{"breakpoints":[{"line":4},{"line":"x"},{"line":2.0},{}]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"configurationDone"}"#);
    c.until(&[("event", "stopped")]);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":5,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#);
    c.until(&[("command", "stackTrace")]);
    c.send(&dir, r#"{"seq":6,"type":"request","command":"continue"}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":7,"type":"request","command":"continue"}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"next","success":true,"body":{},"seq":1}"#,
            r#"{"type":"response","request_seq":2,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":4}]},"seq":2}"#,
            r#"{"type":"response","request_seq":3,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":4}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"debug statement","threadId":1,"allThreadsStopped":true},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: a = a + 1","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"main","line":3,"column":1,"source":{"name":"dbg.tee","path":"{DIR}/dbg.tee"}}],"totalFrames":1},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":8}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: PRINT(a)","threadId":1,"allThreadsStopped":true},"seq":9}"#,
            r#"{"type":"response","request_seq":7,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":10}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"2\n"},"seq":11}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":12}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":13}"#,
        ],
    );
}

fn write_modules(dir: &TempDir) {
    dir.write("mods/lib/calc.tee", "function twice(n) do\n    m = n * 2\n    return m\nend\nfunction thrice(n) do\n    k = n * 3\n    return k\nend\n");
    dir.write("mods/main.tee", "import lib.calc as c\nx = c::twice(4)\ny = c::thrice(x)\nPRINT(x, y)\n");
}

/// The fake for `mods/main.tee`: main breakpoints at 2/3, module breakpoints at calc 2/6.
fn modules_program(run: &mut Run, _: &str) -> Result<Option<Value>, EngineError> {
    let main = run.source_id();
    let calc = main.replace("main.tee", "lib/calc.tee");
    if run.bp(2) {
        run.brk(FakeFrame::at(BreakReason::Breakpoint, 2, 0, "x = c::twice(4)").source(&main));
    }
    if run.module_bp(&calc, 2) {
        run.brk(FakeFrame::at(BreakReason::Breakpoint, 2, 4, "m = n * 2").source(&calc).call("twice", &main, 2, 4));
    }
    if run.bp(3) {
        run.brk(FakeFrame::at(BreakReason::Breakpoint, 3, 0, "y = c::thrice(x)").source(&main));
    }
    if run.module_bp(&calc, 6) {
        let cmd = run.brk(FakeFrame::at(BreakReason::Breakpoint, 6, 4, "k = n * 3").source(&calc).call("thrice", &main, 3, 4));
        if cmd == Some(DebugCommand::StepOut) {
            run.brk(FakeFrame::at(BreakReason::Step, 4, 0, "PRINT(x, y)").source(&main).returned("thrice", int(24)));
        }
    }
    run.out("8 24");
    Ok(None)
}

/// A module that had no breakpoint when the run started gets one while paused: the module's
/// live set was resolved up front from the program's imports.
#[test]
fn module_breakpoint_first_set_mid_run() {
    let dir = TempDir::new("fake-modules");
    write_modules(&dir);
    let mut c = start(None, modules_program);
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/mods/main.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/main.tee"},"breakpoints":[{"line":2}]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"configurationDone"}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":5,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/lib/calc.tee"},"breakpoints":[{"line":6}]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir, r#"{"seq":6,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/main.tee"},"breakpoints":[]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir, r#"{"seq":7,"type":"request","command":"continue"}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":8,"type":"request","command":"stackTrace","arguments":{"threadId":1}}"#);
    c.until(&[("command", "stackTrace")]);
    c.send(&dir, r#"{"seq":9,"type":"request","command":"stepOut"}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":10,"type":"request","command":"variables","arguments":{"variablesReference":1001}}"#);
    c.until(&[("command", "variables")]);
    c.send(&dir, r#"{"seq":11,"type":"request","command":"continue"}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    c.assert_received(
        &dir,
        &[
            INIT_RESPONSE,
            INITIALIZED,
            r#"{"type":"response","request_seq":2,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"response","request_seq":3,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":2}]},"seq":4}"#,
            r#"{"type":"response","request_seq":4,"command":"configurationDone","success":true,"body":{},"seq":5}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: x = c::twice(4)","threadId":1,"allThreadsStopped":true},"seq":6}"#,
            r#"{"type":"response","request_seq":5,"command":"setBreakpoints","success":true,"body":{"breakpoints":[{"verified":true,"line":6}]},"seq":7}"#,
            r#"{"type":"response","request_seq":6,"command":"setBreakpoints","success":true,"body":{"breakpoints":[]},"seq":8}"#,
            r#"{"type":"response","request_seq":7,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":9}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"breakpoint","description":"paused: k = n * 3","threadId":1,"allThreadsStopped":true},"seq":10}"#,
            r#"{"type":"response","request_seq":8,"command":"stackTrace","success":true,"body":{"stackFrames":[{"id":0,"name":"thrice","line":6,"column":5,"source":{"name":"calc.tee","path":"{DIR}/mods/lib/calc.tee"}},{"id":1,"name":"main","line":3,"column":5,"source":{"name":"main.tee","path":"{DIR}/mods/main.tee"}}],"totalFrames":2},"seq":11}"#,
            r#"{"type":"response","request_seq":9,"command":"stepOut","success":true,"body":{},"seq":12}"#,
            r#"{"type":"event","event":"stopped","body":{"reason":"step","description":"paused: PRINT(x, y)","threadId":1,"allThreadsStopped":true},"seq":13}"#,
            r#"{"type":"response","request_seq":10,"command":"variables","success":true,"body":{"variables":[{"name":"(return) thrice","value":"24","variablesReference":0}]},"seq":14}"#,
            r#"{"type":"response","request_seq":11,"command":"continue","success":true,"body":{"allThreadsContinued":true},"seq":15}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"8 24\n"},"seq":16}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":17}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":18}"#,
        ],
    );
}

/// Breakpoints set before `launch` (non-canonical paths) reach the entry and the module.
#[test]
fn breakpoints_before_launch_reach_entry_and_module() {
    let dir = TempDir::new("fake-pending");
    write_modules(&dir);
    let mut c = start(None, modules_program);
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/lib/../lib/calc.tee"},"breakpoints":[{"line":2},{"line":-1},{"line":0}]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"{DIR}/mods/./main.tee"},"breakpoints":[{"line":3}]}}"#);
    c.until(&[("command", "setBreakpoints")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"configurationDone"}"#);
    c.until(&[("command", "configurationDone")]);
    c.send(&dir, r#"{"seq":5,"type":"request","command":"launch","arguments":{"program":"{DIR}/mods/main.tee","moduleRoot":"{DIR}/mods"}}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":6,"type":"request","command":"continue"}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":7,"type":"request","command":"continue"}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    let stops: Vec<&String> = c.received.iter().filter(|m| m.contains(r#""event":"stopped""#)).collect();
    assert_eq!(stops.len(), 2);
    assert!(stops[0].contains("paused: m = n * 2") && stops[1].contains("paused: y = c::thrice(x)"), "{stops:?}");
}

/// A query the paused thread does not answer in time fails with Java's `TimeoutException`; the
/// late answer is dropped and later queries work.
#[test]
fn slow_queries_time_out() {
    let dir = TempDir::new("fake-timeout");
    dir.write("p.tee", "debug\n");
    let mut c = start(Some(Duration::from_millis(100)), |run, _| {
        let frame = FakeFrame::at(BreakReason::DebugStatement, 1, 0, "debug").eval_with(|src| {
            if src == "slow" {
                std::thread::sleep(Duration::from_millis(500));
            }
            Ok(Some(s(src)))
        });
        run.brk(frame);
        Ok(None)
    });
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"configurationDone"}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"evaluate","arguments":{"expression":"slow"}}"#);
    c.until(&[("command", "evaluate")]);
    std::thread::sleep(Duration::from_millis(700));
    c.send(&dir, r#"{"seq":5,"type":"request","command":"evaluate","arguments":{"expression":"fast"}}"#);
    c.until(&[("command", "evaluate")]);
    c.send(&dir, r#"{"seq":6,"type":"request","command":"continue"}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    assert_eq!(
        dir.mask(&c.received[5]),
        r#"{"type":"response","request_seq":4,"command":"evaluate","success":false,"message":"TimeoutException","seq":6}"#
    );
    assert_eq!(
        c.received[6],
        r#"{"type":"response","request_seq":5,"command":"evaluate","success":true,"body":{"result":"\"fast\"","variablesReference":0},"seq":7}"#
    );
}

/// `disconnect` while paused: the reply goes out, the loop returns, and the paused run is quit
/// without running further or writing anything more.
#[test]
fn disconnect_while_paused_quits_the_run_quietly() {
    let dir = TempDir::new("fake-disconnect");
    dir.write("dbg.tee", "a = 1\ndebug\na = a + 1\nPRINT(a)\n");
    let (done_tx, done_rx) = mpsc::channel();
    let done_tx = Mutex::new(done_tx);
    let mut c = start(None, move |run, source| {
        let r = debug_then_step(run, source);
        let _ = done_tx.lock().unwrap().send(format!("{r:?}"));
        r
    });
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"configurationDone"}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"disconnect","arguments":{"terminateDebuggee":true}}"#);
    c.until(&[("command", "disconnect")]);
    let server = c.server.take().unwrap();
    assert_eq!(server.join().unwrap(), Ok(()));
    assert_eq!(done_rx.recv_timeout(Duration::from_secs(10)).unwrap(), "Err(DebugQuit)");
    c.to_server = None;
    // nothing after the disconnect reply (the output stream ends once the run thread is gone)
    match c.rx.recv_timeout(Duration::from_secs(10)) {
        Ok(None) => {}
        Ok(Some(extra)) => panic!("unexpected message after disconnect: {extra}"),
        Err(e) => panic!("{e}"),
    }
    assert_eq!(c.received.last().map(String::as_str), Some(r#"{"type":"response","request_seq":4,"command":"disconnect","success":true,"body":{},"seq":6}"#));
}

/// End of input while paused ends the session the same way.
#[test]
fn end_of_input_while_paused() {
    let dir = TempDir::new("fake-eof");
    dir.write("dbg.tee", "a = 1\ndebug\na = a + 1\nPRINT(a)\n");
    let mut c = start(None, debug_then_step);
    c.send(&dir, INIT);
    c.until(&[("event", "initialized")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"launch","arguments":{"program":"{DIR}/dbg.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"configurationDone"}"#);
    c.until(&[("event", "stopped")]);
    assert_eq!(c.finish(), Ok(()));
    assert_eq!(c.received.len(), 5);
}

/// Frames Java cannot handle end the session with an error (`propertee2: --dap: <reason>`), and
/// so does a request Java cannot answer: its response would echo a `seq` or a `command` holding
/// Infinity (a numeral too large to represent), which JSON has no form for. Nothing is
/// dispatched or sent for it.
#[test]
fn malformed_frames_end_the_session_with_an_error() {
    for (raw, why) in [
        (&b"Content-Length: abc\r\n\r\n{}"[..], "For input string: \"abc\""),
        (&b"Content-Length: 5\r\n\r\n{bad}"[..], "Invalid JSON: expected object key at position 1"),
        (&b"Content-Length: 3\r\n\r\n[1]"[..], "DAP message is not a JSON object"),
        (&b"Content-Length: 50\r\n\r\n{\"seq\":1e999,\"type\":\"request\",\"command\":\"threads\"}"[..], "JSON cannot represent Infinity"),
        (&b"Content-Length: 51\r\n\r\n{\"seq\":[2,-1e999],\"type\":\"request\",\"command\":1e999}"[..], "JSON cannot represent -Infinity"),
        (&b"Content-Length: 53\r\n\r\n{\"seq\":1,\"type\":\"request\",\"command\":[1,{\"k\":-1e999}]}"[..], "JSON cannot represent -Infinity"),
    ] {
        let mut c = start(None, |_, _| Ok(None));
        c.raw(raw);
        assert_eq!(c.finish(), Err(why.to_string()));
        assert!(c.rx.try_iter().all(|m| m.is_none()), "nothing is sent");
    }
    // in a message that gets no response, and anywhere else in a request, such a number is data
    let dir = TempDir::new("fake-big-numbers");
    let mut c = start(None, |_, _| Ok(None));
    c.send(&dir, r#"{"seq":1e999,"type":"event","event":"x"}"#);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"threads","arguments":{"n":1e999}}"#);
    c.until(&[("command", "threads")]);
    assert_eq!(c.finish(), Ok(()));
    assert_eq!(c.received, vec![r#"{"type":"response","request_seq":2,"command":"threads","success":true,"body":{"threads":[{"id":1,"name":"main"}]},"seq":1}"#]);
}

/// A launch whose module root cannot be opened fails; a later launch still works.
#[test]
fn bad_module_root_fails_the_launch() {
    let dir = TempDir::new("fake-root");
    dir.write("p.tee", "PRINT(1)\n");
    let mut c = start(None, |run, _| {
        run.out("ran");
        Ok(None)
    });
    c.send(&dir, r#"{"seq":1,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee","moduleRoot":"{DIR}/nope"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"configurationDone"}"#);
    c.until(&[("command", "configurationDone")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee"}}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    c.assert_received(
        &dir,
        &[
            r#"{"type":"response","request_seq":1,"command":"launch","success":false,"message":"Cannot open module root '{DIR}/nope': {DIR}/nope","seq":1}"#,
            r#"{"type":"response","request_seq":2,"command":"configurationDone","success":true,"body":{},"seq":2}"#,
            r#"{"type":"response","request_seq":3,"command":"launch","success":true,"body":{},"seq":3}"#,
            r#"{"type":"event","event":"output","body":{"category":"stdout","output":"ran\n"},"seq":4}"#,
            r#"{"type":"event","event":"exited","body":{"exitCode":0},"seq":5}"#,
            r#"{"type":"event","event":"terminated","body":{},"seq":6}"#,
        ],
    );
}

/// The server's handler holds the baton for the whole break: a query runs on the paused (script)
/// thread, never on the request thread.
#[test]
fn queries_run_on_the_script_thread() {
    let dir = TempDir::new("fake-thread");
    dir.write("p.tee", "debug\n");
    let main_thread = std::thread::current().id();
    let mut c = start(None, move |run, _| {
        let script_thread = std::thread::current().id();
        assert_ne!(script_thread, main_thread);
        let frame = FakeFrame::at(BreakReason::DebugStatement, 1, 0, "debug").eval_with(move |_| {
            assert_eq!(std::thread::current().id(), script_thread);
            Ok(Some(s("on the script thread")))
        });
        run.brk(frame);
        Ok(None)
    });
    c.send(&dir, r#"{"seq":1,"type":"request","command":"launch","arguments":{"program":"{DIR}/p.tee"}}"#);
    c.until(&[("command", "launch")]);
    c.send(&dir, r#"{"seq":2,"type":"request","command":"configurationDone"}"#);
    c.until(&[("event", "stopped")]);
    c.send(&dir, r#"{"seq":3,"type":"request","command":"evaluate","arguments":{"expression":"x"}}"#);
    c.until(&[("command", "evaluate")]);
    c.send(&dir, r#"{"seq":4,"type":"request","command":"continue"}"#);
    c.until(&[("event", "terminated")]);
    assert_eq!(c.finish(), Ok(()));
    assert!(c.received.iter().any(|m| m.contains(r#""result":"\"on the script thread\"""#)), "{:#?}", c.received);
}
