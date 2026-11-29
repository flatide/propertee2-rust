//! Java `interp/ArgsTest` (spec v0.20.0 `_ARGS`): the host-API corners around fixtures 130/131.

use propertee_core::value::{Obj, Value};
use propertee_core::Engine;
use std::sync::{Arc, Mutex};

/// set_args feeds _ARGS; the engine-level default is the empty array.
#[test]
fn set_args_feeds_the_array() {
    let mut e = Engine::new();
    e.set_args(vec!["a".into(), "b".into()]);
    assert_eq!(e.run("PRINT(LEN(_ARGS), _ARGS.1, _ARGS.2)", &Obj::new()).unwrap(), "2 a b\n");
    assert_eq!(Engine::new().run("PRINT(LEN(_ARGS))", &Obj::new()).unwrap(), "0\n");
}

/// A host-injected _ARGS property wins over set_args — the same precedence rule as _PROPS.
#[test]
fn props_supplied_args_win_over_set_args() {
    let mut e = Engine::new();
    e.set_args(vec!["cli".into()]);
    let mut p = Obj::new();
    p.insert("_ARGS", Value::array(vec![Value::from("prop-wins")]));
    assert_eq!(e.run("PRINT(_ARGS.1)", &p).unwrap(), "prop-wins\n");
}

/// _ARGS does not leak into _PROPS — the documented iterate/dump pattern stays pure.
#[test]
fn args_stay_out_of_props() {
    let mut e = Engine::new();
    e.set_args(vec!["a".into()]);
    let mut p = Obj::new();
    p.insert("w", Value::Int(1));
    let out = e.run("PRINT(LEN(_PROPS))\nPRINT(HAS_KEY(_PROPS, \"_ARGS\"))\nPRINT(HAS_KEY(_PROPS, \"w\"))", &p).unwrap();
    assert_eq!(out, "1\nfalse\ntrue\n");
}

/// Sessions opened from the engine inherit its args (the -i REPL path).
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn session_inherits_engine_args() {
    let out = Arc::new(Mutex::new(Vec::<String>::new()));
    let (o1, o2) = (Arc::clone(&out), Arc::clone(&out));
    let mut e = Engine::new();
    e.set_args(vec!["x".into(), "y".into()]);
    let mut s = e.session(
        &Obj::new(),
        Box::new(move |l: &str| o1.lock().unwrap().push(l.to_string())),
        Box::new(move |l: &str| o2.lock().unwrap().push(l.to_string())),
    );
    assert_eq!(s.eval("_ARGS.2").unwrap().and_then(|v| v.as_str().map(str::to_string)).as_deref(), Some("y"));
}
