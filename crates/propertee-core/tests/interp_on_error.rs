//! Spec v0.37.0 — `onerror` (one word since v0.40.0), as a host sees it, `otherwise` blocks, and the load-time checks
//! (Java `interp/OnErrorTest`). The fixtures `163`–`177` pin what a script sees; these pin the
//! host side: what is reported and where, and how the handler's end reaches the host.

use propertee_core::builtin::Kind;
use propertee_core::coop::AbortHandle;
use propertee_core::interp::Sink;
use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use propertee_core::parser::{self, load_checks};
use propertee_core::value::format::json;
use propertee_core::{Engine, EngineError, HandlerOutcome, Obj, TeeError, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// Both channels, in order.
type Lines = Arc<Mutex<Vec<String>>>;

fn sink(lines: &Lines) -> Sink {
    let lines = Arc::clone(lines);
    Box::new(move |line: &str| lines.lock().unwrap().push(line.to_string()))
}

fn lines_of(lines: &Lines) -> Vec<String> {
    lines.lock().unwrap().clone()
}

/// Run `source`, which must fail: the error and both channels' lines.
fn fail(engine: &Engine, source: &str, props: &Obj) -> (EngineError, Vec<String>) {
    let lines = Lines::default();
    let e = engine.execute(source, props, sink(&lines), sink(&lines)).expect_err("the run fails");
    (e, lines_of(&lines))
}

fn handled(e: EngineError) -> (TeeError, HandlerOutcome) {
    match e {
        EngineError::Handled { error, handler } => (error, handler),
        other => panic!("no handler ran: {other:?}"),
    }
}

fn shown(v: &Value) -> String {
    json(v).unwrap()
}

#[test]
fn the_handlers_value_reaches_the_host_after_the_reported_error() {
    let src = "onerror e do\n    PRINT(\"handler:\", e.message)\n    return {\"failed\": true}\nend\nFAIL(\"boom\")\n";
    let (e, lines) = fail(&Engine::new(), src, &Obj::new());
    assert_eq!(lines, ["Runtime error: Runtime Error at line 5:1: boom", "handler: boom"]);
    let (error, handler) = handled(e);
    assert!(matches!(&handler, HandlerOutcome::Returned(_)));
    assert_eq!(shown(&handler.value()), r#"{"failed":true}"#);
    assert_eq!(error.message, "boom"); // the run fails with the original error
}

/// Spec v0.40.0: `onerror` and `onstop` are one word each, so the parser itself refuses the
/// two-word forms of v0.37.0–v0.39.0 and any other word after `on`; `on` is a name again (Java
/// `theTwoWordFormsAreSyntaxErrors`).
#[test]
fn the_two_word_forms_are_syntax_errors() {
    for source in [
        "on error do\n    PRINT(1)\nend\nPRINT(2)\n",
        "function f() do\n    PRINT(1)\n    on stop do\n    end\nend\n",
        "on test do\nend\n",
    ] {
        let (e, lines) = fail(&Engine::new(), source, &Obj::new());
        assert!(matches!(e, EngineError::Syntax(_)), "{source}: {e:?}");
        assert!(lines.is_empty(), "{source}: nothing runs: {lines:?}");
    }
    let lines = Lines::default();
    Engine::new()
        .execute("on = 1\nconfig = {\"on\": true}\nPRINT(on, config.on)\n", &Obj::new(), sink(&lines), sink(&lines))
        .expect("runs");
    assert_eq!(lines_of(&lines), ["1 true"]);
}

/// The name is optional; without one the handler runs all the same and sees no error object
/// (Java `aHandlerWithoutANameRunsAllTheSame`).
#[test]
fn a_handler_without_a_name_runs_all_the_same() {
    let (e, lines) = fail(&Engine::new(), "onerror do\n    PRINT(\"handler\")\nend\nx = 1 / 0\n", &Obj::new());
    let (_, handler) = handled(e); // the handler ran
    assert!(matches!(&handler, HandlerOutcome::Returned(_)));
    assert!(lines.iter().any(|l| l == "handler"), "{lines:?}");
}

#[test]
fn a_handler_without_return_gives_the_empty_object() {
    let (e, _) = fail(&Engine::new(), "onerror e do\n    PRINT(\"h\")\nend\nx = 1 / 0\n", &Obj::new());
    let (_, handler) = handled(e);
    assert!(matches!(&handler, HandlerOutcome::Returned(_)));
    assert_eq!(shown(&handler.value()), "{}");
}

#[test]
fn an_error_in_the_handler_ends_it_and_the_host_gets_the_empty_object() {
    let (e, lines) = fail(&Engine::new(), "onerror e do\n    x = nope\n    return 1\nend\nFAIL(\"first\")\n", &Obj::new());
    assert_eq!(
        lines,
        [
            "Runtime error: Runtime Error at line 5:1: first",
            "[HANDLER ERROR] Runtime Error at line 2:9: Variable 'nope' is not defined"
        ]
    );
    let (error, handler) = handled(e);
    match &handler {
        HandlerOutcome::Failed(he) => assert_eq!(he.message, "Variable 'nope' is not defined"),
        other => panic!("{other:?}"),
    }
    assert_eq!(shown(&handler.value()), "{}");
    assert_eq!(error.message, "first");
}

#[test]
fn a_host_reporter_replaces_the_reported_line() {
    let reported = Lines::default();
    let r = Arc::clone(&reported);
    let mut engine = Engine::new();
    engine.set_failure_reporter(Some(Arc::new(move |e: &TeeError| r.lock().unwrap().push(e.positioned()))));
    let (e, lines) = fail(&engine, "onerror e do\n    PRINT(\"h\")\nend\nFAIL(\"boom\")\n", &Obj::new());
    assert_eq!(lines_of(&reported), ["Runtime Error at line 4:1: boom"]);
    assert_eq!(lines, ["h"]);
    assert!(matches!(handled(e).1, HandlerOutcome::Returned(_)));
}

#[test]
fn without_a_handler_the_runtime_reports_nothing() {
    let reported = Lines::default();
    let r = Arc::clone(&reported);
    let mut engine = Engine::new();
    engine.set_failure_reporter(Some(Arc::new(move |e: &TeeError| r.lock().unwrap().push(e.positioned()))));
    let (e, lines) = fail(&engine, "PRINT(\"before\")\nFAIL(\"boom\")\n", &Obj::new());
    assert!(matches!(e, EngineError::Runtime(_)), "{e:?}"); // the host prints it, as before
    assert_eq!(lines, ["before"]);
    assert!(lines_of(&reported).is_empty()); // the reporter is for a failure a handler follows
}

#[test]
fn the_error_has_its_position_counted_from_one() {
    let (e, _) = fail(&Engine::new(), "x = 1\n  y = SUBSTRING(\"abc\", 0)\n", &Obj::new());
    let EngineError::Runtime(e) = e else { panic!("{e:?}") };
    assert_eq!(e.line, 2);
    assert_eq!(e.column(), 7); // the call, from 1
    assert_eq!(e.col, 6); // ANTLR's, from 0
}

#[test]
fn a_session_snippet_runs_its_own_handler() {
    let lines = Lines::default();
    let mut session = Engine::new().session(&Obj::new(), sink(&lines), sink(&lines));
    let e = session
        .eval("onerror e do\n    PRINT(\"snippet handler:\", e.line)\nend\nx = 1\ny = x.missing\n")
        .expect_err("the snippet fails");
    assert_eq!(
        lines_of(&lines),
        ["Runtime error: Runtime Error at line 5:5: Property 'missing' does not exist", "snippet handler: 5"]
    );
    assert!(matches!(handled(e).1, HandlerOutcome::Returned(_)));
    assert!(matches!(session.eval("x").unwrap(), Some(Value::Int(1)))); // the session stays usable
}

/// What FILE_LINES reports when the script itself changed the file, a delete included.
const REWRITTEN: &str = "it was rewritten after FILE_LINES() was called — call FILE_LINES() again";

fn temp_file(tag: &str, content: &str) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let f = std::env::temp_dir().join(format!("propertee-rust-on-error-{tag}-{}-{n}.txt", std::process::id()));
    std::fs::write(&f, content).unwrap();
    f
}

fn file_props(f: &std::path::Path) -> Obj {
    let mut props = Obj::new();
    props.insert("f", Value::from(f.to_string_lossy().to_string()));
    props
}

#[test]
fn a_return_value_that_cannot_be_read_is_an_error_in_the_handler() {
    let f = temp_file("handler", "one\ntwo\n");
    let src = "onerror e do\n    x = FILE_LINES(f)\n    DELETE_FILE(f)\n    return x\nend\nFAIL(\"original\")\n";
    let (e, lines) = fail(&Engine::new(), src, &file_props(&f));
    let _ = std::fs::remove_file(&f);
    assert_eq!(
        lines,
        [
            "Runtime error: Runtime Error at line 6:1: original".to_string(),
            format!("[HANDLER ERROR] Runtime Error at line 4:5: FILE_LINES() cannot read '{}': {REWRITTEN}", f.display()),
        ]
    );
    let (error, handler) = handled(e);
    assert_eq!(error.message, "original"); // the original error stays the run's
    assert!(matches!(&handler, HandlerOutcome::Failed(_)));
    assert_eq!(shown(&handler.value()), "{}");
}

#[test]
fn a_snippets_return_value_that_cannot_be_read_runs_its_handler() {
    let f = temp_file("snippet", "one\n");
    let lines = Lines::default();
    let mut session = Engine::new().session(&file_props(&f), sink(&lines), sink(&lines));
    let e = session
        .eval("onerror e do\n    PRINT(\"handler\")\nend\nx = FILE_LINES(f)\nDELETE_FILE(f)\nreturn x\n")
        .expect_err("the snippet fails");
    let _ = std::fs::remove_file(&f);
    assert_eq!(
        lines_of(&lines),
        [
            format!("Runtime error: Runtime Error at line 6:1: FILE_LINES() cannot read '{}': {REWRITTEN}", f.display()),
            "handler".to_string(),
        ]
    );
    assert!(matches!(handled(e).1, HandlerOutcome::Returned(_)));
}

// ---- otherwise blocks ---------------------------------------------------------------------

/// Imports from `sources` (name → source), with the source id `module:<name>`.
fn modules(sources: &[(&str, &str)]) -> Arc<dyn ModuleResolver> {
    let sources: Vec<(String, String)> = sources.iter().map(|(n, s)| (n.to_string(), s.to_string())).collect();
    Arc::new(move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        let name = req.display_name();
        Ok(sources.iter().find(|(n, _)| *n == name).map(|(_, source)| ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: format!("module:{name}"),
            source: source.clone(),
        }))
    })
}

