//! Range arrays (Java `interp/Ranges`, LANGUAGE.md §Range Arrays) checked against the reference
//! runtime, plus fixtures 62/63/75/76/77 at the `ranges::build` level.
//!
//! `JAR_RANGES` / `JAR_ERRORS` hold what the jar printed for `r = [start..end, step]` followed by
//! `PRINT(LEN(r), r)` (or the runtime error, the literal at line 1, column 4). Operands are
//! written as ProperTee expressions: integer literals are `Int`, decimal literals `Dec`,
//! `J(text)` is `UNWRAP(JSON_PARSE("text"))` (to reach magnitudes literals cannot write).

use propertee_core::value::format::display;
use propertee_core::value::ranges::{build, MAX_LEN};
use propertee_core::value::{json, Value};
use propertee_core::TeeError;

/// The value of an operand expression from the tables.
fn operand(e: &str) -> Value {
    if let Some(text) = e.strip_prefix("J(").and_then(|r| r.strip_suffix(')')) {
        return json::parse(text).unwrap();
    }
    match e {
        "-2147483647 - 1" => Value::from(i32::MIN),
        "{}" => Value::empty_object(),
        "[]" => Value::array(vec![]),
        "null" => Value::Null,
        "true" => Value::Bool(true),
        _ if e.starts_with('"') => Value::string(e.trim_matches('"')),
        _ if e.contains('.') => Value::Dec(e.parse().unwrap()),
        _ => Value::Int(e.parse().unwrap()),
    }
}

fn range(start: &str, end: &str, step: Option<&str>) -> Result<Value, TeeError> {
    let step = step.map(operand);
    build(&operand(start), &operand(end), step.as_ref(), 1, 4)
}

fn elements(v: &Value) -> Vec<Value> {
    v.as_array().unwrap().unwrap().to_vec()
}

#[test]
fn ranges_match_the_reference() {
    let mut mismatches = Vec::new();
    for &(start, end, step, expected) in JAR_RANGES {
        let r = range(start, end, step).unwrap();
        let got = format!("{} {}", r.array_len().unwrap().unwrap(), display(&r).unwrap());
        if got != expected {
            mismatches.push(format!("[{start}..{end}, {step:?}]\n  got  {got}\n  java {expected}"));
        }
    }
    assert!(mismatches.is_empty(), "{} mismatches:\n{}", mismatches.len(), mismatches.join("\n"));
}

#[test]
fn range_errors_match_the_reference() {
    for &(start, end, step, expected) in JAR_ERRORS {
        let e = range(start, end, step).unwrap_err();
        assert_eq!(e.message, expected, "[{start}..{end}, {step:?}]");
        assert_eq!((e.line, e.col, e.source_id.as_deref()), (1, 4, None), "the literal's position, no source id");
    }
}

/// 62_range_array: integer ranges yield integers; any decimal operand makes every element a
/// decimal (exact decimal stepping: `[0.0..0.3, 0.1]` ends at 0.3).
#[test]
fn f062_range_array() {
    let r = range("1", "5", None).unwrap();
    assert!(elements(&r).iter().all(|v| matches!(v, Value::Int(_))));
    let r = range("0.0", "0.3", Some("0.1")).unwrap();
    assert_eq!(display(&r).unwrap(), "[ 0, 0.1, 0.2, 0.3 ]");
    let got: Vec<f64> = elements(&r).iter().map(|v| v.as_f64().unwrap()).collect();
    assert_eq!(got, [0.0, 0.1, 0.2, 0.3]);
    assert!(elements(&r).iter().all(|v| matches!(v, Value::Dec(_))));
    // a decimal step or bound makes decimals even when every element is whole
    assert!(elements(&range("1", "3", Some("1.0")).unwrap()).iter().all(|v| matches!(v, Value::Dec(_))));
    assert!(elements(&range("1.0", "3", None).unwrap()).iter().all(|v| matches!(v, Value::Dec(_))));
    assert_eq!(display(&range("3", "3", None).unwrap()).unwrap(), "[ 3 ]");
    assert_eq!(display(&range("5", "1", None).unwrap()).unwrap(), "[ 5, 4, 3, 2, 1 ]");
}

