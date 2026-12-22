//! Every message a catalog built-in raises in the conformance fixtures' `.expected` files is
//! produced verbatim by the call that raises it in the fixture. Since spec v0.37.0 the files show
//! it with the position of the call (`Runtime Error at line L:C: <message>`; a built-in's error had
//! none before): the catalog raises the message without a position and the interpreter adds the
//! call's. The messages are read from the files, so a new fixture message of a catalog built-in
//! without a matching call here fails this test.

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::Builtins;
use propertee_core::value::{Value, MAX_INTEGER};
use std::collections::BTreeSet;
use std::path::Path;
use support::*;

fn fixtures_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures")
}

/// The message of `Runtime Error at [<source id> ]line L:C: <message>`, if `line` holds one.
fn positioned_message(line: &str) -> Option<&str> {
    let mut rest = &line[line.find("Runtime Error at ")? + "Runtime Error at ".len()..];
    loop {
        rest = &rest[rest.find("line ")? + "line ".len()..];
        let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let l = digits(rest);
        let Some(after_line) = rest[l..].strip_prefix(':').filter(|_| l > 0) else { continue };
        let c = digits(after_line);
        if let Some(message) = after_line[c..].strip_prefix(": ").filter(|_| c > 0) {
            return Some(message);
        }
    }
}

/// The messages of all `.expected` files' runtime errors.
fn fixture_messages() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(fixtures_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("expected") {
            continue;
        }
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            assert!(!line.contains("Runtime Error: "), "a runtime error without a position in {}: {line}", path.display());
            if let Some(message) = positioned_message(line) {
                out.insert(message.to_string());
            }
        }
    }
    out
}

/// Whether `message` reads as a catalog built-in's own: `NAME() …` for a registered `NAME`.
/// (`PRINTF`, `SLEEP`, `FAIL` and `UNWRAP` are the interpreter's.)
fn names_a_builtin(b: &Builtins, message: &str) -> bool {
    message.split_once("() ").is_some_and(|(name, _)| b.has(name))
}