#[test]
fn a_block_sets_its_variable_itself_not_in_a_function_it_calls() {
    let must_set = "Runtime error: Runtime Error at line 6:5: The 'otherwise' block must set 'x' or leave with continue, break, return or FAIL\n";
    let mut engine = Engine::new();
    engine.set_module_resolver(Some(modules(&[("util", "function g() do\n    x = 1\n    return x\nend\n")])));
    let src = "import util as u\nfunction f() do\n    x = 99\n    x = ERR(\"no x\") otherwise do\n        u::g()\n    end\n    return x\nend\nPRINT(f())\n";
    assert_eq!(engine.run(src, &Obj::new()).unwrap(), must_set);
    // a setup's own `x` is not the function's either
    let src = "function f() do\n    x = ERR(\"no x\") otherwise do\n        multi do\n            x = 1\n        end\n    end\n    return x\nend\nPRINT(f())\n";
    assert_eq!(Engine::new().run(src, &Obj::new()).unwrap(), must_set);
}

// ---- imports ------------------------------------------------------------------------------

#[test]
fn error_source_names_the_module_and_a_modules_own_handler_is_skipped() {
    let module = "onerror e do\n    PRINT(\"the module's handler does not run in import mode\")\nend\nfunction boom(x) do\n    return x.missing\nend\n";
    let mut engine = Engine::new();
    engine.set_module_resolver(Some(modules(&[("util", module)])));
    let src = "import util as u\nonerror e do\n    PRINT(\"source:\", e.source, \"line\", e.line, \"column\", e.column)\nend\nu::boom({})\n";
    assert_eq!(
        engine.run(src, &Obj::new()).unwrap(),
        "Runtime error: Runtime Error at module:util line 5:12: Property 'missing' does not exist\nsource: module:util line 5 column 12\n"
    );
}

