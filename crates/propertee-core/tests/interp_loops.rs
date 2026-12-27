//! Spec v0.48.0 — a loop goes over a copy of its collection, taken when it starts: what the
//! conformance fixtures (203, 204) do not reach. Java `interp/LoopMemoryTest`, and a collection that
//! a host's builtin changes while the loop runs.

use propertee_core::builtin::Kind;
use propertee_core::interp::{DebugCommand, DebugFrame};
use propertee_core::{Engine, Obj, Session, Value};
use std::sync::{Arc, Mutex, Weak};

/// Runs `loop_` over fifty rows, each of which gets a text of its own from the host, and returns the
/// most texts of rows already passed that were alive when a row asked for its own. The host gives the
/// texts by a builtin, so that the loop copies its collection whole, or by an external function.
fn most_kept(loop_: &str, builtin: bool) -> usize {
    let texts: Arc<Mutex<(Vec<Weak<str>>, usize)>> = Arc::default();
    let given = Arc::clone(&texts);
    let mut e = Engine::new();
    let row_text = move || {
        let mut seen = given.lock().unwrap();
        let alive = seen.0.iter().filter(|t| t.strong_count() > 0).count();
        seen.1 = seen.1.max(alive);
        let text: Arc<str> = format!("text {}", seen.0.len()).into();
        seen.0.push(Arc::downgrade(&text));
        Value::string(text)
    };
    let call = if builtin {
        e.register_builtin("ROW_TEXT", Kind::Pure, Arc::new(move |_| Ok(row_text()))).unwrap();
        "ROW_TEXT()"
    } else {
        e.register_pure("ROW_TEXT", move |_| Ok(row_text())).unwrap();
        "UNWRAP(ROW_TEXT())"
    };
    let src = format!(
        "list = []\nobject = {{}}\nloop n in [1..50] do\n    list = PUSH(list, {{\"n\": n}})\n    object.$(\"k\" + n) = {{\"n\": n}}\nend\n\
         {loop_} do\n    row.text = {call}\n    PRINT(row.n, row.text)\nend\n"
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
        for builtin in [true, false] {
            assert_eq!(most_kept(loop_, builtin), 0, "{loop_} {builtin}");
        }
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

// ---- where the copy is made -------------------------------------------------------------------

/// A hundred rows that all hold one text of the host, and a host that tells how many copies of the
/// rows are alive, by the text: `COPIES()`.
struct Rows {
    engine: Engine,
    props: Obj,
    text: Arc<str>,
}

const ROWS: usize = 100;

/// Held by the tests that count copies: a copy that shares its elements, made by one of them, has
/// the loops of every run already started copy their collections whole.
static COUNTING: Mutex<()> = Mutex::new(());

impl Rows {
    fn new() -> Rows {
        let text: Arc<str> = "a text of the host".into();
        let row = || Value::object(Obj::from_iter([("t", Value::string(Arc::clone(&text)))]));
        let props = Obj::from_iter([("rows", Value::array((0..ROWS).map(|_| row()).collect()))]);
        let mut engine = Engine::new();
        let counted = Arc::clone(&text);
        engine.register_pure("TEXTS", move |_| Ok(Value::Int(Arc::strong_count(&counted) as i64))).unwrap();
        Rows { engine, props, text }
    }

    /// How many more texts there are in the first turn of `loop_` than before it, after `setup`.
    fn copied(&self, setup: &str, loop_: &str) -> String {
        let src = format!(
            "{setup}\nbefore = UNWRAP(TEXTS())\n{loop_} do\n    PRINT(UNWRAP(TEXTS()) - before)\n    break\nend\n"
        );
        self.engine.run(&src, &self.props).unwrap().trim_end().to_string()
    }
}

/// A loop over what a variable holds copies an element when its turn comes, so one that ends early
/// has not copied the rest; what no variable holds is copied whole.
#[test]
fn a_loop_copies_an_element_when_its_turn_comes() {
    let _alone = COUNTING.lock();
    let r = Rows::new();
    let whole = ROWS.to_string();
    for (setup, loop_, copied) in [
        ("list = rows", "loop v in list", "1"),
        ("list = rows", "loop i, v in (list)", "1"),
        ("", "loop v in rows", "1"),
        ("", "loop v in ::rows", "1"),
        ("o = {\"a\": {\"list\": rows}}\nk = \"list\"", "loop v in o.a.$k", "1"),
        ("o = {\"a\": rows, \"b\": rows}", "loop k, v in o", whole.as_str()), // its first entry
        // the elements of `list` in an array of their own, which `list.2.t = 1` does not go through
        ("list = rows", "loop v in SLICE(list, 1)", whole.as_str()),
        ("list = rows", "loop v in PUSH(list, 1)", whole.as_str()),
        ("function get() do\n    return ::rows\nend", "loop v in get()", whole.as_str()),
    ] {
        assert_eq!(r.copied(setup, loop_), copied, "{setup} {loop_}");
    }
}

/// A `FILE_LINES` array that holds objects is copied shallowly, so what it shares with its copy can
/// be written into past any loop: from then on the loops of the run copy at the start.
#[test]
fn a_run_with_shared_elements_copies_its_collections_whole() {
    let _alone = COUNTING.lock();
    let r = Rows::new();
    let file = std::env::temp_dir().join(format!("propertee-loops-{}.txt", std::process::id()));
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let lines = format!("lines = FILE_LINES(\"{}\")", file.display());
    let whole = ROWS.to_string();
    for (what, copied) in [
        ("x = lines.1\ny = lines", "1"), // the copy holds strings
        ("lines.1 = {\"n\": 1}", "1"),   // no copy yet
        ("lines.1 = {\"n\": 1}\ny = lines", whole.as_str()),
    ] {
        assert_eq!(r.copied(&format!("{lines}\n{what}\nlist = rows"), "loop v in list"), copied, "{what}");
    }
    assert_eq!(r.copied("list = rows", "loop v in list"), "1", "the next run");
    std::fs::remove_file(file).unwrap();
}

/// However a loop is left, it lets go of its collection.
#[test]
fn a_loop_left_in_any_way_keeps_nothing() {
    let r = Rows::new();
    let texts = Arc::strong_count(&r.text);
    let src = |body: &str| {
        format!(
            "function run() do\n    list = ::rows\n    loop v in list do\n        loop k, w in list do\n            \
             list.50.t = w\n            {body}\n        end\n    end\nend\n\
             before = UNWRAP(TEXTS())\nrun()\nPRINT(UNWRAP(TEXTS()) - before)\n"
        )
    };
    for body in ["break", "continue", "return", "return w", "ERR(k) otherwise break", "ERR(k) otherwise return 1", "list = null break"] {
        assert_eq!(r.engine.run(&src(body), &r.props).unwrap(), "0\n", "{body}");
    }
    r.engine.run(&src("x = k.none"), &r.props).unwrap();
    assert_eq!(Arc::strong_count(&r.text), texts);
}

/// Java's copy of a `FILE_LINES` array not read yet is read on its own, later. The loop makes the
/// copy it would have made at its start, though the element has been read by then: the jar gives
/// these lines too.
#[test]
fn a_file_read_ahead_of_its_turn_is_read_again() {
    let file = std::env::temp_dir().join(format!("propertee-loops-ahead-{}.txt", std::process::id()));
    let f = file.display();
    let e = Engine::new();
    for (files, second, path) in [
        ("[1, FILE_LINES(f)]", "2", "FILE_LINES() cannot read"),
        ("{\"a\": 1, \"b\": {\"deep\": [FILE_LINES(f)]}}", "b.deep.1", "FILE_LINES() cannot read"),
    ] {
        let src = format!(
            "f = \"{f}\"\nWRITE_FILE(f, \"one\\ntwo\\n\")\nfiles = {files}\nloop k, v in files do\n    if v == 1 then\n        \
             PRINT(files.{second}.1)\n        files.{second}.1 = \"written\"\n        WRITE_FILE(f, \"uno\\ndos\\ntres\\n\")\n    \
             else\n        PRINT(files.{second})\n        PRINT(v)\n    end\nend\n"
        );
        let out = e.run(&src, &Obj::new()).unwrap();
        assert!(out.starts_with("one\n[ 'written', 'two' ]\nRuntime error: "), "{out}");
        assert!(out.contains(path) && out.contains("it was rewritten after FILE_LINES() was called"), "{out}");
    }
    std::fs::remove_file(file).unwrap();
}

// ---- a host that holds what a script holds ------------------------------------------------------

/// Whatever way the host came to an array of the session's, changing it while a loop goes over it
/// does not reach the loop.
#[test]
fn a_host_that_holds_a_collection_does_not_change_a_loop() {
    type Held = Arc<Mutex<Option<Value>>>;
    /// Gives `list` to the host and starts the session with it.
    type Way = fn(&mut Session, &Held);
    const LIST: &str = "list = [{\"n\": 1}, {\"n\": 2}, {\"n\": 3}]\n";
    const LOOP: &str = "loop v in list do\n    POKE()\n    PRINT(v.n)\nend\nPRINT(list.3.n)\n";
    let ways: [(&str, Way); 5] = [
        ("nothing", |s, _| {
            s.eval(LIST).unwrap();
        }),
        ("globals", |s, held| {
            s.eval(LIST).unwrap();
            *held.lock().unwrap() = s.globals().get("list").cloned();
        }),
        ("set_global", |s, held| {
            let list = Value::array((1..=3).map(|n| Value::object(Obj::from_iter([("n", Value::Int(n))]))).collect());
            s.set_global("list", list.clone());
            *held.lock().unwrap() = Some(list);
        }),
        ("echo", |s, held| {
            *held.lock().unwrap() = s.eval(&format!("{LIST}list\n")).unwrap();
        }),
        ("debugger", |s, held| {
            let held = Arc::clone(held);
            s.set_debug_handler(Some(Box::new(move |frame: &mut dyn DebugFrame| {
                *held.lock().unwrap() = frame.globals().get("list").cloned();
                DebugCommand::Continue
            })));
            s.eval(&format!("{LIST}debug\n")).unwrap();
            s.set_debug_handler(None);
        }),
    ];
    for (way, prepare) in ways {
        let held: Held = Arc::default();
        let mut e = Engine::new();
        let poked = Arc::clone(&held);
        e.register_pure("POKE", move |_| {
            if let Some(list) = poked.lock().unwrap().as_ref().and_then(Value::array_ref) {
                for row in list.to_vec().map_err(|e| e.message)? {
                    if let Some(row) = row.as_object() {
                        row.put("n", Value::from("poked"));
                    }
                }
            }
            Ok(Value::Null)
        })
        .unwrap();
        let out = Arc::new(Mutex::new(String::new()));
        let sink = Arc::clone(&out);
        let mut s = e.session(&Obj::new(), Box::new(move |l| sink.lock().unwrap().push_str(&format!("{l} "))), Box::new(|_| {}));
        prepare(&mut s, &held);
        s.eval(LOOP).unwrap();
        let last = if way == "nothing" { "3" } else { "poked" };
        assert_eq!(*out.lock().unwrap(), format!("1 2 3 {last} "), "{way}");
    }
}

/// A property is copied into the run, and a `FILE_LINES` array the host has read shallowly: its
/// elements stay the host's own.
#[test]
fn a_host_that_holds_what_a_property_shares_does_not_change_a_loop() {
    let _alone = COUNTING.lock();
    let file = std::env::temp_dir().join(format!("propertee-loops-prop-{}.txt", std::process::id()));
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let made = Arc::new(Mutex::new(None));
    let mut e = Engine::new();
    let keep = Arc::clone(&made);
    e.register_builtin("KEEP", Kind::Pure, Arc::new(move |args| {
        *keep.lock().unwrap() = args.into_iter().next();
        Ok(Value::Null)
    }))
    .unwrap();
    let src = format!("lines = FILE_LINES(\"{}\")\nlines.2 = {{\"n\": 2}}\nKEEP(lines)\n", file.display());
    assert_eq!(e.run(&src, &Obj::new()).unwrap(), "");
    std::fs::remove_file(file).unwrap();
    let lines = made.lock().unwrap().take().unwrap();
    let row = lines.array_ref().unwrap().get(1).unwrap().unwrap();
    let mut e = Engine::new();
    e.register_pure("POKE", move |_| {
        row.as_object().unwrap().put("n", Value::from("poked"));
        Ok(Value::Null)
    })
    .unwrap();
    let props = Obj::from_iter([("p", lines)]);
    let out = e.run("loop v in p do\n    POKE()\n    PRINT(v)\nend\nPRINT(p)\n", &props).unwrap();
    assert_eq!(out, "one\n{ \"n\": 2 }\n[ 'one', { \"n\": 'poked' } ]\n");
}
