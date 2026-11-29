//! `value::json::parse` (Java `JsonParser`), `JSON_PARSE` over it (Java `Builtins.parsedJson`) and
//! `value::format::json` (Java `TeeFormat.json`), checked against the reference runtime
//! (propertee2-java 0.47.0, spec v0.37.0).
//!
//! `JAR_CASES` was produced by one script run through the reference jar: for each JSON text,
//! `r = JSON_PARSE(text)`, `PRINT(r)`, when `r.ok` `PRINT(JSON_FORMAT(r.value))`, and one letter
//! for every number in the value — `i` for an integer, `d` for a decimal, and a `-` after a
//! negative zero. A script can tell an integer from a decimal only by the integer-overflow rule,
//! so the jar's script probed each number in a `multi` thread with
//! `(n * 0 + 1) * 9007199254740991 * 2`, which fails for an integer alone; and it sees the sign of
//! a zero only in the order `SORT_BY` gives it beside a positive one. The Rust side renders the
//! same through the catalog's `JSON_PARSE` and `JSON_FORMAT`. The texts cover
//! every error message and position rule (UTF-16 positions, incl. non-BMP text), the number
//! grammar of RFC 8259 and what Java's old parser took beyond it, the integer range, numerals too
//! large and too small to represent, `\u` escapes (surrogate pairing; a lone surrogate prints as
//! `?`), whitespace, control characters, duplicate keys and nesting.
//!
//! Two generated sets are pinned by what the jar printed for them, as a count and a digest: the
//! 50,000 mutated texts of Java's `JsonParserTest.onlyTeeErrorsEscape` and every text of up to
//! four characters over sixteen.

use propertee_core::builtin::{Builtins, BuiltinsConfig};
use propertee_core::value::format::{display, json, values_equal};
use propertee_core::value::json::{parse, MAX_DEPTH};
use propertee_core::value::{result, Value};

/// What the jar's script printed for `text` — `PRINT(JSON_PARSE(text))`, then
/// `PRINT(JSON_FORMAT(r.value))` when ok — and the kinds of the value's numbers.
fn run(builtins: &Builtins, text: &str) -> (String, String) {
    let r = builtins.invoke("JSON_PARSE", vec![Value::from(text)]).unwrap();
    assert!(r.is_result());
    let mut printed = display(&r).unwrap();
    printed.push('\n');
    let o = r.as_object().unwrap();
    if !matches!(o.get("ok"), Some(Value::Bool(true))) {
        return (printed, String::new());
    }
    let value = o.get("value").unwrap();
    let text = builtins.invoke("JSON_FORMAT", vec![value.clone()]).unwrap();
    printed.push_str(text.as_str().unwrap());
    printed.push('\n');
    (printed, kinds(&value))
}

/// `i` for every integer and `d` for every decimal in `v` (`d-` for the negative zero), in the
/// order the jar's script found them: the last element or entry of a container first.
fn kinds(v: &Value) -> String {
    let mut out = String::new();
    let mut todo = vec![v.clone()];
    while let Some(x) = todo.pop() {
        match &x {
            Value::Int(_) => out.push('i'),
            Value::Dec(d) if *d == 0.0 && d.is_sign_negative() => out.push_str("d-"),
            Value::Dec(_) => out.push('d'),
            Value::Array(a) => todo.extend(a.to_vec().unwrap()),
            Value::Object(o) => todo.extend(o.entries().into_iter().map(|(_, e)| e)),
            _ => {}
        }
    }
    out
}

fn catalog() -> Builtins {
    Builtins::standard(BuiltinsConfig::default())
}

#[test]
fn json_parse_matches_the_reference() {
    let builtins = catalog();
    let mut mismatches = Vec::new();
    for &(text, printed, kinds) in JAR_CASES {
        let got = run(&builtins, text);
        if got != (printed.to_string(), kinds.to_string()) {
            mismatches.push(format!("{text:?}\n  got  {got:?}\n  java {:?}", (printed, kinds)));
        }
    }
    assert!(mismatches.is_empty(), "{} mismatches:\n{}", mismatches.len(), mismatches.join("\n"));
}

