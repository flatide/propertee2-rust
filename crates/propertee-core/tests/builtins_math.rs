//! The math built-ins, `RANDOM`, `MILTIME`, `TO_NUMBER` and the positions of `SUBSTRING`/`SLICE`
//! as of Java 0.47.0 (spec v0.30.0 rounding to digits and `TRUNC`, v0.33.0 the integer range,
//! v0.34.0 positions, v0.36.0 finite numbers and arrays in `SUM`/`MAX`/`MIN`).
//!
//! The first block is Java `builtin/BuiltinsTest`: its new tests, and the new lines of the tests
//! `builtins_test.rs` already holds. The second runs the scripts of `tests/numbers/`: each was
//! run through the reference jar (`propertee2.jar`, Release 0.47.0, 3 identical runs;
//! `math_range` and `positions` again with Release 0.53.0, where `TYPE_OF(null)` is "object"), and its
//! `.expected` file is the jar's output with stderr merged in (`2>&1`), as `Engine::run` returns
//! it; `tools/diff-run.sh crates/propertee-core/tests/numbers` runs them against the jar again.
//! The rest pins what a script cannot reach: the kind of a result (integer or decimal), NaN and
//! Infinity (a script makes Infinity only with a decimal literal past the double range — see
//! `interp_interpreter.rs` for what the jar dies of there), a `FILE_LINES` array as an argument,
//! and the draws of `RANDOM`.

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::Builtins;
use propertee_core::value::{Obj, Value, INTEGER_OVERFLOW, MAX_INTEGER, NUMBER_OVERFLOW};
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

/// `show` of a call's result.
fn r(name: &str, args: Vec<Value>) -> String {
    show(&c(name, args))
}

/// An integer of any size in the range.
fn big(i: i64) -> Value {
    Value::Int(i)
}

