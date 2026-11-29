//! Java `interp/EngineOutcomeTest`: `Engine::execute` and `Outcome` — what a run leaves for its
//! host (0.34.0).
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::interp::{Outcome, Sink};
use propertee_core::value::{format, Obj, Value};
use propertee_core::Engine;
use std::sync::{Arc, Mutex};

fn sink(lines: &Arc<Mutex<Vec<String>>>) -> Sink {
    let l = Arc::clone(lines);
    Box::new(move |s: &str| l.lock().unwrap().push(s.to_string()))
}

fn execute(src: &str, out: &Arc<Mutex<Vec<String>>>) -> Outcome {
    let err = Arc::new(Mutex::new(Vec::new()));
    Engine::new().execute(src, &Obj::new(), sink(out), sink(&err)).expect("execute")
}

fn show(v: &Value) -> String {
    format::display(v).unwrap()
}

#[test]
fn top_level_return_is_the_result() {
    let out = Arc::new(Mutex::new(Vec::new()));
    let o = execute("PRINT(\"hello\")\nresult = 1\nreturn [true, \"x\"]\nPRINT(\"never\")", &out);
    assert!(o.has_explicit_return);
    assert_eq!(show(&o.return_value), "[ true, 'x' ]");
    assert_eq!(show(&o.result().unwrap()), "[ true, 'x' ]"); // an explicit return beats `result`
    assert_eq!(*out.lock().unwrap(), vec!["hello".to_string()]);
}

#[test]
fn without_return_the_result_global_is_the_result() {
    let out = Arc::new(Mutex::new(Vec::new()));
    let o = execute("result = {\"n\": 2}\nfunction f() do\n    result = 9\n    return 0\nend\nf()", &out);
    assert!(!o.has_explicit_return);
    assert_eq!(show(&o.result().unwrap()), "{ \"n\": 2 }"); // a function's local `result` does not count
}

#[test]
fn with_neither_the_result_is_the_empty_object() {
    let out = Arc::new(Mutex::new(Vec::new()));
    let o = execute("x = 1", &out);
    assert!(!o.has_explicit_return);
    assert_eq!(show(&o.result().unwrap()), "{}"); // absence is {}
    assert!(matches!(o.globals.get("x").as_ref(), Some(Value::Int(1))));
}

#[test]
fn bare_return_and_null_are_deliberate_results() {
    let out = Arc::new(Mutex::new(Vec::new()));
    assert_eq!(show(&execute("result = 5\nreturn", &out).result().unwrap()), "{}");
    assert!(matches!(execute("return null", &out).result().unwrap(), Value::Null));
}

/// The embedding contract (docs/PORTING_PLAN.ko.md §3.7): the engine is shareable, runs and
/// sessions can move to the thread that drives them.
#[test]
fn api_types_cross_threads() {
    fn shared<T: Send + Sync>() {}
    fn movable<T: Send>() {}
    shared::<Engine>();
    shared::<Outcome>();
    movable::<propertee_core::interp::Execution>();
    movable::<propertee_core::interp::Session>();
    movable::<propertee_core::interp::SessionEval>();
}