/// 63_range_step_zero: `Runtime Error at line 2:5: Range step must be positive` (the column is
/// printed from 1 since spec v0.37.0; the range literal starts at the fifth character).
#[test]
fn f063_range_step_zero() {
    let e = build(&Value::Int(1), &Value::Int(5), Some(&Value::Int(0)), 2, 4).unwrap_err();
    assert_eq!(e.positioned(), "Runtime Error at line 2:5: Range step must be positive");
}

/// 75_range_step_eval_once: the step is a value (evaluated once by the caller).
#[test]
fn f075_range_step_eval_once() {
    assert_eq!(display(&build(&Value::Int(1), &Value::Int(5), Some(&Value::Int(2)), 6, 4).unwrap()).unwrap(), "[ 1, 3, 5 ]");
}

/// 76_range_tiny_float_bound: `[0..0.0000000001, 0.0000000002]` is `[ 0 ]`.
#[test]
fn f076_range_tiny_float_bound() {
    let r = range("0", "0.0000000001", Some("0.0000000002")).unwrap();
    assert_eq!(display(&r).unwrap(), "[ 0 ]");
    assert!(matches!(elements(&r)[..], [Value::Dec(z)] if z == 0.0));
}

/// 77_range_int_overflow: the loop runs in 64 bits, so stepping past `i32::MAX` ends the range.
#[test]
fn f077_range_int_overflow() {
    assert_eq!(display(&range("2147483646", "2147483647", Some("2")).unwrap()).unwrap(), "[ 2147483646 ]");
    assert_eq!(display(&range("-2147483647 - 1", "-2147483647", None).unwrap()).unwrap(), "[ -2147483648, -2147483647 ]");
    let r = build(&Value::from(i32::MAX - 2), &Value::from(i32::MAX), Some(&Value::from(i32::MAX)), 1, 0).unwrap();
    assert_eq!(display(&r).unwrap(), "[ 2147483645 ]");
}

/// Each element is the exact decimal `start + k·step` rounded once — not accumulated doubles.
#[test]
fn decimal_steps_do_not_accumulate_error() {
    let r = range("0", "1", Some("0.1")).unwrap();
    let got: Vec<f64> = elements(&r).iter().map(|v| v.as_f64().unwrap()).collect();
    assert_eq!(got, [0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0]);
    let mut acc = 0.0;
    for _ in 0..3 {
        acc += 0.1;
    }
    assert_ne!(acc, 0.3, "the naive sum would differ");
    // 10,000 steps of 0.0001 land exactly on 1
    let r = range("0.0", "1.0", Some("0.0001")).unwrap();
    assert_eq!(r.array_len().unwrap(), Some(10_001));
    assert!(matches!(elements(&r).last(), Some(Value::Dec(x)) if *x == 1.0));
}

/// Where Java fails with an uncaught exception, the port raises a positioned runtime error.
#[test]
fn non_finite_and_huge_ranges_are_errors() {
    let inf = Value::Dec(f64::INFINITY);
    let nan = Value::Dec(f64::NAN);
    let one = Value::Int(1);
    let msg = |r: Result<Value, TeeError>| r.unwrap_err().positioned();
    assert_eq!(msg(build(&inf, &one, None, 3, 7)), "Runtime Error at line 3:8: Range bounds must be finite numbers");
    assert_eq!(msg(build(&one, &nan, None, 3, 7)), "Runtime Error at line 3:8: Range bounds must be finite numbers");
    assert_eq!(msg(build(&one, &Value::Int(2), Some(&nan), 3, 7)), "Runtime Error at line 3:8: Range step must be a finite number");
    assert_eq!(msg(build(&one, &Value::Int(2), Some(&inf), 3, 7)), "Runtime Error at line 3:8: Range step must be a finite number");
    assert_eq!(msg(build(&one, &Value::Int(2), Some(&Value::Dec(f64::NEG_INFINITY)), 3, 7)), "Runtime Error at line 3:8: Range step must be positive");
    let too_large = format!("Runtime Error at line 3:8: Range is too large: more than {MAX_LEN} elements");
    assert_eq!(msg(build(&Value::from(i32::MIN), &Value::from(i32::MAX), None, 3, 7)), too_large);
    assert_eq!(msg(build(&Value::Dec(0.0), &Value::Dec(1e300), Some(&Value::Dec(1e-300)), 3, 7)), too_large);
    assert_eq!(msg(build(&Value::Dec(-1e308), &Value::Dec(1e308), Some(&Value::Dec(5e-324)), 3, 7)), too_large);
}

