//! The engine-session contracts the REPL, its debugger console and the DAP server rely on, checked
//! in-process against the real `Session` as `wiring::engine` builds it (Java `Engine.Session`):
//! `debug_breakpoints_for(id)` is get-or-create and live (a module's lines set before the run
//! imports it fire), `debug_breakpoints()` is one live set for the entry source and every snippet
//! (edited between snippets or from a break), the debug handler runs on the engine's eval thread
//! (not the caller's), `pause_at_entry` stops before the first root statement only, and a failure
//! its `onerror` handler follows is reported before the handler runs and comes back as
//! `EngineError::Handled` (spec v0.37.0) — through the DAP backend, on its out sink.

mod common;
use common::TempDir;
use propertee_cli::dap::{DapBackend, EngineBackend, SessionConfig};
use propertee_cli::file_module_resolver::FileModuleResolver;
use propertee_cli::wiring;
use propertee_core::interp::{BreakReason, Breakpoints, DebugCommand, DebugFrame, Sink};
use propertee_core::task::SimpleTaskRunner;
use propertee_core::value::{format, Obj};
use propertee_core::{EngineError, HandlerOutcome, Session};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

/// One break as the handler saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stop {
    reason: BreakReason,
    source_id: String,
    line: u32,
}

/// What the handler and the out sink recorded.
#[derive(Default)]
struct Log {
    stops: Vec<Stop>,
    handler_threads: Vec<ThreadId>,
    print_threads: Vec<ThreadId>,
    printed: Vec<String>,
}

type Shared = Arc<Mutex<Log>>;

/// A session over `dir` (module root) with source id `source_id`, a recording out sink and a
/// handler that records each stop, runs `on_stop` and continues.
fn session(
    dir: &TempDir,
    source_id: &str,
    on_stop: impl FnMut(&mut dyn DebugFrame) + Send + 'static,
) -> (Session, Shared) {
    let log: Shared = Arc::new(Mutex::new(Log::default()));
    let resolver = Arc::new(FileModuleResolver::new(&dir.path).expect("module root"));
    let engine = wiring::engine(Arc::new(SimpleTaskRunner::new()), Vec::new(), source_id, resolver);
    let out_log = log.clone();
    let out: Sink = Box::new(move |line: &str| {
        let mut l = out_log.lock().unwrap();
        l.printed.push(line.to_string());
        l.print_threads.push(std::thread::current().id());
    });
    let mut session = engine.session(&Obj::new(), out, Box::new(|_: &str| {}));
    let handler_log = log.clone();
    let mut on_stop = on_stop;
    session.set_debug_handler(Some(Box::new(move |frame: &mut dyn DebugFrame| {
        {
            let mut l = handler_log.lock().unwrap();
            l.stops.push(Stop { reason: frame.reason(), source_id: frame.source_id().to_string(), line: frame.line() });
            l.handler_threads.push(std::thread::current().id());
        }
        on_stop(frame);
        DebugCommand::Continue
    })));
    (session, log)
}

fn stops(log: &Shared) -> Vec<Stop> {
    std::mem::take(&mut log.lock().unwrap().stops)
}

fn stop(reason: BreakReason, source_id: &str, line: u32) -> Stop {
    Stop { reason, source_id: source_id.to_string(), line }
}

/// Lines `[..]` as a breakpoint set's content.
fn set_lines(set: &Breakpoints, lines: &[u32]) {
    let mut s = set.lock().unwrap();
    s.clear();
    s.extend(lines.iter().copied());
}

