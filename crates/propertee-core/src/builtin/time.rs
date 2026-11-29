//! Timing builtins (Java `Builtins.registerTiming`): `RANDOM`, `MILTIME`, `DATE`, `TIME` — all
//! `Pure` (non-blocking), all time read from the run's [`Clock`].
//!
//! - `MILTIME()` — `System.currentTimeMillis()`: an integer (spec v0.33.0; a decimal before).
//! - `DATE()` — `LocalDate.now().toString()` in the local zone: `yyyy-MM-dd` (Java's form for
//!   years outside 0000–9999 too: `+10000-01-01`, `-0001-12-31`).
//! - `TIME()` — `LocalTime.now()` as `HH:mm:ss`.
//! - `RANDOM()` in [0, 1); `RANDOM(min, max)` is an integer from `min` to `max`, each equally
//!   likely (spec v0.33.0, v0.34.0: the bounds are integers anywhere in the integer range, `min`
//!   not greater than `max`); one argument is an error (spec v0.7.0 #5).

use super::args::{int_arg, is_range_integer};
use super::rng::{self, Rng};
use super::{Builtins, BuiltinsConfig, Kind};
use crate::coop::Clock;
use crate::error::TeeError;
use crate::value::Value;
use std::sync::Arc;

const MS_PER_DAY: i64 = 86_400_000;

pub(super) fn register(b: &mut Builtins, config: &BuiltinsConfig) {
    let rng = Rng::new(Arc::clone(&config.clock));
    b.add_with("RANDOM", Kind::Pure, move |a| random(&|| rng.next_u64(), a));

    let clock = Arc::clone(&config.clock);
    b.add_with("MILTIME", Kind::Pure, move |_| Ok(Value::from_long(clock.wall_ms())));
    let clock = Arc::clone(&config.clock);
    b.add_with("DATE", Kind::Pure, move |_| Ok(Value::from(date_string(local_ms(clock.as_ref())))));
    let clock = Arc::clone(&config.clock);
    b.add_with("TIME", Kind::Pure, move |_| Ok(Value::from(time_string(local_ms(clock.as_ref())))));
}

/// `RANDOM(…)` over `next`, a source of uniformly random 64-bit words: the catalog's `RANDOM`
/// (Java `Builtins.registerTiming`) for a host that seeds its own generator, as the wasm
/// playground does from `crypto` — the same checks, messages and draws.
///
/// ```
/// use propertee_core::builtin::random;
/// use propertee_core::Value;
///
/// let word = || 0x8000_0000_0000_0000u64; // a "generator" stuck at the middle word
/// assert!(matches!(random(&word, &[]), Ok(Value::Dec(d)) if d == 0.5));
/// assert!(matches!(random(&word, &[Value::Int(1), Value::Dec(4.0)]), Ok(Value::Int(1))));
/// let e = random(&word, &[Value::Int(5), Value::Int(1)]).unwrap_err();
/// assert_eq!(e.message, "RANDOM() min cannot be greater than max");
/// ```
pub fn random(next: &dyn Fn() -> u64, args: &[Value]) -> Result<Value, TeeError> {
    if args.is_empty() {
        return Ok(Value::Dec(rng::unit(next()))); // [0.0, 1.0)
    }
    if args.len() == 1 {
        // Spec v0.7.0 (#5): the single-argument form (0 .. max-1) was removed.
        return Err(TeeError::new("RANDOM() requires zero or two arguments"));
    }
    // Spec v0.33.0: the bounds are integers in the range — before, a bound past 32 bits was cut
    // to 2147483647 and a fraction cut toward zero — and min may not be greater than max.
    let min = int_arg("RANDOM", args, 0)?;
    let max = int_arg("RANDOM", args, 1)?;
    if !(is_range_integer(min) && is_range_integer(max)) {
        return Err(TeeError::new("RANDOM() bounds must be integers within ±9,007,199,254,740,991"));
    }
    let (lo, hi) = (min as i64, max as i64);
    if lo > hi {
        return Err(TeeError::new("RANDOM() min cannot be greater than max"));
    }
    // An integer draw: a random decimal times (hi - lo + 1) skipped integers once the span
    // passed 2^53 (the whole range gave only odd numbers).
    Ok(Value::Int(rng::between(next, lo, hi))) // lo .. hi inclusive
}

/// Local wall time in epoch milliseconds (the JVM default zone's offset at this instant).
fn local_ms(clock: &dyn Clock) -> i64 {
    let ms = clock.wall_ms();
    ms.saturating_add(i64::from(clock.local_offset_minutes(ms)) * 60_000)
}

/// Java `LocalDate.toString()` of the local date at `local_ms`.
pub(crate) fn date_string(local_ms: i64) -> String {
    let (y, m, d) = civil_from_days(local_ms.div_euclid(MS_PER_DAY));
    let mut out = String::with_capacity(10);
    if y.abs() < 1000 {
        // Java: four digits, the sign only when negative
        if y < 0 {
            out.push('-');
        }
        out.push_str(&format!("{:04}", y.abs()));
    } else {
        if y > 9999 {
            out.push('+');
        }
        out.push_str(&y.to_string());
    }
    out.push_str(&format!("-{m:02}-{d:02}"));
    out
}

/// `HH:mm:ss` of the local time of day at `local_ms`.
pub(crate) fn time_string(local_ms: i64) -> String {
    let s = local_ms.rem_euclid(MS_PER_DAY) / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// Days since 1970-01-01 → proleptic Gregorian (year, month, day) (H. Hinnant's
/// `civil_from_days`).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(-719_468), (0, 3, 1));
        assert_eq!(date_string(0), "1970-01-01");
        assert_eq!(date_string(-1), "1969-12-31");
        assert_eq!(time_string(-1), "23:59:59");
        assert_eq!(time_string(MS_PER_DAY - 1), "23:59:59");
        assert_eq!(time_string(3_723_000), "01:02:03");
    }
}
