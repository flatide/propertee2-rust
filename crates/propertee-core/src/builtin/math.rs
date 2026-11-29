//! Math builtins (Java `Builtins.registerMath`): `SUM`, `MAX`, `MIN`, `ABS`, `FLOOR`, `CEIL`,
//! `ROUND`, `TRUNC`. Return types follow Java exactly: `SUM` of integers stays an integer (the
//! running total is checked against the integer range), `MAX`/`MIN` return the chosen number
//! itself, `ABS` keeps the type. `FLOOR`/`CEIL`/`ROUND`/`TRUNC` without digits return an integer
//! (spec v0.13.0, v0.33.0: a result outside the integer range is an overflow error, never a
//! clamp); with digits (spec v0.30.0) they return a decimal rounded on the digits `PRINT` shows.

use super::args::{arg, elements, is_whole, number};
use super::{Builtins, Kind};
use crate::error::TeeError;
use crate::value::digits::{DecimalDigits, Mode};
use crate::value::{decimal, fits_integer, Value, INTEGER_OVERFLOW, MAX_INTEGER, NUMBER_OVERFLOW};

pub(super) fn register(b: &mut Builtins) {
    b.add("SUM", Kind::Pure, sum);
    b.add("MAX", Kind::Pure, |a| min_max("MAX", a, true));
    b.add("MIN", Kind::Pure, |a| min_max("MIN", a, false));
    b.add("ABS", Kind::Pure, abs);
    b.add("FLOOR", Kind::Pure, |a| rounding("FLOOR", a, Mode::Floor));
    b.add("CEIL", Kind::Pure, |a| rounding("CEIL", a, Mode::Ceiling));
    b.add("ROUND", Kind::Pure, |a| rounding("ROUND", a, Mode::HalfUp));
    b.add("TRUNC", Kind::Pure, |a| rounding("TRUNC", a, Mode::Down));
}

fn overflow() -> TeeError {
    TeeError::new(INTEGER_OVERFLOW)
}

/// Java `numbers(fn, args)`: the numbers `SUM`, `MAX` and `MIN` take (spec v0.36.0) — each
/// argument is a number or an array of numbers, as a spreadsheet's `MIN(A1:A10)` takes a range.
/// An array inside an array is not a number. Java iterates an array argument, so a `FILE_LINES`
/// array is loaded.
fn numbers(f: &str, args: &[Value]) -> Result<Vec<Value>, TeeError> {
    let mut out = Vec::with_capacity(args.len());
    for a in args {
        if a.is_array() {
            for e in elements(a)? {
                number(f, &e)?;
                out.push(e);
            }
        } else {
            number(f, a)?;
            out.push(a.clone());
        }
    }
    Ok(out)
}

/// Java `SUM`: integers add in order, like `+`, and a running total outside the range is the
/// overflow (spec v0.33.0); otherwise the double sum in argument order, which must be finite
/// (spec v0.36.0).
fn sum(args: &[Value]) -> Result<Value, TeeError> {
    let numbers = numbers("SUM", args)?;
    if numbers.iter().all(|n| matches!(n, Value::Int(_))) {
        let mut i: i64 = 0;
        for n in &numbers {
            if let Value::Int(n) = n {
                i = i.checked_add(*n).filter(|t| fits_integer(*t)).ok_or_else(overflow)?;
            }
        }
        return Ok(Value::Int(i));
    }
    let mut d = 0.0f64;
    for n in &numbers {
        d += n.as_f64().unwrap_or(0.0);
    }
    Ok(Value::Dec(decimal(d)?))
}

/// Java `minMax`: the first number wins ties, a NaN never replaces (comparisons with it are
/// false), and the winner keeps its integer/decimal type.
fn min_max(f: &str, args: &[Value], max: bool) -> Result<Value, TeeError> {
    let mut best: Option<(Value, f64)> = None;
    for n in numbers(f, args)? {
        let d = n.as_f64().unwrap_or(0.0);
        let better = match &best {
            None => true,
            Some((_, bd)) => {
                if max {
                    d > *bd
                } else {
                    d < *bd
                }
            }
        };
        if better {
            best = Some((n, d));
        }
    }
    match best {
        Some((n, _)) => Ok(n),
        None => Err(TeeError::new(format!("{f}() requires at least one number"))),
    }
}

/// Java `ABS`: the integer range is symmetric, so an integer never overflows.
fn abs(args: &[Value]) -> Result<Value, TeeError> {
    let n = arg("ABS", args, 0)?;
    number("ABS", n)?;
    match n {
        Value::Int(i) => i.checked_abs().map(Value::Int).ok_or_else(overflow),
        Value::Dec(d) => Ok(Value::Dec(d.abs())),
        _ => Err(TeeError::new("ABS() requires numeric arguments")),
    }
}

/// Java `rounding(fn, args, mode)`: `FN(n, [digits])` for `FLOOR`/`CEIL`/`ROUND`/`TRUNC`. A third
/// argument is an error, not dropped — before spec v0.30.0 the second one was silently ignored.
/// Without digits the result is an integer (`ROUND`'s tie goes away from zero, so `ROUND(-2.5)`
/// is -3); with digits it is a decimal: [`DecimalDigits`] rounds the shortest digits at that
/// place, places the number does not reach change nothing, and a result too large to represent is
/// an error (spec v0.36.0).
///
/// An Infinity or NaN with digits is that error too. No script has one (spec v0.36.0); Java, given
/// one by a host, fails with a `StringIndexOutOfBoundsException`.
fn rounding(f: &str, args: &[Value], mode: Mode) -> Result<Value, TeeError> {
    if args.len() > 2 {
        return Err(TeeError::new(format!("{f}() takes at most 2 arguments")));
    }
    let n = number(f, arg(f, args, 0)?)?;
    let Some(digits) = args.get(1) else {
        return int_result(whole_round(n, mode));
    };
    let places = match digits.as_f64() {
        Some(places) if is_whole(digits) => places,
        _ => return Err(TeeError::new(format!("{f}() digits must be an integer"))),
    };
    let shown = DecimalDigits::of(n).ok_or_else(|| TeeError::new(NUMBER_OVERFLOW))?;
    Ok(Value::Dec(decimal(shown.round(places, mode).to_f64())?)) // CEIL(max, -308) (spec v0.36.0)
}

/// Java `wholeRound(n, mode)`: `n` rounded to a whole number; the same value as rounding its
/// shown digits at place 0.
fn whole_round(n: f64, mode: Mode) -> f64 {
    match mode {
        Mode::Floor => n.floor(),
        Mode::Ceiling => n.ceil(),
        Mode::Down => {
            if n < 0.0 {
                n.ceil()
            } else {
                n.floor()
            }
        }
        Mode::HalfUp => {
            // |n| - floor(|n|) is exact, so the tie test is too (floor(|n| + 0.5) would round
            // 0.49999999999999994 up)
            let a = n.abs();
            let f = a.floor();
            let r = if a - f >= 0.5 { f + 1.0 } else { f };
            if n < 0.0 {
                -r
            } else {
                r
            }
        }
    }
}

/// Java `intResult(double)`: the integer range for integer-producing builtins (spec v0.13.0,
/// v0.33.0). Java's test is `!(Math.abs(d) <= MAX_INTEGER)`, which refuses a NaN too.
fn int_result(d: f64) -> Result<Value, TeeError> {
    if d.is_nan() || d.abs() > MAX_INTEGER as f64 {
        return Err(overflow());
    }
    Ok(Value::Int(d as i64))
}
