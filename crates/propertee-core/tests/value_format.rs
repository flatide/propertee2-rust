//! Value rendering and equality (Java `TeeFormat`, `Values.valuesEqual`).
//!
//! The first five tests are Java `TeeFormatTest`, one to one. The rest pin cases checked
//! against the reference jar (the expected strings are its PRINT output): number display edge
//! cases, nested display, JSON escaping, and `==` semantics.

use propertee_core::value::format::{display, json, number, values_equal};
use propertee_core::value::{json as json_parser, result, Obj, Value};

fn arr(items: Vec<Value>) -> Value {
    Value::array(items)
}

fn obj(entries: Vec<(&str, Value)>) -> Value {
    Value::object(entries.into_iter().collect::<Obj>())
}

fn s(text: &str) -> Value {
    Value::string(text)
}

fn d(v: f64) -> Value {
    Value::Dec(v)
}

fn i(v: i32) -> Value {
    Value::from(v)
}

fn show(v: &Value) -> String {
    display(v).unwrap()
}

fn js(v: &Value) -> String {
    json(v).unwrap()
}

fn eq(a: &Value, b: &Value) -> bool {
    values_equal(a, b).unwrap()
}

// ---- TeeFormatTest ----------------------------------------------------------------------------

#[test]
#[allow(clippy::approx_constant)] // Java TeeFormatTest's 3.14
fn numbers() {
    assert_eq!(show(&i(10)), "10");
    assert_eq!(show(&d(3.14)), "3.14");
    assert_eq!(show(&d(10.0 / 3.0)), "3.3333333333333335"); // 02_arithmetic
    assert_eq!(show(&d(10.0 / 2.0)), "5"); // whole double drops .0
    assert_eq!(show(&d(1.0 + 2.0)), "3"); // LANGUAGE.md §Number
    assert_eq!(show(&d(0.0)), "0");
    assert_eq!(show(&i(-5)), "-5");
}

#[test]
fn scalars_and_empties() {
    assert_eq!(show(&s("hello")), "hello"); // top-level string: bare
    assert_eq!(show(&Value::Bool(true)), "true");
    assert_eq!(show(&Value::Bool(false)), "false");
    assert_eq!(show(&Value::empty_object()), "{}");
    assert_eq!(show(&arr(vec![])), "[]");
}

#[test]
fn arrays_display() {
    assert_eq!(show(&arr(vec![i(1), i(2), i(3)])), "[ 1, 2, 3 ]"); // 11_arrays
    assert_eq!(show(&arr(vec![s("a"), s("b"), s("c")])), "[ 'a', 'b', 'c' ]"); // 13_strings
    assert_eq!(show(&arr(vec![i(1), i(2), s("hello")])), "[ 1, 2, 'hello' ]"); // LANGUAGE.md
}

#[test]
fn objects_display() {
    let xyz = obj(vec![("x", i(1)), ("y", i(99)), ("z", i(3))]);
    assert_eq!(show(&xyz), "{ \"x\": 1, \"y\": 99, \"z\": 3 }"); // 82_map_extensions
    assert_eq!(show(&obj(vec![("name", s("Alice")), ("age", i(30))])), "{ \"name\": 'Alice', \"age\": 30 }");
}

#[test]
fn json_compact_and_escaped() {
    assert_eq!(js(&obj(vec![("name", s("Alice")), ("age", i(30))])), "{\"name\":\"Alice\",\"age\":30}"); // 84_json
    assert_eq!(js(&arr(vec![i(1), i(2), i(3)])), "[1,2,3]");
    assert_eq!(js(&s("hello")), "\"hello\"");
    assert_eq!(js(&i(42)), "42");
    assert_eq!(js(&Value::Bool(true)), "true");
    assert_eq!(js(&Value::empty_object()), "{}");
    assert_eq!(js(&s("a\"b\\c")), "\"a\\\"b\\\\c\""); // escaping
}

// ---- numbers (jar-verified) -------------------------------------------------------------------