/// FNV-1a (64 bits) of everything [`run`] gives for `texts`, and how many of them parsed.
fn digest(texts: impl Iterator<Item = String>) -> (usize, u64) {
    let builtins = catalog();
    let (mut ok, mut hash) = (0, 0xcbf2_9ce4_8422_2325_u64);
    for text in texts {
        let (printed, kinds) = run(&builtins, &text);
        ok += usize::from(printed.starts_with("{ \"status\": 'done'"));
        for b in printed.bytes().chain(kinds.bytes()).chain(*b"\n") {
            hash = (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    (ok, hash)
}

/// `java.util.Random`, to make the texts of Java's test again.
struct JavaRandom(u64);

impl JavaRandom {
    fn new(seed: u64) -> JavaRandom {
        JavaRandom((seed ^ 0x5_DEEC_E66D) & ((1 << 48) - 1))
    }

    fn next(&mut self, bits: u32) -> i64 {
        self.0 = (self.0.wrapping_mul(0x5_DEEC_E66D) + 0xB) & ((1 << 48) - 1);
        (self.0 >> (48 - bits)) as i64
    }

    fn next_int(&mut self, bound: i64) -> usize {
        let mut r = self.next(31);
        let m = bound - 1;
        if bound & m == 0 {
            return ((bound * r) >> 31) as usize;
        }
        let mut u = r;
        loop {
            r = u % bound;
            if u - r + m < 1 << 31 {
                return r as usize;
            }
            u = self.next(31);
        }
    }
}

/// Java `JsonParserTest.onlyTeeErrorsEscape`: whatever the text, the parser returns a value or an
/// error — nothing else. These are that test's 50,000 texts (`new Random(35)`), and beyond Java's
/// check each one gives what the jar gave: it parsed 8,756 of them, and the digest is of all it
/// printed.
#[test]
fn mutated_texts_match_the_reference() {
    let alphabet: Vec<char> = "0123456789-+.eE \t\n\u{b}\"\\u/bfnrtAZaz[]{}:,xn\u{3000}\u{1}".chars().collect();
    let seeds = ["1e5", "-0.5", "\"\\u00e9\"", "[1,2]", "{\"a\":[true,null]}", "1.5e+3", "\"a\\\"b\""];
    let mut random = JavaRandom::new(35);
    let texts = (0..50_000).map(move |_| {
        let mut b: Vec<char> = seeds[random.next_int(seeds.len() as i64)].chars().collect();
        for _ in 0..=random.next_int(4) {
            let at = random.next_int(b.len() as i64 + 1);
            match random.next_int(3) {
                0 => b.insert(at, alphabet[random.next_int(alphabet.len() as i64)]),
                1 if at < b.len() => drop(b.remove(at)),
                2 if at < b.len() => b[at] = alphabet[random.next_int(alphabet.len() as i64)],
                _ => {}
            }
        }
        b.into_iter().collect::<String>()
    });
    assert_eq!(digest(texts), (8756, 0x2fd2_0e65_27ae_0a52));
}

/// Every text of up to four characters over `[ ] { } , : " \ 0 1 - . e space t n` — 69,905 of
/// them, 419 of which the jar parsed; the digest is of all it printed.
#[test]
fn short_texts_match_the_reference() {
    let alphabet: Vec<char> = "[]{},:\"\\01-.e tn".chars().collect();
    let n = alphabet.len();
    let texts = (0..=4u32).flat_map(move |len| {
        let alphabet = alphabet.clone();
        (0..n.pow(len)).map(move |k| (0..len).rev().map(|place| alphabet[k / n.pow(place) % n]).collect::<String>())
    });
    assert_eq!(digest(texts), (419, 0x3f7f_9c87_89da_776f));
}

fn err(text: &str) -> String {
    let e = parse(text).unwrap_err();
    assert_eq!(e.line, -1, "JSON errors are positionless");
    e.message
}

fn int(text: &str) -> i64 {
    match parse(text).unwrap() {
        Value::Int(i) => i,
        other => panic!("{text}: not an integer: {other:?}"),
    }
}

fn dec(text: &str) -> f64 {
    match parse(text).unwrap() {
        Value::Dec(d) => d,
        other => panic!("{text}: not a decimal: {other:?}"),
    }
}

// ---- JsonParserTest -----------------------------------------------------------------------------

#[test]
fn numbers_are_json_numbers() {
    let v = parse("[0, -0, 0.5, 1E5, 1e+5, 2.5e-3, -12]").unwrap();
    assert_eq!(json(&v).unwrap(), "[0,0,0.5,100000,100000,0.0025,-12]");
    assert_eq!(kinds(&v), "iddddii"); // from the last: -12, the four decimals, and -0 and 0 as integers
    // the position is where the text stops being a number
    assert_eq!(err("01"), "Invalid JSON: trailing characters at position 1");
    assert_eq!(err("1."), "Invalid JSON: invalid number at position 2");
    assert_eq!(err(".5"), "Invalid JSON: invalid number at position 0");
    assert_eq!(err("1.e5"), "Invalid JSON: invalid number at position 2");
    assert_eq!(err("+1"), "Invalid JSON: invalid number at position 0");
    assert_eq!(err("1e"), "Invalid JSON: invalid number at position 2");
    assert_eq!(err("1e+"), "Invalid JSON: invalid number at position 3");
    assert_eq!(err("--1"), "Invalid JSON: invalid number at position 1");
    assert_eq!(err("1-2"), "Invalid JSON: trailing characters at position 1");
    assert_eq!(err("[1, 2e5.5]"), "Invalid JSON: expected ',' or ']' at position 7"); // was 8, past the '.'
    assert_eq!(err("{\"a\" 1}"), "Invalid JSON: expected ':' at position 5");
    assert_eq!(err("[1, 2e]"), "Invalid JSON: invalid number at position 6");
    assert_eq!(err("{\"x\": Infinity}"), "Invalid JSON: invalid number at position 6"); // as before
    // the parser reads a numeral too large to represent as Infinity; JSON_PARSE refuses it
    let v = parse("[1e999, -1e999, 1e-999]").unwrap();
    let items = v.as_array().unwrap().unwrap();
    assert!(matches!(items[..], [Value::Dec(a), Value::Dec(b), Value::Dec(c)] if a == f64::INFINITY && b == f64::NEG_INFINITY && c == 0.0));
}

#[test]
fn whitespace_and_strings_are_json() {
    assert_eq!(json(&parse(" \t\n\r[1] \r\n").unwrap()).unwrap(), "[1]");
    for c in ['\u{b}', '\u{c}', '\u{1c}', '\u{a0}', '\u{2002}', '\u{3000}', '\u{feff}'] {
        assert_eq!(err(&format!("{c}[1]")), "Invalid JSON: invalid number at position 0");
    }
    assert_eq!(parse("\"a\\tb\\u0041\\u00E9\"").unwrap().as_str(), Some("a\tbA\u{e9}"));
    assert_eq!(err("\"a\tb\""), "Invalid JSON: control character in string at position 2");
    assert_eq!(err("\"\0\""), "Invalid JSON: control character in string at position 1");
    assert_eq!(err("\"\\uZZZZ\""), "Invalid JSON: bad unicode escape at position 3");
    assert_eq!(err("\"\\u41\""), "Invalid JSON: bad unicode escape at position 5");
    assert_eq!(err("\"\\u+041\""), "Invalid JSON: bad unicode escape at position 3");
    assert_eq!(err("\"\\u\u{ff21}041\""), "Invalid JSON: bad unicode escape at position 3"); // fullwidth A
    assert_eq!(err("\"\\u0"), "Invalid JSON: bad unicode escape at position 4");
    assert_eq!(err("{1}"), "Invalid JSON: expected object key at position 1"); // as before
}

#[test]
fn at_most_a_thousand_levels() {
    assert_eq!(MAX_DEPTH, 1000);
    let deep = format!("{}{}", "[".repeat(1000), "]".repeat(1000));
    let v = parse(&deep).unwrap();
    assert_eq!(json(&v).unwrap(), deep);
    assert_eq!(display(&v).unwrap().len(), 4 * 1000 - 2);
    assert!(values_equal(&v, &parse(&deep).unwrap()).unwrap());
    assert_eq!(err(&format!("[{deep}]")), "Invalid JSON: nested more than 1000 levels deep at position 1000");
    let objects = |n: usize| format!("{}1{}", "{\"a\":".repeat(n), "}".repeat(n));
    assert_eq!(json(&parse(&objects(1000)).unwrap()).unwrap(), objects(1000));
    assert_eq!(err(&objects(1001)), "Invalid JSON: nested more than 1000 levels deep at position 5000");
    // far too deep fails the same way rather than overflowing the stack
    assert_eq!(err(&"[".repeat(100_000)), "Invalid JSON: nested more than 1000 levels deep at position 1000");
    assert_eq!(err(&"{\"a\":".repeat(1_000_000)), "Invalid JSON: nested more than 1000 levels deep at position 5000");
    // the count is of containers open at once, and what a string holds does not count
    let siblings = format!("{}[[],{{}},{{\"a\":1}},[]]{}", "[".repeat(998), "]".repeat(998));
    assert_eq!(json(&parse(&siblings).unwrap()).unwrap(), siblings);
    let too_deep = format!("{}[[],[[]]]{}", "[".repeat(998), "]".repeat(998));
    assert_eq!(err(&too_deep), "Invalid JSON: nested more than 1000 levels deep at position 1003");
    let brackets = format!("[\"\\\"{}\"]", "[".repeat(1001));
    assert_eq!(parse(&brackets).unwrap().as_array().unwrap().unwrap()[0].as_str().map(str::len), Some(1002));
    // the position counts UTF-16 units, also in front of the bracket
    assert_eq!(err(&format!("[\"\u{1f600}\u{e9}\",{}", "[".repeat(1000))), "Invalid JSON: nested more than 1000 levels deep at position 1006");
}

/// Java's recursive descent takes a stack frame for every level; here the levels are on the heap,
/// so the deepest text parses — and is shown, written back, compared and dropped — on a thread
/// with a stack far too small for a thousand frames.
#[test]
fn the_deepest_text_needs_no_stack() {
    let run = || {
        // a thousand arrays; five hundred objects each holding an array
        for (open, close, repeats, one_too_many) in [("[", "]", 1000, 1000), ("{\"k\":[", "]}", 500, 3000)] {
            let text = format!("{}{}", open.repeat(repeats), close.repeat(repeats));
            let v = parse(&text).unwrap();
            assert_eq!(json(&v).unwrap(), text);
            assert!(display(&v).unwrap().len() > text.len());
            assert!(values_equal(&v, &parse(&text).unwrap()).unwrap());
            let message = format!("Invalid JSON: nested more than 1000 levels deep at position {one_too_many}");
            assert_eq!(err(&format!("[{text}]")), message);
            assert_eq!(err(&open.repeat(500_000)), message);
        }
    };
    std::thread::Builder::new().stack_size(64 * 1024).spawn(run).unwrap().join().unwrap();
}

// ---- numbers ------------------------------------------------------------------------------------

/// Integer text inside ±(2^53 − 1) is an integer, beyond it a decimal (spec v0.33.0) — the nearest
/// one, as `Double.valueOf` rounds; a fraction or an exponent always makes a decimal.
#[test]
fn integer_text_inside_the_range_is_an_integer() {
    assert_eq!(int("1"), 1);
    assert_eq!(int("-2147483649"), -2147483649);
    assert_eq!(int("5498058138880"), 5498058138880);
    assert_eq!(int("9007199254740991"), 9007199254740991);
    assert_eq!(int("-9007199254740991"), -9007199254740991);
    assert_eq!(dec("9007199254740992"), 9007199254740992.0);
    assert_eq!(dec("-9007199254740992"), -9007199254740992.0);
    assert_eq!(dec("9007199254740993"), 9007199254740992.0); // halfway: to the even neighbour
    assert_eq!(dec("9007199254740995"), 9007199254740996.0);
    assert_eq!(dec("9223372036854775807"), 9223372036854775807.0); // a long, outside the range
    assert_eq!(dec("9223372036854775808"), 9223372036854775808.0); // beyond a long
    assert_eq!(dec("123456789012345678901234567890"), 1.2345678901234568e29);
    assert_eq!(dec("1.0"), 1.0);
    assert_eq!(dec("1e2"), 100.0);
    assert_eq!(dec("9007199254740991.0"), 9007199254740991.0);
    assert_eq!(dec("1E0"), 1.0);
}

/// `-0` is the integer zero; `0.0` and `-0.0` are decimals, and the decimal keeps its sign (a
/// script sees it where `SORT_BY` puts the negative zero first: for
/// `[{"k":0.0,"n":"a"},{"k":-0.0,"n":"b"}]` the jar gives `b`, `a`, and `a`, `b` with `-0`).
#[test]
fn zeros_keep_their_types() {
    assert_eq!(int("0"), 0);
    assert_eq!(int("-0"), 0);
    assert_eq!(dec("0.0").to_bits(), 0.0f64.to_bits());
    assert_eq!(dec("-0.0").to_bits(), (-0.0f64).to_bits());
    assert_eq!(dec("0e0").to_bits(), 0.0f64.to_bits());
    assert_eq!(dec("-0e-0").to_bits(), (-0.0f64).to_bits());
    assert_eq!(json(&parse("[-0, -0.0, 0.0]").unwrap()).unwrap(), "[0,0,0]");
    assert_eq!(kinds(&parse("[0, -0, 0.0, -0.0, -0e5, 1e-999, -1e-999]").unwrap()), "d-dd-d-dii");
    let builtins = catalog();
    let order = |text: &str| {
        let sorted = builtins.invoke("SORT_BY", vec![parse(text).unwrap(), Value::from("k")]).unwrap();
        let names = sorted.as_array().unwrap().unwrap();
        names.iter().map(|row| display(&row.as_object().unwrap().get("n").unwrap()).unwrap()).collect::<String>()
    };
    assert_eq!(order(r#"[{"k":0.0,"n":"a"},{"k":-0.0,"n":"b"}]"#), "ba");
    assert_eq!(order(r#"[{"k":0.0,"n":"a"},{"k":-0,"n":"b"}]"#), "ab");
    assert_eq!(order(r#"[{"k":1e-999,"n":"a"},{"k":-1e-999,"n":"b"}]"#), "ba");
}

/// A numeral too large for a double reads as Infinity (`Double.valueOf`), one too small as zero —
/// with its sign; the largest and the smallest doubles and the halfway points beside them round
/// as Java's do.
#[test]
fn numerals_beyond_the_doubles() {
    assert_eq!(dec("1e999"), f64::INFINITY);
    assert_eq!(dec("-1e999"), f64::NEG_INFINITY);
    assert_eq!(dec(&format!("1{}", "0".repeat(309))), f64::INFINITY); // integer text beyond a double
    assert_eq!(dec(&format!("-1{}", "0".repeat(309))), f64::NEG_INFINITY);
    assert_eq!(dec("1e99999999999999999999"), f64::INFINITY);
    assert_eq!(dec("1.7976931348623157e308"), f64::MAX);
    assert_eq!(dec("1.7976931348623158e308"), f64::MAX); // below the halfway point to 2^1024
    assert_eq!(dec("1.7976931348623159e308"), f64::INFINITY);
    assert_eq!(dec(&format!("1{}", "0".repeat(308))), 1e308);
    assert_eq!(dec("1e-999").to_bits(), 0.0f64.to_bits());
    assert_eq!(dec("-1e-999").to_bits(), (-0.0f64).to_bits());
    assert_eq!(dec("1e-99999999999999999999"), 0.0);
    assert_eq!(dec("0e99999999999999999999"), 0.0);
    assert_eq!(dec("5e-324"), f64::from_bits(1));
    assert_eq!(dec("2.5e-324"), f64::from_bits(1)); // above half of the smallest double
    assert_eq!(dec("2.4e-324"), 0.0);
}

// ---- values -------------------------------------------------------------------------------------

#[test]
fn objects_keep_order_nulls_survive_and_nothing_is_a_genuine_result() {
    let v = parse(r#"{"b":1,"a":null,"b":2,"r":{"status":"done","ok":true,"value":1}}"#).unwrap();
    let o = v.as_object().unwrap();
    assert_eq!(o.keys().iter().map(|k| &**k).collect::<Vec<_>>(), ["b", "a", "r"]);
    assert!(matches!(o.get("b").as_ref(), Some(Value::Int(2))));
    assert!(matches!(o.get("a").as_ref(), Some(Value::Null)));
    assert!(!v.is_result());
    assert!(!o.get("r").unwrap().is_result());
    assert_eq!(json(&v).unwrap(), r#"{"b":2,"a":null,"r":{"status":"done","ok":true,"value":1}}"#);
}

#[test]
fn format_parse_round_trip_is_lossless() {
    let text = r#"{"s":"a\"b\\c\n\u0001é😀","n":[1,-2.5,1e+21,1e-7,null,true],"o":{}}"#;
    let v = parse(text).unwrap();
    assert_eq!(json(&v).unwrap(), text);
    assert!(values_equal(&parse(&json(&v).unwrap()).unwrap(), &v).unwrap());
}

/// A lone surrogate from a `\u` escape stays in a string value, as in Java (see `Text`), whose text
/// — what is printed — shows it as `?`; one that meets its other half makes the character.
/// Documented deviation: an object key is ordinary text, so as keys of one object two different
/// lone surrogates are one key `?` here (the jar printed `{ "?": 1, "?": 2 }` and `{"?":1,"?":2}`).
#[test]
fn lone_surrogates_stay_in_values() {
    let units = |text: &str| {
        let v = parse(text).unwrap();
        let t = v.as_text().unwrap();
        (t.as_str().to_string(), t.has_unpaired_surrogate(), t.utf16().collect::<Vec<u16>>())
    };
    assert_eq!(units(r#""a\ud83db""#), ("a?b".into(), true, vec![0x61, 0xD83D, 0x62]));
    assert_eq!(units(r#""\ude00\ud83d""#), ("??".into(), true, vec![0xDE00, 0xD83D]));
    assert_eq!(units(r#""\ud83d\ud83d\ude00""#), ("?\u{1f600}".into(), true, vec![0xD83D, 0xD83D, 0xDE00]));
    assert_eq!(units("\"\\ud83d\u{1f600}\""), ("?\u{1f600}".into(), true, vec![0xD83D, 0xD83D, 0xDE00]));
    assert_eq!(units(r#""\ud83d\ude00""#), ("\u{1f600}".into(), false, vec![0xD83D, 0xDE00]));
    let (printed, kinds) = run(&catalog(), r#"{"\ud800": 1, "\udc00": 2}"#);
    assert_eq!(printed, "{ \"status\": 'done', \"ok\": true, \"value\": { \"?\": 2 } }\n{\"?\":2}\n");
    assert_eq!(kinds, "i");
}

/// Objects above `Obj`'s 8-entry index threshold: a repeated key keeps its first position and
/// takes the last value, equality ignores key order (and `1` vs `1.0`) and still sees one changed
/// value or one renamed key. What the jar printed for
/// `PRINT(a == b, b == a, a == c, c == a, a == d, d == a, LEN(a), LEN(b))`, `PRINT(a)`,
/// `PRINT(JSON_FORMAT(b))` on these four documents.
#[test]
fn objects_above_the_index_threshold_match_the_reference() {
    let a = r#"{"k0":0,"k1":1,"k2":2,"k3":3,"k4":4,"k5":5,"k6":6,"k7":7,"k8":8,"k9":9,"k10":10,"k11":11,"k3":99,"k0":{"x":[1,2],"é😀":null},"k12":"z"}"#;
    let b = r#"{"k12":"z","k11":11.0,"k10":10.0,"k9":9.0,"k8":8.0,"k7":7.0,"k6":6.0,"k5":5.0,"k4":4.0,"k3":99.0,"k2":2.0,"k1":1.0,"k0":{"é😀":null,"x":[1.0,2]}}"#;
    let c = b.replace(r#""k5":5.0"#, r#""k5":5.5"#);
    let d = b.replace(r#""k12":"z","#, r#""k13":"z","#);
    let (a, b, c, d) = (parse(a).unwrap(), parse(b).unwrap(), parse(&c).unwrap(), parse(&d).unwrap());
    let eq = |x: &Value, y: &Value| values_equal(x, y).unwrap();
    let line = format!(
        "{} {} {} {} {} {} {} {}",
        eq(&a, &b),
        eq(&b, &a),
        eq(&a, &c),
        eq(&c, &a),
        eq(&a, &d),
        eq(&d, &a),
        a.as_object().unwrap().len(),
        b.as_object().unwrap().len()
    );
    assert_eq!(line, "true true false false false false 13 13");
    assert_eq!(
        display(&a).unwrap(),
        r#"{ "k0": { "x": [ 1, 2 ], "é😀": null }, "k1": 1, "k2": 2, "k3": 99, "k4": 4, "k5": 5, "k6": 6, "k7": 7, "k8": 8, "k9": 9, "k10": 10, "k11": 11, "k12": 'z' }"#
    );
    assert_eq!(
        json(&b).unwrap(),
        r#"{"k12":"z","k11":11,"k10":10,"k9":9,"k8":8,"k7":7,"k6":6,"k5":5,"k4":4,"k3":99,"k2":2,"k1":1,"k0":{"é😀":null,"x":[1,2]}}"#
    );
}

/// The parser is a host API too (`-p`, the wasm bridge): it gives the value JSON_PARSE wraps,
/// and the error JSON_PARSE reports as the Result's value.
#[test]
fn json_parse_wraps_what_the_parser_gives() {
    let builtins = catalog();
    for &(text, printed, _) in JAR_CASES {
        let expected = match parse(text) {
            Ok(v) if printed.starts_with("{ \"status\": 'done'") => format!("{}\n{}\n", display(&result::ok(v.clone())).unwrap(), json(&v).unwrap()),
            Ok(v) => {
                // a numeral too large to represent: the parser reads it, JSON_PARSE refuses it
                assert!(json(&v).is_err(), "{text:?}");
                assert!(printed.contains("'JSON_PARSE() value") && printed.ends_with("is a number too large to represent' }\n"), "{text:?}");
                continue;
            }
            Err(e) => format!("{}\n", display(&result::error(&e.message)).unwrap()),
        };
        assert_eq!(run(&builtins, text).0, expected, "{text:?}");
    }
}

/// `(JSON text, what the jar printed, the kinds of the value's numbers)`.
#[rustfmt::skip]
const JAR_CASES: &[(&str, &str, &str)] = &[
    ("42", "{ \"status\": 'done', \"ok\": true, \"value\": 42 }\n42\n", "i"),
    ("-7", "{ \"status\": 'done', \"ok\": true, \"value\": -7 }\n-7\n", "i"),
    ("0", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "i"),
    ("-0", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "i"),
    ("007", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("+5", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("2147483647", "{ \"status\": 'done', \"ok\": true, \"value\": 2147483647 }\n2147483647\n", "i"),
    ("-2147483648", "{ \"status\": 'done', \"ok\": true, \"value\": -2147483648 }\n-2147483648\n", "i"),
    ("2147483648", "{ \"status\": 'done', \"ok\": true, \"value\": 2147483648 }\n2147483648\n", "i"),
    ("-2147483649", "{ \"status\": 'done', \"ok\": true, \"value\": -2147483649 }\n-2147483649\n", "i"),
    ("99999999999", "{ \"status\": 'done', \"ok\": true, \"value\": 99999999999 }\n99999999999\n", "i"),
    ("123456789012345678901234567890", "{ \"status\": 'done', \"ok\": true, \"value\": 1.2345678901234568e+29 }\n1.2345678901234568e+29\n", "d"),
    ("1.5", "{ \"status\": 'done', \"ok\": true, \"value\": 1.5 }\n1.5\n", "d"),
    ("-1.5e-3", "{ \"status\": 'done', \"ok\": true, \"value\": -0.0015 }\n-0.0015\n", "d"),
    ("1e5", "{ \"status\": 'done', \"ok\": true, \"value\": 100000 }\n100000\n", "d"),
    ("1E+5", "{ \"status\": 'done', \"ok\": true, \"value\": 100000 }\n100000\n", "d"),
    (".5", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("5.", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 2' }\n", ""),
    ("1.e5", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 2' }\n", ""),
    ("+.5e-3", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("1e21", "{ \"status\": 'done', \"ok\": true, \"value\": 1e+21 }\n1e+21\n", "d"),
    ("1e-7", "{ \"status\": 'done', \"ok\": true, \"value\": 1e-7 }\n1e-7\n", "d"),
    ("1e999", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("-1e999", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("1e-999", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d"),
    ("-1e-999", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d-"),
    ("0.1", "{ \"status\": 'done', \"ok\": true, \"value\": 0.1 }\n0.1\n", "d"),
    ("-0.0", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d-"),
    ("1e2", "{ \"status\": 'done', \"ok\": true, \"value\": 100 }\n100\n", "d"),
    ("100.0", "{ \"status\": 'done', \"ok\": true, \"value\": 100 }\n100\n", "d"),
    ("true", "{ \"status\": 'done', \"ok\": true, \"value\": true }\ntrue\n", ""),
    ("false", "{ \"status\": 'done', \"ok\": true, \"value\": false }\nfalse\n", ""),
    ("null", "{ \"status\": 'done', \"ok\": true, \"value\": null }\nnull\n", ""),
    ("\"hello\"", "{ \"status\": 'done', \"ok\": true, \"value\": 'hello' }\n\"hello\"\n", ""),
    ("\"\"", "{ \"status\": 'done', \"ok\": true, \"value\": '' }\n\"\"\n", ""),
    ("\"\\\"\\\\\\/\\b\\f\\n\\r\\t\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\"\\/\u{8}\u{c}\n\r\t' }\n\"\\\"\\\\/\\b\\f\\n\\r\\t\"\n", ""),
    ("\"\\u0041\\u00e9\\u4e2d\"", "{ \"status\": 'done', \"ok\": true, \"value\": 'A\u{e9}\u{4e2d}' }\n\"A\u{e9}\u{4e2d}\"\n", ""),
    ("\"\\ud83d\\ude00\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{1f600}' }\n\"\u{1f600}\"\n", ""),
    ("\"a\\ud83db\"", "{ \"status\": 'done', \"ok\": true, \"value\": 'a?b' }\n\"a?b\"\n", ""),
    ("\"a\\ude00b\"", "{ \"status\": 'done', \"ok\": true, \"value\": 'a?b' }\n\"a?b\"\n", ""),
    ("\"\\ud83d\"", "{ \"status\": 'done', \"ok\": true, \"value\": '?' }\n\"?\"\n", ""),
    ("\"\\ud83d\\u0041\"", "{ \"status\": 'done', \"ok\": true, \"value\": '?A' }\n\"?A\"\n", ""),
    ("\"\\ud83d\\ud83d\\ude00\"", "{ \"status\": 'done', \"ok\": true, \"value\": '?\u{1f600}' }\n\"?\u{1f600}\"\n", ""),
    ("\"\\u+041\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u-041\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u-000\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u0000\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{0}' }\n\"\\u0000\"\n", ""),
    ("\"\\u001f\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{1f}' }\n\"\\u001f\"\n", ""),
    ("\"\\u007f\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{7f}' }\n\"\u{7f}\"\n", ""),
    ("\"\\uFFFF\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{ffff}' }\n\"\u{ffff}\"\n", ""),
    ("\"\\uffbf\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{ffbf}' }\n\"\u{ffbf}\"\n", ""),
    ("\"\\u\u{660}\u{660}\u{664}\u{661}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u\u{ff21}\u{ff10}\u{ff14}\u{ff11}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u00Ff\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{ff}' }\n\"\u{ff}\"\n", ""),
    ("\"\\u\u{ff26}\u{ff26}\u{ff11}\u{ff10}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"raw\ttab\nnewline\rcr\u{1}ctl\u{7f}del\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 4' }\n", ""),
    ("\"\u{e9}\u{4e2d}\u{1f600}\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{e9}\u{4e2d}\u{1f600}' }\n\"\u{e9}\u{4e2d}\u{1f600}\"\n", ""),
    ("\"quote'single\"", "{ \"status\": 'done', \"ok\": true, \"value\": 'quote'single' }\n\"quote'single\"\n", ""),
    ("[]", "{ \"status\": 'done', \"ok\": true, \"value\": [] }\n[]\n", ""),
    ("{}", "{ \"status\": 'done', \"ok\": true, \"value\": {} }\n{}\n", ""),
    ("[1,2,3]", "{ \"status\": 'done', \"ok\": true, \"value\": [ 1, 2, 3 ] }\n[1,2,3]\n", "iii"),
    ("[ 1 , 2 , 3 ]", "{ \"status\": 'done', \"ok\": true, \"value\": [ 1, 2, 3 ] }\n[1,2,3]\n", "iii"),
    ("{\"a\":1,\"b\":[true,false,null],\"c\":{\"d\":\"e\"}}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"a\": 1, \"b\": [ true, false, null ], \"c\": { \"d\": 'e' } } }\n{\"a\":1,\"b\":[true,false,null],\"c\":{\"d\":\"e\"}}\n", "i"),
    ("{\"a\":1,\"a\":2}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"a\": 2 } }\n{\"a\":2}\n", "i"),
    ("{\"a\":1,\"b\":2,\"a\":3}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"a\": 3, \"b\": 2 } }\n{\"a\":3,\"b\":2}\n", "ii"),
    ("[[],[[]],{}]", "{ \"status\": 'done', \"ok\": true, \"value\": [ [], [ [] ], {} ] }\n[[],[[]],{}]\n", ""),
    ("{\"\":0}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"\": 0 } }\n{\"\":0}\n", "i"),
    ("{\"k\\n\":\"v\\t\"}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"k\n\": 'v\t' } }\n{\"k\\n\":\"v\\t\"}\n", ""),
    ("[1.0, 2.50, -0.0, 1e400]", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.4 is a number too large to represent' }\n", ""),
    ("{\"x\":{\"y\":{\"z\":[1,{\"w\":null}]}}}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"x\": { \"y\": { \"z\": [ 1, { \"w\": null } ] } } } }\n{\"x\":{\"y\":{\"z\":[1,{\"w\":null}]}}}\n", "i"),
    ("[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]", "{ \"status\": 'done', \"ok\": true, \"value\": [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [ [] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] ] }\n[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]\n", ""),
    (" \t\n\r 1 \t\n\r ", "{ \"status\": 'done', \"ok\": true, \"value\": 1 }\n1\n", "i"),
    ("\u{b}1\u{c}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{1c}\u{1d}\u{1e}\u{1f}1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{2003}1\u{3000}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{2028}1\u{2029}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{1680}1\u{205f}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("[\u{2000}\u{2001}\u{2002}\u{2003}\u{2004}\u{2005}\u{2006}\u{2008}\u{2009}\u{200a}1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("\u{a0}1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{2007}1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{202f}1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{feff}1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{85}1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{180e}1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("1\u{a0}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("[1\u{3000}]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 2' }\n", ""),
    ("", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 0' }\n", ""),
    (" ", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 1' }\n", ""),
    ("{", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("[", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 1' }\n", ""),
    ("\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unterminated string at position 1' }\n", ""),
    ("\"abc", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unterminated string at position 4' }\n", ""),
    ("\"abc\\", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unterminated escape at position 5' }\n", ""),
    ("\"\\u12", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 5' }\n", ""),
    ("\"\\x\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\x at position 3' }\n", ""),
    ("\"\\\u{1f600}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\? at position 3' }\n", ""),
    ("\"\\\u{e9}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\\u{e9} at position 3' }\n", ""),
    ("tru", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 0' }\n", ""),
    ("nul", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 0' }\n", ""),
    ("nope", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 0' }\n", ""),
    ("fals", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 0' }\n", ""),
    ("True", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("x", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("@", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("-", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("-x", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("u", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{1f600}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{e9}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("{invalid}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("{\"a\" 1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ':' at position 5' }\n", ""),
    ("{\"a\":1 \"b\":2}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or '}' at position 7' }\n", ""),
    ("{\"a\":1,}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 7' }\n", ""),
    ("{,}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("{\"a\"}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ':' at position 4' }\n", ""),
    ("{\"a\":}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 5' }\n", ""),
    ("{1:2}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("{\"a\":1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or '}' at position 6' }\n", ""),
    ("[1 2]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 3' }\n", ""),
    ("[1,]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 3' }\n", ""),
    ("[,1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("[1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 2' }\n", ""),
    ("[1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 2' }\n", ""),
    ("[1,", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 3' }\n", ""),
    ("{\"a\":", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 5' }\n", ""),
    ("{\"a\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 4' }\n", ""),
    ("{\"a\":1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 6' }\n", ""),
    ("{\"a\":1,", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 7' }\n", ""),
    ("1 2", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("\"a\" x", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 4' }\n", ""),
    ("truex", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 4' }\n", ""),
    ("nullnull", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 4' }\n", ""),
    ("[]]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("{}x", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("1 \u{1f600}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("[1 \u{1f600}]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 3' }\n", ""),
    ("{\"\u{1f600}\" 1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ':' at position 6' }\n", ""),
    ("\"\u{1f600}\" x", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 5' }\n", ""),
    ("\u{1f600}\u{1f600}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("{\"\u{e9}\":1 \"x\"}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or '}' at position 7' }\n", ""),
    ("[ \"a\" , \u{4e2d} ]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 8' }\n", ""),
    ("\u{3000}x", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("[0, -0, 0.5, 1E5, 1e+5, 2.5e-3, -12]", "{ \"status\": 'done', \"ok\": true, \"value\": [ 0, 0, 0.5, 100000, 100000, 0.0025, -12 ] }\n[0,0,0.5,100000,100000,0.0025,-12]\n", "iddddii"),
    ("01", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("-01", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("1.", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 2' }\n", ""),
    ("+1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("1e", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 2' }\n", ""),
    ("1e+", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 3' }\n", ""),
    ("1e-", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 3' }\n", ""),
    ("--1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("1-2", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("1e5.5", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 3' }\n", ""),
    ("1+", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("[1, 2e5.5]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 7' }\n", ""),
    ("[1, 2e]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 6' }\n", ""),
    ("{\"x\": Infinity}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 6' }\n", ""),
    ("{\"x\": NaN}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 6' }\n", ""),
    ("-Infinity", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("0x10", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("1_000", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("00", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("-00", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("0.", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 2' }\n", ""),
    ("-.5", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("1.5.5", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 3' }\n", ""),
    ("-e5", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("1E", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 2' }\n", ""),
    ("0e", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 2' }\n", ""),
    ("0e0", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d"),
    ("-0e-0", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d-"),
    ("-0.0e-0", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d-"),
    ("0.0", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d"),
    ("1.0", "{ \"status\": 'done', \"ok\": true, \"value\": 1 }\n1\n", "d"),
    ("1e0", "{ \"status\": 'done', \"ok\": true, \"value\": 1 }\n1\n", "d"),
    ("5e-1", "{ \"status\": 'done', \"ok\": true, \"value\": 0.5 }\n0.5\n", "d"),
    ("[1.e5]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 3' }\n", ""),
    ("{\"a\":01}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or '}' at position 6' }\n", ""),
    ("{\"a\":1.}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 7' }\n", ""),
    ("[-]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 2' }\n", ""),
    ("[+1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("[.5]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("2.50", "{ \"status\": 'done', \"ok\": true, \"value\": 2.5 }\n2.5\n", "d"),
    ("1e05", "{ \"status\": 'done', \"ok\": true, \"value\": 100000 }\n100000\n", "d"),
    ("1e+05", "{ \"status\": 'done', \"ok\": true, \"value\": 100000 }\n100000\n", "d"),
    ("1e-05", "{ \"status\": 'done', \"ok\": true, \"value\": 0.00001 }\n0.00001\n", "d"),
    ("0.10", "{ \"status\": 'done', \"ok\": true, \"value\": 0.1 }\n0.1\n", "d"),
    ("10.0e-1", "{ \"status\": 'done', \"ok\": true, \"value\": 1 }\n1\n", "d"),
    ("5498058138880", "{ \"status\": 'done', \"ok\": true, \"value\": 5498058138880 }\n5498058138880\n", "i"),
    ("9007199254740991", "{ \"status\": 'done', \"ok\": true, \"value\": 9007199254740991 }\n9007199254740991\n", "i"),
    ("-9007199254740991", "{ \"status\": 'done', \"ok\": true, \"value\": -9007199254740991 }\n-9007199254740991\n", "i"),
    ("9007199254740992", "{ \"status\": 'done', \"ok\": true, \"value\": 9007199254740992 }\n9007199254740992\n", "d"),
    ("-9007199254740992", "{ \"status\": 'done', \"ok\": true, \"value\": -9007199254740992 }\n-9007199254740992\n", "d"),
    ("9007199254740993", "{ \"status\": 'done', \"ok\": true, \"value\": 9007199254740992 }\n9007199254740992\n", "d"),
    ("9007199254740994", "{ \"status\": 'done', \"ok\": true, \"value\": 9007199254740994 }\n9007199254740994\n", "d"),
    ("9007199254740995", "{ \"status\": 'done', \"ok\": true, \"value\": 9007199254740996 }\n9007199254740996\n", "d"),
    ("9223372036854775807", "{ \"status\": 'done', \"ok\": true, \"value\": 9223372036854776000 }\n9223372036854776000\n", "d"),
    ("9223372036854775808", "{ \"status\": 'done', \"ok\": true, \"value\": 9223372036854776000 }\n9223372036854776000\n", "d"),
    ("-9223372036854775808", "{ \"status\": 'done', \"ok\": true, \"value\": -9223372036854776000 }\n-9223372036854776000\n", "d"),
    ("-9223372036854775809", "{ \"status\": 'done', \"ok\": true, \"value\": -9223372036854776000 }\n-9223372036854776000\n", "d"),
    ("18446744073709551616", "{ \"status\": 'done', \"ok\": true, \"value\": 18446744073709552000 }\n18446744073709552000\n", "d"),
    ("100000000000000000000", "{ \"status\": 'done', \"ok\": true, \"value\": 100000000000000000000 }\n100000000000000000000\n", "d"),
    ("1e15", "{ \"status\": 'done', \"ok\": true, \"value\": 1000000000000000 }\n1000000000000000\n", "d"),
    ("9007199254740991.0", "{ \"status\": 'done', \"ok\": true, \"value\": 9007199254740991 }\n9007199254740991\n", "d"),
    ("9007199254740991e0", "{ \"status\": 'done', \"ok\": true, \"value\": 9007199254740991 }\n9007199254740991\n", "d"),
    ("[9007199254740991, 9007199254740992, 1e3, 1000]", "{ \"status\": 'done', \"ok\": true, \"value\": [ 9007199254740991, 9007199254740992, 1000, 1000 ] }\n[9007199254740991,9007199254740992,1000,1000]\n", "iddi"),
    ("1e308", "{ \"status\": 'done', \"ok\": true, \"value\": 1e+308 }\n1e+308\n", "d"),
    ("1.7976931348623157e308", "{ \"status\": 'done', \"ok\": true, \"value\": 1.7976931348623157e+308 }\n1.7976931348623157e+308\n", "d"),
    ("1.7976931348623158e308", "{ \"status\": 'done', \"ok\": true, \"value\": 1.7976931348623157e+308 }\n1.7976931348623157e+308\n", "d"),
    ("1.7976931348623159e308", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("2e308", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("1e309", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("-1E400", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("100000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000", "{ \"status\": 'done', \"ok\": true, \"value\": 1e+308 }\n1e+308\n", "d"),
    ("1000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("-1000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("1e99999999999999999999", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value is a number too large to represent' }\n", ""),
    ("1e-99999999999999999999", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d"),
    ("0e99999999999999999999", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d"),
    ("5e-324", "{ \"status\": 'done', \"ok\": true, \"value\": 4.9e-324 }\n4.9e-324\n", "d"),
    ("4.9e-324", "{ \"status\": 'done', \"ok\": true, \"value\": 4.9e-324 }\n4.9e-324\n", "d"),
    ("2.5e-324", "{ \"status\": 'done', \"ok\": true, \"value\": 4.9e-324 }\n4.9e-324\n", "d"),
    ("2.4e-324", "{ \"status\": 'done', \"ok\": true, \"value\": 0 }\n0\n", "d"),
    ("1e-323", "{ \"status\": 'done', \"ok\": true, \"value\": 9.9e-324 }\n9.9e-324\n", "d"),
    ("2.2250738585072014e-308", "{ \"status\": 'done', \"ok\": true, \"value\": 2.2250738585072014e-308 }\n2.2250738585072014e-308\n", "d"),
    ("[1e-999, 123456789012345678901234567890, 1.7976931348623157e308, -0, 0.5, 1E5, 1e+5, 2.5e-3, -0.0e-0]", "{ \"status\": 'done', \"ok\": true, \"value\": [ 0, 1.2345678901234568e+29, 1.7976931348623157e+308, 0, 0.5, 100000, 100000, 0.0025, 0 ] }\n[0,1.2345678901234568e+29,1.7976931348623157e+308,0,0.5,100000,100000,0.0025,0]\n", "d-ddddiddd"),
    ("{\"rows\": [{\"size\": 1}, {\"size\": -1E400}]}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.rows.2.size is a number too large to represent' }\n", ""),
    ("{\"unit price\": 1e309, \"later\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"unit price\" is a number too large to represent' }\n", ""),
    ("[1, 1000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000]", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.2 is a number too large to represent' }\n", ""),
    ("{\"rows\": [1, {\"size\": -1e999}]}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.rows.2.size is a number too large to represent' }\n", ""),
    ("{\"size\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.size is a number too large to represent' }\n", ""),
    ("[[[1e999]]]", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.1.1.1 is a number too large to represent' }\n", ""),
    ("{\"\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"\" is a number too large to represent' }\n", ""),
    ("{\"a\": {\"\": [1, 2, 1e999]}}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.a.\"\".3 is a number too large to represent' }\n", ""),
    ("{\"2\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"2\" is a number too large to represent' }\n", ""),
    ("{\"a\\\"b\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"a\\\"b\" is a number too large to represent' }\n", ""),
    ("{\"_x9\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value._x9 is a number too large to represent' }\n", ""),
    ("{\"\u{d569}\u{acc4}\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"\u{d569}\u{acc4}\" is a number too large to represent' }\n", ""),
    ("{\"a\\nb\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"a\\nb\" is a number too large to represent' }\n", ""),
    ("{\"a\\u0001b\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"a\\u0001b\" is a number too large to represent' }\n", ""),
    ("{\"\u{1f600}\": [1e999]}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"\u{1f600}\".1 is a number too large to represent' }\n", ""),
    ("{\"a b\": {\"c-d\": 1e999}}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.\"a b\".\"c-d\" is a number too large to represent' }\n", ""),
    ("{\"A1\": 1e999, \"B\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.A1 is a number too large to represent' }\n", ""),
    ("{\"a\": 1, \"a\": 1e999}", "{ \"status\": 'error', \"ok\": false, \"value\": 'JSON_PARSE() value.a is a number too large to represent' }\n", ""),
    ("{\"a\": 1e999, \"a\": 1}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"a\": 1 } }\n{\"a\":1}\n", "i"),
    ("[1e999, \"x", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unterminated string at position 10' }\n", ""),
    ("[1e999, 01]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 9' }\n", ""),
    ("{\"k\": 1e400, \"k2\": tru}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 19' }\n", ""),
    (" \t\n\r[1] \r\n", "{ \"status\": 'done', \"ok\": true, \"value\": [ 1 ] }\n[1]\n", "i"),
    ("\u{b}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{c}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{1c}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{1f}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{a0}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{2002}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{3000}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{feff}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{85}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("\u{2028}[1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("[1\u{b}]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 2' }\n", ""),
    ("[1,\u{c}2]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 3' }\n", ""),
    ("[\u{3000}1]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("{\"a\"\u{a0}:1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ':' at position 4' }\n", ""),
    ("{\"a\":\u{2028}1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 5' }\n", ""),
    ("1\u{b}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("1\u{3000}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 1' }\n", ""),
    ("{\u{b}}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("[\u{c}]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("\u{0}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("[\u{0}]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    (" \u{1}1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("\"a\\tb\\u0041\\u00E9\"", "{ \"status\": 'done', \"ok\": true, \"value\": 'a\tbA\u{e9}' }\n\"a\\tbA\u{e9}\"\n", ""),
    ("\"a\tb\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 2' }\n", ""),
    ("\"\u{0}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 1' }\n", ""),
    ("\"a\nb\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 2' }\n", ""),
    ("\"a\rb\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 2' }\n", ""),
    ("\"\u{1f}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 1' }\n", ""),
    ("\"\u{7f}\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{7f}' }\n\"\u{7f}\"\n", ""),
    ("\"\u{80}\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{80}' }\n\"\u{80}\"\n", ""),
    ("\"a\u{b}b\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 2' }\n", ""),
    ("{\"a\tb\":1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 3' }\n", ""),
    ("{\"a\":\"b\u{1}\"}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 7' }\n", ""),
    ("[\"\u{e9}\u{1f600}\u{2}\"]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: control character in string at position 5' }\n", ""),
    ("\"\\uZZZZ\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u41\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 5' }\n", ""),
    ("\"\\u\u{ff21}041\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u0\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 4' }\n", ""),
    ("\"\\u0", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 4' }\n", ""),
    ("\"\\u", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u00", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 5' }\n", ""),
    ("\"\\u004", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 6' }\n", ""),
    ("\"\\u004\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 6' }\n", ""),
    ("\"\\u00G1\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 5' }\n", ""),
    ("\"\\u004g\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 6' }\n", ""),
    ("\"\\u A\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u\u{ff10}\u{ff10}\u{ff14}\u{ff11}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 3' }\n", ""),
    ("\"\\u12\u{1f600}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 5' }\n", ""),
    ("\"\\uD83D\\uDE00\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{1f600}' }\n\"\u{1f600}\"\n", ""),
    ("\"\\ud83d\\uDE00\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{1f600}' }\n\"\u{1f600}\"\n", ""),
    ("\"\u{1f600}\\u00e9\\uzz\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 11' }\n", ""),
    ("[\"\u{e9}\", \"\\u+-12\"]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad unicode escape at position 9' }\n", ""),
    ("\"\\x41\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\x at position 3' }\n", ""),
    ("\"\\U0041\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\U at position 3' }\n", ""),
    ("\"\\0\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\0 at position 3' }\n", ""),
    ("\"\\a\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\a at position 3' }\n", ""),
    ("\"\\'\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\' at position 3' }\n", ""),
    ("\"\\ \"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\  at position 3' }\n", ""),
    ("\"\\\t\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\\t at position 3' }\n", ""),
    ("\"\\\n\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\\n at position 3' }\n", ""),
    ("\"\\\u{1}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\\u{1} at position 3' }\n", ""),
    ("\"\u{1f600}\\\u{1f600}\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\? at position 5' }\n", ""),
    ("\"\\N\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\N at position 3' }\n", ""),
    ("\"\\T\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: bad escape \\T at position 3' }\n", ""),
    ("\"a\\", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unterminated escape at position 3' }\n", ""),
    ("{1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("[1, 2 3]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 6' }\n", ""),
    ("{\"a\":1,,}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 7' }\n", ""),
    ("[\"a\" \"b\"]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 5' }\n", ""),
    ("{\"a\":1;}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or '}' at position 6' }\n", ""),
    ("[1;2]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 2' }\n", ""),
    ("{\"a\"=1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ':' at position 4' }\n", ""),
    ("[\"\u{1f600}\" \u{1f600}]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 6' }\n", ""),
    ("{\"\u{1f600}\":1 \u{1f600}}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or '}' at position 8' }\n", ""),
    ("[\"\u{1f600}\u{1f600}\", 1e]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 11' }\n", ""),
    ("{\"\u{e9}\u{1f600}\": tru}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 8' }\n", ""),
    ("[\u{1f600}]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("{\"a\":\u{1f600}}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 5' }\n", ""),
    ("{\u{1f600}}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("[\"\u{1f600}\", {\"\u{1f600}\": [1, 2 3]}]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected ',' or ']' at position 20' }\n", ""),
    ("[1]]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 3' }\n", ""),
    ("{}}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("[1],", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 3' }\n", ""),
    ("null,", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 4' }\n", ""),
    ("true false", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 5' }\n", ""),
    ("\"a\"\"b\"", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 3' }\n", ""),
    ("[][]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("{}{}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("1 1", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 2' }\n", ""),
    ("nulll", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 4' }\n", ""),
    ("truee", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 4' }\n", ""),
    ("falsee", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: trailing characters at position 5' }\n", ""),
    ("n", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 0' }\n", ""),
    ("t", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 0' }\n", ""),
    ("f", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 0' }\n", ""),
    ("none", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 0' }\n", ""),
    ("TRUE", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("Null", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 0' }\n", ""),
    ("[nul]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 1' }\n", ""),
    ("[tru]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 1' }\n", ""),
    ("{\"a\":fals}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid literal at position 5' }\n", ""),
    ("[null,]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 6' }\n", ""),
    ("{\"a\":null,}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 10' }\n", ""),
    ("[,]", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: invalid number at position 1' }\n", ""),
    ("{:}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("{,\"a\":1}", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 1' }\n", ""),
    ("[[", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 2' }\n", ""),
    ("[{", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 2' }\n", ""),
    ("{\"a\":[", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 6' }\n", ""),
    ("{\"a\":{", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: expected object key at position 6' }\n", ""),
    ("\"a", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unterminated string at position 2' }\n", ""),
    ("\n", "{ \"status\": 'error', \"ok\": false, \"value\": 'Invalid JSON: unexpected end of input at position 1' }\n", ""),
    ("[[]]", "{ \"status\": 'done', \"ok\": true, \"value\": [ [] ] }\n[[]]\n", ""),
    ("[{}]", "{ \"status\": 'done', \"ok\": true, \"value\": [ {} ] }\n[{}]\n", ""),
    ("{\"a\":{}}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"a\": {} } }\n{\"a\":{}}\n", ""),
    ("{\"a\":[]}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"a\": [] } }\n{\"a\":[]}\n", ""),
    ("[null]", "{ \"status\": 'done', \"ok\": true, \"value\": [ null ] }\n[null]\n", ""),
    ("[true,false]", "{ \"status\": 'done', \"ok\": true, \"value\": [ true, false ] }\n[true,false]\n", ""),
    ("{\"b\":1,\"a\":2,\"b\":3}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"b\": 3, \"a\": 2 } }\n{\"b\":3,\"a\":2}\n", "ii"),
    ("{\"a\":{\"a\":{\"a\":1}}}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"a\": { \"a\": { \"a\": 1 } } } }\n{\"a\":{\"a\":{\"a\":1}}}\n", "i"),
    ("[1,[2,[3,[4]]]]", "{ \"status\": 'done', \"ok\": true, \"value\": [ 1, [ 2, [ 3, [ 4 ] ] ] ] }\n[1,[2,[3,[4]]]]\n", "iiii"),
    ("{\"k\":\"v\",\"n\":null,\"t\":true,\"f\":false,\"i\":1,\"d\":1.5,\"a\":[1,\"x\"],\"o\":{\"z\":0}}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"k\": 'v', \"n\": null, \"t\": true, \"f\": false, \"i\": 1, \"d\": 1.5, \"a\": [ 1, 'x' ], \"o\": { \"z\": 0 } } }\n{\"k\":\"v\",\"n\":null,\"t\":true,\"f\":false,\"i\":1,\"d\":1.5,\"a\":[1,\"x\"],\"o\":{\"z\":0}}\n", "iidi"),
    ("\"\\u0000\\u001f\\u007f\\u0080\\uffff\"", "{ \"status\": 'done', \"ok\": true, \"value\": '\u{0}\u{1f}\u{7f}\u{80}\u{ffff}' }\n\"\\u0000\\u001f\u{7f}\u{80}\u{ffff}\"\n", ""),
    ("\"\\ude00\"", "{ \"status\": 'done', \"ok\": true, \"value\": '?' }\n\"?\"\n", ""),
    ("\"\\ude00\\ud83d\"", "{ \"status\": 'done', \"ok\": true, \"value\": '??' }\n\"??\"\n", ""),
    ("{\"\\u0061\": 1, \"a\": 2}", "{ \"status\": 'done', \"ok\": true, \"value\": { \"a\": 2 } }\n{\"a\":2}\n", "i"),
];
