//! Spec v0.48.0 — a loop goes over a copy of its collection, taken when it starts: what the
//! conformance fixtures (203, 204) do not reach. Java `interp/LoopMemoryTest`, and a collection that
//! a host's builtin changes while the loop runs.

use propertee_core::builtin::Kind;
use propertee_core::{Engine, Obj, Value};
use std::sync::{Arc, Mutex, Weak};

/// Runs `loop_` over fifty rows, each of which gets a text of its own from the host, and returns the
/// most texts of rows already passed that were alive when a row asked for its own.
fn most_kept(loop_: &str) -> usize {
    let texts: Arc<Mutex<(Vec<Weak<str>>, usize)>> = Arc::default();
    let given = Arc::clone(&texts);
    let mut e = Engine::new();
    e.register_builtin("ROW_TEXT", Kind::Pure, Arc::new(move |_| {
        let mut seen = given.lock().unwrap();
        let alive = seen.0.iter().filter(|t| t.strong_count() > 0).count();
        seen.1 = seen.1.max(alive);
        let text: Arc<str> = format!("text {}", seen.0.len()).into();
        seen.0.push(Arc::downgrade(&text));
        Ok(Value::string(text))
    }))
    .unwrap();
    let src = format!(
        "list = []\nobject = {{}}\nloop n in [1..50] do\n    list = PUSH(list, {{\"n\": n}})\n    object.$(\"k\" + n) = {{\"n\": n}}\nend\n\
         {loop_} do\n    row.text = ROW_TEXT()\n    PRINT(row.n, row.text)\nend\n"
    );
    let expected: String = (0..50).map(|i| format!("{} text {i}\n", i + 1)).collect();
    assert_eq!(e.run(&src, &Obj::new()).unwrap(), expected, "{loop_}");
    let seen = texts.lock().unwrap();
    assert_eq!(seen.0.len(), 50, "{loop_}");
    seen.1
}

/// What the body puts into the loop variable goes with the next element: a loop that reads a file
/// into each row does not hold every file until it ends.
#[test]
fn a_loop_keeps_nothing_of_a_passed_element() {
    for loop_ in ["loop row in list", "loop row in object", "loop i, row in list", "loop k, row in object"] {
        assert_eq!(most_kept(loop_), 0, "{loop_}");
    }
}

/// A builtin of the host gets the live values, and what it does to the collection does not reach the
/// loop either.
#[test]
fn a_host_changes_the_collection_and_not_the_loop() {
    let mut e = Engine::new();
    e.register_builtin("CLEAR", Kind::Pure, Arc::new(|args| {
        if let Some(rows) = args.first().and_then(Value::array_ref) {
            for row in rows.to_vec()? {
                if let Some(row) = row.as_object() {
                    row.insert("name", Value::from("cleared"));
                }
            }
            rows.push(Value::Int(1))?;
        }
        Ok(Value::empty_object())
    }))
    .unwrap();
    let src = "rows = [{\"name\": \"a\"}, {\"name\": \"b\"}]\nloop row in rows do\n    CLEAR(rows)\n    PRINT(row.name, LEN(rows))\nend\n\
               loop i, row in rows do\n    CLEAR(rows)\n    PRINT(i, row)\nend\nPRINT(rows)\n";
    assert_eq!(
        e.run(src, &Obj::new()).unwrap(),
        "a 3\nb 4\n1 { \"name\": 'cleared' }\n2 { \"name\": 'cleared' }\n3 1\n4 1\n\
         [ { \"name\": 'cleared' }, { \"name\": 'cleared' }, 1, 1, 1, 1, 1, 1 ]\n"
    );
}

/// The copy is made at once: a value that cannot be copied fails the loop before its first turn, and
/// what is no collection fails as it did.
#[test]
fn what_cannot_be_gone_over_fails_at_the_loop() {
    let e = Engine::new();
    for (value, kind) in [("5", "number"), ("\"text\"", "string"), ("true", "boolean")] {
        for head in ["loop v in", "loop k, v in"] {
            assert_eq!(
                e.run(&format!("x = {value}\n{head} x do\n    PRINT(v)\nend\n"), &Obj::new()).unwrap(),
                format!("Runtime error: Runtime Error at line 2:1: Cannot iterate over {kind}\n")
            );
        }
    }
    assert_eq!(e.run("loop v in null do\n    PRINT(v)\nend\nloop k, v in {} do\n    PRINT(v)\nend\nPRINT(\"none\")\n", &Obj::new()).unwrap(), "none\n");
}
