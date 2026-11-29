//! The JSON builtins: Java `BuiltinsTest` (`jsonFormatRejectsNonFinite`, the JSON_PARSE cases of
//! `objectAndJsonExtended`), `TeeFormatTest` (`jsonHasNoNonFiniteNumbers`,
//! `firstNonFiniteNamesThePath`), `FileIoErrorTest`'s READ_JSON_FILE case and
//! `FacadeHttpBuiltinTest.bodyJsonCannotHoldIsARuntimeErrorAndNothingIsSent`.
//!
//! JSON has no Infinity, -Infinity or NaN (spec v0.32.0). Since spec v0.36.0 arithmetic cannot
//! make such a number and a host cannot pass one in; a script reaches the writers' refusal only
//! with a decimal literal past the double range, which both runtimes read as Infinity (Java's
//! `DecimalAtom`). The values here are built through the Rust API. The expected texts are
//! Java's — its tests named above, and the fixtures `155_error_json_nonfinite` and
//! `156_error_write_json_nonfinite` of propertee2-java 0.41.0–0.44.0, which a script could still
//! run then (they were removed in 0.45.0) — and each is what the 0.47.0 jar's own classes give
//! for the same value (`Builtins.invokeRaw`, `TeeFormat.json`, `TeeFormat.firstNonFinite`).

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::http::{build_request, try_build_request};
use propertee_core::value::format::{self, first_non_finite, try_json, NonFinite, NotJson};
use propertee_core::value::Value;
use std::sync::Arc;
use support::*;

const INF: f64 = f64::INFINITY;
const NAN: f64 = f64::NAN;

fn found(path: &str, number: &str) -> Option<NonFinite> {
    Some(NonFinite { path: path.to_string(), number: number.to_string() })
}

// ---- TeeFormatTest --------------------------------------------------------------------------------

#[test]
fn json_has_no_non_finite_numbers() {
    assert_eq!(format::json(&arr(vec![int(1), dec(INF)])).unwrap_err().message, "JSON cannot represent Infinity");
    assert_eq!(format::json(&obj(vec![("a", dec(NAN))])).unwrap_err().message, "JSON cannot represent NaN");
    assert_eq!(format::json(&dec(-INF)).unwrap_err().message, "JSON cannot represent -Infinity");
    // Java's NotJsonException, kept apart from an error
    assert!(matches!(try_json(&arr(vec![int(1), dec(INF)])), Ok(Err(NotJson(d))) if d == INF));
    assert!(matches!(try_json(&obj(vec![("a", dec(NAN))])), Ok(Err(NotJson(d))) if d.is_nan()));
    assert_eq!(try_json(&arr(vec![dec(-INF), dec(NAN)])), Ok(Err(NotJson(-INF)))); // the first one
    assert_eq!(NotJson(-INF).to_string(), "JSON cannot represent -Infinity");
    assert_eq!(try_json(&arr(vec![dec(f64::MAX), dec(-0.0)])), Ok(Ok("[1.7976931348623157e+308,0]".to_string())));
    // display is unchanged
    assert_eq!(display(&dec(INF)), "Infinity");
    assert_eq!(display(&arr(vec![dec(INF), dec(-INF), dec(NAN)])), "[ Infinity, -Infinity, NaN ]");
}

#[test]
fn first_non_finite_names_the_path() {
    let at = |v: &Value, name: &str| first_non_finite(v, name).unwrap();
    assert_eq!(at(&obj(vec![("a", arr(vec![int(1), dec(2.5), s("Infinity")]))]), "value"), None);
    assert_eq!(at(&dec(INF), "value"), found("value", "Infinity"));
    let rows = obj(vec![("rows", arr(vec![obj(vec![("rate", dec(0.5))]), obj(vec![("rate", dec(-INF))])]))]);
    assert_eq!(at(&rows, "body"), found("body.rows.2.rate", "-Infinity"));
    // the first in the order JSON is written
    assert_eq!(at(&arr(vec![dec(NAN), dec(INF)]), "v"), found("v.1", "NaN"));
    // a key that is not a plain name is quoted as JSON writes a string
    let path = |key: &str| at(&obj(vec![(key, dec(INF))]), "v").unwrap().path;
    assert_eq!(path("2"), "v.\"2\"");
    assert_eq!(path("a\"b"), "v.\"a\\\"b\"");
    assert_eq!(path(""), "v.\"\"");
    assert_eq!(path("_x9"), "v._x9");
    assert_eq!(path("합계"), "v.\"합계\"");
    assert_eq!(path("a\nb\u{1}"), "v.\"a\\nb\\u0001\"");
    assert_eq!(path("x-1"), "v.\"x-1\"");
    assert_eq!(path("A_z0"), "v.A_z0");
}

