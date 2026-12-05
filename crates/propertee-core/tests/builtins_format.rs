//! `FORMAT` / `PRINTF`, `TEXT` and its number patterns, `ALIGN_LEFT` / `ALIGN_RIGHT` /
//! `ALIGN_CENTER` as of Java 0.47.0 (spec v0.30.0, v0.31.0).
//!
//! The first block is Java `builtin/BuiltinsTest` (`format`, `text`, `align`), one to one. The
//! second runs the scripts of `tests/numbers/`: each was run through the reference jar
//! (`propertee2.jar`, Release 0.47.0, 3 identical runs; `align`, `format_strings` and
//! `text_invalid` again with Release 0.53.0, where `TYPE_OF(null)` and the messages name an
//! object), and its `.expected` file is the jar's
//! output with stderr merged in (`2>&1`), as `Engine::run` returns it; `tools/diff-run.sh
//! crates/propertee-core/tests/numbers` runs them against the jar again. The rest pins what the
//! scripts do not: every short string against the spec's grammar for a pattern, very long
//! patterns, Infinity and NaN (NaN only a host can pass; a script makes Infinity only with a
//! decimal literal past the double range), a `FILE_LINES` array as an argument, and fixture 153's
//! counting of a character outside the Basic Multilingual Plane as two UTF-16 units, as the jar
//! counts it.

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::Builtins;
use propertee_core::value::{Obj, Value};
use propertee_core::Engine;
use std::path::PathBuf;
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

/// The text a call returns.
fn t(name: &str, args: Vec<Value>) -> String {
    match &c(name, args) {
        Value::Str(text) => text.to_string(),
        other => panic!("{name} did not return text: {}", show(other)),
    }
}