#[test]
fn number_display_edge_cases() {
    let cases: &[(f64, &str)] = &[
        (1e21, "1e+21"),
        (1e-7, "1e-7"),
        (0.0001, "0.0001"),
        (123456789012345680000.0, "123456789012345680000"),
        (-0.0, "0"),
        (f64::NAN, "NaN"),
        (f64::INFINITY, "Infinity"),
        (f64::NEG_INFINITY, "-Infinity"),
        (5e-324, "4.9e-324"), // JDK: the closer two-digit decimal (Rust's shortest is 5e-324)
        (1.7976931348623157e308, "1.7976931348623157e+308"),
        (0.1 + 0.2, "0.30000000000000004"),
        (9.999999999999999e20, "999999999999999900000"),
        (1e-6, "0.000001"),
        (9.99999e-7, "9.99999e-7"),
        (-1.5, "-1.5"),
        (-1e21, "-1e+21"),
        (1.5e300, "1.5e+300"),
        (-2.5e-10, "-2.5e-10"),
        (100e18, "100000000000000000000"),
        (15000000.5, "15000000.5"),
        (6000000000.0, "6000000000"),
        (1125899906842624.0 + 0.25, "1125899906842624.2"), // JDK: a halfway shortest pair takes the even digit
        (10.0 / 4.0, "2.5"),
    ];
    for &(v, expected) in cases {
        assert_eq!(number(v), expected, "{v:e}");
        assert_eq!(show(&d(v)), expected);
        if v.is_finite() {
            assert_eq!(js(&d(v)), expected); // uniform across PRINT / TO_STRING / JSON_FORMAT
        } else {
            // JSON has no form for it (spec v0.32.0; until then JSON_FORMAT wrote the display text)
            assert_eq!(json(&d(v)).unwrap_err().message, format!("JSON cannot represent {expected}"));
        }
    }
    assert_eq!(show(&i(i32::MAX)), "2147483647");
    assert_eq!(show(&i(i32::MIN)), "-2147483648");
    assert_eq!(show(&arr(vec![d(f64::NAN), d(f64::INFINITY), d(f64::NEG_INFINITY), d(-0.0)])), "[ NaN, Infinity, -Infinity, 0 ]");
    assert_eq!(js(&arr(vec![d(f64::MAX), d(-f64::MAX), d(5e-324), d(-0.0)])), "[1.7976931348623157e+308,-1.7976931348623157e+308,4.9e-324,0]");
}

/// Exact midpoints between two shortest decimals (`x = m·2^(q-1)` with `m·5^-q` odd) occur at
/// every decimal scale from `q = -1` to `q = -24`; the JDK keeps the even last digit where Rust's
/// shortest digits round up (`…3`). One jar-verified double per scale.
#[test]
fn halfway_shortest_pairs_take_the_even_digit_at_every_scale() {
    let cases: &[(u64, &str)] = &[
        (0x3e60000000000000, "2.9802322387695312e-8"),
        (0x3ea4000000000000, "5.960464477539062e-7"),
        (0x3eec800000000000, "0.000013589859008789062"),
        (0x3f17200000000000, "0.00008821487426757812"),
        (0x3f42280000000000, "0.0005540847778320312"),
        (0x3f8f090000000000, "0.015153884887695312"),
        (0x3fb09e4000000000, "0.06491470336914062"),
        (0x3fe1f75000000000, "0.5614395141601562"),
        (0x402ce09200000000, "14.438613891601562"),
        (0x4051073280000000, "68.11245727539062"),
        (0x4088fd93a0000000, "799.6970825195312"),
        (0x40c10e8374000000, "8733.026977539062"),
        (0x40fd0bab41000000, "118970.70336914062"),
        (0x412c9e2915400000, "937748.5415039062"),
        (0x416897f780880000, "12894140.016601562"),
        (0x419622fee0720000, "92848056.11132812"),
        (0x41cbb19e6b808000, "929250519.0039062"),
        (0x4209af66066dd000, "13789610189.726562"),
        (0x423cb7a0a10b9400, "123339841803.57812"),
        (0x4263445470ca5100, "662006105682.5312"),
        (0x42a8123361ea56a0, "13233225266475.312"),
        (0x42d7fb44be282728, "105471830171804.62"),
        (0x4306ef5c17e69b5a, "806953538081643.2"),
    ];
    for &(bits, expected) in cases {
        let v = f64::from_bits(bits);
        assert_eq!(number(v), expected, "{bits:016x}");
        assert_eq!(number(-v), format!("-{expected}"));
    }
}

