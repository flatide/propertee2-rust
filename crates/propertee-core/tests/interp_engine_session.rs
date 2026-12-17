//! Java `interp/EngineSessionTest`: `Session` — the persistent-state snippet API behind the REPL
//! (0.18.0).
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::interp::{Session, Sink};
use propertee_core::value::{format, Obj, Value};
use propertee_core::{Engine, EngineError};
use std::sync::{Arc, Mutex};

type Lines = Arc<Mutex<Vec<String>>>;

fn sink(lines: &Lines) -> Sink {
    let l = Arc::clone(lines);
    Box::new(move |s: &str| l.lock().unwrap().push(s.to_string()))
}

fn session(engine: &Engine, out: &Lines) -> Session {
    engine.session(&Obj::new(), sink(out), sink(&Arc::new(Mutex::new(Vec::new()))))
}

/// The echo as a comparable string (`None` = nothing to echo).
fn echo(r: Result<Option<Value>, EngineError>) -> Option<String> {
    r.expect("eval").map(|v| format::display(&v).unwrap())
}

#[test]
fn state_accumulates_across_snippets() {
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    assert_eq!(echo(s.eval("x = 10")), None); // assignment: nothing to echo
    assert_eq!(echo(s.eval("x + 5")), Some("15".into())); // a trailing bare expression echoes
    assert_eq!(echo(s.eval("function double(n) do\n    return n * 2\nend")), None);
    assert_eq!(echo(s.eval("double(x)")), Some("20".into())); // the function persists too
    assert!(matches!(s.globals().get("x").as_ref(), Some(Value::Int(10))));
}

#[test]
fn echo_rules() {
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    assert_eq!(echo(s.eval("\"a\" + \"b\"")), Some("ab".into()));
    assert!(matches!(s.eval("null").unwrap(), Some(Value::Null))); // the null VALUE echoes
    // a {}-valued trailing expression comes back as the empty object (the host suppresses it)
    assert_eq!(echo(s.eval("PRINT(\"hi\")")), Some("{}".into()));
    assert_eq!(echo(s.eval("SLEEP(0)")), Some("{}".into()));
    assert_eq!(*out.lock().unwrap(), vec!["hi".to_string()]); // PRINT went to the sink exactly once
    assert_eq!(echo(s.eval("if true then\n    y = 7\nend\ny")), Some("7".into()));
}

#[test]
fn top_level_return_echoes() {
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    assert_eq!(echo(s.eval("return 42")), Some("42".into()));
}