/// `(start, end, step, what the jar printed for PRINT(LEN(r), r))`.
#[rustfmt::skip]
const JAR_RANGES: &[(&str, &str, Option<&str>, &str)] = &[
    ("1", "5", None, "5 [ 1, 2, 3, 4, 5 ]"),
    ("1", "6", Some("2"), "3 [ 1, 3, 5 ]"),
    ("10", "5", Some("1"), "6 [ 10, 9, 8, 7, 6, 5 ]"),
    ("0.0", "0.3", Some("0.1"), "4 [ 0, 0.1, 0.2, 0.3 ]"),
    ("3", "3", None, "1 [ 3 ]"),
    ("5", "1", None, "5 [ 5, 4, 3, 2, 1 ]"),
    ("0", "0.0000000001", Some("0.0000000002"), "1 [ 0 ]"),
    ("2147483646", "2147483647", Some("2"), "1 [ 2147483646 ]"),
    ("1", "5", Some("2"), "3 [ 1, 3, 5 ]"),
    ("1", "2", Some("0.5"), "3 [ 1, 1.5, 2 ]"),
    ("0.1", "0.5", Some("0.1"), "5 [ 0.1, 0.2, 0.3, 0.4, 0.5 ]"),
    ("1.0", "0.0", Some("0.1"), "11 [ 1, 0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1, 0 ]"),
    ("-0.3", "0.3", Some("0.1"), "7 [ -0.3, -0.2, -0.1, 0, 0.1, 0.2, 0.3 ]"),
    ("0", "1", Some("0.3"), "4 [ 0, 0.3, 0.6, 0.9 ]"),
    ("5", "1", Some("2"), "3 [ 5, 3, 1 ]"),
    ("-2147483647 - 1", "-2147483647", None, "2 [ -2147483648, -2147483647 ]"),
    ("2147483647", "2147483645", None, "3 [ 2147483647, 2147483646, 2147483645 ]"),
    ("0.0", "1.0", Some("0.25"), "5 [ 0, 0.25, 0.5, 0.75, 1 ]"),
    ("1", "1.5", None, "1 [ 1 ]"),
    ("1.5", "1", None, "1 [ 1.5 ]"),
    ("0.1", "0.3", None, "1 [ 0.1 ]"),
    ("0.7", "0.1", Some("0.2"), "4 [ 0.7, 0.5, 0.3, 0.1 ]"),
    ("0.1", "0.7", Some("0.2"), "4 [ 0.1, 0.3, 0.5, 0.7 ]"),
    ("1.1", "2.2", Some("0.1"), "12 [ 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 1.9, 2, 2.1, 2.2 ]"),
    ("0", "1", Some("0.1"), "11 [ 0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1 ]"),
    ("0", "0.9", Some("0.3"), "4 [ 0, 0.3, 0.6, 0.9 ]"),
    ("3", "0", Some("0.75"), "5 [ 3, 2.25, 1.5, 0.75, 0 ]"),
    ("-1", "1", Some("0.4"), "6 [ -1, -0.6, -0.2, 0.2, 0.6, 1 ]"),
    ("0.000001", "0.000005", Some("0.000001"), "5 [ 0.000001, 0.000002, 0.000003, 0.000004, 0.000005 ]"),
    ("100", "101", Some("0.25"), "5 [ 100, 100.25, 100.5, 100.75, 101 ]"),
    ("J(1e300)", "J(1e300)", Some("J(1e-300)"), "1 [ 1e+300 ]"),
    ("J(0.5)", "J(1e25)", Some("J(1e24)"), "10 [ 0.5, 1e+24, 2e+24, 3e+24, 4e+24, 5e+24, 6e+24, 7e+24, 8e+24, 9e+24 ]"),
    ("J(1e20)", "J(1.0000000000000002e20)", Some("J(10000)"), "3 [ 100000000000000000000, 100000000000000020000, 100000000000000020000 ]"),
    ("J(5e-324)", "J(2e-323)", Some("J(5e-324)"), "4 [ 4.9e-324, 9.9e-324, 1.5e-323, 2e-323 ]"),
    ("0", "J(1e-322)", Some("J(4.9e-324)"), "21 [ 0, 4.9e-324, 9.9e-324, 1.5e-323, 2e-323, 2.5e-323, 3e-323, 3.5e-323, 4e-323, 4.4e-323, 4.9e-323, 5.4e-323, 5.9e-323, 6.4e-323, 6.9e-323, 7.4e-323, 7.9e-323, 8.4e-323, 8.9e-323, 9.4e-323, 9.9e-323 ]"),
    ("J(-1e-5)", "J(1e-5)", Some("J(3e-6)"), "7 [ -0.00001, -0.000007, -0.000004, -0.000001, 0.000002, 0.000005, 0.000008 ]"),
    ("J(9007199254740990)", "J(9007199254740994)", Some("1"), "5 [ 9007199254740990, 9007199254740991, 9007199254740992, 9007199254740992, 9007199254740994 ]"),
    ("J(9007199254740990.0)", "J(9007199254740994.0)", Some("1"), "5 [ 9007199254740990, 9007199254740991, 9007199254740992, 9007199254740992, 9007199254740994 ]"),
    ("J(1.7976931348623157e308)", "J(1.7976931348623157e308)", None, "1 [ 1.7976931348623157e+308 ]"),
    ("J(-1.7976931348623157e308)", "J(1.7976931348623157e308)", Some("J(1e308)"), "4 [ -1.7976931348623157e+308, -7.976931348623157e+307, 2.023068651376843e+307, 1.2023068651376843e+308 ]"),
    ("J(0.1)", "J(0.30000000000000004)", Some("J(0.1)"), "3 [ 0.1, 0.2, 0.3 ]"),
    ("J(1125899906842624.25)", "J(1125899906842625)", Some("J(0.25)"), "4 [ 1125899906842624.2, 1125899906842624.5, 1125899906842624.8, 1125899906842625 ]"),
    ("J(-0.0)", "J(0.2)", Some("J(0.1)"), "3 [ 0, 0.1, 0.2 ]"),
    ("J(0.2)", "J(-0.0)", Some("J(0.1)"), "3 [ 0.2, 0.1, 0 ]"),
    ("J(123456789.123456789)", "J(123456789.5)", Some("J(0.1)"), "4 [ 123456789.12345679, 123456789.22345679, 123456789.3234568, 123456789.42345679 ]"),
    ("1", "10", Some("3"), "4 [ 1, 4, 7, 10 ]"),
    ("-5", "5", Some("5"), "3 [ -5, 0, 5 ]"),
    ("10", "-10", Some("7"), "3 [ 10, 3, -4 ]"),
    ("0", "0", Some("0.5"), "1 [ 0 ]"),
    ("J(2.5)", "J(2.5)", Some("1"), "1 [ 2.5 ]"),
];

/// `(start, end, step, the jar's runtime error message — at line 1:4)`.
#[rustfmt::skip]
const JAR_ERRORS: &[(&str, &str, Option<&str>, &str)] = &[
    ("\"a\"", "1", None, "Range bounds must be numbers"),
    ("1", "\"b\"", None, "Range bounds must be numbers"),
    ("1", "2", Some("\"x\""), "Range step must be a number"),
    ("1", "2", Some("-1"), "Range step must be positive"),
    ("1", "2", Some("0"), "Range step must be positive"),
    ("1", "2", Some("0.0"), "Range step must be positive"),
    ("1", "2", Some("-0.5"), "Range step must be positive"),
    ("{}", "1", None, "Range bounds must be numbers"),
    ("1", "[]", None, "Range bounds must be numbers"),
    ("null", "1", None, "Range bounds must be numbers"),
    ("1", "2", Some("null"), "Range step must be a number"),
    ("true", "2", Some("0"), "Range bounds must be numbers"),
    ("1", "2", Some("J(-0.0)"), "Range step must be positive"),
    ("\"a\"", "1", Some("\"x\""), "Range bounds must be numbers"),
    ("1", "\"b\"", Some("0"), "Range bounds must be numbers"),
];
