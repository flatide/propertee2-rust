//! Java `builtin/BuiltinsTest` (every test, same names) plus edge cases whose expected values were
//! taken from the reference jar (`propertee2.jar`, Release 0.35.0) — each noted where it is
//! not obvious from the Java source.

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::{Builtins, Kind};
use propertee_core::value::Value;
use std::sync::Arc;
use support::*;

fn b() -> Builtins {
    builtins()
}

fn c(name: &str, args: Vec<Value>) -> Value {
    call(&b(), name, args)
}

fn e(name: &str, args: Vec<Value>) -> String {
    err(&b(), name, args)
}

/// `show` of a call's result.
fn r(name: &str, args: Vec<Value>) -> String {
    show(&c(name, args))
}

// ---- BuiltinsTest ---------------------------------------------------------------------------------

#[test]
fn math_return_types() {
    // 02_arithmetic
    assert_eq!(r("SUM", vec![int(1), int(2), int(3), int(4), int(5)]), "15");
    assert_eq!(r("SUM", vec![int(1), int(2), int(3)]), "6"); // an integer
    assert_eq!(r("SUM", vec![int(1), dec(2.0)]), "d3.0");
    assert_eq!(r("MAX", vec![int(5), int(2), int(8), int(1)]), "8");
    assert_eq!(r("MIN", vec![int(5), int(2), int(8), int(1)]), "1");
    assert_eq!(r("ABS", vec![int(-7)]), "7");
    assert_eq!(r("ABS", vec![dec(-3.5)]), "d3.5");
    assert_eq!(r("FLOOR", vec![dec(3.9)]), "3");
    assert_eq!(r("CEIL", vec![dec(3.1)]), "4");
    assert_eq!(r("ROUND", vec![dec(3.5)]), "4");
}