// ---- display (jar-verified) -------------------------------------------------------------------

#[test]
fn nested_display_quotes_strings_only_inside_containers() {
    let v = arr(vec![
        i(1),
        s("a"),
        arr(vec![i(2), s("b")]),
        obj(vec![("k", s("v")), ("n", arr(vec![Value::Bool(true), Value::Null]))]),
        Value::empty_object(),
        arr(vec![]),
        d(1.5),
        Value::Bool(false),
    ]);
    assert_eq!(show(&v), "[ 1, 'a', [ 2, 'b' ], { \"k\": 'v', \"n\": [ true, null ] }, {}, [], 1.5, false ]");
    // nothing is escaped in display: not quotes in strings, not quotes in keys
    assert_eq!(
        show(&arr(vec![s("it's"), s("say \"hi\""), s("back\\slash"), s("tab\there")])),
        "[ 'it's', 'say \"hi\"', 'back\\slash', 'tab\there' ]"
    );
    assert_eq!(
        show(&obj(vec![("a\"b", i(1)), ("", s("e")), ("k", obj(vec![("z", arr(vec![]))]))])),
        "{ \"a\"b\": 1, \"\": 'e', \"k\": { \"z\": [] } }"
    );
    assert_eq!(show(&arr(vec![arr(vec![arr(vec![])])])), "[ [ [] ] ]");
    assert_eq!(show(&arr(vec![Value::empty_object()])), "[ {} ]");
    assert_eq!(show(&obj(vec![("a", Value::empty_object())])), "{ \"a\": {} }");
    assert_eq!(show(&Value::Null), "null");
    assert_eq!(show(&s("")), "");
    assert_eq!(show(&arr(vec![s("")])), "[ '' ]");
}

#[test]
fn a_result_displays_as_the_plain_object() {
    assert_eq!(show(&result::ok(i(1))), "{ \"status\": 'done', \"ok\": true, \"value\": 1 }");
    assert_eq!(show(&result::error("boom")), "{ \"status\": 'error', \"ok\": false, \"value\": 'boom' }");
    assert_eq!(show(&result::running()), "{ \"status\": 'running', \"ok\": false, \"value\": {} }");
    assert_eq!(js(&result::ok(Value::Null)), "{\"status\":\"done\",\"ok\":true,\"value\":null}");
}

// ---- JSON (jar-verified) ----------------------------------------------------------------------

#[test]
fn json_escapes_control_characters_and_keeps_the_rest() {
    let text = "q\"b\\s/n\nr\rt\tdel\u{1}\u{1f}\u{7f}\u{8}\u{c}\u{0}é😀";
    assert_eq!(js(&s(text)), "\"q\\\"b\\\\s/n\\nr\\rt\\tdel\\u0001\\u001f\u{7f}\\b\\f\\u0000é😀\"");
    for c in 0u8..0x20 {
        let expected = match c {
            0x08 => "\"\\b\"".to_string(),
            0x09 => "\"\\t\"".to_string(),
            0x0a => "\"\\n\"".to_string(),
            0x0c => "\"\\f\"".to_string(),
            0x0d => "\"\\r\"".to_string(),
            _ => format!("\"\\u{c:04x}\""),
        };
        assert_eq!(js(&s(&char::from(c).to_string())), expected);
    }
    let mixed = arr(vec![s("v"), i(1), d(2.5), Value::Null, Value::Bool(true), Value::empty_object(), arr(vec![])]);
    assert_eq!(js(&obj(vec![("k\"ey", mixed)])), "{\"k\\\"ey\":[\"v\",1,2.5,null,true,{},[]]}");
    assert_eq!(js(&arr(vec![])), "[]");
    assert_eq!(js(&s("")), "\"\"");
    assert_eq!(js(&d(-0.0)), "0");
    assert_eq!(js(&d(10.0 / 4.0)), "2.5");
}

#[test]
fn json_drops_the_result_brand() {
    let text = js(&result::ok(arr(vec![i(1)])));
    let back = json_parser::parse(&text).unwrap();
    assert!(!back.is_result());
    assert!(eq(&back, &result::ok(arr(vec![i(1)]))));
}

// ---- equality (jar-verified) ------------------------------------------------------------------