// ---- BuiltinsTest ---------------------------------------------------------------------------------

#[test]
fn json_format_rejects_non_finite() {
    let b = builtins();
    let e = |v: Value| err(&b, "JSON_FORMAT", vec![v]);
    assert_eq!(e(dec(INF)), "JSON_FORMAT() value is Infinity, which JSON cannot represent");
    assert_eq!(e(obj(vec![("list", arr(vec![int(1), dec(NAN)]))])), "JSON_FORMAT() value.list.2 is NaN, which JSON cannot represent");
    assert_eq!(e(obj(vec![("my key", arr(vec![dec(-INF)]))])), "JSON_FORMAT() value.\"my key\".1 is -Infinity, which JSON cannot represent");
    assert_eq!(display(&call(&b, "JSON_FORMAT", vec![arr(vec![dec(f64::MAX)])])), "[1.7976931348623157e+308]");
}

/// Fixture `155_error_json_nonfinite` of Java 0.41.0–0.44.0: its thirteen values and what each
/// thread's error said after `Runtime Error: `.
#[test]
fn json_format_names_the_first_number_and_its_path() {
    let b = builtins();
    let (inf, ninf, nan) = (dec(INF), dec(-INF), dec(NAN));
    let finite = obj(vec![("max", dec(f64::MAX)), ("text", s("Infinity")), ("zero", dec(-0.0))]);
    assert_eq!(display(&call(&b, "JSON_FORMAT", vec![finite])), r#"{"max":1.7976931348623157e+308,"text":"Infinity","zero":0}"#);
    let cases = [
        (inf.clone(), "value is Infinity"),
        (ninf.clone(), "value is -Infinity"),
        (nan.clone(), "value is NaN"),
        (arr(vec![int(1), int(2), inf.clone()]), "value.3 is Infinity"),
        (obj(vec![("list", arr(vec![int(1), nan.clone()]))]), "value.list.2 is NaN"),
        (arr(vec![nan.clone(), inf.clone()]), "value.1 is NaN"),
        (
            obj(vec![("rows", arr(vec![obj(vec![("id", int(1)), ("rate", dec(0.5))]), obj(vec![("id", int(2)), ("rate", ninf)])]))]),
            "value.rows.2.rate is -Infinity",
        ),
        (obj(vec![("my key", arr(vec![inf.clone()]))]), "value.\"my key\".1 is Infinity"),
        (obj(vec![("2", inf.clone())]), "value.\"2\" is Infinity"),
        (obj(vec![("a\"b", nan.clone())]), "value.\"a\\\"b\" is NaN"),
        (obj(vec![("합계", inf.clone())]), "value.\"합계\" is Infinity"),
        (obj(vec![("_x9", obj(vec![("", inf)]))]), "value._x9.\"\" is Infinity"),
        (arr(vec![arr(vec![]), obj(vec![]), arr(vec![arr(vec![nan])])]), "value.3.1.1 is NaN"),
    ];
    for (value, what) in cases {
        assert_eq!(err(&b, "JSON_FORMAT", vec![value]), format!("JSON_FORMAT() {what}, which JSON cannot represent"));
    }
}

#[test]
fn json_parse_numbers_and_results() {
    let b = builtins();
    let r = |text: &str| show(&call(&b, "JSON_PARSE", vec![s(text)]));
    assert_eq!(r(r#"{"name":"Alice","age":30}"#), r#"R{"status":"done","ok":true,"value":{"name":"Alice","age":30}}"#);
    assert_eq!(r("{invalid}"), r#"R{"status":"error","ok":false,"value":"Invalid JSON: expected object key at position 1"}"#);
    assert_eq!(r("null"), r#"R{"status":"done","ok":true,"value":null}"#); // spec v0.8.0 (#4): null preserved
    assert_eq!(r("42"), r#"R{"status":"done","ok":true,"value":42}"#);
    assert_eq!(r("5498058138880"), r#"R{"status":"done","ok":true,"value":5498058138880}"#);
    assert_eq!(r("9007199254740992"), r#"R{"status":"done","ok":true,"value":d9007199254740992.0}"#);
    // spec v0.35.0: a numeral too large to represent is an error naming where it is, not Infinity
    assert_eq!(
        r(r#"{"rows": [1, {"size": -1e999}]}"#),
        r#"R{"status":"error","ok":false,"value":"JSON_PARSE() value.rows.2.size is a number too large to represent"}"#
    );
    assert_eq!(r("1e-999"), r#"R{"status":"done","ok":true,"value":d0.0}"#); // too small is 0
    assert_eq!(r("1e"), r#"R{"status":"error","ok":false,"value":"Invalid JSON: invalid number at position 2"}"#);
    // the error Result is genuine, and a value that parsed holds no Result
    assert!(call(&b, "JSON_PARSE", vec![s("1e999")]).is_result());
    assert_eq!(err(&b, "JSON_PARSE", vec![int(1)]), "JSON_PARSE() requires a string argument");
    assert_eq!(err(&b, "JSON_PARSE", vec![]), "JSON_PARSE() missing argument 1");
}

// ---- the files (FileIoErrorTest, fixture 156) -------------------------------------------------------

#[test]
fn read_json_file_refuses_a_numeral_too_large() {
    let dir = TempDir::new("jsonhuge");
    let b = builtins();
    let read = |name: &str, content: &str| {
        let path = dir.path(name);
        std::fs::write(&path, content).unwrap();
        show(&call(&b, "READ_JSON_FILE", vec![s(&path)]))
    };
    // spec v0.35.0: a numeral too large to represent is an error Result naming where it is
    assert_eq!(
        read("huge.json", r#"{"size": 1e999}"#),
        r#"R{"status":"error","ok":false,"value":"READ_JSON_FILE() value.size is a number too large to represent"}"#
    );
    assert_eq!(
        read("bom.json", "\u{feff}[1, [2, -1E400]]\n"),
        r#"R{"status":"error","ok":false,"value":"READ_JSON_FILE() value.2.2 is a number too large to represent"}"#
    );
    assert_eq!(read("tiny.json", "[1e-999, 9007199254740991, 9007199254740992]"), r#"R{"status":"done","ok":true,"value":[d0.0,9007199254740991,d9007199254740992.0]}"#);
    // the text is JSON as JSON_PARSE reads it: one BOM is ignored, positions count from after it
    assert_eq!(read("strict.json", "\u{feff}[01]"), r#"R{"status":"error","ok":false,"value":"Invalid JSON: expected ',' or ']' at position 2"}"#);
    assert_eq!(read("twoboms.json", "\u{feff}\u{feff}1"), r#"R{"status":"error","ok":false,"value":"Invalid JSON: invalid number at position 0"}"#);
    assert_eq!(read("tab.json", "[\"a\tb\"]"), r#"R{"status":"error","ok":false,"value":"Invalid JSON: control character in string at position 3"}"#);
    let deep = format!("{}{}", "[".repeat(1001), "]".repeat(1001));
    assert_eq!(
        read("deep.json", &deep),
        r#"R{"status":"error","ok":false,"value":"Invalid JSON: nested more than 1000 levels deep at position 1000"}"#
    );
    assert_eq!(read("empty.json", ""), r#"R{"status":"error","ok":false,"value":"Invalid JSON: unexpected end of input at position 0"}"#);
}

/// Fixture `156_error_write_json_nonfinite` of Java 0.41.0–0.44.0: the value is checked before
/// the file is touched, so nothing is written and a bad path does not matter.
#[test]
fn write_json_file_refuses_a_number_json_cannot_hold_and_writes_nothing() {
    let dir = TempDir::new("jsonnonfinite");
    let b = builtins();
    let path = dir.path("cfg.json");
    assert_eq!(show(&call(&b, "WRITE_JSON_FILE", vec![s(&path), obj(vec![("rate", dec(0.5))])])), r#"R{"status":"done","ok":true,"value":{}}"#);
    assert_eq!(
        err(&b, "WRITE_JSON_FILE", vec![s(&path), obj(vec![("rate", dec(INF))])]),
        "WRITE_JSON_FILE() value.rate is Infinity, which JSON cannot represent"
    );
    let nowhere = dir.path("no/such/dir/x.json");
    assert_eq!(err(&b, "WRITE_JSON_FILE", vec![s(&nowhere), arr(vec![dec(INF)])]), "WRITE_JSON_FILE() value.1 is Infinity, which JSON cannot represent");
    // the file is as it was
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"rate\":0.5}\n");
    assert!(!std::path::Path::new(&dir.path("no")).exists());
    // a FILE_LINES array the script changed is checked too
    let lines_path = dir.path("lines.txt");
    std::fs::write(&lines_path, "a\nb\n").unwrap();
    let lines = call(&b, "FILE_LINES", vec![s(&lines_path)]);
    lines.array_ref().unwrap().set(1, dec(NAN)).unwrap();
    assert_eq!(err(&b, "WRITE_JSON_FILE", vec![s(&path), lines]), "WRITE_JSON_FILE() value.2 is NaN, which JSON cannot represent");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"rate\":0.5}\n");
    // a write that failed is no rewrite: an array of the file made before it still reads
    let before = call(&b, "FILE_LINES", vec![s(&path)]);
    assert_eq!(err(&b, "WRITE_JSON_FILE", vec![s(&path), dec(NAN)]), "WRITE_JSON_FILE() value is NaN, which JSON cannot represent");
    assert_eq!(show(&before), r#"["{\"rate\":0.5}"]"#);
    // the path is checked first, as in Java
    assert_eq!(err(&b, "WRITE_JSON_FILE", vec![int(1), dec(INF)]), "WRITE_JSON_FILE() requires a string argument");
}

/// Java's writer walks the value in document order and the path is looked for only after it met
/// a number it cannot write: a `FILE_LINES` array that cannot be read before the number is that
/// read's error, one that comes after the number is never read.
#[test]
fn the_writer_stops_at_whichever_comes_first() {
    let dir = TempDir::new("jsonorder");
    let b = builtins();
    let gone = || {
        let path = dir.path("gone.txt");
        std::fs::write(&path, "a\nb\n").unwrap();
        let lines = call(&b, "FILE_LINES", vec![s(&path)]);
        std::fs::remove_file(&path).unwrap();
        (lines, format!("FILE_LINES() cannot read '{path}': it was deleted after FILE_LINES() was called"))
    };
    let (lines, cannot_read) = gone();
    assert_eq!(err(&b, "JSON_FORMAT", vec![arr(vec![lines.clone(), dec(INF)])]), cannot_read);
    assert_eq!(try_json(&arr(vec![lines, dec(INF)])).unwrap_err().message, cannot_read);
    let (lines, _) = gone();
    let value = obj(vec![("n", dec(NAN)), ("lines", lines.clone())]);
    assert_eq!(err(&b, "JSON_FORMAT", vec![value.clone()]), "JSON_FORMAT() value.n is NaN, which JSON cannot represent");
    assert!(lines.array_ref().unwrap().unread_lines().is_some(), "not read by the writer nor by the search");
    // an array still unread holds only strings: the search does not read it
    assert_eq!(first_non_finite(&value, "v").unwrap(), found("v.n", "NaN"));
    assert_eq!(first_non_finite(&arr(vec![lines, dec(INF)]), "v").unwrap(), found("v.2", "Infinity"));
}

// ---- HTTP bodies (FacadeHttpBuiltinTest) ------------------------------------------------------------

#[test]
fn a_body_json_cannot_hold_is_a_runtime_error_and_nothing_is_sent() {
    let platform = Arc::new(FsPlatform::new());
    let ok = propertee_core::host::HttpResponse { status: 200, body: "got".to_string(), headers: vec![] };
    platform.http.lock().unwrap().insert("http://h/echo".to_string(), Ok(ok));
    let b = builtins_with(platform.clone(), Arc::new(propertee_core::task::UnsupportedTaskRunner), Arc::new(FakeClock::new(0, 0)));
    let post = vec![s("http://h/echo"), obj(vec![("rows", arr(vec![int(1), dec(NAN)]))])];
    assert_eq!(err(&b, "HTTP_POST", post.clone()), "HTTP_POST() body.rows.2 is NaN, which JSON cannot represent");
    let general = vec![s("PUT"), s("http://h/echo"), obj(vec![("body", arr(vec![dec(-INF)]))])];
    assert_eq!(err(&b, "HTTP", general.clone()), "HTTP() body.1 is -Infinity, which JSON cannot represent");
    assert_eq!(err(&b, "HTTP_POST", vec![s("http://h/echo"), dec(INF)]), "HTTP_POST() body is Infinity, which JSON cannot represent");
    // a header's value is not JSON (`String.valueOf`): the body is what is refused
    let options = obj(vec![("headers", obj(vec![("h", dec(INF))])), ("body", obj(vec![("x", dec(NAN))]))]);
    assert_eq!(err(&b, "HTTP", vec![s("PUT"), s("http://h/echo"), options]), "HTTP() body.x is NaN, which JSON cannot represent");
    assert!(platform.requests.lock().unwrap().is_empty(), "nothing was sent");
    // the request builders that hosts share: Java's runtime error, or an error Result
    assert_eq!(try_build_request("HTTP_POST", &post).unwrap_err().message, "HTTP_POST() body.rows.2 is NaN, which JSON cannot represent");
    let refused = build_request("HTTP", &general).unwrap_err();
    assert_eq!(show(&refused), r#"R{"status":"error","ok":false,"value":"HTTP() body.1 is -Infinity, which JSON cannot represent"}"#);
    // a string body is sent as it is, whatever it says, and the largest decimal is a number
    call(&b, "HTTP_POST", vec![s("http://h/echo"), s("Infinity")]);
    call(&b, "HTTP_POST", vec![s("http://h/echo"), obj(vec![("rate", dec(f64::MAX))])]);
    let sent: Vec<Option<String>> = platform.requests.lock().unwrap().iter().map(|r| r.body.clone()).collect();
    assert_eq!(sent, [Some("Infinity".to_string()), Some("{\"rate\":1.7976931348623157e+308}".to_string())]);
}