#[test]
fn a_module_breaking_a_load_rule_is_refused_with_its_source() {
    let mut engine = Engine::new();
    engine.set_module_resolver(Some(modules(&[("bad", "function f() do\n    continue\nend\n")])));
    assert_eq!(
        engine.run("import bad as b\nPRINT(\"not printed\")\n", &Obj::new()).unwrap(),
        "Runtime error: Runtime Error at module:bad line 2:5: 'continue' must be inside a loop\n"
    );
}

// ---- load-time checks ---------------------------------------------------------------------

fn refusal(source: &str) -> Option<String> {
    load_checks::first_violation(&parser::parse(source, "").unwrap()).map(|e| e.positioned())
}

#[test]
fn a_monitor_body_is_a_function_body_for_break_and_continue() {
    assert_eq!(
        refusal("multi r do\n    thread a: SLEEP(1)\nmonitor 10\n    PRINT(\"tick\")\n    continue\nend\n").as_deref(),
        Some("Runtime Error at line 5:5: 'continue' must be inside a loop")
    );
    assert_eq!(refusal("multi r do\n    thread a: SLEEP(1)\nmonitor 10\n    loop i in [1] do\n        continue\n    end\nend\n"), None);
}

#[test]
fn a_setup_is_no_boundary_but_a_function_in_a_loop_is() {
    assert_eq!(refusal("loop i in [1, 2] do\n    multi do\n        break\n    end\nend\n"), None);
    assert_eq!(
        refusal("loop i in [1, 2] do\n    function f() do\n        break\n    end\nend\n").as_deref(),
        Some("Runtime Error at line 3:9: 'break' must be inside a loop")
    );
    assert_eq!(
        refusal("x = ERR(1) otherwise break\n").as_deref(),
        Some("Runtime Error at line 1:22: 'break' must be inside a loop")
    );
}