#[test]
fn equality_is_structural() {
    assert!(eq(&i(1), &d(1.0)));
    assert!(eq(&Value::empty_object(), &Value::empty_object()));
    assert!(eq(&obj(vec![("a", i(1)), ("b", i(2))]), &obj(vec![("b", i(2)), ("a", i(1))]))); // key order is irrelevant
    assert!(!eq(&arr(vec![i(1), i(2)]), &arr(vec![i(2), i(1)]))); // element order is not
    assert!(eq(&Value::Null, &Value::Null));
    // `null` is the empty object (spec v0.41.0; jar 0.53.0)
    assert!(eq(&Value::Null, &Value::empty_object()));
    assert!(eq(&Value::empty_object(), &Value::Null));
    assert!(!eq(&Value::Null, &obj(vec![("a", Value::Null)])));
    assert!(!eq(&Value::Null, &arr(vec![])));
    assert!(!eq(&Value::Null, &i(0)));
    // the genuine-Result brand is invisible to equality
    assert!(eq(&result::ok(i(1)), &obj(vec![("status", s("done")), ("ok", Value::Bool(true)), ("value", i(1))])));
    assert!(!eq(&s("1"), &i(1)));
    assert!(!eq(&Value::Bool(true), &i(1)));
    assert!(!eq(&arr(vec![]), &Value::empty_object()));
    let nested = |one: Value| arr(vec![one, arr(vec![i(2), obj(vec![("x", Value::Null)])])]);
    assert!(eq(&nested(i(1)), &nested(d(1.0))));
    assert!(!eq(&obj(vec![("a", i(1))]), &obj(vec![("a", i(1)), ("b", i(2))])));
    assert!(!eq(&obj(vec![("a", i(1)), ("b", i(2))]), &obj(vec![("a", i(1)), ("c", i(2))])));
    assert!(!eq(&arr(vec![i(1), i(2)]), &arr(vec![i(1), i(2), i(3)])));
    assert!(eq(&s("a"), &s("a")));
    assert!(!eq(&s("a"), &s("A")));
    assert!(eq(&Value::Bool(false), &Value::Bool(false)));
    assert!(eq(&d(f64::INFINITY), &d(f64::INFINITY)));
    assert!(!eq(&d(f64::NEG_INFINITY), &d(f64::INFINITY)));
    assert!(eq(&d(-0.0), &i(0)));
}

/// Java compares boxed values by identity first, so a NaN equals itself (`y == y`,
/// `[y] == [y]`, copies of it). Rust has no identity for numbers: NaNs with the same bits are
/// equal (two separately computed NaNs are too — documented deviation).
#[test]
fn a_nan_equals_itself() {
    let nan = f64::INFINITY - f64::INFINITY;
    let y = d(nan);
    assert!(eq(&y, &y.clone()));
    assert!(eq(&arr(vec![y.clone()]), &arr(vec![y.clone()])));
    assert!(eq(&obj(vec![("n", y.clone())]), &obj(vec![("n", y.clone())])));
    assert!(!eq(&y, &d(1.0)));
    assert!(!eq(&y, &i(0)));
}

/// Display, JSON, equality and dropping a `Value` walk containers without recursion, so this
/// runs on the default test thread.
#[test]
fn deeply_nested_values_render_without_recursion() {
    let depth = 20_000;
    let build = |innermost: Value| {
        let mut v = arr(vec![innermost]);
        for _ in 0..depth {
            v = obj(vec![("k", arr(vec![v]))]);
        }
        v
    };
    let v = build(i(1));
    let shown = show(&v);
    assert_eq!(shown.len(), depth * 13 + 5); // `{ "k": [ ` + ` ] }` a level, `[ 1 ]` inside
    assert!(shown.starts_with(&"{ \"k\": [ ".repeat(depth)));
    assert!(shown.ends_with(&format!("[ 1 ]{}", " ] }".repeat(depth))));
    let text = js(&v);
    assert_eq!(text.len(), depth * 8 + 3);
    let copy = json_parser::parse(&text);
    assert_eq!(copy.unwrap_err().message, "Invalid JSON: nested more than 1000 levels deep at position 3000"); // json::MAX_DEPTH
    assert!(eq(&v, &build(d(1.0)))); // separately built: compared level by level
    assert!(!eq(&v, &build(i(2))));
}
