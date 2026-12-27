//! A value that contains itself (a documented deviation): no script can make one, a host that
//! writes into the script's live containers can (see `propertee_core::value`). Java overflows its
//! stack on every walk over such a value; here each walk fails with the runtime error `The value
//! contains itself` — in a script at the position of the call or statement that walked it, through
//! the value API without one — and `Debug` — what a host logs — shows it once, with a marker.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::builtin::{Builtins, BuiltinsConfig, Kind};
use propertee_core::value::{format, Obj, Value, CONTAINS_ITSELF};
use propertee_core::{Engine, EngineError, Session};
use std::sync::{Arc, Mutex};

/// An engine whose host builtin `TIE(a)` puts two arrays of `a`'s own elements into `a.1`, an
/// object, as `k` and `j`: `a` holds itself twice per level from then on.
fn engine() -> Engine {
    let mut e = Engine::new();
    let tie = |args: Vec<Value>| {
        let items = args[0].as_array().unwrap().unwrap();
        let first = items[0].as_object().unwrap();
        first.insert("k", Value::array(items.clone()));
        first.insert("j", Value::array(items.clone()));
        Ok(Value::empty_object())
    };
    e.register_builtin("TIE", Kind::Pure, Arc::new(tie)).unwrap();
    e
}

/// `x` contains itself: `x.1` holds two arrays with `x`'s elements, each holding `x.1`.
const TIED: &str = "x = [{}, \"b\"]\nTIE(x)\nPRINT(LEN(x), LEN(x.1.k))\n";

const SHOWN: &str = r#"[{"k": [{<cycle>}, Str("b")], "j": [{<cycle>}, Str("b")]}, Str("b")]"#;

#[test]
fn walks_fail_and_debug_shows_a_value_inside_itself_once() {
    let out = Arc::new(Mutex::new(String::new()));
    let o = Arc::clone(&out);
    let sink = Box::new(move |l: &str| o.lock().unwrap().push_str(&format!("{l}\n")));
    let mut s = engine().session(&Obj::new(), sink, Box::new(|_: &str| {}));
    let echo = s.eval(&format!("{TIED}x\n")).expect("eval").expect("an echo");
    assert_eq!(out.lock().unwrap().as_str(), "2 2\n");
    assert_eq!(format::display(&echo).unwrap_err().message, CONTAINS_ITSELF);
    assert_eq!(format!("{echo:?}"), SHOWN);
    match s.eval("PRINT(x)\n") {
        Err(EngineError::Runtime(e)) => assert_eq!(e.message, CONTAINS_ITSELF),
        other => panic!("expected the runtime error, got {other:?}"),
    }
    // the session goes on, and breaking the cycle makes the value printable again
    s.eval("x.1.k = 0\nx.1.j = 0\nPRINT(x)\n").expect("eval");
    assert_eq!(out.lock().unwrap().as_str(), "2 2\n[ { \"k\": 0, \"j\": 0 }, 'b' ]\n");
}

/// A `multi` snapshot copies every global, so a session that holds such a value fails a later
/// `multi` until the value is gone.
#[test]
fn a_later_multi_fails_while_a_global_holds_the_value() {
    let (mut s, out) = session();
    let multi = "multi r do\n    thread a: LEN(::x)\nend\nPRINT(\"multi\", r.a.value)\n";
    assert_eq!(runtime_error(&mut s, multi), CONTAINS_ITSELF);
    s.eval("x.1.k = 0\nx.1.j = 0\n").expect("eval");
    assert_eq!(runtime_error(&mut s, multi), CONTAINS_ITSELF); // `y`
    s.eval(&format!("y.1.k = 0\ny.1.j = 0\n{multi}")).expect("eval");
    assert_eq!(out.lock().unwrap().as_str(), "2 2\nmulti 2\n");
}

/// A loop copies its collection when it starts and a thread's value is copied into its result (spec
/// v0.48.0): a value that contains itself fails the loop before its first turn, and fails the
/// thread, with an `onstop` block's value too. (Java 0.63.0 overflowed its stack at the loop,
/// reported `StackOverflowError` for the thread, and left the stopped thread `running`.)
#[test]
fn a_loop_and_a_thread_copy_what_they_give() {
    let (mut s, out) = session();
    for over in ["x", "[1, x.1]"] {
        assert_eq!(runtime_error(&mut s, &format!("loop v in {over} do\n    PRINT(\"a turn\")\nend\n")), CONTAINS_ITSELF);
    }
    s.eval("x.1.k = 0\nx.1.j = 0\ny.1.k = 0\ny.1.j = 0\n").expect("break the cycles");
    let own = "t = [{}, \"b\"]\n    TIE(t)\n    return t.1\n";
    s.eval(&format!(
        "function f() do\n    {own}end\n\
         function g(k) do\n    STOP_THREAD(k, \"enough\")\n    onstop do\n    {own}    end\nend\n\
         function h(k) do\n    STOP_THREAD(k, \"enough\")\nend\n\
         multi q do\n    thread a: f()\n    thread b: g(\"b\")\n    thread c: h(\"c\")\nend\n\
         loop k, e in q do\n    PRINT(k, e.status, e.value)\nend\n"
    ))
    .expect("eval");
    assert_eq!(
        out.lock().unwrap().as_str(),
        format!("2 2\na error Runtime Error: {CONTAINS_ITSELF}\nb error Runtime Error: {CONTAINS_ITSELF}\nc stopped enough\n")
    );
}