#[test]
fn the_handler_comes_right_after_the_imports() {
    assert_eq!(refusal("import a as b\nonerror e do\n    PRINT(1)\nend\nPRINT(2)\n"), None);
    assert_eq!(
        refusal("function f() do\n    PRINT(1)\n    onerror e do\n    end\nend\n").as_deref(),
        Some("Runtime Error at line 3:5: 'onerror' must come right after the imports")
    );
}

#[test]
fn a_return_value_starts_on_the_return_line() {
    assert_eq!(refusal("function f() do\n    return\nend\n"), None); // nothing follows but `end`
    assert_eq!(refusal("function f(r) do\n    v = r otherwise return {}\n    PRINT(v)\nend\n"), None);
    assert_eq!(
        refusal("function f() do\n    return\n        5\nend\n").as_deref(),
        Some("Runtime Error at line 2:5: The value of 'return' must start on the same line")
    );
}

#[test]
fn the_first_violation_in_document_order_wins_across_checks() {
    let set = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<HashSet<String>>();
    let program = parser::parse("if true then\n    PRINT(1)\nend\ncontinue\n", "").unwrap();
    let hidden_first = load_checks::first_violation_with(&program, &set(&["if"]), &set(&[])).unwrap();
    assert_eq!(hidden_first.positioned(), "Runtime Error at line 1:1: 'if' is not available in this environment");
    let program = parser::parse("break\nSHELL(\"x\")\n", "").unwrap();
    let rule_first = load_checks::first_violation_with(&program, &set(&[]), &set(&["SHELL"])).unwrap();
    assert_eq!(rule_first.positioned(), "Runtime Error at line 1:1: 'break' must be inside a loop");
}

// ---- stops (Java FacadeTest: the façade's stop timing, here through the engine) -----------------


/// An engine with the host builtins `STOP_NOW()` (stops the run, returns 1), `HALT()` (stops the
/// run, then fails) and `REFUSE()` (fails), and the slot the run's abort handle goes into.
fn stopping_engine() -> (Engine, Arc<Mutex<Option<AbortHandle>>>) {
    let slot: Arc<Mutex<Option<AbortHandle>>> = Arc::default();
    let stop = |slot: &Arc<Mutex<Option<AbortHandle>>>| {
        if let Some(h) = slot.lock().unwrap().as_ref() {
            h.abort();
        }
    };
    let mut e = Engine::new();
    let s = Arc::clone(&slot);
    e.register_builtin("STOP_NOW", Kind::Pure, Arc::new(move |_| {
        stop(&s);
        Ok(Value::Int(1))
    }))
    .unwrap();
    let s = Arc::clone(&slot);
    e.register_builtin("HALT", Kind::Pure, Arc::new(move |_| {
        stop(&s);
        Err(TeeError::new("killed"))
    }))
    .unwrap();
    e.register_builtin("REFUSE", Kind::Pure, Arc::new(|_| Err(TeeError::new("REFUSE(): not allowed")))).unwrap();
    (e, slot)
}

/// Run `source` on `engine` with its abort handle in `slot`: the result, stdout and stderr lines.
fn run_stopping(engine: &Engine, slot: &Arc<Mutex<Option<AbortHandle>>>, source: &str) -> (Result<(), EngineError>, Vec<String>, Vec<String>) {
    let (out, err) = (Lines::default(), Lines::default());
    let exec = engine.start(source, &Obj::new(), sink(&out), sink(&err)).expect("starts");
    *slot.lock().unwrap() = Some(exec.abort_handle());
    let r = exec.block_on().map(drop);
    (r, lines_of(&out), lines_of(&err))
}

/// A stop asked for before the error makes the run stopped, whatever the error — a stop can
/// itself make a call fail — and the handler does not run.
#[test]
fn a_stop_before_the_error_is_a_stop_and_skips_the_handler() {
    let (e, slot) = stopping_engine();
    let (r, out, err) = run_stopping(&e, &slot, "onerror e do\n    PRINT(\"handler\")\nend\nx = STOP_NOW() + nope\n");
    assert!(matches!(r, Err(EngineError::Aborted)), "{r:?}");
    assert!(out.is_empty() && err.is_empty(), "{out:?} {err:?}");
}