#[test]
fn module_breakpoints_are_get_or_create_and_fire_when_set_before_the_import() {
    let dir = TempDir::new("contract-module");
    dir.write("lib/m.tee", "function f(n) do\n    k = n + 1\n    return k\nend\n");
    let module_id = dir.file("lib/m.tee");
    let (mut session, log) = session(&dir, "<memory>", |_| {});
    // get-or-create: the same live set every time, created before anything imported the module
    let set = session.debug_breakpoints_for(&module_id);
    assert!(Arc::ptr_eq(&set, &session.debug_breakpoints_for(&module_id)));
    set_lines(&set, &[2]);
    let echo = session.eval("import lib.m as m\nx = m::f(1)\nx\n").expect("eval");
    assert_eq!(echo.map(|v| format::display(&v).expect("display")), Some("2".to_string()));
    assert_eq!(stops(&log), vec![stop(BreakReason::Breakpoint, &module_id, 2)]);
    // live: cleared between snippets, the module's line no longer fires
    set_lines(&set, &[]);
    session.eval("m::f(2)\n").expect("eval");
    assert_eq!(stops(&log), vec![]);
    // a set for a source nothing imports is created on demand and simply never consulted
    let other = session.debug_breakpoints_for(&dir.file("lib/none.tee"));
    set_lines(&other, &[1, 2]);
    session.eval("m::f(3)\n").expect("eval");
    assert_eq!(stops(&log), vec![]);
}

#[test]
fn the_entry_set_is_one_live_set_for_every_snippet() {
    let dir = TempDir::new("contract-entry");
    let (mut session, log) = session(&dir, "<memory>", |_| {});
    let lines = session.debug_breakpoints();
    assert!(Arc::ptr_eq(&lines, &session.debug_breakpoints()));
    set_lines(&lines, &[2]);
    session.eval("a = 1\nb = 2\nc = 3\n").expect("eval");
    // the same line numbers apply to the next snippet (every snippet shares the entry source id)
    session.eval("x = 1\ny = 2\n").expect("eval");
    assert_eq!(
        stops(&log),
        vec![stop(BreakReason::Breakpoint, "<memory>", 2), stop(BreakReason::Breakpoint, "<memory>", 2)]
    );
    // a function defined in one snippet breaks at its own lines when a later snippet calls it
    set_lines(&lines, &[]);
    session.eval("function g() do\n    r = 7\n    return r\nend\n").expect("eval");
    set_lines(&lines, &[2]);
    session.eval("g()\n").expect("eval");
    assert_eq!(stops(&log), vec![stop(BreakReason::Breakpoint, "<memory>", 2)]);
}

#[test]
fn a_breakpoint_added_from_a_break_fires_later_in_the_same_run() {
    let dir = TempDir::new("contract-live");
    dir.write("lib/m.tee", "function f(n) do\n    k = n + 1\n    return k\nend\n");
    let module_id = dir.file("lib/m.tee");
    // the sets the DAP server pre-resolves and edits from its request thread while the run is paused
    let entry: Arc<Mutex<Option<(Breakpoints, Breakpoints)>>> = Arc::new(Mutex::new(None));
    let sets = entry.clone();
    let (mut session, log) = session(&dir, "/virtual/main.tee", move |frame| {
        if frame.line() == 2 {
            if let Some((main, module)) = sets.lock().unwrap().as_ref() {
                set_lines(main, &[4]);
                set_lines(module, &[2]);
            }
        }
    });
    *entry.lock().unwrap() = Some((session.debug_breakpoints(), session.debug_breakpoints_for(&module_id)));
    session.eval("import lib.m as m\ndebug\nx = 1\ny = m::f(x)\nPRINT(y)\n").expect("eval");
    assert_eq!(
        stops(&log),
        vec![
            stop(BreakReason::DebugStatement, "/virtual/main.tee", 2),
            stop(BreakReason::Breakpoint, "/virtual/main.tee", 4),
            stop(BreakReason::Breakpoint, &module_id, 2),
        ]
    );
    assert_eq!(log.lock().unwrap().printed, vec!["2".to_string()]);
}

