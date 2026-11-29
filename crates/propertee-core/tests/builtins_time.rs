//! `MILTIME` / `DATE` / `TIME` through the run's clock (a fake one here) and `RANDOM` (Java
//! `Builtins.registerTiming`). The DATE/TIME expectations are Java's own
//! `LocalDate.ofInstant(…).toString()` / `LocalTime…format("HH:mm:ss")` for each instant and offset.

#[path = "builtins_support.rs"]
mod support;

use propertee_core::builtin::Kind;
use propertee_core::task::UnsupportedTaskRunner;
use propertee_core::value::Value;
use std::sync::Arc;
use support::*;

/// (epoch ms, local offset in minutes, Java DATE, Java TIME)
const INSTANTS: &[(i64, i32, &str, &str)] = &[
    (1760000000000, 540, "2025-10-09", "17:53:20"),
    (0, 0, "1970-01-01", "00:00:00"),
    (-1, 0, "1969-12-31", "23:59:59"),
    (0, -60, "1969-12-31", "23:00:00"),
    (86399999, 0, "1970-01-01", "23:59:59"),
    (951782400000, 0, "2000-02-29", "00:00:00"),
    (951868799000, 540, "2000-03-01", "08:59:59"),
    (-62135596800000, 0, "0001-01-01", "00:00:00"),
    (-62167219200000, 0, "0000-01-01", "00:00:00"),
    (-62198755200000, 0, "-0001-01-01", "00:00:00"),
    (253402300800000, 0, "+10000-01-01", "00:00:00"),
    (253402300799999, 0, "9999-12-31", "23:59:59"),
    (-30610224000000, 0, "1000-01-01", "00:00:00"),
    (4102444800000, -720, "2099-12-31", "12:00:00"),
    (1709251199000, 840, "2024-03-01", "13:59:59"),
    (-2208988800001, 0, "1899-12-31", "23:59:59"),
    (-377705116800000, 0, "-9999-01-01", "00:00:00"),
    (32503680000000, 0, "3000-01-01", "00:00:00"),
];

#[test]
fn date_and_time_follow_the_clock_and_its_zone() {
    let clock = Arc::new(FakeClock::new(0, 0));
    let b = builtins_with(Arc::new(FsPlatform::new()), Arc::new(UnsupportedTaskRunner), clock.clone());
    for &(ms, offset, date, time) in INSTANTS {
        clock.set(ms, offset);
        assert_eq!(display(&call(&b, "DATE", vec![])), date, "{ms} {offset}");
        assert_eq!(display(&call(&b, "TIME", vec![])), time, "{ms} {offset}");
        // MILTIME: System.currentTimeMillis() — an integer (spec v0.33.0; a decimal before), the
        // zone does not matter
        assert_eq!(show(&call(&b, "MILTIME", vec![])), show(&Value::Int(ms)));
    }
    // extra arguments are ignored
    clock.set(0, 0);
    assert_eq!(display(&call(&b, "DATE", vec![int(1)])), "1970-01-01");
    for n in ["RANDOM", "MILTIME", "DATE", "TIME"] {
        assert_eq!(b.kind_of(n), Some(Kind::Pure), "{n}");
    }
}

#[test]
fn random_ranges() {
    let b = builtins();
    for _ in 0..2000 {
        match call(&b, "RANDOM", vec![]) {
            Value::Dec(d) => assert!((0.0..1.0).contains(&d)),
            other => panic!("{}", show(&other)),
        }
    }
    // RANDOM(lo, hi): lo..=hi, every value reachable
    let mut seen = [false; 10];
    for _ in 0..2000 {
        match call(&b, "RANDOM", vec![int(1), int(10)]) {
            Value::Int(i) if (1..=10).contains(&i) => seen[(i - 1) as usize] = true,
            other => panic!("{}", show(&other)),
        }
    }
    assert!(seen.iter().all(|&x| x));
    // 64_time_functions / 91_error_random_single_arg
    assert_eq!(show(&call(&b, "RANDOM", vec![int(5), int(5)])), "5");
    assert_eq!(err(&b, "RANDOM", vec![int(10)]), "RANDOM() requires zero or two arguments");
    assert_eq!(err(&b, "RANDOM", vec![s("a")]), "RANDOM() requires zero or two arguments");
    assert_eq!(err(&b, "RANDOM", vec![s("a"), int(1)]), "RANDOM() requires numeric arguments");
    assert_eq!(err(&b, "RANDOM", vec![int(1), Value::Null]), "RANDOM() requires numeric arguments");
    // spec v0.33.0 (jar 0.47.0): the bounds are integers anywhere in the integer range — the full
    // 32-bit range used to wrap to its lower bound, max < min gave values between them and a
    // fraction was cut — and a third argument is still ignored
    let (mut low, mut high) = (false, false);
    for _ in 0..200 {
        let Value::Int(w) = call(&b, "RANDOM", vec![int(i32::MIN), int(i32::MAX)]) else { panic!() };
        assert!((i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&w), "{w}");
        low |= w < 0;
        high |= w >= 0;
        let Value::Int(z) = call(&b, "RANDOM", vec![int(0), int(9), s("x")]) else { panic!() };
        assert!((0..=9).contains(&z));
    }
    assert!(low && high);
    assert_eq!(err(&b, "RANDOM", vec![int(10), int(1)]), "RANDOM() min cannot be greater than max");
    assert_eq!(err(&b, "RANDOM", vec![dec(1.9), dec(2.9)]), "RANDOM() bounds must be integers within ±9,007,199,254,740,991");
    // two registries do not repeat each other's sequence
    let other = builtins();
    let a: Vec<String> = (0..8).map(|_| show(&call(&b, "RANDOM", vec![]))).collect();
    let c: Vec<String> = (0..8).map(|_| show(&call(&other, "RANDOM", vec![]))).collect();
    assert_ne!(a, c);
}