/// The calls that raise `message` in its fixtures; `None` for a message no built-in raises there.
fn call_for(message: &str) -> Option<Vec<(&'static str, Vec<Value>)>> {
    if let Some(rest) = message.strip_prefix("TO_NUMBER() cannot convert '") {
        let arg = rest.strip_suffix("' to number").unwrap();
        return Some(vec![("TO_NUMBER", vec![s(arg)])]);
    }
    if let Some(rest) = message.strip_prefix("TO_NUMBER() value out of range: '") {
        return Some(vec![("TO_NUMBER", vec![s(rest.strip_suffix('\'').unwrap())])]);
    }
    // 154_error_text_align: the pattern is checked before the number (`text("x", "y")`)
    if let Some(rest) = message.strip_prefix("TEXT() invalid pattern: '") {
        let pattern = rest.strip_suffix('\'').unwrap();
        return Some(vec![("TEXT", vec![if pattern == "y" { s("x") } else { int(3) }, s(pattern)])]);
    }
    // 150_error_format: `{x}` comes from "{x} {" — the first invalid placeholder, left to right
    if let Some(placeholder) = message.strip_prefix("FORMAT() invalid format: ").filter(|rest| rest.starts_with('{')) {
        let format = if placeholder == "{x}" { "{x} {" } else { placeholder };
        return Some(vec![("FORMAT", vec![s(format), int(1)])]);
    }
    let big = || dec(f64::MAX);
    let hello = || s("hello");
    let list = || j("[1,2,3]");
    Some(match message {
        // 110_error_integer_overflow_builtin, 115_error_sum_overflow, 147, 157, 162 (also the interpreter's own, for + - *)
        "Integer overflow: the result is outside ±9,007,199,254,740,991" => vec![
            ("FLOOR", vec![dec(10000000000000000.7)]),
            ("SUM", vec![Value::Int(5_000_000_000_000_000), Value::Int(5_000_000_000_000_000)]),
            ("TRUNC", vec![dec(10000000000000000.5)]),
            ("ROUND", vec![dec(-10000000000000000.0)]),
            ("SUM", vec![Value::Int(MAX_INTEGER), int(1), int(-1)]),
            ("SUM", vec![arr(vec![Value::Int(MAX_INTEGER), int(1)])]),
        ],
        // 161_error_number_overflow (also the interpreter's own, for + - * /)
        "Number overflow: the result is too large to represent" => vec![
            ("SUM", vec![arr(vec![big(), big()])]),
            ("CEIL", vec![big(), int(-308)]),
            ("FLOOR", vec![dec(-f64::MAX), int(-308)]),
        ],
        // 123_error_find_empty
        "FIND() requires a non-empty search string" => vec![("FIND", vec![s("abc"), s("")])],
        // 135_error_split_empty_delimiter
        "SPLIT() requires a non-empty delimiter" => vec![("SPLIT", vec![s("abc"), s("")])],
        // 139_error_file_lines_missing
        "FILE_LINES() cannot read '/no/such/dir/users.csv': no such file" => vec![("FILE_LINES", vec![s("/no/such/dir/users.csv")])],
        // 144_error_regex_invalid_pattern
        "REGEX_FIND_ALL() invalid regex pattern: ([a-z]" => vec![("REGEX_FIND_ALL", vec![s("abc"), s("([a-z]")])],
        // 65_keys
        "KEYS() argument must be an object" => vec![("KEYS", vec![list()]), ("KEYS", vec![hello()]), ("KEYS", vec![int(42)])],
        // 67_sort_errors
        "SORT() requires all elements to be the same type (number or string)" => vec![("SORT", vec![j(r#"[1,"two",3]"#)])],
        "SORT() requires an array argument" => vec![("SORT", vec![hello()])],
        "Property 'score' does not exist in array element at index 2" => {
            vec![("SORT_BY", vec![j(r#"[{"name":"A","score":10},{"name":"B"}]"#), s("score")])]
        }
        // 91_error_random_single_arg, 157_integer_range_builtins
        "RANDOM() requires zero or two arguments" => vec![("RANDOM", vec![int(10)])],
        "RANDOM() bounds must be integers within ±9,007,199,254,740,991" => {
            vec![("RANDOM", vec![int(0), dec(10000000000000000.0)]), ("RANDOM", vec![dec(1.2), dec(1.5)])]
        }
        "RANDOM() min cannot be greater than max" => vec![("RANDOM", vec![int(5), int(1)])],
        // 92_error_len_non_collection
        "LEN() requires a string, array, or object argument" => vec![("LEN", vec![int(42)])],
        // 147_error_round_args, 151_error_math_args
        "ROUND() digits must be an integer" => vec![("ROUND", vec![dec(3.48), dec(1.5)])],
        "FLOOR() digits must be an integer" => vec![("FLOOR", vec![dec(3.48), s("1")])],
        "CEIL() takes at most 2 arguments" => vec![("CEIL", vec![dec(3.48), int(1), int(9)])],
        "TRUNC() missing argument 1" => vec![("TRUNC", vec![])],
        "ROUND() requires numeric arguments" => vec![("ROUND", vec![s("3.48"), int(1)])],
        "ROUND() missing argument 1" => vec![("ROUND", vec![])],
        "FLOOR() requires numeric arguments" => vec![("FLOOR", vec![Value::Bool(true)])],
        "ABS() missing argument 1" => vec![("ABS", vec![])],
        "ABS() requires numeric arguments" => vec![("ABS", vec![s("x")])],
        "SUM() requires numeric arguments" => vec![("SUM", vec![s("a"), int(1)]), ("SUM", vec![j(r#"[1,"2"]"#)])],
        "MIN() requires numeric arguments" => vec![("MIN", vec![int(1), s("2")]), ("MIN", vec![j("[[1],2]")])],
        // 151_error_math_args, 162_min_max_sum_lists
        "MAX() requires at least one number" => vec![("MAX", vec![])],
        "MIN() requires at least one number" => vec![("MIN", vec![j("[]")])],
        // 150_error_format
        "FORMAT() requires a string format" => vec![("FORMAT", vec![int(5)])],
        "FORMAT() format has 2 placeholders, got 3 values" => vec![("FORMAT", vec![s("{} {}"), int(1), int(2), int(3)])],
        "FORMAT() format has 1 placeholder, got 0 values" => vec![("FORMAT", vec![s("{}")])],
        "FORMAT() invalid format: unclosed {" => vec![("FORMAT", vec![s("total {"), int(1)])],
        "FORMAT() invalid format: unmatched }" => vec![("FORMAT", vec![s("a } b")])],
        "FORMAT() {0.00} requires a number, got string" => vec![("FORMAT", vec![s("{0.00}"), s("3.4")])],
        // 154_error_text_align
        "TEXT() missing argument 1" => vec![("TEXT", vec![])],
        "TEXT() missing argument 2" => vec![("TEXT", vec![int(3)])],
        "TEXT() takes at most 2 arguments" => vec![("TEXT", vec![int(3), s("0"), int(1)])],
        "TEXT() requires a string pattern" => vec![("TEXT", vec![int(3), int(2)])],
        "TEXT() requires a number, got string" => vec![("TEXT", vec![s("3.4"), s("0.00")])],
        "TEXT() requires a number, got boolean" => vec![("TEXT", vec![Value::Bool(true), s("0")])],
        "ALIGN_RIGHT() missing argument 1" => vec![("ALIGN_RIGHT", vec![])],
        "ALIGN_LEFT() missing argument 2" => vec![("ALIGN_LEFT", vec![s("a")])],
        "ALIGN_RIGHT() takes at most 2 arguments" => vec![("ALIGN_RIGHT", vec![s("7"), int(3), s("0")])],
        "ALIGN_CENTER() width must be an integer from 0 to 999" => {
            [int(-1), int(1000), dec(2.5), s("5")].into_iter().map(|width| ("ALIGN_CENTER", vec![s("a"), width])).collect()
        }
        // 158_error_positions, 163_on_error
        "SUBSTRING() start must be an integer of 1 or more" => {
            vec![("SUBSTRING", vec![hello(), int(0), int(3)]), ("SUBSTRING", vec![hello(), int(-1), int(3)]), ("SUBSTRING", vec![hello(), dec(2.5)]), ("SUBSTRING", vec![hello(), s("2")])]
        }
        "SUBSTRING() length must be an integer of 0 or more" => {
            vec![("SUBSTRING", vec![hello(), int(3), int(-2)]), ("SUBSTRING", vec![hello(), int(2), dec(1.5)])]
        }
        "SLICE() start must be an integer of 1 or more" => vec![("SLICE", vec![list(), int(0), int(2)])],
        "SLICE() count must be an integer of 0 or more" => vec![("SLICE", vec![list(), int(2), int(-1)])],
        // 180_error_get_arguments (spec v0.38.0)
        "GET() argument must be an object or an array" => vec![("GET", vec![s("{\"enabled\": true}"), s("enabled")])],
        // `null` is an object (spec v0.41.0): `HAS_KEY(null, "k")` is false, no error
        "HAS_KEY() argument must be an object or an array" => vec![("HAS_KEY", vec![int(5), s("k")]), ("HAS_KEY", vec![Value::Bool(true), s("k")])],
        "HAS_KEY() keys must be strings or integers" => {
            vec![("HAS_KEY", vec![j(r#"{"true": 1}"#), Value::Bool(true)]), ("HAS_KEY", vec![j("{}"), j(r#"["a", "b"]"#)])]
        }
        "GET() keys must be strings or integers" => {
            vec![("GET", vec![j(r#"{"1.5": 1}"#), dec(1.5)]), ("GET", vec![j("{}"), s("missing"), Value::Null])]
        }
        "GET() missing argument 2" => vec![("GET", vec![j(r#"{"a": 1}"#)])],
        // 193_error_null_as_object, 195_error_operand_types (Java 0.53.0)
        "PUSH() requires an array argument" => vec![("PUSH", vec![Value::Null, int(1)]), ("PUSH", vec![j("{}"), int(1)])],
        "POP() requires an array argument" => vec![("POP", vec![s("a")])],
        "JOIN() requires an array argument" => vec![("JOIN", vec![int(1), s(",")])],
        "CONCAT() requires an array argument" => vec![("CONCAT", vec![j("[1]"), int(2)])],
        // 199_list_dir_options (spec v0.46.0): checked before the directory is looked at
        "LIST_DIR() options must be an object" => vec![("LIST_DIR", vec![s("d"), s("*"), s("file")])],
        "LIST_DIR_NAMES() option type must be a string" => vec![("LIST_DIR_NAMES", vec![s("d"), s("*"), j(r#"{"type": ["file", "dir"]}"#)])],
        "LIST_DIR() option hidden must be a boolean" => vec![("LIST_DIR", vec![s("d"), j(r#"{"hidden": "yes"}"#)])],
        _ => return None,
    })
}

#[test]
fn every_fixture_message_of_a_builtin_is_produced_verbatim() {
    let messages = fixture_messages();
    assert!(messages.len() >= 130, "{messages:?}");
    let b = builtins();
    let mut checked = 0;
    for m in &messages {
        match call_for(m) {
            Some(calls) => {
                // a built-in another work package adds is checked once it is in the catalog
                for (name, args) in calls.into_iter().filter(|(name, _)| b.has(name)) {
                    assert_eq!(&err(&b, name, args), m, "{name}");
                    checked += 1;
                }
            }
            None => assert!(!names_a_builtin(&b, m), "no builtin call known for the fixture message {m:?}"),
        }
    }
    assert!(checked >= 100, "{checked}");
}

#[test]
fn positioned_messages_are_found() {
    assert_eq!(positioned_message("Runtime error: Runtime Error at line 72:1: PRINTF() format has 2 placeholders, got 1 value"), Some("PRINTF() format has 2 placeholders, got 1 value"));
    assert_eq!(positioned_message("[THREAD ERROR] Runtime Error at fixture:util/file.2.tee line 3:12: boom: line 4"), Some("boom: line 4"));
    assert_eq!(positioned_message("k false Runtime Error at line 3:12: TEXT() invalid pattern: '0.0.0'"), Some("TEXT() invalid pattern: '0.0.0'"));
    assert_eq!(positioned_message("a line 3:4: that is no error"), None);
    assert_eq!(positioned_message("Runtime Error at line x"), None);
}

#[test]
fn shell_fixture_texts() {
    // 72_shell / 78_task_basic / 80_task_unique_ids compare SHELL's error Result to this text
    let expected = "SHELL() requires a host-provided TaskRunner in this environment";
    for f in ["72_shell.tee", "78_task_basic.tee", "80_task_unique_ids.tee"] {
        let src = std::fs::read_to_string(fixtures_dir().join(f)).unwrap();
        assert!(src.contains(&format!("expected = \"{expected}\"")), "{f}");
    }
    let b = builtins();
    let r = call(&b, "SHELL", vec![s("echo hello")]);
    assert_eq!(display(&r.as_object().unwrap().get("value").unwrap()), expected);
    // 72: an invalid cwd is an error Result from SHELL_CTX
    let ctx = call(&b, "SHELL_CTX", vec![s("/nonexistent_xyz_dir_12345")]);
    assert_eq!(show(&ctx.as_object().unwrap().get("ok").unwrap()), "false");
}