#[test]
fn the_handler_runs_on_the_engine_eval_thread() {
    let dir = TempDir::new("contract-thread");
    let (mut session, log) = session(&dir, "<memory>", |_| {});
    let caller = std::thread::current().id();
    session.eval("PRINT(1)\ndebug\nPRINT(2)\n").expect("eval");
    let l = log.lock().unwrap();
    assert_eq!(l.handler_threads.len(), 1);
    // the console and the DAP handler are Send: they run where the script runs, off the caller
    assert_ne!(l.handler_threads[0], caller);
    assert!(l.print_threads.iter().all(|t| *t == l.handler_threads[0]), "{:?}", l.print_threads);
}

#[test]
fn pause_at_entry_stops_before_the_first_root_statement_only() {
    let dir = TempDir::new("contract-entry-pause");
    let (mut session, log) = session(&dir, "/virtual/s.tee", |_| {});
    session.eval_with("function f() do\n    return 1\nend\na = f()\nb = 2\n", true).expect("eval");
    assert_eq!(stops(&log), vec![stop(BreakReason::Step, "/virtual/s.tee", 1)]);
    // a leading debug statement is the entry pause itself (one stop)
    session.eval_with("debug\nc = 3\n", true).expect("eval");
    assert_eq!(stops(&log), vec![stop(BreakReason::DebugStatement, "/virtual/s.tee", 1)]);
    // an empty snippet does not leak its entry pause into the next one
    session.eval_with("// nothing\n", true).expect("eval");
    session.eval_with("d = 4\n", false).expect("eval");
    assert_eq!(stops(&log), vec![]);
}

/// The DAP backend's session (Java `Dap.openSession`'s `setFailureReporter`): a failure the
/// script's `onerror` handler follows goes to the out sink as `Runtime error: <report>` before
/// the handler's own output, and the run fails with `EngineError::Handled` carrying what the
/// handler returned; a failure without a handler is not reported by the session — it is the
/// run's `EngineError::Runtime`, for the server to print.
#[test]
fn the_dap_backend_reports_a_failure_on_out_before_the_handler_runs() {
    let dir = TempDir::new("contract-failure-report");
    let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = |tag: &'static str| -> Sink {
        let lines = lines.clone();
        Box::new(move |line: &str| lines.lock().unwrap().push(format!("{tag}: {line}")))
    };
    let config = SessionConfig {
        program_path: dir.file("h.tee"),
        source_id: dir.file("h.tee"),
        props: Obj::new(),
        args: Vec::new(),
        resolver: Arc::new(FileModuleResolver::new(&dir.path).expect("module root")),
        task_runner: Arc::new(SimpleTaskRunner::new()),
        thread_observer: None,
    };
    let mut session = EngineBackend.open_session(&config, sink("out"), sink("err"));
    let handled = session.eval("onerror failure do\n    PRINT(\"handler\", failure.line, failure.column)\n    return 7\nend\nPRINT(\"before\")\nx = 1 / 0\n");
    match handled {
        Err(EngineError::Handled { error, handler: HandlerOutcome::Returned(value) }) => {
            assert_eq!(error.positioned(), "Runtime Error at line 6:5: Division by zero");
            assert_eq!(format::display(&value).expect("display"), "7");
        }
        other => panic!("{other:?}"),
    }
    let failed = session.eval("onerror failure do\n    y = nope\nend\nx = 1 / 0\n");
    assert!(matches!(failed, Err(EngineError::Handled { handler: HandlerOutcome::Failed(_), .. })), "{failed:?}");
    let plain = session.eval("x = 1 / 0\n");
    assert!(matches!(plain, Err(EngineError::Runtime(_))), "{plain:?}");
    assert_eq!(
        *lines.lock().unwrap(),
        [
            "out: before",
            "out: Runtime error: Runtime Error at line 6:5: Division by zero",
            "out: handler 6 5",
            "out: Runtime error: Runtime Error at line 4:5: Division by zero",
            "err: [HANDLER ERROR] Runtime Error at line 2:9: Variable 'nope' is not defined",
        ]
    );
}