/// Java 0.58.0 `resultIsTheLastSnippetsAsAHostReportsARun`: the result of the last snippet, as a
/// host reports a run's — its top-level return, else the result global, else {} — which is not
/// the echoed value, and is each snippet's own.
#[test]
fn result_is_the_last_snippets_as_a_host_reports_a_run() {
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    let result = |s: &Session| format::json(&s.result().expect("result")).unwrap();
    assert_eq!(result(&s), "{}"); // nothing has run
    assert_eq!(echo(s.eval("x = 5\nx")), Some("5".into())); // echoed ...
    assert_eq!(result(&s), "{}"); // ... but no result: no return, no global
    assert_eq!(echo(s.eval("return [1, \"a\"]")), Some("[ 1, 'a' ]".into()));
    assert_eq!(result(&s), r#"[1,"a"]"#);
    assert_eq!(echo(s.eval("y = 1")), None);
    assert_eq!(result(&s), "{}"); // the earlier snippet's return is not this one's
    s.eval("result = {\"n\": 2}").unwrap();
    assert_eq!(result(&s), r#"{"n":2}"#); // the session's result global
    assert_eq!(echo(s.eval("return 7")), Some("7".into()));
    assert_eq!(result(&s), "7"); // a return comes before the global
    assert!(matches!(s.eval("nope + 1"), Err(EngineError::Runtime(_))));
    assert_eq!(result(&s), r#"{"n":2}"#); // a snippet that failed returned nothing
    assert!(matches!(s.eval("return null").unwrap(), Some(Value::Null)));
    assert!(matches!(s.result(), Ok(Value::Null)));
    // a snippet refused before it runs (a syntax error) leaves the last one's result, as Java's
    // `eval` parses before `runSnippet` resets it
    assert!(matches!(s.eval("return ("), Err(EngineError::Syntax(_))));
    assert!(matches!(s.result(), Ok(Value::Null)));
}

#[test]
fn runtime_error_leaves_the_session_usable() {
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    s.eval("a = 1").unwrap();
    match s.eval("b = 2\nc = nope + 1") {
        Err(EngineError::Runtime(e)) => assert!(e.message.contains("nope"), "{e:?}"),
        other => panic!("expected a runtime error, got {other:?}"),
    }
    assert_eq!(echo(s.eval("b")), Some("2".into())); // the statement before the error took effect
    assert_eq!(echo(s.eval("a")), Some("1".into())); // and prior state survives
}

#[test]
fn snippets_run_with_full_script_semantics() {
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    s.eval("function work(n) do\n    SLEEP(10)\n    return n * n\nend").unwrap();
    let echoed = s.eval("multi r do\n    thread a: work(3)\n    thread b: work(4)\nend\nr.a.value + r.b.value");
    assert_eq!(echo(echoed), Some("25".into()));
}

#[test]
fn load_time_rejection_applies_per_snippet() {
    let out = Lines::default();
    let mut e = Engine::new();
    e.set_ignored_functions(["ENV"]);
    let mut s = session(&e, &out);
    assert_eq!(echo(s.eval("1 + 2")), Some("3".into()));
    match s.eval("if false then\n    ENV(\"HOME\")\nend") {
        Err(EngineError::Runtime(e)) => assert!(e.message.contains("not available"), "{e:?}"),
        other => panic!("expected the load-time rejection, got {other:?}"),
    }
    assert_eq!(echo(s.eval("2 + 2")), Some("4".into())); // the rejected snippet didn't poison the session
}

#[test]
fn syntax_exception_reports_eof_for_incomplete_input() {
    let mut s = session(&Engine::new(), &Lines::default());
    for (src, at_eof) in [("if x then\n", true), ("x = \n", true), ("x = )\n", false)] {
        match s.eval(src) {
            Err(EngineError::Syntax(e)) => assert_eq!(e.at_eof, at_eof, "{src:?}"),
            other => panic!("expected a syntax error for {src:?}, got {other:?}"),
        }
    }
}

/// The poll-driven form (wasm hosts): the same snippet semantics without a blocking driver.
#[test]
fn start_eval_is_poll_driven() {
    use propertee_core::coop::Step;
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    let mut e = s.start_eval("x = 2\nPRINT(x)\nx * 21", false).unwrap();
    loop {
        match e.poll() {
            Step::Done => break,
            Step::Sleep(_) | Step::WaitHost => std::thread::yield_now(),
        }
    }
    assert_eq!(echo(e.finish()), Some("42".into()));
    assert_eq!(*out.lock().unwrap(), vec!["2".to_string()]);
    assert!(matches!(s.globals().get("x").as_ref(), Some(Value::Int(2))));
}

/// The session's globals can be injected between snippets.
#[test]
fn globals_can_be_injected() {
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    s.set_global("g", Value::from("injected"));
    assert_eq!(echo(s.eval("g")), Some("injected".into()));
}

/// The session latch aborts the running snippet and every later one; a snippet-only abort does not
/// latch.
#[test]
fn abort_latch_and_snippet_abort() {
    use propertee_core::coop::Step;
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    let mut e = s.start_eval("x = 1\nloop true infinite do\n    x = x + 1\n    SLEEP(1)\nend", false).unwrap();
    assert!(matches!(e.poll(), Step::Sleep(_)));
    e.abort_handle().abort();
    loop {
        if e.poll() == Step::Done {
            break;
        }
    }
    assert!(matches!(e.finish(), Err(EngineError::Aborted)));
    assert_eq!(echo(s.eval("x > 1")), Some("true".into())); // effects kept, session usable
    s.abort_handle().abort();
    assert!(matches!(s.eval("PRINT(\"never\")\nPRINT(\"never\")"), Err(EngineError::Aborted)));
}

/// Snippets of one session share its globals, so only one runs at a time; a dropped unfinished
/// snippet frees the session (keeping the effects of what ran).
#[test]
fn one_snippet_at_a_time() {
    use propertee_core::coop::Step;
    let out = Lines::default();
    let mut s = session(&Engine::new(), &out);
    let mut first = s.start_eval("a = 1\nSLEEP(5)\nb = 2", false).unwrap();
    assert!(matches!(first.poll(), Step::Sleep(_)));
    assert!(matches!(s.start_eval("c = 3", false), Err(EngineError::Runtime(_))));
    drop(first); // unfinished: the run is dropped, its globals come back
    assert_eq!(echo(s.eval("a")), Some("1".into()));
    assert!(matches!(s.eval("b"), Err(EngineError::Runtime(_))));
}
