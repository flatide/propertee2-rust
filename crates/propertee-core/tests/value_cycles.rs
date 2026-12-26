//! A value that contains itself (a documented deviation): a script gets one only through the
//! shallow copy Java makes of a loaded `FILE_LINES` array (see `propertee_core::value`). Java
//! overflows its stack on every walk over such a value; here each walk fails with the runtime
//! error `The value contains itself` — in a script at the position of the call or statement that
//! walked it, through the value API without one — and `Debug` — what a host logs — shows it once,
//! with a marker.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::builtin::{Builtins, BuiltinsConfig};
use propertee_core::value::{format, Obj, Value, CONTAINS_ITSELF};
use propertee_core::{Engine, EngineError, Session};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("propertee-value-cycles-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `x` holds itself twice per level: `x.1` holds two shallow copies of `x`, each holding `x.1`.
fn script(dir: &Dir) -> String {
    let file = dir.0.join("two.txt");
    std::fs::write(&file, "a\nb\n").unwrap();
    let path = file.to_string_lossy().replace('\\', "\\\\");
    format!("x = FILE_LINES(\"{path}\")\nx.1 = {{}}\nx.1.k = x\nx.1.j = x\nPRINT(LEN(x), LEN(x.1.k))\n")
}

const SHOWN: &str = r#"[{"k": [{<cycle>}, Str("b")], "j": [{<cycle>}, Str("b")]}, Str("b")]"#;

#[test]
fn walks_fail_and_debug_shows_a_script_made_value_inside_itself_once() {
    let dir = Dir::new("session");
    let out = Arc::new(Mutex::new(String::new()));
    let o = Arc::clone(&out);
    let sink = Box::new(move |l: &str| o.lock().unwrap().push_str(&format!("{l}\n")));
    let mut s = Engine::new().session(&Obj::new(), sink, Box::new(|_: &str| {}));
    let echo = s.eval(&format!("{}x\n", script(&dir))).expect("eval").expect("an echo");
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

/// A `multi` snapshot deep-copies every global, and the copy of a loaded `FILE_LINES` array is
/// shallow, as in Java: a session whose only route to the value is `x` itself runs a later
/// `multi`, and one that also holds a plain copy of `x` (`y = x`, an array holding `x.1`) fails
/// it, where the jar overflows its stack at the same `multi` (checked against the jar, W4b-2b).
#[test]
fn a_later_multi_fails_only_when_its_snapshot_reaches_the_value_through_a_plain_container() {
    let dir = Dir::new("multi");
    let out = Arc::new(Mutex::new(String::new()));
    let o = Arc::clone(&out);
    let sink = Box::new(move |l: &str| o.lock().unwrap().push_str(&format!("{l}\n")));
    let mut s = Engine::new().session(&Obj::new(), sink, Box::new(|_: &str| {}));
    let multi = "multi r do\n    thread a: LEN(::x)\nend\nPRINT(\"multi\", r.a.value)\n";
    s.eval(&format!("{}{multi}", script(&dir))).expect("eval");
    assert_eq!(out.lock().unwrap().as_str(), "2 2\nmulti 2\n");
    s.eval("y = x\n").expect("eval");
    match s.eval(multi) {
        Err(EngineError::Runtime(e)) => assert_eq!(e.message, CONTAINS_ITSELF),
        other => panic!("expected the runtime error, got {other:?}"),
    }
    s.eval(&format!("y = 0\n{multi}")).expect("eval");
    assert_eq!(out.lock().unwrap().as_str(), "2 2\nmulti 2\nmulti 2\n");
    // break the cycle so the test does not leak it
    s.eval("x.1.k = 0\nx.1.j = 0\n").expect("eval");
}

/// A loop copies its collection when it starts and a thread's value is copied into its result (spec
/// v0.48.0, Java 0.63.0): a value that contains itself fails the loop before its first turn, and
/// fails the thread, with an `onstop` block's value too. (The jar overflows its stack at the loop,
/// reports `StackOverflowError` for the thread, and leaves the stopped thread `running`.) The copy of
/// `x` itself is shallow, so a loop over it goes on, as on the jar.
#[test]
fn a_loop_and_a_thread_copy_what_they_give() {
    let dir = Dir::new("loop");
    let (mut s, out) = session(&dir);
    s.eval("loop v in x do\n    PRINT(\"over x\", LEN(x))\nend\n").expect("a shallow copy");
    assert_eq!(runtime_error(&mut s, "loop v in [1, x.1] do\n    PRINT(\"a turn\")\nend\n"), CONTAINS_ITSELF);
    let own = "y = FILE_LINES(::path)\n    y.1 = {}\n    y.1.k = y\n";
    let path = dir.0.join("two.txt").to_string_lossy().replace('\\', "\\\\");
    s.eval(&format!(
        "path = \"{path}\"\nfunction f() do\n    {own}    return y.1\nend\n\
         function g(k) do\n    STOP_THREAD(k, \"enough\")\n    onstop do\n    {own}    return y.1\n    end\nend\n\
         function h(k) do\n    STOP_THREAD(k, \"enough\")\nend\n\
         multi q do\n    thread a: f()\n    thread b: g(\"b\")\n    thread c: h(\"c\")\nend\n\
         loop k, e in q do\n    PRINT(k, e.status, e.value)\nend\n"
    ))
    .expect("eval");
    assert_eq!(
        out.lock().unwrap().as_str(),
        format!(
            "2 2\nover x 2\nover x 2\na error Runtime Error: {CONTAINS_ITSELF}\nb error Runtime Error: {CONTAINS_ITSELF}\nc stopped enough\n"
        )
    );
    // break the cycles so the test does not leak them
    s.eval("x.1.k = 0\nx.1.j = 0\ny.1.k = 0\ny.1.j = 0\n").expect("eval");
}

#[test]
fn an_outcome_that_holds_a_value_inside_itself_can_be_logged() {
    let dir = Dir::new("outcome");
    let outcome = Engine::new()
        .execute(&script(&dir), &Obj::new(), Box::new(|_: &str| {}), Box::new(|_: &str| {}))
        .expect("the run");
    let shown = format!("{outcome:?}");
    assert!(shown.contains(&format!("\"x\": {SHOWN}")), "{shown}");
    // break the cycle so the test does not leak it
    if let Some(x) = outcome.globals.get("x").and_then(|x| x.array_ref()) {
        x.set(0, propertee_core::Value::Null).expect("set");
    }
}

/// The message of the runtime error `src` ends with.
fn runtime_error(s: &mut Session, src: &str) -> String {
    match s.eval(src) {
        Err(EngineError::Runtime(e)) => e.message,
        other => panic!("expected a runtime error from {src:?}, got {other:?}"),
    }
}

/// A session holding the script's `x` and a `y` made the same way (each contains itself),
/// printing into the returned buffer.
fn session(dir: &Dir) -> (Session, Arc<Mutex<String>>) {
    let out = Arc::new(Mutex::new(String::new()));
    let o = Arc::clone(&out);
    let sink = Box::new(move |l: &str| o.lock().unwrap().push_str(&format!("{l}\n")));
    let mut s = Engine::new().session(&Obj::new(), sink, Box::new(|_: &str| {}));
    s.eval(&script(dir)).expect("eval");
    let path = dir.0.join("two.txt").to_string_lossy().replace('\\', "\\\\");
    s.eval(&format!("y = FILE_LINES(\"{path}\")\ny.1 = {{}}\ny.1.k = y\ny.1.j = y\n")).expect("eval");
    (s, out)
}

/// `SORT_BY` as Java's `sortBy`: every element is checked for the key first, and a key's
/// `String.valueOf` text is made only inside a comparison of two keys that are not both numbers
/// — so a key that contains itself fails the sort only when it is compared (outputs from the
/// jar; where it fails, Java overflows its stack).
#[test]
fn sort_by_makes_a_key_text_only_for_a_comparison() {
    let dir = Dir::new("sort-by");
    let (mut s, out) = session(&dir);
    s.eval("PRINT(LEN(SORT_BY([{\"k\": x, \"id\": 1}], \"k\")), LEN(SORT_BY_DESC([{\"k\": x}], \"k\")))\n")
        .expect("a lone key is never compared");
    s.eval("PRINT(SORT_BY([{\"k\": 2, \"c\": x}, {\"k\": 1, \"c\": x}], \"k\").1.k)\n")
        .expect("numbers compare as numbers");
    assert_eq!(out.lock().unwrap().as_str(), "2 2\n1 1\n1\n");
    assert_eq!(
        runtime_error(&mut s, "r = SORT_BY([{\"k\": x, \"id\": 1}, {\"id\": 2}], \"k\")\n"),
        "Property 'k' does not exist in array element at index 2"
    );
    assert_eq!(runtime_error(&mut s, "r = SORT_BY_DESC([{\"k\": 1}, {\"k\": x}], \"k\")\n"), CONTAINS_ITSELF);
    assert_eq!(
        runtime_error(&mut s, "r = SORT_BY([{\"k\": x}, {\"k\": \"a\"}, {\"k\": 3}], \"k\")\n"),
        CONTAINS_ITSELF
    );
    s.eval("x.1.k = 0\nx.1.j = 0\ny.1.k = 0\ny.1.j = 0\n").expect("break the cycles");
}

/// `CONTAINS` and `JOIN` read the array in place and walk a container element only after
/// releasing the array's lock: the walk may lock the array again (a deadlock natively, a trap
/// on wasm32 if the lock were held). Results and errors are those of a walk over each element.
#[test]
fn contains_and_join_walk_elements_outside_the_array_lock() {
    let dir = Dir::new("contains");
    let (mut s, out) = session(&dir);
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

/// A host value that holds itself directly (no script can make one): `JOIN` renders the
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