/// A stop asked for while the handler runs ends the handler; the run stays failed with the
/// original error.
#[test]
fn a_stop_during_the_handler_ends_it_and_the_run_stays_failed() {
    let (out, err) = (Lines::default(), Lines::default());
    let src = "onerror e do\n    PRINT(\"handler\")\n    SLEEP(60000)\n    PRINT(\"never\")\nend\nFAIL(\"boom\")\n";
    let exec = Engine::new().start(src, &Obj::new(), sink(&out), sink(&err)).unwrap();
    let abort = exec.abort_handle();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        abort.abort();
    });
    let started = std::time::Instant::now();
    let r = exec.block_on();
    stopper.join().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    let (error, handler) = handled(r.map(drop).expect_err("the run fails"));
    assert_eq!(error.positioned(), "Runtime Error at line 6:1: boom");
    assert!(matches!(handler, HandlerOutcome::Stopped), "{handler:?}");
    assert_eq!(shown(&handler.value()), "{}");
    assert_eq!(lines_of(&out), ["handler"]);
    assert_eq!(lines_of(&err), ["Runtime error: Runtime Error at line 6:1: boom"]);
}

/// An error in the handler: the host gets how it ended and that error, positioned.
#[test]
fn a_handler_error_reaches_the_host() {
    let (e, _) = fail(&Engine::new(), "onerror e do\n    x = nope\nend\nFAIL(\"boom\")\n", &Obj::new());
    let (error, handler) = handled(e);
    assert_eq!(error.positioned(), "Runtime Error at line 4:1: boom");
    match &handler {
        HandlerOutcome::Failed(he) => assert_eq!(he.positioned(), "Runtime Error at line 2:9: Variable 'nope' is not defined"),
        other => panic!("{other:?}"),
    }
    assert_eq!(shown(&handler.value()), "{}");
}

/// A host builtin's error is a runtime error at its call (spec v0.37.0): the handler runs, and in
/// the handler it is a handler error that keeps the original failure; in a worker it is that
/// thread's error.
#[test]
fn a_host_builtins_error_is_a_runtime_error_the_handler_sees() {
    let (e, slot) = stopping_engine();
    let (r, out, _) = run_stopping(&e, &slot, "onerror e do\n    PRINT(\"handler:\", e.message)\nend\nx = 1 + REFUSE()\n");
    let (error, handler) = handled(r.expect_err("fails"));
    assert_eq!(error.positioned(), "Runtime Error at line 4:9: REFUSE(): not allowed");
    assert!(matches!(handler, HandlerOutcome::Returned(_)));
    assert_eq!(out, ["handler: REFUSE(): not allowed"]);

    let (r, _, _) = run_stopping(&e, &slot, "onerror e do\n    REFUSE()\nend\nFAIL(\"first\")\n");
    let (error, handler) = handled(r.expect_err("fails"));
    assert_eq!(error.positioned(), "Runtime Error at line 4:1: first");
    match &handler {
        HandlerOutcome::Failed(he) => assert_eq!(he.positioned(), "Runtime Error at line 2:5: REFUSE(): not allowed"),
        other => panic!("{other:?}"),
    }

    let (r, _, err) = run_stopping(&e, &slot, "multi do\n    thread bad: REFUSE()\nend\n");
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(err, ["[THREAD ERROR] Runtime Error at line 2:17: REFUSE(): not allowed"]);
}

/// A host builtin that stops the run and then fails: the stop came first, so it is a stop — before
/// the handler, the run is stopped; inside it, the handler ends as stopped and the run stays failed.
#[test]
fn a_host_builtin_that_stops_the_run_and_fails_is_a_stop() {
    let (e, slot) = stopping_engine();
    let (r, out, err) = run_stopping(&e, &slot, "onerror e do\n    PRINT(\"handler\")\nend\nx = 1 + HALT()\n");
    assert!(matches!(r, Err(EngineError::Aborted)), "{r:?}");
    assert!(out.is_empty() && err.is_empty(), "{out:?} {err:?}");

    let (r, out, err) = run_stopping(&e, &slot, "onerror e do\n    HALT()\n    PRINT(\"never\")\nend\nFAIL(\"first\")\n");
    let (error, handler) = handled(r.expect_err("fails"));
    assert_eq!(error.positioned(), "Runtime Error at line 5:1: first");
    assert!(matches!(handler, HandlerOutcome::Stopped), "{handler:?}");
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(err, ["Runtime error: Runtime Error at line 5:1: first"]);
}
