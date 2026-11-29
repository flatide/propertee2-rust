//! String lengths and positions (`LEN`, `s.$i`, `SUBSTRING`, concatenation) and case conversion
//! on every representation of a string value (`propertee_core::value::Text`: ASCII, short and
//! long other text, the latter with a unit index, and text holding half of a surrogate pair),
//! checked against the reference jar.
//!
//! Every script in `tests/strings/` was run through the propertee2 jar (0.47.0, 3 identical runs,
//! exit 0); its `.expected` file is the jar's output with stderr merged in, as `Engine::run`
//! returns it (`str_index` and `str_substring` write to stderr: the thread-error lines of their
//! `multi` blocks, which hold the positions that are errors since spec v0.34.0). `str_pairs` has
//! text outside the Basic Multilingual Plane, where positions count UTF-16 units as in Java.

#[path = "builtins_support.rs"]
mod support;

use propertee_core::value::{Obj, Value};
use propertee_core::Engine;
use std::path::PathBuf;
use support::*;

fn read(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("strings").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The script prints what the jar printed.
fn check(name: &str) {
    let out = Engine::new().run(&read(&format!("{name}.tee")), &Obj::new()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert_eq!(out, read(&format!("{name}.expected")), "{name}");
}

/// The output of a script that runs without errors.
fn run(source: &str) -> String {
    Engine::new().run(source, &Obj::new()).expect("run")
}

#[test]
fn lengths_are_counted_once_and_add_up_like_the_jar() {
    check("str_len");
}

#[test]
fn indexing_like_the_jar_out_of_bounds_included() {
    check("str_index");
}

#[test]
fn substring_gives_less_past_the_end_on_every_kind_of_text() {
    check("str_substring");
}

#[test]
fn case_conversion_of_long_text_like_the_jar() {
    check("str_case");
}

#[test]
fn characters_beyond_the_bmp_count_two_units_like_the_jar() {
    check("str_pairs");
}

#[test]
fn characters_beyond_the_bmp_in_long_text() {
    // the jar's output
    let out = run(concat!(
        "s = \"\"\n",
        "loop i in [1..500] infinite do\n    s = s + \"a😀\"\nend\n",
        "PRINT(LEN(s), s.$(2), s.$(999), s.$(1000), SUBSTRING(s, 998, 3), LEN(SUBSTRING(s, 2, 997)))\n",
        "t = s + \"\u{10ffff}\"\n",
        "PRINT(LEN(t), t.$(1501) + t.$(1502) == \"\u{10ffff}\", SUBSTRING(t, 1500) == s.$(1500) + \"\u{10ffff}\", LEN(CHARS(t)))\n",
    ));
    assert_eq!(out, "1500 ? ? a 😀a 997\n1502 true true 1502\n");
}

#[test]
fn case_conversion_returns_the_argument_when_nothing_changes() {
    let b = builtins();
    let same = |name: &str, v: &Value| {
        let out = call(&b, name, vec![v.clone()]);
        out.as_text().zip(v.as_text()).is_some_and(|(o, a)| o.ptr_eq(a))
    };
    let long_hangul = s(&"가나다라".repeat(300));
    let long_mixed = s(&"abc é ü 가나 😀 123 ".repeat(100));
    for v in [s(""), s("abc 123"), s("가나다"), s("é ü"), s("😀"), long_hangul.clone(), long_mixed.clone()] {
        assert!(same("LOWERCASE", &v), "LOWERCASE {}", show(&v));
    }
    for v in [s(""), s("ABC 123"), s("가나다"), s("É Ü"), s("😀"), long_hangul.clone()] {
        assert!(same("UPPERCASE", &v), "UPPERCASE {}", show(&v));
    }
    // a change makes a new string, equal to the per-character mapping
    for v in [s("abc"), s("é"), long_mixed.clone(), s(&("가".repeat(600) + "a"))] {
        assert!(!same("UPPERCASE", &v));
        assert_eq!(show(&call(&b, "UPPERCASE", vec![v.clone()])), show(&s(&v.as_str().expect("string").to_uppercase())));
    }
    for v in [s("ABC"), s("É"), s("ΣΑΣ"), s(&("가".repeat(600) + "A"))] {
        assert!(!same("LOWERCASE", &v));
    }
}

#[test]
fn edge_positions_through_the_builtins() {
    let long = s(&"é가".repeat(300)); // 1,500 bytes: indexed text
    assert_eq!(r(&long, &[int(600)]), "\"가\"");
    assert_eq!(r(&long, &[int(599), int(2)]), "\"é가\"");
    assert_eq!(r(&long, &[int(601)]), "\"\"");
    // spec v0.33.0, v0.34.0: positions past 32 bits are past the end like any other (Java's int
    // wrapped them around), and a start below 1 or a NaN is an error
    assert_eq!(show(&call(&builtins(), "LEN", vec![call(&builtins(), "SUBSTRING", vec![long.clone(), int(2), int(i32::MAX)])])), "599");
    assert_eq!(r(&long, &[int(599), dec(1e300)]), "\"é가\"");
    assert_eq!(r(&long, &[int(i32::MAX), int(i32::MAX)]), "\"\"");
    assert_eq!(r(&long, &[dec(9007199254740991.0)]), "\"\"");
    for start in [int(0), int(i32::MIN), dec(f64::NAN)] {
        assert_eq!(err(&builtins(), "SUBSTRING", vec![long.clone(), start, int(2)]), "SUBSTRING() start must be an integer of 1 or more");
    }
    assert_eq!(r(&s(""), &[int(1)]), "\"\"");
    assert_eq!(err(&builtins(), "SUBSTRING", vec![s(""), int(-3), int(5)]), "SUBSTRING() start must be an integer of 1 or more");
    assert_eq!(r(&s("e\u{301}x"), &[int(2), int(1)]), "\"\u{301}\""); // a combining mark is a character
    assert_eq!(show(&call(&builtins(), "LEN", vec![long.clone()])), "600");
    assert_eq!(show(&call(&builtins(), "LEN", vec![s("")])), "0");
}

/// `SUBSTRING(text, args…)`, shown.
fn r(text: &Value, args: &[Value]) -> String {
    let mut all = vec![text.clone()];
    all.extend_from_slice(args);
    show(&call(&builtins(), "SUBSTRING", all))
}

/// Documented deviation (R-VAL-5): an object key is ordinary text, so half a character used as a
/// key is its `?` — two different halves are one key, and the same key as a real `?`. The jar
/// printed `{ "?": 1, "?": 2 } 2 true false true {"?":1,"?":2}` and
/// `{ "?": 0, "?": 1 } 2 { "x": 1, "?": 0, "?": 1 }`.
#[test]
fn halves_as_object_keys_are_their_question_marks() {
    let out = run(concat!(
        "s = \"a😀b\"\nh = s.2\nl = s.3\no = {}\no.$h = 1\no.$l = 2\n",
        "PRINT(o, LEN(o), KEYS(o).1 == h, HAS_KEY(o, \"?\"), HAS_KEY(o, h), JSON_FORMAT(o))\n",
        "p = {\"?\": 0}\np.$h = 1\nPRINT(p, LEN(p), MERGE({\"x\": 1}, p))\n",
    ));
    assert_eq!(out, "{ \"?\": 2 } 1 false true true {\"?\":2}\n{ \"?\": 1 } 1 { \"x\": 1, \"?\": 1 }\n");
}

/// Documented deviation: an error's message is ordinary text, so half a character in it (`FAIL`'s
/// value, `UNWRAP`'s message) is its `?` there; printed, it is the same. The jar printed
/// `handled true 1 ?` after the error line.
#[test]
fn a_half_in_an_error_message_is_its_question_mark() {
    let out = run(concat!(
        "on error do\n    PRINT(\"handled\", _ERROR.message == SUBSTRING(\"😀\", 1, 1), LEN(_ERROR.message), _ERROR.message)\nend\n",
        "s = \"a😀b\"\nh = s.2\nFAIL(h)\n",
    ));
    assert_eq!(out, "Runtime error: Runtime Error at line 6:1: ?\nhandled false 1 ?\n");
}

/// Documented deviation: a string holds at most 2,147,483,647 UTF-16 units (Java's
/// `Integer.MAX_VALUE`). Where Java dies of `OutOfMemoryError`, the operation whose result would
/// be longer is a positioned runtime error, before the result is made — here with results known
/// from 64-K-unit strings. The jar: `REPLACE` dies with `OutOfMemoryError: Required length exceeds
/// implementation limit` after printing `65536 40000 105535`; `JOIN` with
/// `OutOfMemoryError: Required array length 2147483639 + 10047 is too large`; in a worker,
/// `[THREAD ERROR] Runtime Error: OutOfMemoryError: Required length exceeds implementation limit`
/// and `error false`, the run going on.
#[test]
fn a_string_longer_than_java_s_longest_is_an_error() {
    let grown = "s = \"x\"\nloop i in [1..16] do\n    s = s + s\nend\n";
    let too_long = "String is too long: more than 2147483647 UTF-16 code units";
    let out = run(&format!(
        "{grown}w = SUBSTRING(s, 1, 40000)\nfew = \"y\" + SUBSTRING(s, 2)\nPRINT(LEN(s), LEN(w), LEN(REPLACE(few, \"y\", w)))\nt = REPLACE(s, \"x\", w)\n"
    ));
    assert_eq!(out, format!("65536 40000 105535\nRuntime error: Runtime Error at line 8:5: {too_long}\n"));
    let out = run(&format!("{grown}t = JOIN(CHARS(s), SUBSTRING(s, 1, 40000))\n"));
    assert_eq!(out, format!("Runtime error: Runtime Error at line 5:5: {too_long}\n"));
    let out = run(&format!("{grown}t = REPLACE(s, \"\", s)\n"));
    assert_eq!(out, format!("Runtime error: Runtime Error at line 5:5: {too_long}\n"));
    let out = run(&format!(
        "function grow(s) do\n    return REPLACE(s, \"\", s)\nend\n{grown}multi r do\n    thread t: grow(::s)\nend\nPRINT(r.t.status, r.t.ok)\n"
    ));
    assert_eq!(out, format!("[THREAD ERROR] Runtime Error at line 2:12: {too_long}\nerror false\n"));
}