fn tests_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The script `tests/numbers/<name>.tee` prints what the jar printed.
fn check(name: &str) {
    let dir = tests_dir().join("numbers");
    let out = Engine::new().run(&read(dir.join(format!("{name}.tee"))), &Obj::new()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert_eq!(out, read(dir.join(format!("{name}.expected"))), "{name}");
}

// ---- BuiltinsTest ---------------------------------------------------------------------------------

#[test]
fn format() {
    // spec v0.31.0: 148_format, 150_error_format
    assert_eq!(t("FORMAT", vec![s("{}개, 평균 {0.00}점"), int(3), dec(3.4)]), "3개, 평균 3.40점");
    assert_eq!(
        t("FORMAT", vec![s("[{000}] [{#,##0.00}] [{0.0%}] [{{}}]"), int(-7), dec(1234567.891), dec(0.4567)]),
        "[-007] [1,234,567.89] [45.7%] [{}]"
    );
    assert_eq!(t("FORMAT", vec![s("[{0.0}] [{0}] [{0.00}]"), dec(-0.04), dec(2.5), dec(1.005)]), "[0.0] [3] [1.01]");
    assert_eq!(e("FORMAT", vec![s("{}"), int(1), int(2)]), "FORMAT() format has 1 placeholder, got 2 values");
    assert_eq!(e("FORMAT", vec![s("{:.2f}"), int(1)]), "FORMAT() invalid format: {:.2f}"); // spec v0.30.0's syntax
    assert_eq!(e("FORMAT", vec![s("{0.00}"), s("3.4")]), "FORMAT() {0.00} requires a number, got string");
}

#[test]
fn text() {
    // spec v0.31.0: 152_text, 154_error_text_align
    assert_eq!(t("TEXT", vec![dec(1234567.891), s("#,##0.00")]), "1,234,567.89");
    assert_eq!(t("TEXT", vec![dec(3.4), s("0.00")]), "3.40");
    assert_eq!(t("TEXT", vec![int(3), s("0.##")]), "3"); // no point when no decimal is left
    assert_eq!(t("TEXT", vec![dec(0.5), s("#.##")]), "0.5"); // at least one integer digit
    assert_eq!(t("TEXT", vec![int(-7), s("0,000")]), "-0,007"); // zeros after the sign, grouped
    assert_eq!(t("TEXT", vec![dec(0.145), s("0%")]), "15%"); // the point moves on the shown digits
    assert_eq!(t("TEXT", vec![dec(-0.004), s("0.00")]), "0.00"); // no sign on zero
    assert_eq!(t("TEXT", vec![dec(f64::INFINITY), s("0.00")]), "Infinity");
    assert_eq!(e("TEXT", vec![int(3), s("0.0.0")]), "TEXT() invalid pattern: '0.0.0'");
    assert_eq!(e("TEXT", vec![s("x"), s("y")]), "TEXT() invalid pattern: 'y'"); // the pattern is checked first
    assert_eq!(e("TEXT", vec![s("3"), s("0")]), "TEXT() requires a number, got string");
}

#[test]
fn align() {
    // spec v0.31.0: 153_align, 154_error_text_align
    assert_eq!(t("ALIGN_LEFT", vec![s("ab"), int(6)]), "ab    ");
    assert_eq!(t("ALIGN_RIGHT", vec![int(42), int(6)]), "    42");
    assert_eq!(t("ALIGN_CENTER", vec![s("ab"), int(7)]), "  ab   ");
    assert_eq!(t("ALIGN_LEFT", vec![s("사과"), int(6)]), "사과  "); // a Hangul syllable takes two columns
    assert_eq!(t("ALIGN_RIGHT", vec![s("long"), int(2)]), "long"); // not cut
    assert_eq!(e("ALIGN_LEFT", vec![s("a"), int(1000)]), "ALIGN_LEFT() width must be an integer from 0 to 999");
    assert_eq!(e("ALIGN_RIGHT", vec![s("7"), int(3), s("0")]), "ALIGN_RIGHT() takes at most 2 arguments");
}

// ---- scripts run through the jar ------------------------------------------------------------------

#[test]
fn number_patterns_like_the_jar() {
    check("text_patterns");
}

#[test]
fn what_is_a_pattern_and_the_order_of_the_checks_like_the_jar() {
    check("text_invalid");
}

#[test]
fn format_strings_like_the_jar() {
    check("format_strings");
}

#[test]
fn printf_prints_one_line_like_the_jar() {
    check("printf");
}

#[test]
fn align_like_the_jar() {
    check("align");
}

#[test]
fn the_columns_at_the_table_edges_like_the_jar() {
    check("align_columns");
}

// ---- what the scripts do not reach ----------------------------------------------------------------

/// The spec's grammar for a pattern, read off its regular expression
/// `(#(,?#)*(,?0)*|0(,?0)*)(\.(0+#*|#+))?%?`.
fn is_pattern(p: &str) -> bool {
    /// `(,?c)*` from `i`: where it ends.
    fn run(b: &[u8], mut i: usize, c: u8) -> usize {
        loop {
            if b.get(i) == Some(&c) {
                i += 1;
            } else if b.get(i) == Some(&b',') && b.get(i + 1) == Some(&c) {
                i += 2;
            } else {
                return i;
            }
        }
    }
    let b = p.as_bytes();
    let mut i = match b.first() {
        Some(b'#') => run(b, run(b, 1, b'#'), b'0'),
        Some(b'0') => run(b, 1, b'0'),
        _ => return false,
    };
    if b.get(i) == Some(&b'.') {
        let zeros = b[i + 1..].iter().take_while(|&&c| c == b'0').count();
        let hashes = b[i + 1 + zeros..].iter().take_while(|&&c| c == b'#').count();
        if zeros + hashes == 0 {
            return false;
        }
        i += 1 + zeros + hashes;
    }
    if b.get(i) == Some(&b'%') {
        i += 1;
    }
    i == b.len()
}

#[test]
fn every_string_of_up_to_seven_symbols_is_a_pattern_or_not_as_the_grammar_says() {
    // Java's own run compared every such string over `0 # , . % x`; so did this port's run
    // against the jar (335,923 strings, the same 652 patterns). Here: against the grammar.
    let b = b();
    let symbols = *b"0#,.%x";
    let (mut strings, mut patterns) = (0, 0);
    for length in 0..=7u32 {
        for mut code in 0..6usize.pow(length) {
            let mut text = String::new();
            for _ in 0..length {
                text.push(char::from(symbols[code % 6]));
                code /= 6;
            }
            strings += 1;
            match b.invoke("TEXT", vec![dec(1234.5), s(&text)]) {
                Ok(_) => {
                    assert!(is_pattern(&text), "{text:?} was taken as a pattern");
                    patterns += 1;
                }
                Err(e) => {
                    assert!(!is_pattern(&text), "{text:?} was refused");
                    assert_eq!(e.message, format!("TEXT() invalid pattern: '{text}'"));
                }
            }
            // a placeholder holds the same patterns ({} alone is the plain one)
            if length <= 4 {
                let placeholder = format!("{{{text}}}");
                match b.invoke("FORMAT", vec![s(&placeholder), dec(1234.5)]) {
                    Ok(_) => assert!(text.is_empty() || is_pattern(&text), "{placeholder}"),
                    Err(e) => assert_eq!(e.message, format!("FORMAT() invalid format: {placeholder}")),
                }
            }
        }
    }
    assert_eq!((strings, patterns), (335_923, 652));
}

#[test]
fn a_long_pattern_is_read_in_one_pass() {
    // 152_text has a pattern of 4,096 symbols (Java's first parser, a regex, overflowed its
    // stack there); a million symbols take a scan, not a recursion
    let zeros = "0".repeat(1_000_000);
    assert_eq!(t("TEXT", vec![int(1), s(&zeros)]).len(), 1_000_000);
    let text = t("TEXT", vec![dec(-1234.5), s(&format!("#,{zeros}.{zeros}%"))]);
    assert_eq!(text.len(), 1 + 1_000_000 + 333_333 + 1 + 1_000_000 + 1);
    assert!(text.starts_with("-0,000,000,") && text.ends_with("000%") && text.contains(",123,450.000"));
    let hashes = "#,".repeat(500_000) + "#";
    assert_eq!(t("TEXT", vec![int(1234567), s(&hashes)]), "1,234,567");
    assert_eq!(t("FORMAT", vec![s(&format!("{{{zeros}}}")), int(7)]).len(), 1_000_000);
    assert_eq!(e("TEXT", vec![int(1), s(&(zeros.clone() + "#"))]).len(), "TEXT() invalid pattern: ''".len() + 1_000_001);
    // a format with many placeholders, and one very long literal
    let format = "{0.0}|".repeat(10_000);
    let values: Vec<Value> = std::iter::once(s(&format)).chain((0..10_000).map(int)).collect();
    let line = t("FORMAT", values);
    assert!(line.starts_with("0.0|1.0|2.0|") && line.ends_with("|9999.0|"));
    assert_eq!(t("FORMAT", vec![s(&"{{}}".repeat(100_000))]), "{}".repeat(100_000));
}

#[test]
fn infinity_and_nan_are_written_as_print_shows_them() {
    // A script's numbers are finite (spec v0.36.0); a host's call can still pass one (Java `shape`).
    for (x, shown) in [(f64::INFINITY, "Infinity"), (f64::NEG_INFINITY, "-Infinity"), (f64::NAN, "NaN")] {
        for pattern in ["0", "0.00", "#,##0.0#", "000%", "#.#%"] {
            assert_eq!(t("TEXT", vec![dec(x), s(pattern)]), shown, "{pattern}");
            assert_eq!(t("FORMAT", vec![s(&format!("[{{{pattern}}}]")), dec(x)]), format!("[{shown}]"));
        }
        assert_eq!(t("FORMAT", vec![s("{}"), dec(x)]), shown);
        assert_eq!(t("ALIGN_RIGHT", vec![dec(x), int(10)]), format!("{shown:>10}"));
        // as a width it is no integer from 0 to 999
        assert_eq!(e("ALIGN_LEFT", vec![s("a"), dec(x)]), "ALIGN_LEFT() width must be an integer from 0 to 999");
    }
}

#[test]
fn the_results_are_strings_and_the_arguments_are_checked_in_java_order() {
    // FORMAT: the format's type, the format itself left to right, the count, then each value
    assert_eq!(e("FORMAT", vec![]), "FORMAT() missing argument 1");
    assert_eq!(e("FORMAT", vec![int(5), s("x")]), "FORMAT() requires a string format");
    assert_eq!(e("FORMAT", vec![s("{x} {"), int(1)]), "FORMAT() invalid format: {x}");
    assert_eq!(e("FORMAT", vec![s("{ {x}"), int(1)]), "FORMAT() invalid format: { {x}"); // up to the first }
    assert_eq!(e("FORMAT", vec![s("{0.0} } {x}")]), "FORMAT() invalid format: unmatched }");
    assert_eq!(e("FORMAT", vec![s("{0.0} {")]), "FORMAT() invalid format: unclosed {");
    assert_eq!(e("FORMAT", vec![s("{0.0} {0.0}"), s("a")]), "FORMAT() format has 2 placeholders, got 1 value");
    assert_eq!(e("FORMAT", vec![s("{0.0}"), s("a"), s("b")]), "FORMAT() format has 1 placeholder, got 2 values");
    assert_eq!(e("FORMAT", vec![s("no placeholder"), Value::Null]), "FORMAT() format has 0 placeholders, got 1 value");
    // `null` is an object (spec v0.41.0)
    assert_eq!(e("FORMAT", vec![s("{} {0.0} {#}"), s("a"), Value::Null, s("b")]), "FORMAT() {0.0} requires a number, got object");
    for (v, kind) in [(s("3.4"), "string"), (Value::Bool(true), "boolean"), (Value::Null, "object"), (j("[1]"), "array"), (j("{}"), "object")] {
        assert_eq!(e("FORMAT", vec![s("{#,##0}"), v.clone()]), format!("FORMAT() {{#,##0}} requires a number, got {kind}"));
        assert_eq!(e("TEXT", vec![v, s("0")]), format!("TEXT() requires a number, got {kind}"));
    }
    // PRINTF's text is FORMAT's, under its own name (the interpreter prints it)
    assert_eq!(show(&c("FORMAT", vec![s("{{{}}}"), int(5)])), "\"{5}\"");
    assert!(!b().has("PRINTF"));
    // TEXT: the count, both arguments there, the pattern's type, the pattern, the number
    assert_eq!(e("TEXT", vec![]), "TEXT() missing argument 1");
    assert_eq!(e("TEXT", vec![s("x")]), "TEXT() missing argument 2");
    assert_eq!(e("TEXT", vec![s("x"), int(2), int(3)]), "TEXT() takes at most 2 arguments");
    assert_eq!(e("TEXT", vec![s("x"), int(2)]), "TEXT() requires a string pattern");
    assert_eq!(e("TEXT", vec![s("x"), s("")]), "TEXT() invalid pattern: ''");
    // ALIGN_*: the count, the value, the width there, the width
    for f in ["ALIGN_LEFT", "ALIGN_RIGHT", "ALIGN_CENTER"] {
        assert_eq!(e(f, vec![]), format!("{f}() missing argument 1"));
        assert_eq!(e(f, vec![s("a")]), format!("{f}() missing argument 2"));
        assert_eq!(e(f, vec![s("a"), s("x"), int(1)]), format!("{f}() takes at most 2 arguments"));
        for width in [int(-1), int(1000), dec(2.5), dec(999.5), s("5"), Value::Null, Value::Bool(true), j("[3]")] {
            assert_eq!(e(f, vec![s("a"), width]), format!("{f}() width must be an integer from 0 to 999"));
        }
        assert_eq!(t(f, vec![s("a"), dec(-0.0)]), "a");
        assert_eq!(t(f, vec![s(""), dec(999.0)]).len(), 999);
        assert_eq!(show(&c(f, vec![j("[1,\"a\"]"), int(0)])), "\"[ 1, 'a' ]\"");
    }
    assert_eq!(t("ALIGN_CENTER", vec![s("ab"), int(5)]), " ab  "); // the odd space on the right
    assert_eq!(t("ALIGN_CENTER", vec![s("가"), int(5)]), " 가  ");
    // the text counts its characters like any other string
    assert_eq!(show(&c("LEN", vec![c("ALIGN_LEFT", vec![s("사과"), int(6)])])), "4");
    assert_eq!(show(&c("LEN", vec![c("TEXT", vec![dec(1234.5), s("#,##0.00")])])), "8");
    assert_eq!(show(&c("LEN", vec![c("FORMAT", vec![s("{}원"), int(5)])])), "2");
}

#[test]
fn a_file_lines_array_is_shown_or_refused_as_any_array() {
    let dir = TempDir::new("format-lines");
    let path = dir.path("lines.txt");
    std::fs::write(&path, "a\nb\n").unwrap();
    let b = b();
    let lines = || call(&b, "FILE_LINES", vec![s(&path)]);
    let loaded = |v: &Value| v.array_ref().unwrap().is_loaded();
    // {} and ALIGN_* show it as PRINT does, which reads it
    let v = lines();
    assert_eq!(display(&call(&b, "FORMAT", vec![s("<{}>"), v.clone()])), "<[ 'a', 'b' ]>");
    assert!(loaded(&v));
    assert_eq!(display(&call(&b, "ALIGN_RIGHT", vec![lines(), int(14)])), "  [ 'a', 'b' ]");
    // under a pattern it is no number: refused by its type, unread
    let v = lines();
    assert_eq!(err(&b, "FORMAT", vec![s("{0}"), v.clone()]), "FORMAT() {0} requires a number, got array");
    assert_eq!(err(&b, "TEXT", vec![v.clone(), s("0")]), "TEXT() requires a number, got array");
    assert_eq!(err(&b, "FORMAT", vec![s("{} {x}"), v.clone()]), "FORMAT() invalid format: {x}");
    assert_eq!(err(&b, "FORMAT", vec![s("{}"), v.clone(), int(1)]), "FORMAT() format has 1 placeholder, got 2 values");
    assert_eq!(err(&b, "ALIGN_LEFT", vec![v.clone(), int(1), int(2)]), "ALIGN_LEFT() takes at most 2 arguments");
    assert!(!loaded(&v));
    // ALIGN_* shows the value before it looks at the width (Java: `TeeFormat.display(arg(fn, args, 0))` first)
    let gone = lines();
    std::fs::remove_file(&path).unwrap();
    let message = format!("FILE_LINES() cannot read '{path}': it was deleted after FILE_LINES() was called");
    assert_eq!(err(&b, "ALIGN_LEFT", vec![gone.clone()]), message);
    assert_eq!(err(&b, "ALIGN_LEFT", vec![gone.clone(), s("x")]), message);
    assert_eq!(err(&b, "FORMAT", vec![s("{0.0} {}"), s("x"), gone.clone()]), "FORMAT() {0.0} requires a number, got string");
    assert_eq!(err(&b, "FORMAT", vec![s("{} {0.0}"), gone, s("x")]), message);
}

#[test]
fn fixture_153_counts_utf16_units_like_the_jar() {
    // 153_align prints LEN("😀") and LEN(ALIGN_LEFT("😀", 4)) — 2 and 4: an emoji is two UTF-16
    // units — and the length of ALIGN_LEFT(SUBSTRING("😀", 1, 1), 3): the substring is half the
    // emoji, an unpaired surrogate of one column, so two spaces follow it (3)
    let fixtures = tests_dir().join("fixtures");
    let out = Engine::new().run(&read(fixtures.join("153_align.tee")), &Obj::new()).expect("run");
    let expected = read(fixtures.join("153_align.expected"));
    assert!(expected.contains("2 4 2 4\n") && expected.contains("[ｱ   ] 3\n"));
    assert_eq!(out, expected);
}