/// The script `tests/numbers/<name>.tee` prints what the jar printed.
fn check(name: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("numbers");
    let read = |file: String| std::fs::read_to_string(dir.join(&file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    let out = Engine::new().run(&read(format!("{name}.tee")), &Obj::new()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert_eq!(out, read(format!("{name}.expected")), "{name}");
}

// ---- BuiltinsTest ---------------------------------------------------------------------------------

#[test]
fn rounding_digits() {
    // spec v0.30.0: 145_round_digits, 146_round_ties
    assert_eq!(r("FLOOR", vec![dec(3.48), int(1)]), "d3.4");
    assert_eq!(r("FLOOR", vec![dec(-3.48), int(1)]), "d-3.5");
    assert_eq!(r("CEIL", vec![dec(-3.48), int(1)]), "d-3.4");
    assert_eq!(r("TRUNC", vec![dec(-3.48), int(1)]), "d-3.4");
    assert_eq!(r("ROUND", vec![dec(3.48), int(1)]), "d3.5");
    assert_eq!(r("FLOOR", vec![dec(0.29), int(2)]), "d0.29"); // the shown digits, not 0.28999…
    assert_eq!(r("ROUND", vec![dec(1.005), int(2)]), "d1.01");
    assert_eq!(r("ROUND", vec![dec(1234.5), int(-2)]), "d1200.0");
    assert_eq!(r("ROUND", vec![int(5), int(2)]), "d5.0"); // with digits: a decimal
    assert_eq!(r("TRUNC", vec![dec(-3.9)]), "-3"); // without: an integer
    assert_eq!(r("ROUND", vec![dec(-2.5)]), "-3"); // a tie away from zero
    assert_eq!(r("ROUND", vec![dec(0.49999999999999994)]), "0");
    assert_eq!(r("ROUND", vec![dec(3000000000.7), int(0)]), "d3000000001.0"); // no integer overflow
    // spec v0.36.0: a result too large to represent is an error, not Infinity; NaN is no integer
    assert_eq!(e("CEIL", vec![dec(f64::MAX), int(-308)]), "Number overflow: the result is too large to represent");
    assert_eq!(r("FLOOR", vec![dec(f64::MAX), int(-308)]), "d1e308");
    for f in ["FLOOR", "CEIL", "ROUND", "TRUNC"] {
        assert_eq!(e(f, vec![dec(f64::NAN)]), INTEGER_OVERFLOW, "{f}");
    }
    assert_eq!(r("ROUND", vec![dec(3.48), dec(1e300)]), "d3.48"); // any whole digits
    assert_eq!(e("ROUND", vec![dec(3.48), dec(1.5)]), "ROUND() digits must be an integer");
    assert_eq!(e("CEIL", vec![dec(3.48), int(1), int(9)]), "CEIL() takes at most 2 arguments");
    assert_eq!(r("TRUNC", vec![dec(3000000000.5)]), "3000000000"); // spec v0.33.0: inside the range
    assert_eq!(e("TRUNC", vec![dec(1e16)]), "Integer overflow: the result is outside ±9,007,199,254,740,991");
}

#[test]
fn substring_and_slice_positions_are_integers_in_range() {
    // spec v0.34.0, 158_error_positions
    for bad in [int(0), int(-1), dec(2.5), dec(f64::NAN), dec(f64::INFINITY), s("2")] {
        assert_eq!(e("SUBSTRING", vec![s("hello"), bad, int(3)]), "SUBSTRING() start must be an integer of 1 or more");
    }
    for bad in [int(-1), dec(1.5), dec(f64::NAN)] {
        assert_eq!(e("SUBSTRING", vec![s("hello"), int(2), bad]), "SUBSTRING() length must be an integer of 0 or more");
    }
    assert_eq!(e("SLICE", vec![j("[1,2,3]"), int(0)]), "SLICE() start must be an integer of 1 or more");
    assert_eq!(e("SLICE", vec![j("[1,2,3]"), int(2), int(-1)]), "SLICE() count must be an integer of 0 or more");
    // past the end there is just less, and a whole decimal is an integer
    assert_eq!(r("SUBSTRING", vec![s("hello"), int(2), int(0)]), "\"\"");
    assert_eq!(r("SUBSTRING", vec![s("hello"), int(6)]), "\"\"");
    assert_eq!(r("SUBSTRING", vec![s("hello"), dec(1e300)]), "\"\"");
    assert_eq!(r("SUBSTRING", vec![s("hello"), int(4), int(10)]), "\"lo\"");
    assert_eq!(r("SUBSTRING", vec![s("hello"), dec(2.0), dec(3.0)]), "\"ell\"");
    assert_eq!(r("SLICE", vec![j("[1,2,3]"), int(4), int(1)]), "[]");
    assert_eq!(r("SLICE", vec![j("[1,2,3]"), dec(2.0), dec(1e300)]), "[2,3]");
}

#[test]
fn to_number_numerals() {
    // BuiltinsTest.toNumberNumerals, the lines of spec v0.33.0: integer text inside the range is
    // an integer (Java: an Integer within 32 bits, a Long beyond), a wider value a decimal
    assert_eq!(r("TO_NUMBER", vec![s("2147483648")]), "2147483648");
    assert_eq!(r("TO_NUMBER", vec![s("9007199254740991")]), "9007199254740991");
    assert_eq!(r("TO_NUMBER", vec![s("-9007199254740991")]), "-9007199254740991");
    assert_eq!(r("TO_NUMBER", vec![s("9007199254740992")]), "d9007199254740992.0");
    assert_eq!(r("TO_NUMBER", vec![s("100000000000000000000")]), "d1e20");
}

#[test]
fn timing() {
    // BuiltinsTest.timing, the lines of spec v0.33.0 and v0.34.0
    let b = b();
    // bounds anywhere in the range (a bound past 32 bits used to be cut to 2147483647), the ends
    // included; min may not be greater than max
    for _ in 0..200 {
        let Value::Int(n) = call(&b, "RANDOM", vec![big(4_000_000_000), big(5_000_000_000)]) else { panic!("an integer") };
        assert!((4_000_000_000..=5_000_000_000).contains(&n), "{n}");
        let Value::Int(any) = call(&b, "RANDOM", vec![big(-MAX_INTEGER), big(MAX_INTEGER)]) else { panic!("an integer") };
        assert!(any.abs() <= MAX_INTEGER, "{any}");
    }
    // every integer can come up: the whole range used to give only odd numbers, because
    // Math.random() * 2^54 steps by 2
    let (mut even, mut odd) = (false, false);
    for _ in 0..200 {
        match call(&b, "RANDOM", vec![big(-MAX_INTEGER), big(MAX_INTEGER)]) {
            Value::Int(n) if n % 2 == 0 => even = true,
            _ => odd = true,
        }
    }
    assert!(even && odd, "even {even}, odd {odd}");
    assert_eq!(show(&call(&b, "RANDOM", vec![big(MAX_INTEGER), big(MAX_INTEGER)])), "9007199254740991");
    assert_eq!(show(&call(&b, "RANDOM", vec![dec(3.0), int(3)])), "3"); // a whole decimal will do
    for bad in [[int(0), dec(1e16)], [dec(1.2), dec(1.5)], [dec(-1.5), dec(-1.2)], [int(0), dec(f64::NAN)], [int(0), dec(f64::INFINITY)]] {
        assert_eq!(err(&b, "RANDOM", bad.to_vec()), "RANDOM() bounds must be integers within ±9,007,199,254,740,991");
    }
    assert_eq!(err(&b, "RANDOM", vec![int(5), int(1)]), "RANDOM() min cannot be greater than max");
    // MILTIME: an integer (spec v0.33.0); the support's clock stands at 1,760,000,000,000
    assert_eq!(show(&call(&b, "MILTIME", vec![])), "1760000000000");
}

// ---- scripts run through the jar ------------------------------------------------------------------

#[test]
fn rounding_to_digits_like_the_jar() {
    check("round_digits");
}

#[test]
fn rounding_to_a_whole_number_and_its_errors_like_the_jar() {
    check("round_whole");
}

#[test]
fn positions_like_the_jar() {
    check("positions");
}

#[test]
fn sum_max_min_like_the_jar() {
    check("sum_max_min");
}

#[test]
fn the_integer_range_in_abs_to_number_random_and_miltime_like_the_jar() {
    check("math_range");
}

#[test]
fn integer_or_decimal_results_like_the_jar() {
    check("kinds");
}

// ---- what a script cannot reach -------------------------------------------------------------------

#[test]
fn the_kind_of_a_rounded_number() {
    for f in ["ROUND", "FLOOR", "CEIL", "TRUNC"] {
        // without digits an integer, whatever the argument
        assert_eq!(r(f, vec![int(7)]), "7");
        assert_eq!(r(f, vec![dec(7.0)]), "7");
        assert_eq!(r(f, vec![dec(-0.0)]), "0");
        assert_eq!(r(f, vec![big(-MAX_INTEGER)]), "-9007199254740991");
        assert_eq!(r(f, vec![dec(9007199254740991.0)]), "9007199254740991");
        // with digits a decimal, for digits 0 and for an integer too; zero has no sign
        assert_eq!(r(f, vec![int(7), int(0)]), "d7.0");
        assert_eq!(r(f, vec![int(7), int(3)]), "d7.0");
        assert_eq!(r(f, vec![big(MAX_INTEGER), int(2)]), "d9007199254740991.0");
        assert_eq!(r(f, vec![dec(-0.0), int(2)]), "d0.0");
        assert_eq!(r(f, vec![int(0), int(-2)]), "d0.0");
        assert_eq!(r(f, vec![dec(1e300), int(-299)]), "d1e300");
        // digits: any whole number
        assert_eq!(r(f, vec![dec(3.5), dec(-0.0)]), r(f, vec![dec(3.5), int(0)]));
        assert_eq!(r(f, vec![dec(3.456), big(MAX_INTEGER)]), "d3.456");
        assert_eq!(r(f, vec![dec(3.456), dec(f64::MAX)]), "d3.456");
    }
    assert_eq!(r("CEIL", vec![dec(-0.001), int(2)]), "d0.0");
    assert_eq!(r("ROUND", vec![dec(-0.004), int(2)]), "d0.0");
    assert_eq!(r("FLOOR", vec![dec(-0.001), int(2)]), "d-0.01");
    assert_eq!(r("TRUNC", vec![dec(3.456), dec(-f64::MAX)]), "d0.0");
    assert_eq!(e("CEIL", vec![dec(3.456), dec(-f64::MAX)]), NUMBER_OVERFLOW);
}

#[test]
fn infinity_and_nan_come_only_from_a_host() {
    // A script's numbers are finite (spec v0.36.0); these reach a built-in only through the API.
    let (inf, nan) = (f64::INFINITY, f64::NAN);
    for f in ["ROUND", "FLOOR", "CEIL", "TRUNC"] {
        // without digits: no integer (Java `intResult`)
        for x in [inf, -inf, nan] {
            assert_eq!(e(f, vec![dec(x)]), INTEGER_OVERFLOW, "{f} {x}");
        }
        // with digits Java fails with a StringIndexOutOfBoundsException (`DecimalDigits.of`); here
        // the result, which would not be finite, is the number overflow — after the digits check
        for x in [inf, -inf, nan] {
            assert_eq!(e(f, vec![dec(x), int(2)]), NUMBER_OVERFLOW, "{f} {x}");
            assert_eq!(e(f, vec![dec(x), dec(1.5)]), format!("{f}() digits must be an integer"));
        }
        for digits in [inf, -inf, nan] {
            assert_eq!(e(f, vec![dec(3.48), dec(digits)]), format!("{f}() digits must be an integer"));
        }
    }
    // SUM's total must be finite; MAX and MIN give the number chosen as it is, ABS likewise (Java)
    assert_eq!(e("SUM", vec![dec(inf), int(1)]), NUMBER_OVERFLOW);
    assert_eq!(e("SUM", vec![j("[1.5]"), dec(nan)]), NUMBER_OVERFLOW);
    assert_eq!(display(&c("MAX", vec![dec(1.0), dec(inf)])), "Infinity");
    assert_eq!(display(&c("MIN", vec![arr(vec![dec(nan), int(1)])])), "NaN"); // a NaN first is never replaced
    assert_eq!(r("MIN", vec![arr(vec![int(1), dec(nan)])]), "1");
    assert_eq!(display(&c("ABS", vec![dec(-inf)])), "Infinity");
    // positions and bounds
    for x in [inf, -inf, nan] {
        assert_eq!(e("SUBSTRING", vec![s("hello"), dec(x)]), "SUBSTRING() start must be an integer of 1 or more");
        assert_eq!(e("SLICE", vec![j("[1,2]"), int(1), dec(x)]), "SLICE() count must be an integer of 0 or more");
        assert_eq!(e("RANDOM", vec![dec(x), int(1)]), "RANDOM() bounds must be integers within ±9,007,199,254,740,991");
    }
}

#[test]
fn the_kind_of_a_sum_and_of_the_number_max_and_min_choose() {
    // SUM of integers is an integer, with a decimal among them a decimal; arrays count one level deep
    assert_eq!(r("SUM", vec![]), "0");
    assert_eq!(r("SUM", vec![j("[]")]), "0");
    assert_eq!(r("SUM", vec![j("[1,2]"), int(3)]), "6");
    assert_eq!(r("SUM", vec![j("[1,2.5]")]), "d3.5");
    assert_eq!(r("SUM", vec![j("[]"), dec(0.0)]), "d0.0");
    assert_eq!(r("SUM", vec![big(MAX_INTEGER), int(-1), int(1)]), "9007199254740991");
    assert_eq!(e("SUM", vec![big(MAX_INTEGER), int(1), int(-1)]), INTEGER_OVERFLOW); // the running total
    assert_eq!(e("SUM", vec![arr(vec![big(MAX_INTEGER), int(1)]), int(-1)]), INTEGER_OVERFLOW);
    assert_eq!(r("SUM", vec![big(MAX_INTEGER), dec(1.0)]), "d9007199254740992.0"); // decimals do not overflow there
    assert_eq!(e("SUM", vec![dec(f64::MAX), dec(f64::MAX)]), NUMBER_OVERFLOW);
    assert_eq!(e("SUM", vec![dec(f64::MAX), dec(f64::MAX), dec(-f64::MAX)]), NUMBER_OVERFLOW);
    assert_eq!(r("SUM", vec![dec(f64::MAX), dec(-f64::MAX), dec(f64::MAX)]), "d1.7976931348623157e308");
    // every argument is checked before anything is added
    assert_eq!(e("SUM", vec![big(MAX_INTEGER), int(1), s("x")]), "SUM() requires numeric arguments");
    assert_eq!(e("SUM", vec![j("[1,[2]]")]), "SUM() requires numeric arguments"); // an array inside an array is not a number
    // MAX and MIN: the number itself, the first of equals, of either kind
    assert_eq!(r("MAX", vec![j("[1,1.0]")]), "1");
    assert_eq!(r("MAX", vec![j("[1.0,1]")]), "d1.0");
    assert_eq!(r("MIN", vec![int(0), dec(-0.0)]), "0");
    assert_eq!(r("MIN", vec![dec(-0.0), int(0)]), "d-0.0");
    assert_eq!(r("MAX", vec![int(2), j("[3.0]"), int(3)]), "d3.0");
    assert_eq!(r("MIN", vec![j("[12.5,3,7.25,3]")]), "3");
    assert_eq!(r("MAX", vec![int(-1), j("[]")]), "-1");
    for f in ["MAX", "MIN"] {
        assert_eq!(e(f, vec![]), format!("{f}() requires at least one number"));
        assert_eq!(e(f, vec![j("[]"), j("[]")]), format!("{f}() requires at least one number"));
        // the numbers are checked first: an empty array before text is the text's error
        assert_eq!(e(f, vec![j("[]"), s("x")]), format!("{f}() requires numeric arguments"));
        assert_eq!(e(f, vec![j("[[1],2]")]), format!("{f}() requires numeric arguments"));
        assert_eq!(e(f, vec![int(1), j(r#"[2,"3"]"#)]), format!("{f}() requires numeric arguments"));
    }
    // ABS keeps the kind; the range is symmetric, so an integer cannot overflow
    assert_eq!(r("ABS", vec![big(-MAX_INTEGER)]), "9007199254740991");
    assert_eq!(r("ABS", vec![dec(-0.0)]), "d0.0");
    assert_eq!(r("ABS", vec![int(-7), s("ignored")]), "7");
}

#[test]
fn a_file_lines_array_argument_is_read_as_java_reads_a_list() {
    let dir = TempDir::new("numbers-lines");
    let write = |name: &str, text: &str| {
        let path = dir.path(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let b = b();
    let lines = |path: &str| call(&b, "FILE_LINES", vec![s(path)]);
    let loaded = |v: &Value| v.array_ref().unwrap().is_loaded();
    let (text, empty) = (write("text.txt", "10\n20\n30\n"), write("empty.txt", ""));

    // SUM, MAX and MIN iterate an array argument, which loads the file: its lines are strings
    for f in ["SUM", "MAX", "MIN"] {
        let v = lines(&text);
        assert_eq!(err(&b, f, vec![v.clone()]), format!("{f}() requires numeric arguments"));
        assert!(loaded(&v), "{f}");
        // an argument before it that is not a number fails first, and the file is not read
        let v = lines(&text);
        assert_eq!(err(&b, f, vec![s("x"), v.clone()]), format!("{f}() requires numeric arguments"));
        assert!(!loaded(&v), "{f}");
    }
    let none = lines(&empty);
    assert_eq!(show(&call(&b, "SUM", vec![none.clone(), int(5)])), "5");
    assert!(loaded(&none));
    assert_eq!(err(&b, "MIN", vec![lines(&empty)]), "MIN() requires at least one number");

    // SLICE counts the lines before it looks at the positions, and loads them only for a range
    // that has elements (Java: `span("SLICE", args, "count", arr.size())`, then `arr.get(i)`)
    let v = lines(&text);
    assert_eq!(show(&call(&b, "SLICE", vec![v.clone(), int(4)])), "[]");
    assert_eq!(show(&call(&b, "SLICE", vec![v.clone(), int(2), int(0)])), "[]");
    assert_eq!(err(&b, "SLICE", vec![v.clone(), int(0)]), "SLICE() start must be an integer of 1 or more");
    assert!(!loaded(&v));
    assert_eq!(show(&call(&b, "SLICE", vec![v.clone(), int(2), dec(1e300)])), r#"["20","30"]"#);
    assert!(loaded(&v));
    // a file gone since the call: counting fails, whatever the positions are
    let gone = lines(&write("gone.txt", "a\nb\n"));
    std::fs::remove_file(dir.path("gone.txt")).unwrap();
    let message = format!("FILE_LINES() cannot read '{}': it was deleted after FILE_LINES() was called", dir.path("gone.txt"));
    for args in [vec![int(0)], vec![s("x")], vec![int(1), int(-1)], vec![int(1)], vec![]] {
        let mut all = vec![gone.clone()];
        all.extend(args);
        assert_eq!(err(&b, "SLICE", all), message);
    }
    assert_eq!(err(&b, "SUM", vec![gone]), message);
}

#[test]
fn random_draws_every_integer_of_the_span_equally() {
    let b = b();
    let draw = |lo: i64, hi: i64| match call(&b, "RANDOM", vec![big(lo), big(hi)]) {
        Value::Int(n) if (lo..=hi).contains(&n) => n,
        other => panic!("RANDOM({lo}, {hi}) gave {}", show(&other)),
    };
    // a die: 60,000 draws, each face about 10,000 times (a fair die strays past ±600, more than
    // six standard deviations, less than once in a hundred million runs)
    let mut faces = [0u32; 6];
    for _ in 0..60_000 {
        faces[(draw(1, 6) - 1) as usize] += 1;
    }
    assert!(faces.iter().all(|&n| (9_400..=10_600).contains(&n)), "{faces:?}");
    // a span that is no power of two, below zero, and one of two
    let mut three = [0u32; 3];
    let mut coin = [0u32; 2];
    for _ in 0..30_000 {
        three[(draw(-1, 1) + 1) as usize] += 1;
        coin[draw(0, 1) as usize] += 1;
    }
    assert!(three.iter().all(|&n| (9_400..=10_600).contains(&n)), "{three:?}");
    assert!(coin.iter().all(|&n| (14_400..=15_600).contains(&n)), "{coin:?}");
    // the whole integer range, 2^54 − 1 integers: every bit of the result is drawn — a random
    // decimal scaled to the span gave only odd numbers — and both halves and both ends come up
    let (mut ones, mut negative, mut top) = ([0u32; 53], 0u32, 0u32);
    for _ in 0..20_000 {
        let n = draw(-MAX_INTEGER, MAX_INTEGER);
        negative += u32::from(n < 0);
        top += u32::from(n.unsigned_abs() > (MAX_INTEGER as u64) / 2);
        for (bit, count) in ones.iter_mut().enumerate() {
            *count += u32::from((n.unsigned_abs() >> bit) & 1 == 1);
        }
    }
    for n in ones.into_iter().chain([negative, top]) {
        assert!((9_500..=10_500).contains(&n), "{ones:?} {negative} {top}");
    }
    // spans past 32 bits and next to the ends of the range
    for _ in 0..2_000 {
        draw(MAX_INTEGER - 2, MAX_INTEGER);
        draw(-MAX_INTEGER, 2 - MAX_INTEGER);
        draw(-5_000_000_000, 5_000_000_000);
        assert_eq!(draw(-MAX_INTEGER, -MAX_INTEGER), -MAX_INTEGER);
    }
    let mut ends = [false; 3];
    for _ in 0..200 {
        ends[(draw(MAX_INTEGER - 2, MAX_INTEGER) - (MAX_INTEGER - 2)) as usize] = true;
    }
    assert_eq!(ends, [true; 3]);
    // RANDOM() stays a decimal in [0, 1); a third argument is ignored, as in Java
    for _ in 0..2_000 {
        assert!(matches!(call(&b, "RANDOM", vec![]), Value::Dec(d) if (0.0..1.0).contains(&d)));
    }
    assert_eq!(show(&call(&b, "RANDOM", vec![int(3), dec(3.0), s("ignored")])), "3");
    // the checks, in Java's order: the count, then each bound a number, then both integers in
    // the range, then their order
    assert_eq!(err(&b, "RANDOM", vec![s("a")]), "RANDOM() requires zero or two arguments");
    assert_eq!(err(&b, "RANDOM", vec![s("a"), dec(1.5)]), "RANDOM() requires numeric arguments");
    assert_eq!(err(&b, "RANDOM", vec![dec(1.5), s("a")]), "RANDOM() requires numeric arguments");
    assert_eq!(err(&b, "RANDOM", vec![int(5), dec(1.5)]), "RANDOM() bounds must be integers within ±9,007,199,254,740,991");
    assert_eq!(err(&b, "RANDOM", vec![dec(9007199254740992.0), int(1)]), "RANDOM() bounds must be integers within ±9,007,199,254,740,991");
    assert_eq!(err(&b, "RANDOM", vec![big(MAX_INTEGER), big(-MAX_INTEGER)]), "RANDOM() min cannot be greater than max");
    assert_eq!(show(&call(&b, "RANDOM", vec![dec(-0.0), int(0)])), "0");
}