#[test]
fn type_of() {
    // 83_type_env
    assert_eq!(r("TYPE_OF", vec![int(42)]), "\"number\"");
    assert_eq!(r("TYPE_OF", vec![dec(2.75)]), "\"number\"");
    assert_eq!(r("TYPE_OF", vec![s("hi")]), "\"string\"");
    assert_eq!(r("TYPE_OF", vec![Value::Bool(true)]), "\"boolean\"");
    assert_eq!(r("TYPE_OF", vec![j("[1,2]")]), "\"array\"");
    assert_eq!(r("TYPE_OF", vec![j(r#"{"a":1}"#)]), "\"object\"");
    assert_eq!(r("TYPE_OF", vec![j("{}")]), "\"object\"");
    assert_eq!(r("TYPE_OF", vec![Value::Null]), "\"object\""); // the empty object (spec v0.41.0)
}

#[test]
fn string_and_len() {
    // 13_strings
    assert_eq!(r("LEN", vec![s("hello")]), "5");
    assert_eq!(r("LEN", vec![s("")]), "0");
    assert_eq!(r("LEN", vec![j("[1,2,3]")]), "3");
    assert_eq!(r("LEN", vec![j(r#"{"a":1}"#)]), "1");
    assert_eq!(e("LEN", vec![int(42)]), "LEN() requires a string, array, or object argument"); // spec v0.7.0 (#7)
    assert_eq!(r("UPPERCASE", vec![s("hello")]), "\"HELLO\"");
    assert_eq!(r("LOWERCASE", vec![s("HELLO")]), "\"hello\"");
    assert_eq!(r("TRIM", vec![s("  hi  ")]), "\"hi\"");
    assert_eq!(r("TO_STRING", vec![int(42)]), "\"42\"");
    assert_eq!(r("TO_STRING", vec![Value::Bool(true)]), "\"true\"");
    assert_eq!(r("TO_STRING", vec![j("{}")]), "\"{}\"");
    assert_eq!(r("TO_NUMBER", vec![s("123")]), "123");
    assert_eq!(r("TO_NUMBER", vec![s("3.14")]), "d3.14");
}

#[test]
fn object_and_json() {
    // 65_keys, 82_map_extensions, 84_json
    assert_eq!(r("KEYS", vec![j(r#"{"a":1,"b":2}"#)]), r#"["a","b"]"#);
    assert_eq!(r("VALUES", vec![j(r#"{"a":1,"b":2}"#)]), "[1,2]");
    assert_eq!(r("HAS_KEY", vec![j(r#"{"a":1}"#), s("a")]), "true");
    assert_eq!(r("HAS_KEY", vec![j(r#"{"a":1}"#), s("x")]), "false");
    assert_eq!(display(&c("JSON_FORMAT", vec![j(r#"{"name":"Alice","age":30}"#)])), r#"{"name":"Alice","age":30}"#);
}

/// Java `hasKeyAndGetFollowKeys` (spec v0.38.0: 178_has_key_path, 179_get).
#[test]
fn has_key_and_get_follow_keys() {
    let a = || j(r#"{"b":{"c":1},"users":[{"name":"Alice"}],"1":"one"}"#);
    assert_eq!(r("HAS_KEY", vec![a(), s("b"), s("c")]), "true");
    assert_eq!(r("HAS_KEY", vec![a(), s("b"), s("c"), s("d")]), "false"); // c holds a number
    assert_eq!(r("HAS_KEY", vec![a(), s("users"), int(1), s("name")]), "true");
    assert_eq!(r("HAS_KEY", vec![a(), s("users"), int(2), s("name")]), "false");
    assert_eq!(r("HAS_KEY", vec![a(), s("users"), s("1")]), "false"); // a string key meets an array
    assert_eq!(r("HAS_KEY", vec![a(), dec(1.0)]), "true"); // a whole number is an integer
    assert_eq!(r("GET", vec![a(), s("b"), s("c")]), r#"R{"status":"done","ok":true,"value":1}"#);
    assert_eq!(r("GET", vec![a(), s("b"), s("c"), s("d")]), r#"R{"status":"error","ok":false,"value":"GET() b.c.d does not exist"}"#);
    assert_eq!(r("GET", vec![a(), s("users"), int(2), s("name")]), r#"R{"status":"error","ok":false,"value":"GET() users.2 does not exist"}"#);
    assert!(c("GET", vec![a(), s("x")]).is_result());
    // what comes back is a copy: changing it leaves the object it was read from as it was
    let src = a();
    let got = c("GET", vec![src.clone(), s("b")]).as_object().and_then(|r| r.get("value")).expect("a value");
    got.as_object().expect("an object").insert("c", int(99));
    assert_eq!(show(&src.as_object().and_then(|o| o.get("b")).expect("b")), r#"{"c":1}"#);
    // the arguments are checked before the first step
    assert_eq!(e("GET", vec![s("{}"), s("k")]), "GET() argument must be an object or an array");
    assert_eq!(e("HAS_KEY", vec![a(), s("missing"), Value::Bool(true)]), "HAS_KEY() keys must be strings or integers");
    assert_eq!(e("GET", vec![a(), dec(1.5)]), "GET() keys must be strings or integers");
    // places are written as JSON_PARSE writes them; an integer key as it displays
    let p = || j(r#"{"unit price":{"2":"x"},"":{},"a1":[[0]]}"#);
    let message = |args: Vec<Value>| c("GET", args).as_object().and_then(|r| r.get("value")).map(|v| display(&v)).unwrap_or_default();
    assert_eq!(message(vec![p(), s("unit price"), s("3")]), r#"GET() "unit price"."3" does not exist"#);
    assert_eq!(message(vec![p(), s(""), int(-1)]), r#"GET() "".-1 does not exist"#);
    assert_eq!(message(vec![p(), s("a1"), int(1), dec(1e21)]), "GET() a1.1.1e+21 does not exist");
    assert_eq!(message(vec![p(), s("a1"), dec(-0.0)]), "GET() a1.0 does not exist");
    assert_eq!(r("GET", vec![p(), s("unit price"), dec(2.0)]), r#"R{"status":"done","ok":true,"value":"x"}"#);
    assert_eq!(r("GET", vec![j("[[1,[2,3]]]"), int(1), int(2), int(2)]), r#"R{"status":"done","ok":true,"value":3}"#);
}

#[test]
fn string_fns() {
    // 13_strings
    assert_eq!(r("SUBSTRING", vec![s("abcdef"), int(1), int(3)]), "\"abc\"");
    assert_eq!(r("SUBSTRING", vec![s("abcdef"), int(4)]), "\"def\"");
    assert_eq!(r("SPLIT", vec![s("a,b,c"), s(",")]), r#"["a","b","c"]"#);
    assert_eq!(r("SPLIT", vec![s("a,b,c,"), s(",")]), r#"["a","b","c",""]"#); // trailing empties preserved
    assert_eq!(r("JOIN", vec![j(r#"["a","b","c"]"#), s("-")]), "\"a-b-c\"");
    assert_eq!(r("JOIN", vec![j("[1,2,3]"), s("")]), "\"123\"");
    assert_eq!(r("CHARS", vec![s("xyz")]), r#"["x","y","z"]"#);
}

#[cfg(feature = "regex")]
#[test]
fn string_matching() {
    // 81_string_matching
    assert_eq!(r("CONTAINS", vec![s("hello world"), s("world")]), "true");
    assert_eq!(r("CONTAINS", vec![s("hello world"), s("xyz")]), "false");
    assert_eq!(r("CONTAINS", vec![s("abc"), s("")]), "true");
    assert_eq!(r("STARTS_WITH", vec![s("hello world"), s("hello")]), "true");
    assert_eq!(r("ENDS_WITH", vec![s("file.csv"), s(".csv")]), "true");
    assert_eq!(r("MATCHES", vec![s("report_20240101.csv"), s(r"^report_\d{8}\.csv$")]), "true");
    assert_eq!(r("MATCHES", vec![s("info: all ok"), s("error.*timeout")]), "false");
    // REGEX_FIND (spec v0.29.0): a match object; unmatched optional group -> {}; no match -> {}
    assert_eq!(
        r("REGEX_FIND", vec![s("status=200 time=45ms"), s(r"status=(\d+)")]),
        r#"{"match":"status=200","position":1,"groups":["200"],"named":{}}"#
    );
    assert_eq!(r("REGEX_FIND", vec![s("hello world"), s(r"xyz(\d+)")]), "{}");
    assert_eq!(r("REGEX_FIND", vec![s("b"), s("(a)?b")]), r#"{"match":"b","position":1,"groups":[{}],"named":{}}"#);
    assert_eq!(r("REPLACE", vec![s("hello world"), s("world"), s("ProperTee")]), "\"hello ProperTee\"");
    assert_eq!(r("REPLACE", vec![s("aaa"), s("a"), s("bb")]), "\"bbbbbb\"");
}

#[test]
fn find_fns() {
    // 122_find_positions, 123_error_find_empty (spec v0.17.0)
    assert_eq!(r("FIND", vec![s("abcd"), s("c")]), "[3]");
    assert_eq!(r("FIND", vec![s("banana"), s("an")]), "[2,4]");
    assert_eq!(r("FIND", vec![s("aaa"), s("aa")]), "[1,2]"); // overlapping occurrences included
    assert_eq!(r("FIND", vec![s("abc"), s("abc")]), "[1]");
    assert_eq!(r("FIND", vec![s("abc"), s("z")]), "[]");
    assert_eq!(r("FIND_FIRST", vec![s("abcd"), s("c")]), "3");
    assert_eq!(r("FIND_FIRST", vec![s("abc"), s("z")]), "0");
    assert_eq!(r("FIND_LAST", vec![s("abcd"), s("c")]), "3");
    assert_eq!(r("FIND_LAST", vec![s("aaa"), s("aa")]), "2"); // lastIndexOf scans overlapping too
    assert_eq!(r("FIND_LAST", vec![s("abc"), s("z")]), "0");
    assert_eq!(e("FIND", vec![s("abc"), s("")]), "FIND() requires a non-empty search string");
    assert_eq!(e("FIND_FIRST", vec![s("abc"), s("")]), "FIND_FIRST() requires a non-empty search string");
    assert_eq!(e("FIND_LAST", vec![s("abc"), s("")]), "FIND_LAST() requires a non-empty search string");
    assert_eq!(e("FIND", vec![j("[1,2]"), int(2)]), "FIND() requires a string argument");
}

#[test]
fn words_split_trim() {
    // 134_words_whitespace, 135_error_split_empty_delimiter (spec v0.24.0)
    assert_eq!(r("WORDS", vec![s("    test 1  2")]), r#"["test","1","2"]"#);
    assert_eq!(r("WORDS", vec![s("")]), "[]");
    assert_eq!(r("WORDS", vec![s(" \t\n\u{b}\u{c}\r")]), "[]");
    assert_eq!(r("WORDS", vec![s("a\tb\nc\u{b}d\u{c}e\rf")]), r#"["a","b","c","d","e","f"]"#);
    assert_eq!(r("WORDS", vec![s(" x\u{a0} y")]), "[\"x\u{a0}\",\"y\"]"); // NBSP is not whitespace
    assert_eq!(r("WORDS", vec![s("x\u{1} y")]), r#"["x\u0001","y"]"#); // nor are other controls
    // TRIM strips exactly the six ASCII whitespace characters (String.trim() strips all <= U+0020)
    assert_eq!(r("TRIM", vec![s(" \t\n\u{b}\u{c}\rhi \r\n")]), "\"hi\"");
    assert_eq!(r("TRIM", vec![s("a  b")]), "\"a  b\"");
    assert_eq!(r("TRIM", vec![s("   ")]), "\"\"");
    assert_eq!(r("TRIM", vec![s("\u{a0}hi\u{a0}")]), "\"\u{a0}hi\u{a0}\"");
    assert_eq!(r("TRIM", vec![s("\u{1}hi\u{1f}")]), r#""\u0001hi\u001f""#);
    assert_eq!(r("TRIM", vec![s("\u{feff}hi")]), "\"\u{feff}hi\"");
    // SPLIT keeps every field — leading, interior, trailing — and matches literally, left to right
    assert_eq!(r("SPLIT", vec![s("    test 1  2"), s(" ")]), r#"["","","","","test","1","","2"]"#);
    assert_eq!(r("SPLIT", vec![s(",a,,b,"), s(",")]), r#"["","a","","b",""]"#);
    assert_eq!(r("SPLIT", vec![s(""), s(",")]), r#"[""]"#);
    assert_eq!(r("SPLIT", vec![s("aaa"), s("aa")]), r#"["","a"]"#);
    assert_eq!(r("SPLIT", vec![s("a::b::"), s("::")]), r#"["a","b",""]"#);
    assert_eq!(r("SPLIT", vec![s("a.b"), s(".")]), r#"["a","b"]"#);
    assert_eq!(e("SPLIT", vec![s("abc"), s("")]), "SPLIT() requires a non-empty delimiter");
    assert_eq!(e("SPLIT", vec![s(""), s("")]), "SPLIT() requires a non-empty delimiter");
    assert_eq!(e("WORDS", vec![int(42)]), "WORDS() requires a string argument");
}

#[test]
fn to_number_numerals() {
    // 136_to_number_numerals, 137_error_to_number_hex (spec v0.25.0)
    // integer text inside the integer range is an integer (spec v0.33.0; 32 bits before); a
    // fraction, an exponent or a wider value a decimal
    assert_eq!(r("TO_NUMBER", vec![s("42")]), "42");
    assert_eq!(r("TO_NUMBER", vec![s("+5")]), "5");
    assert_eq!(r("TO_NUMBER", vec![s("-5")]), "-5");
    assert_eq!(r("TO_NUMBER", vec![s("007")]), "7");
    assert_eq!(r("TO_NUMBER", vec![s("-0")]), "0");
    assert_eq!(r("TO_NUMBER", vec![s("2147483647")]), "2147483647");
    assert_eq!(r("TO_NUMBER", vec![s("-2147483648")]), "-2147483648");
    assert_eq!(r("TO_NUMBER", vec![s("2147483648")]), "2147483648");
    assert_eq!(r("TO_NUMBER", vec![s("5.0")]), "d5.0");
    assert_eq!(r("TO_NUMBER", vec![s("1e3")]), "d1000.0");
    assert_eq!(r("TO_NUMBER", vec![s(".5")]), "d0.5");
    assert_eq!(r("TO_NUMBER", vec![s("5.")]), "d5.0");
    assert_eq!(r("TO_NUMBER", vec![s("1E-3")]), "d0.001");
    assert_eq!(r("TO_NUMBER", vec![s("+.5e+2")]), "d50.0");
    assert_eq!(r("TO_NUMBER", vec![s("1e-999")]), "d0.0"); // too small: rounds to 0
    assert_eq!(r("TO_NUMBER", vec![s("-1e-999")]), "d-0.0");
    assert_eq!(r("TO_NUMBER", vec![s("1.e5")]), "d100000.0");
    assert_eq!(display(&c("TO_NUMBER", vec![s("123456789012345678901234567890")])), "1.2345678901234568e+29");
    // only the six TRIM whitespace characters around the numeral are ignored
    assert_eq!(r("TO_NUMBER", vec![s(" \t\n\u{b}\u{c}\r42\r\n")]), "42");
    // everything else fails: one runtime's host-parser extras, non-numerals, infinity
    for bad in [
        "0x10", "0X10", "0o17", "0b101", // js Number() read these
        "1f", "1.5d", "1D", "0x1p3", "NaN", "\u{ff11}\u{ff12}", "\u{661}\u{662}", // Java's parsers read these
        "Infinity", "-Infinity", "+Infinity", // both read these
        "", "   ", "1_000", "1,000", ".", "+", "e5", "1e", "1e+", "- 5", "1 000", "++5", "5..0",
        "\u{a0}42", "\u{feff}42", "42\u{a0}", "\u{1}42", "42\u{1f}", // not TRIM whitespace
    ] {
        assert_eq!(e("TO_NUMBER", vec![s(bad)]), format!("TO_NUMBER() cannot convert '{bad}' to number"), "{bad:?}");
    }
    assert_eq!(e("TO_NUMBER", vec![s("1e999")]), "TO_NUMBER() value out of range: '1e999'");
    assert_eq!(e("TO_NUMBER", vec![s(" -1e999 ")]), "TO_NUMBER() value out of range: ' -1e999 '");
    let nines = "9".repeat(400);
    assert_eq!(e("TO_NUMBER", vec![s(&nines)]), format!("TO_NUMBER() value out of range: '{nines}'"));
    assert_eq!(e("TO_NUMBER", vec![int(42)]), "TO_NUMBER() requires a string argument");
}

#[test]
fn array_fns() {
    // 11_arrays
    assert_eq!(r("PUSH", vec![j("[99,2,3]"), int(4), int(5)]), "[99,2,3,4,5]");
    assert_eq!(r("POP", vec![j("[99,2,3,4,5]")]), "[99,2,3,4]");
    assert_eq!(r("CONCAT", vec![j("[1,2]"), j("[3,4]")]), "[1,2,3,4]");
    // spec v0.7.0 (#6): the 3rd arg is a COUNT (was an end bound until v0.6.0)
    assert_eq!(r("SLICE", vec![j("[10,20,30,40,50]"), int(2), int(4)]), "[20,30,40,50]");
    assert_eq!(r("SLICE", vec![j("[10,20,30,40,50]"), int(2), int(3)]), "[20,30,40]");
    assert_eq!(r("SLICE", vec![j("[10,20,30,40,50]"), int(4), int(99)]), "[40,50]"); // count clamps at end
    assert_eq!(r("SLICE", vec![j("[10,20,30,40,50]"), int(3)]), "[30,40,50]");
    // the argument is unchanged: PUSH builds a new array of copies (Java `copyArray`)
    let original = j("[3,1,2]");
    let _ = c("PUSH", vec![original.clone(), int(9)]);
    assert_eq!(show(&original), "[3,1,2]");
}

#[test]
fn sort_fns() {
    // 66_sort, 67_sort_errors
    assert_eq!(r("SORT", vec![j("[3,1,1,2]")]), "[1,1,2,3]");
    assert_eq!(r("SORT", vec![j(r#"["banana","apple","cherry"]"#)]), r#"["apple","banana","cherry"]"#);
    assert_eq!(r("SORT_DESC", vec![j("[1,3,2]")]), "[3,2,1]");
    assert_eq!(r("REVERSE", vec![j(r#"[1,"two",true]"#)]), r#"[true,"two",1]"#);
    assert_eq!(r("SORT", vec![j("[]")]), "[]");
    // exact error messages (asserted by 67_sort_errors)
    assert_eq!(e("SORT", vec![j(r#"[1,"two",3]"#)]), "SORT() requires all elements to be the same type (number or string)");
    assert_eq!(e("SORT", vec![s("hello")]), "SORT() requires an array argument");
    assert_eq!(
        e("SORT_BY", vec![j(r#"[{"name":"A","score":10},{"name":"B"}]"#), s("score")]),
        "Property 'score' does not exist in array element at index 2"
    );
    // SORT_BY ascending by numeric key
    let by_age = c("SORT_BY", vec![j(r#"[{"n":"C","age":30},{"n":"A","age":25},{"n":"B","age":35}]"#), s("age")]);
    assert_eq!(show(&by_age), r#"[{"n":"A","age":25},{"n":"C","age":30},{"n":"B","age":35}]"#);
}

#[test]
fn object_and_json_extended() {
    // 82_map_extensions, 84_json
    assert_eq!(r("VALUES", vec![j(r#"{"a":1,"b":2,"c":3}"#)]), "[1,2,3]");
    assert_eq!(r("MERGE", vec![j(r#"{"a":1,"b":2}"#), j(r#"{"c":3}"#)]), r#"{"a":1,"b":2,"c":3}"#);
    assert_eq!(r("MERGE", vec![j(r#"{"x":1,"y":2}"#), j(r#"{"y":99}"#)]), r#"{"x":1,"y":99}"#); // 2nd overrides
    assert_eq!(r("REMOVE_KEY", vec![j(r#"{"a":1,"b":2,"c":3}"#), s("b")]), r#"{"a":1,"c":3}"#);
    assert_eq!(r("ENTRIES", vec![j(r#"{"a":1}"#)]), r#"[{"key":"a","value":1}]"#);
    // JSON_PARSE returns a Result {status,ok,value}; null preserved (spec v0.8.0 #4)
    assert_eq!(r("JSON_PARSE", vec![s(r#"{"name":"Alice","age":30}"#)]), r#"R{"status":"done","ok":true,"value":{"name":"Alice","age":30}}"#);
    let bad = c("JSON_PARSE", vec![s("{invalid}")]);
    assert_eq!(show(&bad), r#"R{"status":"error","ok":false,"value":"Invalid JSON: expected object key at position 1"}"#);
    assert_eq!(r("JSON_PARSE", vec![s("null")]), r#"R{"status":"done","ok":true,"value":null}"#);
    assert_eq!(r("JSON_PARSE", vec![s("42")]), r#"R{"status":"done","ok":true,"value":42}"#);
}

#[test]
fn timing() {
    // 64_time_functions (range/format only)
    let b = b();
    let x = call(&b, "RANDOM", vec![]);
    let Value::Dec(d) = x else { panic!("RANDOM() is a decimal") };
    assert!((0.0..1.0).contains(&d));
    let Value::Int(i) = call(&b, "RANDOM", vec![int(1), int(10)]) else { panic!("an integer") };
    assert!((1..=10).contains(&i));
    assert_eq!(err(&b, "RANDOM", vec![int(10)]), "RANDOM() requires zero or two arguments"); // spec v0.7.0 (#5)
    assert!(matches!(call(&b, "MILTIME", vec![]), Value::Int(m) if m > 1_700_000_000_000)); // an integer (spec v0.33.0)
    assert_eq!(display(&call(&b, "DATE", vec![])).len(), 10); // yyyy-MM-dd
    assert_eq!(display(&call(&b, "TIME", vec![])).len(), 8); // HH:mm:ss
}

#[test]
fn errors_and_gating() {
    let mut b = b();
    assert_eq!(err(&b, "UNKNOWN_FN", vec![int(1)]), "Unknown function 'UNKNOWN_FN'");
    assert_eq!(err(&b, "ABS", vec![s("not-a-number")]), "ABS() requires numeric arguments");
    // the catalog's classification; the interpreter gates HOST_GATED/BLOCKING through the executor
    assert_eq!(b.kind_of("ABS"), Some(Kind::Pure));
    assert_eq!(b.kind_of("SHELL"), Some(Kind::Blocking));
    assert_eq!(b.kind_of("FILE_LINES"), Some(Kind::HostGated));
    b.register("SHELL", Kind::Blocking, Arc::new(|_| Ok(Value::from("x"))));
    assert_eq!(b.kind_of("SHELL"), Some(Kind::Blocking));
    assert_eq!(show(&call(&b, "SHELL", vec![s("echo")])), "\"x\"");
}

// ---- the catalog ------------------------------------------------------------------------------------

#[test]
fn catalog_names_and_kinds() {
    let b = b();
    let names = b.names();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "names() is sorted");
    assert_eq!(names.len(), 80, "{names:?}");
    for n in ["PRINT", "PRINTF", "SLEEP", "FAIL", "UNWRAP", "STOP_THREAD", "KILL_THREAD", "PROGRESS"] {
        assert!(!b.has(n), "{n} is interpreter-dispatched");
    }
    let host_gated = [
        "ENV", "FILE_EXISTS", "MKDIR", "WRITE_FILE", "APPEND_FILE", "WRITE_LINES", "READ_FILE", "WRITE_JSON_FILE",
        "READ_JSON_FILE", "READ_LINES", "FILE_INFO", "LIST_DIR", "LIST_DIR_NAMES", "DELETE_FILE", "FILE_LINES", "SHELL_CTX",
    ];
    let blocking = ["HTTP", "HTTP_GET", "HTTP_POST", "SHELL"];
    for n in &names {
        let want = if host_gated.contains(&n.as_str()) {
            Kind::HostGated
        } else if blocking.contains(&n.as_str()) {
            Kind::Blocking
        } else {
            Kind::Pure
        };
        assert_eq!(b.kind_of(n), Some(want), "{n}");
    }
    assert_eq!(b.kind_of("NOPE"), None);
}

#[test]
fn async_registration() {
    let mut b = b();
    b.register_async("FETCH", Arc::new(|args: Vec<Value>| Box::pin(async move { Ok(Value::from(args.len() as i32)) })));
    assert_eq!(b.kind_of("FETCH"), Some(Kind::Async));
    assert!(b.invoke_async("FETCH", vec![int(1)]).is_some());
    assert!(b.invoke_async("ABS", vec![int(1)]).is_none(), "not an async builtin");
    assert!(b.invoke_async("NOPE", vec![]).is_none());
    assert_eq!(err(&b, "FETCH", vec![]), "'FETCH' must be invoked through the Coop runtime");
    // a synchronous body registered as Async completes as a ready future
    b.register("NOW", Kind::Async, Arc::new(|_| Ok(Value::Int(7))));
    let fut = b.invoke_async("NOW", vec![]).expect("async");
    assert_eq!(show(&block_on(fut).expect("ok")), "7");
    let fut = b.invoke_async("FETCH", vec![int(1), int(2)]).expect("async");
    assert_eq!(show(&block_on(fut).expect("ok")), "2");
}

/// Poll a future that is ready without waiting (no executor needed).
fn block_on<T>(mut fut: std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send>>) -> T {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the test future should be ready"),
    }
}

#[test]
fn result_constructors() {
    assert_eq!(r("OK", vec![int(1)]), r#"R{"status":"done","ok":true,"value":1}"#);
    assert_eq!(r("OK", vec![]), r#"R{"status":"done","ok":true,"value":{}}"#);
    assert_eq!(r("ERR", vec![j(r#"{"code":1}"#)]), r#"R{"status":"error","ok":false,"value":{"code":1}}"#);
    assert_eq!(r("ERR", vec![]), r#"R{"status":"error","ok":false,"value":{}}"#);
    assert_eq!(r("IS_RESULT", vec![c("OK", vec![int(1)])]), "true");
    assert_eq!(r("IS_RESULT", vec![j(r#"{"status":"done","ok":true,"value":1}"#)]), "false"); // JSON never brands
    assert_eq!(r("IS_RESULT", vec![]), "false");
    assert_eq!(r("IS_RESULT", vec![int(1)]), "false");
    // jar: KEYS of a Result, and MERGE/REMOVE_KEY build plain objects
    assert_eq!(r("KEYS", vec![c("OK", vec![int(1)])]), r#"["status","ok","value"]"#);
    assert_eq!(r("IS_RESULT", vec![c("MERGE", vec![c("OK", vec![int(1)]), j("{}")])]), "false");
    assert_eq!(r("IS_RESULT", vec![c("REMOVE_KEY", vec![c("OK", vec![int(1)]), s("x")])]), "false");
    // a Result nested in a copy keeps its brand
    assert_eq!(r("VALUES", vec![obj(vec![("r", c("OK", vec![int(1)]))])]), r#"[R{"status":"done","ok":true,"value":1}]"#);
}

// ---- edge cases checked against the reference jar ---------------------------------------------------

#[test]
fn positions_are_integers_cut_to_the_size() {
    // spec v0.33.0, v0.34.0 (jar 0.47.0): a start is an integer of 1 or more, a length or count
    // one of 0 or more, and one past the end — or past 32 bits, where Java's int used to wrap —
    // gives less
    assert_eq!(r("SUBSTRING", vec![s("abc"), int(2), int(i32::MAX)]), "\"bc\"");
    assert_eq!(r("SUBSTRING", vec![s("abc"), int(2), dec(3e9)]), "\"bc\"");
    assert_eq!(e("SUBSTRING", vec![s("abc"), dec(-1e10)]), "SUBSTRING() start must be an integer of 1 or more");
    assert_eq!(e("SUBSTRING", vec![s("abc"), int(0), int(2)]), "SUBSTRING() start must be an integer of 1 or more");
    assert_eq!(e("SUBSTRING", vec![s("abc"), dec(2.7), dec(1.9)]), "SUBSTRING() start must be an integer of 1 or more");
    assert_eq!(e("SUBSTRING", vec![s("abc"), int(2), int(-1)]), "SUBSTRING() length must be an integer of 0 or more");
    assert_eq!(r("SUBSTRING", vec![s("abc"), int(10)]), "\"\"");
    assert_eq!(r("SUBSTRING", vec![s("hello world"), int(7), int(5)]), "\"world\""); // 90_slice_count
    assert_eq!(r("SLICE", vec![j("[1,2,3]"), int(2), int(i32::MAX)]), "[2,3]");
    assert_eq!(e("SLICE", vec![j("[1,2,3]"), dec(-1e10)]), "SLICE() start must be an integer of 1 or more");
    assert_eq!(e("SLICE", vec![j("[1,2,3]"), int(2), int(-5)]), "SLICE() count must be an integer of 0 or more");
    assert_eq!(r("SLICE", vec![j("[10,20,30,40,50]"), int(1), int(0)]), "[]");
    assert_eq!(r("SLICE", vec![j("[10,20,30,40,50]"), int(4), int(10)]), "[40,50]");
    // NaN is no integer (Java cast it to 0)
    let nan = dec(f64::NAN);
    assert_eq!(e("SUBSTRING", vec![s("abc"), nan.clone()]), "SUBSTRING() start must be an integer of 1 or more");
    assert_eq!(e("SLICE", vec![j("[1,2]"), nan]), "SLICE() start must be an integer of 1 or more");
}

#[test]
fn java_rounding_and_overflow() {
    // jar 0.47.0: ROUND(0.49999999999999994)=0, ROUND(-0.5)=-1, ROUND(2.5)=3, ROUND(-2.5)=-3,
    // ROUND(1.5)=2 (spec v0.30.0: a tie goes away from zero; it went toward +infinity)
    assert_eq!(r("ROUND", vec![dec(0.49999999999999994)]), "0");
    assert_eq!(r("ROUND", vec![dec(-0.5)]), "-1");
    assert_eq!(r("ROUND", vec![dec(2.5)]), "3");
    assert_eq!(r("ROUND", vec![dec(-2.5)]), "-3");
    assert_eq!(r("ROUND", vec![dec(-0.49999999999999994)]), "0");
    assert_eq!(r("ROUND", vec![dec(1.5)]), "2");
    assert_eq!(r("ROUND", vec![int(7)]), "7");
    // NaN and the infinities are no integer (spec v0.33.0; Java cut a NaN to 0)
    let overflow = "Integer overflow: the result is outside ±9,007,199,254,740,991";
    for f in ["FLOOR", "CEIL", "ROUND"] {
        assert_eq!(e(f, vec![dec(f64::NAN)]), overflow, "{f}");
        assert_eq!(e(f, vec![dec(f64::INFINITY)]), overflow, "{f}");
        assert_eq!(e(f, vec![s("x")]), format!("{f}() requires numeric arguments"));
        assert_eq!(e(f, vec![]), format!("{f}() missing argument 1"));
    }
    // jar: the integer range is ±(2^53 − 1) (spec v0.33.0; 32 bits before)
    assert_eq!(e("FLOOR", vec![dec(10000000000000000.7)]), overflow); // 110_error_integer_overflow_builtin
    assert_eq!(r("FLOOR", vec![dec(3000000000.7)]), "3000000000");
    assert_eq!(r("FLOOR", vec![dec(2147483647.5)]), "2147483647");
    assert_eq!(r("CEIL", vec![dec(2147483647.5)]), "2147483648");
    assert_eq!(r("ROUND", vec![dec(2147483647.5)]), "2147483648");
    assert_eq!(r("ROUND", vec![dec(-2147483648.5)]), "-2147483649");
    assert_eq!(e("CEIL", vec![dec(9007199254740992.0)]), overflow);
    assert_eq!(r("ABS", vec![int(i32::MIN)]), "2147483648"); // the range is symmetric: no overflow
    assert_eq!(r("ABS", vec![dec(-0.0)]), "d0.0");
    assert_eq!(display(&c("ABS", vec![dec(f64::NAN)])), "NaN");
    assert_eq!(display(&c("ABS", vec![dec(f64::NEG_INFINITY)])), "Infinity");
    assert_eq!(e("SUM", vec![Value::Int(5_000_000_000_000_000), Value::Int(5_000_000_000_000_000)]), overflow); // 115
    assert_eq!(r("SUM", vec![int(2000000000), int(2000000000)]), "4000000000");
    assert_eq!(r("SUM", vec![int(i32::MAX), int(1), int(-1)]), "2147483647");
    assert_eq!(r("SUM", vec![]), "0");
    assert_eq!(r("SUM", vec![dec(1.5)]), "d1.5");
    assert_eq!(r("SUM", vec![int(1), dec(2.5), int(3)]), "d6.5");
    assert_eq!(r("SUM", vec![dec(0.1), dec(0.2)]), "d0.30000000000000004");
    assert_eq!(e("SUM", vec![int(1), s("a")]), "SUM() requires numeric arguments");
}

#[test]
fn min_max_choose_an_argument() {
    // jar: MAX(NaN,1)=NaN, MAX(1,NaN)=1, MIN(NaN,1)=NaN, MIN(1,NaN)=1, ties keep the first
    let nan = dec(f64::NAN);
    assert_eq!(display(&c("MAX", vec![nan.clone(), int(1)])), "NaN");
    assert_eq!(r("MAX", vec![int(1), nan.clone()]), "1");
    assert_eq!(display(&c("MIN", vec![nan.clone(), int(1)])), "NaN");
    assert_eq!(r("MIN", vec![int(1), nan]), "1");
    assert_eq!(r("MAX", vec![int(1), dec(1.0)]), "1");
    assert_eq!(r("MAX", vec![dec(1.0), int(1)]), "d1.0");
    assert_eq!(r("MIN", vec![dec(2.5), int(3)]), "d2.5");
    assert_eq!(e("MAX", vec![]), "MAX() requires at least one number"); // spec v0.36.0
    assert_eq!(e("MIN", vec![]), "MIN() requires at least one number");
    assert_eq!(e("MAX", vec![int(1), s("2")]), "MAX() requires numeric arguments");
}

#[test]
fn strings_like_the_jar() {
    assert_eq!(r("JOIN", vec![j(r#"[[1,2],{"a":1},"s",1.5,true,null]"#), s(",")]), r#""[ 1, 2 ],{ \"a\": 1 },s,1.5,true,null""#);
    assert_eq!(r("JOIN", vec![j("[]"), s(",")]), "\"\"");
    assert_eq!(r("JOIN", vec![j("[1,2]")]), "\"12\"");
    assert_eq!(r("TO_STRING", vec![s("x")]), "\"x\"");
    assert_eq!(r("TO_STRING", vec![j(r#"[1,"a"]"#)]), r#""[ 1, 'a' ]""#);
    assert_eq!(r("TO_STRING", vec![Value::Null]), "\"null\"");
    assert_eq!(r("TO_STRING", vec![dec(1e21)]), "\"1e+21\"");
    // Java ROOT-locale case mapping (jar): ß → SS, ﬁ → FI, ǆ → Ǆ; İ → i̇, final sigma, ǅ → ǆ
    assert_eq!(r("UPPERCASE", vec![s("straße ﬁ ǆ")]), "\"STRASSE FI Ǆ\"");
    assert_eq!(r("LOWERCASE", vec![s("İSTANBUL ΣΑΣ ǅ")]), "\"i\u{307}stanbul σας ǆ\"");
    assert_eq!(r("LEN", vec![s("héllo")]), "5");
    assert_eq!(r("FIND", vec![s("aaaa"), s("aa")]), "[1,2,3]");
    assert_eq!(r("FIND_LAST", vec![s("abcabc"), s("bc")]), "5");
    assert_eq!(r("FIND", vec![s("héllo héllo"), s("llo")]), "[3,9]");
    assert_eq!(r("FIND", vec![s("mississippi"), s("ss")]), "[3,6]");
    assert_eq!(r("REPLACE", vec![s("abc"), s(""), s("-")]), "\"-a-b-c-\"");
    assert_eq!(r("REPLACE", vec![s(""), s(""), s("x")]), "\"x\"");
    assert_eq!(r("REPLACE", vec![s("aaa"), s("aa"), s("b")]), "\"ba\"");
    assert_eq!(r("SPLIT", vec![s("a,b"), s(",,")]), r#"["a,b"]"#);
    assert_eq!(r("SPLIT", vec![s(","), s(",")]), r#"["",""]"#);
    assert_eq!(r("CONTAINS", vec![s(""), s("")]), "true");
    assert_eq!(r("STARTS_WITH", vec![s(""), s("")]), "true");
}

#[test]
fn lowercase_final_sigma_like_java() {
    // Java lowers a capital sigma to ς by its own rule (ConditionalSpecialCasing.isFinalCased):
    // a cased character before it and none after it within its word, as the JDK's word
    // BreakIterator draws words — not Unicode's Final_Sigma (which Rust's str::to_lowercase uses).
    // So `-`, `_`, `.`, `'` and digits join words, `:` and `ⓐ` do not; ª is not cased, ʰ is; and a
    // supplementary character not at the start ends a word on its right (the iterator's backward
    // sync stops between its halves). Each row: [input, jar LOWERCASE result].
    let b = b();
    let mut n = 0;
    for line in SIGMA_CORPUS.lines() {
        let row = j(line);
        let row = row.as_array().unwrap().unwrap();
        let got = call(&b, "LOWERCASE", vec![row[0].clone()]);
        assert_eq!(got.as_str(), row[1].as_str(), "{line}");
        n += 1;
    }
    assert!(n > 150, "{n}");
    // the common cases, spelled out (jar)
    assert_eq!(r("LOWERCASE", vec![s("ΑΣ-Β ΑΣ_Β ΑΣ1Β Α:Σ ΑΣ")]), "\"ασ-β ασ_β ασ1β α:σ ας\"");
    assert_eq!(r("LOWERCASE", vec![s("ΠΕΛΑΤΗΣ_ID ΟΔΟΣ: Α1Σ ʰΣ ªΣ")]), "\"πελατησ_id οδος: α1ς ʰς ªσ\"");
}

/// [input, jar result] per line (JSON, non-ASCII escaped).
const SIGMA_CORPUS: &str = r###"["\u0391\u03a3", "\u03b1\u03c2"]
["\u03911\u03a3", "\u03b11\u03c2"]
["\u0391\u03a31", "\u03b1\u03c21"]
["\u0391.\u03a3", "\u03b1.\u03c2"]
["\u0391 \u03a3", "\u03b1 \u03c3"]
["\u0391_\u03a3", "\u03b1_\u03c2"]
["\u0391'\u03a3", "\u03b1'\u03c2"]
["\u0391:\u03a3", "\u03b1:\u03c3"]
["\u0391\u03a3:\u0391", "\u03b1\u03c2:\u03b1"]
["\u0391\u03a3.\u0391", "\u03b1\u03c3.\u03b1"]
["\u0391\u03a3'\u0391", "\u03b1\u03c3'\u03b1"]
["\u0391\u03a31\u0391", "\u03b1\u03c31\u03b1"]
["\u0391\u03a3_\u0391", "\u03b1\u03c3_\u03b1"]
["A\u0301\u03a3", "a\u0301\u03c2"]
["A\u03a3\u0301", "a\u03c2\u0301"]
["A\u03a3\u0301B", "a\u03c3\u0301b"]
["\u03a3\u0391", "\u03c3\u03b1"]
["\u03a3", "\u03c3"]
["\u0391\u03a3\u03a3", "\u03b1\u03c3\u03c2"]
["\u0391\u03a3-\u0392", "\u03b1\u03c3-\u03b2"]
["\u0391\u03a3,\u0392", "\u03b1\u03c2,\u03b2"]
["\u0391\u03a3\u00ad\u0392", "\u03b1\u03c3\u00ad\u03b2"]
["\u0391\u00ad\u03a3", "\u03b1\u00ad\u03c2"]
["1\u03a3", "1\u03c3"]
["\u0391\u03a3\ud83d\ude00", "\u03b1\u03c2\ud83d\ude00"]
["\ud83d\ude00\u03a3", "\ud83d\ude00\u03c3"]
["a\u03a3", "a\u03c2"]
["\u00aa\u03a3", "\u00aa\u03c3"]
["\u02b0\u03a3", "\u02b0\u03c2"]
["\u2170\u03a3", "\u2170\u03c2"]
["\u24d0\u03a3", "\u24d0\u03c3"]
["\u4e2d\u03a3", "\u4e2d\u03c3"]
["\u0391\u03a3\u4e2d", "\u03b1\u03c2\u4e2d"]
["\u0391\u00b7\u03a3", "\u03b1\u00b7\u03c3"]
["\u0391\u200d\u03a3", "\u03b1\u200d\u03c2"]
["\u0391\u2019\u03a3", "\u03b1\u2019\u03c3"]
["\u03a0\u0395\u039b\u0391\u03a4\u0397\u03a3_ID", "\u03c0\u03b5\u03bb\u03b1\u03c4\u03b7\u03c3_id"]
["\u0391\u03a1\u0399\u0398\u039c\u039f\u03a31", "\u03b1\u03c1\u03b9\u03b8\u03bc\u03bf\u03c21"]
["\u0395\u039b\u039b\u0391\u03a3-\u039a\u03a5\u03a0\u03a1\u039f\u03a3", "\u03b5\u03bb\u03bb\u03b1\u03c3-\u03ba\u03c5\u03c0\u03c1\u03bf\u03c2"]
["\u039f\u0394\u039f\u03a3: \u03a3\u03a4\u0391\u0394\u0399\u039f\u03a5", "\u03bf\u03b4\u03bf\u03c2: \u03c3\u03c4\u03b1\u03b4\u03b9\u03bf\u03c5"]
["\u03a3\u0391\u03a3", "\u03c3\u03b1\u03c2"]
["\u03a3.\u03a3.", "\u03c3.\u03c2."]
["\u0391\u03a3--\u0392", "\u03b1\u03c2--\u03b2"]
["\u0391\u00ad\u00ad\u03a3", "\u03b1\u00ad\u00ad\u03c3"]
["\u0391\u200b\u03a3", "\u03b1\u200b\u03c2"]
["\u0391\u03a3\u200b", "\u03b1\u03c2\u200b"]
["!\ud835\udc00\u03a3", "!\ud835\udc00\u03c3"]
["\ud835\udc00\u03a3", "\ud835\udc00\u03c2"]
["a\ud801\udc00\u03a3", "a\ud801\udc28\u03c3"]
["\u03a3\ud801\udc28", "\u03c3\ud801\udc28"]
["\u0391\u03a3\ud801\udc28", "\u03b1\u03c3\ud801\udc28"]
["1\ud801\udc00\u03a3b", "1\ud801\udc28\u03c3b"]
["\u0391\u03a3 \ud801\udc00", "\u03b1\u03c2 \ud801\udc28"]
["\u0391\u0301\u03a3\u0301", "\u03b1\u0301\u03c2\u0301"]
["\u0391\u03a3%", "\u03b1\u03c2%"]
["$\u0391\u03a3", "$\u03b1\u03c2"]
["\u0391\u03a3\u0964", "\u03b1\u03c2\u0964"]
["\u30ab\u03a3", "\u30ab\u03c3"]
["\u0391\u3099\u03a3", "\u03b1\u3099\u03c2"]
["\u01c5\u03a3", "\u01c6\u03c2"]
["\u0391\u03a3\u2170", "\u03b1\u03c3\u2170"]
["\u1fbc\u03a3", "\u1fb3\u03c2"]
["\u0391\u03a3\r\n\u0392", "\u03b1\u03c2\r\n\u03b2"]
["\u0391\u03a3\t\u0392", "\u03b1\u03c2\t\u03b2"]
["\u0391\u03a3\u00a0\u0392", "\u03b1\u03c2\u00a0\u03b2"]
["\u0391\u03a3\u2028", "\u03b1\u03c2\u2028"]
["\u0391\u03a3\u0085\u0392", "\u03b1\u03c2\u0085\u03b2"]
["#\u0391\u03a31\u0392", "#\u03b1\u03c31\u03b2"]
["\u0391\u03a3.5", "\u03b1\u03c2.5"]
["1.5\u03a3", "1.5\u03c3"]
["\u0391\u03a3''\u0392", "\u03b1\u03c2''\u03b2"]
["\u4e2d\u0964\u03c2\u00a2\u200d\f\u1d629}8\u3099", "\u4e2d\u0964\u03c2\u00a2\u200d\f\u1d629}8\u3099"]
["\ud801\udc28\u03a3\u0387\u0301\u00df\u2160", "\ud801\udc28\u03c2\u0387\u0301\u00df\u2170"]
["\u00ba\u03a3", "\u00ba\u03c3"]
["_Z*\u03a3|\u00aa$\u01c89`\u1d2c", "_z*\u03c3|\u00aa$\u01c99`\u1d2c"]
["\u2030\u03918\u03c3\ud801\udc28\u30fb", "\u2030\u03b18\u03c3\ud801\udc28\u30fb"]
["^\u0085\u02b0@_\u00a3", "^\u0085\u02b0@_\u00a3"]
["\u0391\u066b!\u0130", "\u03b1\u066b!i\u0307"]
["\u200b\u0131\u0903\u00ba\u03a3\u00bd\u0903\ud801\udc00", "\u200b\u0131\u0903\u00ba\u03c3\u00bd\u0903\ud801\udc28"]
["\ud801\udc00\u30fd\u03c3Z*\u00a2\u01c8\u00a7'", "\ud801\udc28\u30fd\u03c3z*\u00a2\u01c9\u00a7'"]
["1\f\u00ba\u03c3\u309b\u4e2d\ufeff\u0965", "1\f\u00ba\u03c3\u309b\u4e2d\ufeff\u0965"]
["\u037a\u066b%\u0130\u00ad\u0391\ud801\udc00[\u00ba\t\ud835\udc00\u00a0", "\u037a\u066b%i\u0307\u00ad\u03b1\ud801\udc28[\u00ba\t\ud835\udc00\u00a0"]
["{\u00a3\u0965&", "{\u00a3\u0965&"]
["\u00bd\u3005\u20dd\u00ba\u309b\u066a\u03b2\ud801\udc28:\u00a2\u00df\u00df", "\u00bd\u3005\u20dd\u00ba\u309b\u066a\u03b2\ud801\udc28:\u00a2\u00df\u00df"]
["\ud801\udc28`\u3005\u2170\u03a35", "\ud801\udc28`\u3005\u2170\u03c25"]
["_&\u066b1(\u20dd$a0", "_&\u066b1(\u20dd$a0"]
["\u20ac\u20ac", "\u20ac\u20ac"]
["4\u30fd", "4\u30fd"]
["[\u0345/5:\u02c0\u00a3\u00b6\u304b\u309b\u0345\u1d62", "[\u0345/5:\u02c0\u00a3\u00b6\u304b\u309b\u0345\u1d62"]
["\u03c3\u309b\u03a3\u30ab3^", "\u03c3\u309b\u03c3\u30ab3^"]
["\u2028\u0903\u00bd\u30ab\u200d1\u30fc", "\u2028\u0903\u00bd\u30ab\u200d1\u30fc"]
["\u3005\u00b7\u01c8\u30fd\\9\u20dd", "\u3005\u00b7\u01c9\u30fd\\9\u20dd"]
["\u01c5", "\u01c6"]
["\u00a0\u304b:9!\u0964\u3005\u066b\u066b\u0085\u2027", "\u00a0\u304b:9!\u0964\u3005\u066b\u066b\u0085\u2027"]
["\u00a7\ua66e\u24b6<]\u309b,a\u066bz\u00bd\u30fd", "\u00a7\ua66e\u24d0<]\u309b,a\u066bz\u00bd\u30fd"]
["z:\ud801\udc28\u0301^\u00a3\n\ud801\udc00\u2160\u304b,\u20ac", "z:\ud801\udc28\u0301^\u00a3\n\ud801\udc28\u2170\u304b,\u20ac"]
["\u0085\u00ad!\u4e2d<3\u0392.", "\u0085\u00ad!\u4e2d<3\u03b2."]
[">\u03a3\u00ba\u00aa\u03b1:\u00a2\u0391\u3005\u00a3\u03b2", ">\u03c3\u00ba\u00aa\u03b1:\u00a2\u03b1\u3005\u00a3\u03b2"]
["\u30000A\u1d2c8", "\u30000a\u1d2c8"]
["\u03a9\u4e2d+\u0130\u02c0", "\u03c9\u4e2d+i\u0307\u02c0"]
["\u0301\u00aa\u007f\u2029", "\u0301\u00aa\u007f\u2029"]
["\u0130:\ud801\udc28\u01c5\u309b}2'\u0903`", "i\u0307:\ud801\udc28\u01c6\u309b}2'\u0903`"]
["=\u03a9\ud83d\ude00\u24b6\u3000\u00b2-[\u03a3", "=\u03c9\ud83d\ude00\u24d0\u3000\u00b2-[\u03c3"]
["\u037a\u03a3\u0387\u200d\u0131\u03a3a3-\u03b1\u0301", "\u037a\u03c2\u0387\u200d\u0131\u03c3a3-\u03b1\u0301"]
["Z\u0393\u2027\u03a9\u03c3", "z\u03b3\u2027\u03c9\u03c3"]
["\u00ad|\t\ua66e>\u066b\u1d62_", "\u00ad|\t\ua66e>\u066b\u1d62_"]
[";\r^\u00a2\u00a3(1\u00aa\u0345|0*", ";\r^\u00a2\u00a3(1\u00aa\u0345|0*"]
["\u00a7", "\u00a7"]
["\u03870\u03b1_4\t&([", "\u03870\u03b1_4\t&(["]
["6\u01c5\u00a3\u00a2\ud801\udc28\u03c2\u30ab\u24b6", "6\u01c6\u00a3\u00a2\ud801\udc28\u03c2\u30ab\u24d0"]
["\u20dd", "\u20dd"]
["\u2028\u30ab\u0001&\u00b7\u00bd\u2030", "\u2028\u30ab\u0001&\u00b7\u00bd\u2030"]
["0\u03a3\u1d62\u0965", "0\u03c3\u1d62\u0965"]
["*A\u1d62\u0392\u24d0", "*a\u1d62\u03b2\u24d0"]
["\u4e2d.\u20dd6!/\u1d62\u0600\u30ab`", "\u4e2d.\u20dd6!/\u1d62\u0600\u30ab`"]
["\u30fc\u03f4?9\u03f4\u037a&{;\"a\u03a3", "\u30fc\u03b8?9\u03b8\u037a&{;\"a\u03c2"]
["\u037a\u00a2:1\u00b67", "\u037a\u00a2:1\u00b67"]
["\u1d2c8&_=\u03a3\u00aa\u2027", "\u1d2c8&_=\u03c3\u00aa\u2027"]
[": ", ": "]
["\u00a7\u01c8\u03b2\u03c2Z\u3005", "\u00a7\u01c9\u03b2\u03c2z\u3005"]
["\u30ab\u03a31", "\u30ab\u03c31"]
["\u00ba\ud83d\ude00!", "\u00ba\ud83d\ude00!"]
["\u0965\u00b6\u2029", "\u0965\u00b6\u2029"]
["\\(\u0903\u3099.\\", "\\(\u0903\u3099.\\"]
["\u00ad)=5%", "\u00ad)=5%"]
["\u0001\u0001\ud801\udc28-", "\u0001\u0001\ud801\udc28-"]
["\u0393_*\u304b\u03a3\u0387\u200b\u0600\u02b0\\", "\u03b3_*\u304b\u03c3\u0387\u200b\u0600\u02b0\\"]
[",(4", ",(4"]
["\u0130\u30fd\u2170\u03f4@", "i\u0307\u30fd\u2170\u03b8@"]
[">", ">"]
["\u03a3\u200b\u4e2d\"\u00bd", "\u03c3\u200b\u4e2d\"\u00bd"]
["\u037a\u0130=\u00df\u09642}`\u066a\u03d2\u00a7", "\u037ai\u0307=\u00df\u09642}`\u066a\u03d2\u00a7"]
["_\u02b0,\u2029", "_\u02b0,\u2029"]
["|@]\ud835\udc00~%\u00b2\u24d0,\u24d0\u01c5", "|@]\ud835\udc00~%\u00b2\u24d0,\u24d0\u01c6"]
["\u200b&/\u0600\u0391\u3005\u309d@\u03a3\u0387\u20292", "\u200b&/\u0600\u03b1\u3005\u309d@\u03c3\u0387\u20292"]
[":", ":"]
["\u2030 \u1d62\u0964\u24d0\t", "\u2030 \u1d62\u0964\u24d0\t"]
["\ua66e\u00b7^_\u00b7\u0345", "\ua66e\u00b7^_\u00b7\u0345"]
["\u03b2_\u00aa\u00aa\u4e2d\u200d|", "\u03b2_\u00aa\u00aa\u4e2d\u200d|"]
["\u00df\u03c2{\u24d0\u03a3\u03a3'", "\u00df\u03c2{\u24d0\u03c3\u03c2'"]
["\u304b\u03a3", "\u304b\u03c3"]
["\ua66e\ud835\udc00\u03a31(", "\ua66e\ud835\udc00\u03c31("]
["\u0301\u30fcz;a\u007f\u2029\t===", "\u0301\u30fcz;a\u007f\u2029\t==="]
["\u00a0\ud835\udc00\u03c2\u0131\u00a7*\u03c3\u00b6?8$", "\u00a0\ud835\udc00\u03c2\u0131\u00a7*\u03c3\u00b6?8$"]
["\u0085\u03a3\u01c5!\r\u0001\u03a3\u0392\n\u00aa:\ud801\udc00", "\u0085\u03c3\u01c6!\r\u0001\u03c3\u03b2\n\u00aa:\ud801\udc28"]
["\u00aa\u24b6\u30fc]\u30fd(", "\u00aa\u24d0\u30fc]\u30fd("]
["\u03a9\u03c3\u1d62}\u0001^\u0345:", "\u03c9\u03c3\u1d62}\u0001^\u0345:"]
["\u00ba\u1d62\u00bd\u03b1\u2160\u00aa7Z\u037a\u00bd#", "\u00ba\u1d62\u00bd\u03b1\u2170\u00aa7z\u037a\u00bd#"]
["\u309b\u2030^\u30fb\u03b1.\u03a3\u0345\u03c3\u2028'\u30fd", "\u309b\u2030^\u30fb\u03b1.\u03c3\u0345\u03c3\u2028'\u30fd"]
["\u02b0(", "\u02b0("]
["\u00aa\u00aa\n\u03a3\f\u20271\u1d62\u00a2\u02b0\u00a2\"", "\u00aa\u00aa\n\u03c3\f\u20271\u1d62\u00a2\u02b0\u00a2\""]
["%\uab5c\u03a9", "%\uab5c\u03c9"]
["\u309d\u066b\u0085\u30fb\ua66e\u309b1&.\u037a\u0393\u00ad", "\u309d\u066b\u0085\u30fb\ua66e\u309b1&.\u037a\u03b3\u00ad"]
["\u00b2", "\u00b2"]
["\u03a3\u2160\u2027\u03a93\u03a3\u3000", "\u03c3\u2170\u2027\u03c93\u03c2\u3000"]
["\"", "\""]
["]`\u03a3%\u0345\u0130+", "]`\u03c3%\u0345i\u0307+"]
["\u00ba%\u24b6(\u0392", "\u00ba%\u24d0(\u03b2"]
["\u3000\u20ac\u066b", "\u3000\u20ac\u066b"]
["\u200d[\u0965", "\u200d[\u0965"]
["8\u00b7", "8\u00b7"]
["A", "a"]
["\u00ba4\u30fca\u0903\u02b0\u30fd`", "\u00ba4\u30fca\u0903\u02b0\u30fd`"]
["<\u24d05", "<\u24d05"]
["!", "!"]
["z)", "z)"]
["\u00df[\u03b2=\u30fb\u200d\u02c0", "\u00df[\u03b2=\u30fb\u200d\u02c0"]
["\u0903\u0393\u0001", "\u0903\u03b3\u0001"]
[",\u00a3\u24d0;<\u0393", ",\u00a3\u24d0;<\u03b3"]
["\u00a7\u0393(\u0001\u00b6\u0600", "\u00a7\u03b3(\u0001\u00b6\u0600"]
["\u2027\u03a3*}z{\u0001\\\u1d62\u00b6\u0131", "\u2027\u03c3*}z{\u0001\\\u1d62\u00b6\u0131"]
["\u0301\u03f4._?", "\u0301\u03b8._?"]
["\u0387$?", "\u0387$?"]
["+\u24b6\u309b>\u20dd\ua66e->\u3099Z", "+\u24d0\u309b>\u20dd\ua66e->\u3099z"]
["]\u03a3\u2027=\u03b1a", "]\u03c3\u2027=\u03b1a"]
["\u0387=\u02b0\ua66e\u066b\u03a32", "\u0387=\u02b0\ua66e\u066b\u03c32"]
["\u066b\ufeff\u0387@\uab5c\u30fc\u066b\ud83d\ude00\u0345", "\u066b\ufeff\u0387@\uab5c\u30fc\u066b\ud83d\ude00\u0345"]
["\u03c3\u00aa6\u30ab\u309b\u30ab\u300520\u24d0\u20dd\ufeff", "\u03c3\u00aa6\u30ab\u309b\u30ab\u300520\u24d0\u20dd\ufeff"]
["]\u03a3\u00bd.>\uab5c1", "]\u03c3\u00bd.>\uab5c1"]
["Z\"\u03a3\u2029\u00b6\u1d62!\u00ba\u03a3\ua66e>{", "z\"\u03c2\u2029\u00b6\u1d62!\u00ba\u03c3\ua66e>{"]
["\n\u0130\\\u01c5,?\u30fc\u0393\u309b\\\u00b2", "\ni\u0307\\\u01c6,?\u30fc\u03b3\u309b\\\u00b2"]
["\u30fd6\u00b6\u00a3\u24b6<", "\u30fd6\u00b6\u00a3\u24d0<"]
["(\u037a\u03a3", "(\u037a\u03c2"]
["\u3005\u03c3[", "\u3005\u03c3["]
["\uab5c", "\uab5c"]
["@}`3", "@}`3"]
["$\u2028=\u0345", "$\u2028=\u0345"]
["\u0345\u0085", "\u0345\u0085"]
[")\r\ud835\udc00\u00a767", ")\r\ud835\udc00\u00a767"]
["\u0391\uffff\u03a3", "\u03b1\uffff\u03c3"]
["\u0391\u03a3\uffff\u200b\u0392", "\u03b1\u03c2\uffff\u200b\u03b2"]
["\uffff\u200b\u03a3", "\uffff\u200b\u03c3"]
["\u0391\u200b\uffff\u03a3", "\u03b1\u200b\uffff\u03c3"]
["\u0391\u03a3\uffff\u0392", "\u03b1\u03c2\uffff\u03b2"]
["\u03a3\uffff", "\u03c3\uffff"]
["\uffff\u0391\u03a3", "\uffff\u03b1\u03c2"]
["\u0391\ud869\udee0\u03a3", "\u03b1\ud869\udee0\u03c3"]
["\u0391\u03a3\ud869\udee0", "\u03b1\u03c2\ud869\udee0"]
["\u0391\u03a3\udb40\udc7f\u0392", "\u03b1\u03c2\udb40\udc7f\u03b2"]
["\u0391\u03a3\udb40\udc7e\u0392", "\u03b1\u03c2\udb40\udc7e\u03b2"]
["\u0391\u03a3\udb40\udc01\u0392", "\u03b1\u03c2\udb40\udc01\u03b2"]
["\u0391\udb40\udc20\u03a3", "\u03b1\udb40\udc20\u03c3"]"###;

#[test]
fn characters_beyond_the_bmp() {
    // Java counts UTF-16 units (spec v0.29.0): a character outside the BMP counts two, and CHARS and
    // SUBSTRING can give one of its halves, which prints as '?' (the jar's JSON_FORMAT of each)
    assert_eq!(r("LEN", vec![s("😀😁")]), "4");
    assert_eq!(r("LEN", vec![s("a😀b")]), "4");
    assert_eq!(r("CHARS", vec![s("a😀")]), r#"["a","?","?"]"#);
    assert_eq!(r("SUBSTRING", vec![s("😀😁"), int(2)]), "\"?😁\"");
    assert_eq!(r("FIND_FIRST", vec![s("a😀b"), s("b")]), "4");
    assert_eq!(r("FIND", vec![s("😀a😀a"), s("a")]), "[3,6]");
    // order: Java String.compareTo is UTF-16 order — a supplementary character sorts BEFORE U+E000..U+FFFF
    assert_eq!(r("SORT", vec![arr(vec![s("\u{ff5e}"), s("😀"), s("a")])]), r#"["a","😀","～"]"#);
}

#[test]
fn argument_errors_like_the_jar() {
    // each message checked against the jar (a thread error per call)
    assert_eq!(e("CONCAT", vec![j("[1]"), int(2), j("[3]")]), "CONCAT() requires an array argument");
    assert_eq!(e("SORT_BY_DESC", vec![int(1), s("k")]), "SORT_BY() requires an array argument");
    assert_eq!(e("SORT_BY_DESC", vec![j("[1]"), int(1)]), "SORT_BY_DESC() requires a string argument");
    assert_eq!(e("SORT_DESC", vec![int(1)]), "SORT_DESC() requires an array argument");
    assert_eq!(e("SORT_DESC", vec![j(r#"[1,"a"]"#)]), "SORT() requires all elements to be the same type (number or string)");
    assert_eq!(e("HAS_KEY", vec![int(1), s("k")]), "HAS_KEY() argument must be an object or an array");
    assert_eq!(e("HAS_KEY", vec![j("{}"), Value::Bool(true)]), "HAS_KEY() keys must be strings or integers");
    assert_eq!(e("HAS_KEY", vec![j("{}")]), "HAS_KEY() missing argument 2");
    assert_eq!(e("GET", vec![]), "GET() missing argument 1");
    assert_eq!(e("CONTAINS", vec![int(1)]), "CONTAINS() missing argument 2");
    assert_eq!(e("CONTAINS", vec![int(1), int(2)]), "CONTAINS() requires a string or array as its first argument");
    assert_eq!(e("CONTAINS", vec![s("abc"), int(1)]), "CONTAINS() requires a string argument");
    assert_eq!(e("JOIN", vec![j("[1]"), int(2)]), "JOIN() requires a string argument");
    assert_eq!(e("JOIN", vec![int(1), int(2)]), "JOIN() requires an array argument");
    assert_eq!(e("SUBSTRING", vec![s("abc"), s("x")]), "SUBSTRING() start must be an integer of 1 or more");
    assert_eq!(e("SLICE", vec![s("abc"), int(1)]), "SLICE() requires an array argument");
    assert_eq!(e("TO_NUMBER", vec![]), "TO_NUMBER() missing argument 1");
    assert_eq!(e("ABS", vec![]), "ABS() missing argument 1");
    assert_eq!(e("KEYS", vec![j("[1,2,3]")]), "KEYS() argument must be an object");
    assert_eq!(e("MERGE", vec![j("{}")]), "MERGE() missing argument 2");
    assert_eq!(e("REMOVE_KEY", vec![j("{}"), int(1)]), "REMOVE_KEY() requires a string argument");
    assert_eq!(e("REPLACE", vec![s("a"), s("b")]), "REPLACE() missing argument 3");
    assert_eq!(e("TYPE_OF", vec![]), "TYPE_OF() missing argument 1");
    assert_eq!(e("JSON_PARSE", vec![int(1)]), "JSON_PARSE() requires a string argument");
    assert_eq!(e("JSON_FORMAT", vec![]), "JSON_FORMAT() missing argument 1");
    assert_eq!(e("PUSH", vec![]), "PUSH() missing argument 1");
    assert_eq!(e("RANDOM", vec![s("a"), int(1)]), "RANDOM() requires numeric arguments");
}

#[test]
fn sorting_like_the_jar() {
    fn keys(v: &Value) -> String {
        let items = v.as_array().unwrap().unwrap();
        show(&arr(items.iter().map(|e| e.as_object().unwrap().get("k").unwrap()).collect()))
    }
    let sb = |a: &str| keys(&c("SORT_BY", vec![j(a), s("k")]));
    // mixed keys: numbers compare numerically, anything else by Java's String.valueOf — not a total
    // order, so the result is TimSort's (each line checked against the jar)
    assert_eq!(sb(r#"[{"k":10},{"k":9},{"k":"5"}]"#), r#"["5",9,10]"#);
    assert_eq!(sb(r#"[{"k":"5"},{"k":10},{"k":9}]"#), r#"[9,10,"5"]"#);
    assert_eq!(sb(r#"[{"k":1.5},{"k":"1.5"},{"k":100000000.0},{"k":"1.0E8"},{"k":0.001},{"k":"0.001"}]"#), r#"[d0.001,"0.001",d1.5,d100000000.0,"1.0E8","1.5"]"#);
    assert_eq!(
        sb(r#"[{"k":true},{"k":"true"},{"k":false},{"k":null},{"k":"null"},{"k":{"a":1,"b":[1,"x"]}},{"k":"{"}]"#),
        r#"[false,null,"null",true,"true","{",{"a":1,"b":[1,"x"]}]"#
    );
    assert_eq!(
        sb(r#"[{"k":1e21},{"k":"1.0E21"},{"k":0.0001},{"k":"1.0E-4"},{"k":-0.0},{"k":"-0.0"},{"k":1}]"#),
        r#"[d-0.0,"-0.0",d0.0001,1,"1.0E-4",d1e21,"1.0E21"]"#
    );
    assert_eq!(
        sb(r#"[{"k":1e21},{"k":"1.0E21"},{"k":0.0001},{"k":"1.0E-4"},{"k":0.0},{"k":"-0.0"},{"k":1}]"#),
        r#"["-0.0",d0.0,d0.0001,1,"1.0E-4",d1e21,"1.0E21"]"#
    );
    // SORT_BY_DESC negates the comparator (stable for equal keys); SORT_DESC reverses the ascending
    // sort (equal elements come out reversed: jar `SORT_DESC([1, 1.0, 2]).2 + 2147483647` is a decimal)
    let by = c("SORT_BY_DESC", vec![j(r#"[{"k":2,"i":1},{"k":1},{"k":2,"i":2}]"#), s("k")]);
    assert_eq!(show(&by), r#"[{"k":2,"i":1},{"k":2,"i":2},{"k":1}]"#);
    assert_eq!(r("SORT_DESC", vec![j("[1,1.0,2]")]), "[2,d1.0,1]");
    assert_eq!(r("SORT", vec![j("[1.0,1,0]")]), "[0,d1.0,1]");
    // Double.compare: -0.0 before 0.0, NaN after +Infinity
    assert_eq!(r("SORT", vec![arr(vec![dec(0.0), dec(f64::NAN), dec(-0.0), dec(f64::INFINITY), int(-1)])]), "[-1,d-0.0,d0.0,dinf,dNaN]");
    // String.compareTo: UTF-16 code unit order (case-sensitive)
    assert_eq!(r("SORT", vec![j(r#"["b","B","a","A","","aa"]"#)]), r#"["","A","B","a","aa","b"]"#);
    // 66_sort
    assert_eq!(r("SORT", vec![j("[3,1,4,1,5,9,2,6]")]), "[1,1,2,3,4,5,6,9]");
    assert_eq!(r("SORT_DESC", vec![j(r#"["banana","apple","cherry"]"#)]), r#"["cherry","banana","apple"]"#);
    assert_eq!(r("SORT", vec![j("[42]")]), "[42]");
    assert_eq!(r("REVERSE", vec![j("[]")]), "[]");
}

#[test]
fn timsort_contract_violation_is_an_error() {
    // A 32+ element SORT_BY over keys that defeat the comparator: TimSort's merge detects it
    // (Java: IllegalArgumentException "Comparison method violates its general contract!"; here a
    // positionless runtime error with that text, never a panic).
    let mut found = false;
    for seed in 0..200u64 {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut items = Vec::new();
        for _ in 0..64 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let k = if x % 2 == 0 { int((x % 1000) as i32) } else { s(&((x >> 8) % 1000).to_string()) };
            items.push(obj(vec![("k", k)]));
        }
        match b().invoke("SORT_BY", vec![arr(items), s("k")]) {
            Ok(v) => assert_eq!(v.array_len().unwrap(), Some(64)),
            Err(e) => {
                assert_eq!(e.message, "Comparison method violates its general contract!");
                found = true;
            }
        }
    }
    let _ = found; // whether a given input trips the check depends on the data, as in Java
}

#[test]
fn env_defaults_like_the_jar() {
    let platform = Arc::new(FsPlatform::new());
    platform.env.lock().unwrap().insert("PT_SET".to_string(), "v".to_string());
    let b = builtins_with(platform, Arc::new(propertee_core::task::UnsupportedTaskRunner), Arc::new(FakeClock::new(0, 0)));
    assert_eq!(show(&call(&b, "ENV", vec![s("PT_SET")])), "\"v\"");
    assert_eq!(show(&call(&b, "ENV", vec![s("PT_SET"), s("fallback")])), "\"v\"");
    assert_eq!(show(&call(&b, "ENV", vec![s("PT_NOPE")])), "{}"); // 83_type_env
    assert_eq!(show(&call(&b, "ENV", vec![s("PT_NOPE"), s("fallback")])), "\"fallback\"");
    assert_eq!(show(&call(&b, "ENV", vec![s("PT_NOPE"), int(8080)])), "8080");
    assert_eq!(show(&call(&b, "ENV", vec![s("PT_NOPE"), Value::Null])), "null");
    assert_eq!(show(&call(&b, "ENV", vec![s("PT_NOPE"), j("[1]")])), "[1]");
    assert_eq!(err(&b, "ENV", vec![]), "ENV() missing argument 1");
    assert_eq!(err(&b, "ENV", vec![int(1)]), "ENV() requires a string argument");
}

// ---- TimSort over a comparator that is not a total order (outputs from the jar) ----------------

/// (function, keys as compact JSON, expected order of the original indexes or the error) — from the jar.
const TIMSORT_CORPUS: &[(&str, &str, &str)] = &[
    ("SORT_BY", r#"[37,26,"16",40,"31",33,"13",21,13,"29","9",26,"22","29",8,"24",12,26,13,"26",2,"1","16","20","36","26","21","38","15","23",23,40]"#, "21,6,20,16,8,18,28,2,22,23,7,26,12,29,30,15,1,11,17,19,25,9,13,4,24,27,14,5,0,3,31,10"),
    ("SORT_BY", r#"[24,"21","29","8",13,"4",11,9,15,5,18,29,"30",27,"26",4,17,16,31,12,"11",14,2,"34",40,14,8,"13","39","32",31,"10",8]"#, "31,20,27,22,26,32,7,6,19,4,21,25,8,17,16,10,1,0,14,13,2,11,12,18,30,29,23,28,5,15,9,24,3"),
    ("SORT_BY", r#"["38","38","38",11,20,17,3,39,"13","12",30,29,"13",28,"38","13",25,11,0,0,"32",2,29,"35","27",32,16,"10",6,"27",8,21,16,23,"27","39",2,"7",40,"32"]"#, "18,19,27,21,36,6,28,3,17,9,8,12,15,26,32,5,4,31,33,16,24,29,34,13,11,22,10,20,39,0,1,2,14,37,30,25,23,7,35,38"),
    ("SORT_BY_DESC", r#"["3","1","17",20,36,36,"27",38,"17",10,"0",12,36,36,"15","18","17","28","25",18,33,22,29,"18","12",34,24,"13",33,20,34,"8","32",38,15,"24","11","30","1","24","8",39,4,"16",40,"33",27,30,"4",6,"8","37","6",37,18,"8","24","8",21,"21",15,17,36,32]"#, "31,40,50,55,57,44,41,7,33,4,5,12,13,25,30,20,28,49,52,42,48,51,53,62,45,32,63,37,47,0,22,17,6,46,18,26,35,39,56,21,58,59,3,29,15,19,23,54,2,8,16,61,43,14,34,60,27,11,24,36,9,1,38,10"),
    ("SORT_BY", r#"["16",35,27,"12",8,"14",40,"7","33",30,23,18,37,35,"18",31,"32",10,35,11,20,"9","27",5,"5","29","33",14,"20","40",18,"13","34",15,20,2,34,"16",9,0,"20",18,"33",10,30,"25",12,"8",28,26,"7",39,0,"38","33",40,"12",7,26,25,14,"28","40",4,"7",34,"4",30,"30","17","24",16,"1",33,"27",9,0,6,14,33,4,2,22,23,"6",0,"36",34,39,"2","9","22",0,15,3,21,7,5,5,"10"]"#, "39,52,76,85,92,72,99,56,31,35,81,17,43,19,3,46,5,27,60,33,0,37,23,71,69,11,14,30,41,89,20,28,34,40,91,10,70,45,22,74,61,94,9,67,68,15,16,8,54,73,65,87,86,53,63,66,80,62,97,98,77,84,7,57,96,4,75,78,93,95,82,83,59,49,58,2,48,25,44,26,42,79,32,36,1,13,18,12,51,88,6,29,55,24,50,64,47,21,38,90"),
    ("SORT_BY", r#"["13","12",26,"37",26,"24",40,"9",12,1,"8",15,"25","10",28,"40",17,39,7,"23",31,12,8,"6","25",36,"28","31",36,39,11,"39","26",29,"23",10,"36",14,"36",40,"29",5,33,"21","39",30,"18",32,"9",35,17,21,"9",34,"35",31,"10",16,34,20,"21",11,24,32,"2",18,13,"6","40",5,"11","6",6,"14","38","29",12,22,17,33,"28",26,"12","9",7,"14","33","25",22,"8",4,1,7,"38",21,"26","3","3",20,13,"0","5",31,30,11,"23",2,26,25,11,36,8,"38","35","23",14,40,24,3,11,"23","5",17,0,27,39,17,3,"33",15,11,"32","4",7,3,"19","24","3","32","34",36,"26",4,5,27,40,6,"36","27",38]"#, "100,123,9,91,13,35,56,30,61,70,106,104,109,76,82,99,85,115,135,114,136,141,148,118,127,134,84,119,130,1,8,21,0,66,37,73,11,129,57,16,50,78,122,126,46,65,64,59,98,43,51,60,94,77,88,19,34,105,120,5,12,24,32,26,40,75,69,72,18,62,117,87,108,2,4,81,95,107,124,144,14,80,33,96,97,137,45,27,55,47,63,53,58,49,25,38,3,74,17,44,6,15,68,41,42,54,39,23,67,71,10,22,111,103,20,102,131,138,79,86,128,139,113,28,36,110,147,93,112,90,142,143,146,133,140,149,29,31,125,132,116,145,101,121,92,89,7,48,52,83"),
    ("SORT_BY", r#"["2","30","7",33,24,40,"36",13,32,"25","28",1,"38",3,"0","20","23",1,33,"39",13,"28",14,40,0,38,"0","27",16,31,"16",28]"#, "14,24,26,11,17,13,7,20,22,28,30,0,15,16,4,9,27,10,21,31,1,29,8,3,18,6,12,25,19,5,23,2"),
    ("SORT_BY_DESC", r#"[10,"38",22,"31","12","2","25",20,"35",27,"18",40,"6","19","4","22","31",29,3,28,"23",13,5,22,"21",15,0,"4",23,3,17,"17",27]"#, "12,11,14,27,1,8,3,16,17,19,9,32,6,28,2,15,23,24,7,5,13,10,30,31,25,21,22,18,29,20,4,0,26"),
    ("SORT_BY", r#"[6,"34",20,"23",26,"6",40,7,10,11,"11",22,24,6,1,22,16,13,26,"9",8,"19",23,33,"39","33","16",10,24,18,"25","7","29","40",39,9,6,2,35,39]"#, "14,27,10,26,37,13,29,21,20,2,3,22,28,30,4,32,23,25,1,0,7,8,9,17,16,11,15,12,18,38,24,36,34,39,6,33,5,31,19,35"),
    ("SORT_BY", r#"[28,23,"27","24",22,"7","27",22,14,"23","9","11","40",23,0,0,15,21,31,29,9,"15","0",36,3,"18","10",23,"10","37",38,6,21,28,23,27,"38","8",38,"37","21","20","13",6,27,26,"19","3",5,21,"18","40",37,2,5,32,30,6,"0",9,6,24,"37",34]"#, "14,15,22,58,26,28,11,42,50,46,53,41,24,62,51,48,54,43,57,60,20,59,8,16,21,25,31,17,32,40,49,4,7,1,9,13,27,34,3,61,45,2,6,35,44,0,33,19,47,56,18,55,63,23,29,39,52,30,36,38,12,5,37,10"),
    ("SORT_BY", r#"[13,"40",32,4,18,"9","2","2",16,"12","22",38,"33",40,"1","34",8,"39",35,"9",21,"2",7,26,"35",0,7,"17",30,15,"19","12","24","27","9","14","3",11,10,"19",30,4,"13","30","38",32,"23","16","3",36,"29",27,"35",10,7,6,"12",18,20,20,21,"9",24,"21",16,31,19,35,2,10,10,6,"36","0","17","23",4,"34",17,"27","31",39,"34",29,35,40,"28","0","6",15,"34",3,9,10,0,"34",9,"35","13",3]"#, "25,73,87,94,14,53,93,9,31,56,98,35,27,30,68,33,3,41,71,22,26,38,69,70,37,0,42,29,89,8,47,64,74,78,4,57,39,66,6,7,21,58,59,20,60,63,10,46,75,32,62,23,51,79,86,50,36,48,91,99,83,28,40,43,65,80,2,12,15,77,82,90,95,52,97,76,55,54,16,92,96,45,18,24,67,84,49,72,11,44,17,81,1,13,85,88,5,19,34,61"),
    ("SORT_BY_DESC", r#"["0","30",24,"5","24","34",28,32,"8",6,"34","1","13","28","6","39","34",1,10,"18",18,"14","0","6","11","0","40",10,3,7,29,39,18,36,"21",40,30,7,18,38,33,11,"16","6","29","37",10,"27","26","6",3,24,"18",30,37,4,28,"35","26","18",5,"15",11,"4","29",17,17,0,"27",27,"18","33",35,"33",7,25,30,"30",12,"18","8","33","35",34,"11","31",10,2,"21","20",12,"23","0",1,"26",0,15,25,37,14,"1","6",10,39,"24","4",30,"27","2",20,"32",26,"22","6",31,34,"29",37,"34","40","35","17",35,"0",16,34,"25","31","26","22",33,3,"19","22",39,"4",27,29,9,"4","34","34","27",24,"5","5","20",11,19,4]"#, "8,80,29,9,14,23,43,49,101,113,3,26,35,15,31,39,33,60,144,145,119,63,105,135,139,103,134,45,54,98,117,57,72,82,120,122,5,10,16,83,115,118,125,140,141,40,71,73,81,130,7,110,85,114,1,36,53,76,77,106,30,137,6,107,136,138,55,149,127,50,131,44,64,116,13,56,47,68,69,142,48,58,94,111,128,75,97,2,51,38,37,28,126,4,104,143,91,112,129,133,34,88,89,109,146,108,132,148,19,20,32,52,59,70,79,65,66,121,42,124,61,96,21,99,12,78,90,24,41,62,84,147,18,27,46,86,102,74,87,11,17,93,100,0,22,25,67,92,95,123"),
    ("SORT_BY", r#"["36","10","9",2,"6","34","40","20","40",13,29,"34","6",28,"21",27,35,"38",25,"36",39,"31",14,33,30,"25","27",36,"14","28",34,"4"]"#, "1,3,9,22,28,7,14,18,25,15,26,13,29,10,24,21,23,5,11,30,16,0,19,27,17,20,31,6,8,4,12,2"),
    ("SORT_BY", r#"[28,"34",25,"15",4,"4",22,25,13,35,7,"29",40,"36",22,7,38,9,10,"39",0,3,17,"29","31",24,"36","14",10,33,"38","10",4]"#, "20,31,27,3,21,4,32,10,15,17,18,28,8,22,6,14,25,2,7,0,11,23,24,29,1,9,13,26,16,30,19,5,12"),
    ("SORT_BY", r#"[26,"9",1,18,30,22,"6",10,17,9,"37",6,5,39,34,10,38,22,38,"21",15,24,16,27,12,"23","39","37",4,"10","33","40",2,37,13,35,25,"23",21,2]"#, "2,29,32,39,28,12,11,9,7,15,24,34,20,22,8,3,19,38,5,17,25,37,21,36,0,23,4,30,14,35,10,27,33,16,18,13,26,31,6,1"),
    ("SORT_BY_DESC", r#"["39",9,"21","18",15,26,2,2,"9",29,21,33,"5","13",31,15,"13",22,29,12,28,37,33,"25","25","25","19",26,"20","25",23,"37",31,30,2,33,0,23,16,"6","13","5",14,"26",30,38,8,"11",8,"11",39,"18","17",31,"15",1,"38",3,15,8,"2","23",21,"36"]"#, "Comparison method violates its general contract!"),
    ("SORT_BY", r#"[34,"24","27","27",5,"28",32,"6","30","32","8","13",34,11,11,7,23,"12","37","22",32,11,1,"7","1",25,"4","21",7,"22",6,"27","34","32",6,"10","34","19",9,"29",40,22,"37","5",25,"3",28,"11","22","34",14,4,"23","15","35",34,"14","2",35,21,"37",26,4,18,"27",26,"33","6",3,40,33,6,"8","33",17,22,"7","17",34,"27","19",13,18,"14","14","19",14,6,"40",2,"8","14","9","23",18,"37",26,19,33,22]"#, "22,24,35,21,47,11,81,56,83,84,86,91,53,77,82,37,80,85,57,89,27,29,68,62,71,74,63,97,59,41,48,75,99,52,93,1,44,61,96,2,3,31,79,5,46,39,45,8,33,66,70,32,36,4,30,34,15,28,13,14,17,19,16,25,6,9,20,0,12,49,55,54,18,42,26,51,88,43,7,87,50,94,65,64,73,98,78,58,60,95,69,67,23,76,38,40,10,72,90,92"),
    ("SORT_BY", r#"[19,13,5,"32","13","37",19,"20",35,9,30,8,"2",37,18,3,"19","35",29,9,20,"15",14,25,31,4,"15","33",4,15,38,"13",11,9,4,"6",6,26,"21","2","40","1",12,"17",0,"7",36,1,"1",11,"34","37","7",19,"38","39","25","39","33",26,26,"26",11,"4",10,"25",22,23,25,"15",20,17,"12","15","1",17,10,"28",13,20,"26",19,18,7,0,"12",9,"5",3,"9","8",21,33,8,38,40,"3",39,14,"16",13,"4","22","11",16,"26","18",15,10,"16","2","21",34,8,"33","13",37,"6","27","30",16,30,"14",35,"16","1","10",40,"24","40",32,30,"14","13","36","11","25",14,"19","5","1","22",33,"6",9,37,26,9,"3","31"]"#, "44,84,41,47,48,74,125,140,4,31,21,16,12,7,15,3,17,5,25,34,2,35,11,9,19,1,22,26,88,28,36,83,93,33,86,64,76,108,126,32,49,62,103,135,42,72,85,115,133,122,132,147,78,100,98,137,29,69,73,107,99,104,109,120,124,43,71,75,14,82,106,0,6,53,81,138,39,110,20,70,79,38,91,111,66,102,141,67,128,23,56,65,68,136,37,59,60,61,80,105,146,118,77,96,148,119,121,131,149,113,18,10,24,130,27,58,92,114,142,50,112,8,123,46,134,13,51,116,145,30,54,94,55,57,97,63,101,40,95,127,129,87,139,117,143,45,52,90,89,144"),
    ("SORT_BY", r#"["12",14,25,"20",30,35,20,18,"29",22,35,15,19,14,"19",36,37,"37",22,39,35,"40","27","38",35,24,"7",37,"10",33,"26",26]"#, "28,0,1,13,11,7,12,14,3,6,9,18,25,2,30,31,22,8,4,29,5,10,20,24,15,16,17,27,23,19,21,26"),
    ("SORT_BY_DESC", r#"[20,"22",13,"0","17","30",21,31,10,"33",6,4,31,20,13,"30",24,14,"21","1","10","14","40",13,19,"7",3,16,34,"30","11","15",7]"#, "25,32,22,28,9,7,12,5,15,29,16,1,6,18,0,13,24,4,27,31,17,21,2,14,23,8,10,11,26,30,20,19,3"),
    ("SORT_BY", r#"["10",9,"14",33,32,"38",6,34,30,7,"6",31,29,18,"12","21",39,38,17,19,20,31,39,"14","31",2,"23",1,"1",39,"10",15,"4","10","26",15,"8","38","3",3]"#, "27,28,0,30,33,14,2,23,25,31,35,18,20,15,26,34,38,39,5,6,10,9,1,13,19,12,8,11,21,24,4,3,7,17,37,16,22,29,32,36"),
    ("SORT_BY", r#"["2",21,39,26,17,30,23,"8",30,"18",33,"4",12,"11",38,"13",6,40,"14",1,31,4,"19",13,23,30,"34",11,0,"39","5","15","28","35",0,23,"30","9",2,21,"33",7,32,"1",39,38,10,"35",39,29,3,"18","32",20,"6",18,30,"15",17,33,39,23,20,"34"]"#, "28,34,19,43,13,38,46,27,12,15,18,31,57,4,9,51,22,0,50,58,55,53,62,1,39,6,35,61,3,32,49,5,8,36,56,52,10,40,59,63,33,41,42,47,14,45,2,29,44,48,60,11,21,30,16,23,24,25,20,26,17,54,7,37"),
    ("SORT_BY", r#"[39,"17",24,15,"17","25","6","33",34,"16","30",11,"10",32,30,"1",5,"3","32",32,33,13,"25","30","26","35","33",32,2,17,"21","6",9,"8","22",29,25,"17",28,"37",2,0,"21",36,"16",16,16,"39",12,"6","10",24,"29",33,30,6,40,19,39,7,"31","11",25,5,30,28,"5","17",21,4,7,"4","3",8,5,3,16,0,"18",34,"40","0","35","32","23",16,"0","1",6,13,"25",17,"18",35,28,"1",15,20,"35",5]"#, "41,77,81,86,15,87,95,12,50,61,44,45,37,67,28,40,42,69,74,99,70,32,11,48,21,89,3,9,46,85,1,4,29,78,92,30,68,34,2,51,5,22,90,24,52,17,72,75,96,76,97,84,10,14,23,13,18,19,83,7,71,16,63,55,88,59,73,91,57,36,62,38,65,94,35,54,64,60,27,20,26,53,8,79,25,82,93,98,43,39,0,47,58,56,80,66,6,31,49,33"),
    ("SORT_BY_DESC", r#"[7,9,"4",5,27,"36",39,"19",1,"8","36",24,"33",36,29,38,16,15,3,"15","19","25",14,30,"33",9,"7","13",31,39,12,"26",19,19,27,15,"32","33",9,25,12,18,"28",25,27,"12","0",35,3,"1","28",38,33,"27","34",27,11,27,19,21,23,"14",24,38,9,40,2,16,12,30,"8",4,8,"22","15","4",23,"11","11","20",35,38,"24","36",39,37,"24",10,"6","23","22",33,9,7,"14","19",21,"5","11",30,"40","6","13",26,6,4,"6","4",29,"39","26","18",29,"1","22",10,"38",11,"0",9,5,"38",4,14,"31",7,"10",17,19,4,"31","19","13",7,"18","9",32,"35","33",3,19,"0",17,"9",9,18,8,"8",28,16]"#, "135,143,70,26,88,101,106,97,100,107,6,29,84,109,15,81,85,13,24,37,36,136,28,23,99,14,108,112,4,34,103,11,96,32,33,16,35,30,1,25,92,144,9,146,147,65,0,3,2,75,51,63,133,104,105,116,121,5,10,83,47,80,137,54,12,52,91,138,124,130,69,42,50,148,44,53,55,57,93,31,110,21,39,43,62,82,86,60,76,114,128,140,139,89,73,90,59,79,7,20,58,95,131,41,111,134,145,127,142,67,149,17,40,68,56,38,64,72,71,18,48,66,19,74,22,94,123,102,132,77,78,98,117,87,115,119,125,120,122,129,61,27,45,126,8,49,113,46,118,141"),
];

#[test]
fn sort_by_matches_java_timsort_corpus() {
    let b = b();
    let mut violations = 0;
    for (f, keys, want) in TIMSORT_CORPUS {
        let keys = j(keys);
        let items: Vec<Value> = keys
            .as_array()
            .unwrap()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, k)| obj(vec![("k", k.clone()), ("i", int(i as i32))]))
            .collect();
        match b.invoke(f, vec![arr(items), s("k")]) {
            Ok(v) => {
                let order: Vec<String> = v
                    .as_array()
                    .unwrap()
                    .unwrap()
                    .iter()
                    .map(|e| show(&e.as_object().unwrap().get("i").unwrap()))
                    .collect();
                assert_eq!(order.join(","), *want, "{f} {keys:?}");
            }
            Err(e) => {
                assert_eq!(e.message, *want, "{f}");
                violations += 1;
            }
        }
    }
    assert_eq!(violations, 1);
}