#[test]
fn an_outcome_that_holds_a_value_inside_itself_can_be_logged() {
    let outcome = engine()
        .execute(TIED, &Obj::new(), Box::new(|_: &str| {}), Box::new(|_: &str| {}))
        .expect("the run");
    let shown = format!("{outcome:?}");
    assert!(shown.contains(&format!("\"x\": {SHOWN}")), "{shown}");
    // break the cycle so the test does not leak it
    if let Some(x) = outcome.globals.get("x").and_then(|x| x.array_ref()) {
        x.set(0, Value::Null).expect("set");
    }
}

/// The message of the runtime error `src` ends with.
fn runtime_error(s: &mut Session, src: &str) -> String {
    match s.eval(src) {
        Err(EngineError::Runtime(e)) => e.message,
        other => panic!("expected a runtime error from {src:?}, got {other:?}"),
    }
}

/// A session holding `x` and a `y` made the same way (each contains itself), printing into the
/// returned buffer.
fn session() -> (Session, Arc<Mutex<String>>) {
    let out = Arc::new(Mutex::new(String::new()));
    let o = Arc::clone(&out);
    let sink = Box::new(move |l: &str| o.lock().unwrap().push_str(&format!("{l}\n")));
    let mut s = engine().session(&Obj::new(), sink, Box::new(|_: &str| {}));
    s.eval(TIED).expect("eval");
    s.eval("y = [{}, \"b\"]\nTIE(y)\n").expect("eval");
    (s, out)
}

/// `SORT_BY` copies its array before it looks at it, as Java's `sortBy` does: a value that contains
/// itself is refused there, before an element without the key is, and whether or not a key's text
/// would be needed to compare it.
#[test]
fn sort_by_refuses_the_value_before_it_looks_for_the_key() {
    let (mut s, _) = session();
    for array in ["[{\"k\": x}]", "[{\"k\": 2, \"c\": x}, {\"k\": 1}]", "[{\"k\": x}, {\"id\": 2}]"] {
        for sort in ["SORT_BY", "SORT_BY_DESC"] {
            assert_eq!(runtime_error(&mut s, &format!("r = {sort}({array}, \"k\")\n")), CONTAINS_ITSELF);
        }
    }
    s.eval("x.1.k = 0\nx.1.j = 0\ny.1.k = 0\ny.1.j = 0\n").expect("break the cycles");
}

/// `CONTAINS` and `JOIN` read the array in place and walk a container element only after
/// releasing the array's lock: the walk may lock the array again (a deadlock natively, a trap
/// on wasm32 if the lock were held). Results and errors are those of a walk over each element.
#[test]
fn contains_and_join_walk_elements_outside_the_array_lock() {
    let (mut s, out) = session();
    // `x` = [{"k": [<the object>, "b"], "j": …}, "b"]; `big`'s first element is as long as
    // `big`, so comparing the two reads `big` again
    s.eval(
        "big = [[1, 2], 3]\nPRINT(CONTAINS(big, big), CONTAINS([big], big), CONTAINS(big, [1, 2]), CONTAINS(big, 3))\n\
         PRINT(CONTAINS(x, x), CONTAINS([x], x), CONTAINS(x, \"b\"), CONTAINS(x, 2), CONTAINS(x, {}))\n\
         PRINT(JOIN(big, \"-\"), JOIN([1, 2.5, \"s\", true, null, [1], {}], \",\"))\n",
    )
    .expect("eval");
    assert_eq!(
        out.lock().unwrap().as_str(),
        "2 2\nfalse true true true\nfalse true true false false\n[ 1, 2 ]-3 1,2.5,s,true,null,[ 1 ],{}\n"
    );
    assert_eq!(runtime_error(&mut s, "PRINT(JOIN(x, \",\"))\n"), CONTAINS_ITSELF);
    assert_eq!(runtime_error(&mut s, "PRINT(CONTAINS(x, y.1))\n"), CONTAINS_ITSELF); // two such values, walked side by side
    s.eval("x.1.k = 0\nx.1.j = 0\ny.1.k = 0\ny.1.j = 0\n").expect("break the cycles");
}

/// A value that holds itself directly: `JOIN` renders the
/// element — the array itself — after releasing the array's lock, so the walk reports the
/// cycle instead of locking the array a second time; `CONTAINS` meets it by identity.
#[test]
fn join_and_contains_over_an_array_that_holds_itself() {
    let a = Value::array(vec![Value::Int(1)]);
    a.array_ref().expect("an array").push(a.clone()).expect("push");
    let b = Builtins::standard(BuiltinsConfig::default());
    assert_eq!(b.invoke("JOIN", vec![a.clone(), Value::from(",")]).unwrap_err().message, CONTAINS_ITSELF);
    assert!(b.invoke("CONTAINS", vec![a.clone(), a.clone()]).expect("identity").is_true());
    assert!(!b.invoke("CONTAINS", vec![a.clone(), Value::Int(2)]).expect("scalars").is_true());
    a.array_ref().expect("an array").set(1, Value::Null).expect("break the cycle");
}
