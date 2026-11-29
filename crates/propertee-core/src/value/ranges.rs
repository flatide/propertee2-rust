//! Range arrays `[start..end, step]` (Java `interp/Ranges`, LANGUAGE.md §Range Arrays).
//!
//! All-integer ranges iterate in i64 and yield integers (77_range_int_overflow); any decimal
//! bound/step iterates in exact decimal arithmetic (Java `BigDecimal.valueOf(double)`, i.e. the
//! decimal `Double.toString` prints for each double — see [`super::format`]) so `[0.0..0.3, 0.1]`
//! is `[0, 0.1, 0.2, 0.3]` (62) and a tiny bound is not over-included (76). Each element is the
//! exact sum `start ± k·step` rounded once to the nearest double (`BigDecimal.doubleValue`).
//! Errors carry the range literal's position and no source id, exactly like Java
//! (`new TeeError(msg, line, col)`).
//!
//! Deviations (Java fails with an uncaught exception — a crash — in each case):
//! - a decimal range with a NaN or infinite bound: `Range bounds must be finite numbers`; with a
//!   NaN or infinite step: `Range step must be a finite number` (Java: `NumberFormatException`
//!   from `BigDecimal.valueOf`; a NaN step even passes Java's `step <= 0` check);
//! - more than [`MAX_LEN`] elements (Java's array limit): `Range is too large: more than
//!   2147483647 elements`, and `Range is too large: not enough memory for N elements` when the
//!   allocation fails (Java: `OutOfMemoryError`).

use super::format::{decimal_to_f64, java_shortest};
use super::Value;
use crate::error::TeeError;
use std::cmp::Ordering;

/// The most elements a range may have: Java arrays stop here.
pub const MAX_LEN: usize = i32::MAX as usize;

/// `Ranges.build(start, end, step, line, col)`; `step` is `None` when omitted.
pub fn build(start: &Value, end: &Value, step: Option<&Value>, line: i32, col: i32) -> Result<Value, TeeError> {
    let err = |msg: &str| TeeError::at(msg, line, col);
    let (Some(s), Some(e)) = (start.as_f64(), end.as_f64()) else {
        return Err(err("Range bounds must be numbers"));
    };
    let mut all_int = matches!(start, Value::Int(_)) && matches!(end, Value::Int(_));
    let st = match step {
        None => 1.0,
        Some(v) => {
            let Some(st) = v.as_f64() else {
                return Err(err("Range step must be a number"));
            };
            if st <= 0.0 {
                return Err(err("Range step must be positive"));
            }
            if !matches!(v, Value::Int(_)) {
                all_int = false;
            }
            st
        }
    };
    let ascending = s <= e;
    let items = if all_int {
        int_range(s as i64, e as i64, st as i64, ascending).map_err(|m| err(&m))?
    } else {
        if !s.is_finite() || !e.is_finite() {
            return Err(err("Range bounds must be finite numbers"));
        }
        if !st.is_finite() {
            return Err(err("Range step must be a finite number"));
        }
        decimal_range(s, e, st, ascending).map_err(|m| err(&m))?
    };
    Ok(Value::array(items))
}

fn too_many() -> String {
    format!("Range is too large: more than {MAX_LEN} elements")
}

fn allocate(count: usize) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    out.try_reserve_exact(count)
        .map_err(|_| format!("Range is too large: not enough memory for {count} elements"))?;
    Ok(out)
}

/// Java's `long` loop: `for (v = s; v <= e; v += st)` (or `>=` / `-=`), each `Values.integer(v)`.
fn int_range(s: i64, e: i64, st: i64, ascending: bool) -> Result<Vec<Value>, String> {
    let span = if ascending { e - s } else { s - e }; // ≥ 0, < 2^54: no overflow from integers in range
    let count = span / st + 1;
    let count = usize::try_from(count).ok().filter(|&n| n <= MAX_LEN).ok_or_else(too_many)?;
    let mut out = allocate(count)?;
    let delta = if ascending { st } else { -st };
    let mut v = s;
    for _ in 0..count {
        out.push(Value::Int(v)); // between the bounds: inside the integer range
        v += delta;
    }
    Ok(out)
}

/// Java's `BigDecimal` loop. Every value is an integer multiple of `10^q` (`q` = the smallest
/// exponent among the three decimals), so the loop runs on exact integers: `i128` when the
/// scaled values stay below 10^37, a small big-integer otherwise.
fn decimal_range(s: f64, e: f64, st: f64, ascending: bool) -> Result<Vec<Value>, String> {
    // A cheap upper estimate rules out absurd ranges before anything is allocated.
    let half_span = if ascending { e * 0.5 - s * 0.5 } else { s * 0.5 - e * 0.5 };
    let estimate = (half_span / st * 2.0).floor() + 1.0;
    if estimate.is_nan() || estimate > MAX_LEN as f64 {
        return Err(too_many());
    }
    let ds = Dec::of(s);
    let de = Dec::of(e);
    let dst = Dec::of(st);
    let q = [ds, de, dst].iter().filter(|d| d.digits != 0).map(|d| d.exp).min().unwrap_or(0);
    let max_shift = [ds, de, dst].iter().filter(|d| d.digits != 0).map(|d| d.exp - q).max().unwrap_or(0);
    let mut out = allocate(estimate as usize)?;
    if max_shift <= 20 {
        let (vs, ve, vst) = (ds.scaled_i128(q), de.scaled_i128(q), dst.scaled_i128(q));
        let delta = if ascending { vst } else { -vst };
        let mut v = vs;
        while if ascending { v <= ve } else { v >= ve } {
            if out.len() >= MAX_LEN {
                return Err(too_many());
            }
            out.push(Value::Dec(decimal_to_f64(v, q)));
            v = v.checked_add(delta).ok_or_else(too_many)?; // |v| < 2·10^37: never overflows
        }
    } else {
        let (vs, ve, vst) = (Big::scaled(ds, q), Big::scaled(de, q), Big::scaled(dst, q));
        let delta = if ascending { vst } else { vst.negated() };
        let mut v = vs;
        loop {
            let c = v.cmp(&ve);
            if (ascending && c == Ordering::Greater) || (!ascending && c == Ordering::Less) {
                break;
            }
            if out.len() >= MAX_LEN {
                return Err(too_many());
            }
            out.push(Value::Dec(v.to_f64(q)));
            v = v.add(&delta);
        }
    }
    Ok(out)
}

/// `BigDecimal.valueOf(d)` = `new BigDecimal(Double.toString(d))`: `±digits × 10^exp`. Zero
/// (also `-0.0`, which `BigDecimal` cannot represent) is `digits == 0`.
#[derive(Clone, Copy, Debug)]
struct Dec {
    neg: bool,
    digits: u64,
    exp: i32,
}

impl Dec {
    fn of(d: f64) -> Dec {
        if d == 0.0 {
            return Dec { neg: false, digits: 0, exp: 0 };
        }
        let (digits, exp) = java_shortest(d.abs());
        Dec { neg: d < 0.0, digits, exp }
    }

    /// The value in units of `10^q` (`q ≤ exp`, shift ≤ 20: at most 10^17 · 10^20).
    fn scaled_i128(self, q: i32) -> i128 {
        if self.digits == 0 {
            return 0;
        }
        let mut v = i128::from(self.digits);
        for _ in q..self.exp {
            v *= 10;
        }
        if self.neg {
            -v
        } else {
            v
        }
    }
}

/// A signed big integer: little-endian base-10^18 limbs, no high zero limbs (zero is empty and
/// non-negative). Only what the range loop needs: add, compare, decimal rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Big {
    neg: bool,
    mag: Vec<u64>,
}

const BASE: u64 = 1_000_000_000_000_000_000;

impl Big {
    /// `±digits × 10^(exp − q)`.
    fn scaled(d: Dec, q: i32) -> Big {
        if d.digits == 0 {
            return Big { neg: false, mag: Vec::new() };
        }
        let shift = (d.exp - q).max(0) as usize;
        let mut mag = vec![0u64; shift / 18];
        let mut x = u128::from(d.digits);
        for _ in 0..shift % 18 {
            x *= 10; // < 10^17 · 10^17 = 10^34
        }
        while x > 0 {
            mag.push((x % u128::from(BASE)) as u64);
            x /= u128::from(BASE);
        }
        Big { neg: d.neg, mag }
    }

    fn negated(&self) -> Big {
        Big { neg: !self.neg && !self.mag.is_empty(), mag: self.mag.clone() }
    }

    fn add(&self, other: &Big) -> Big {
        if self.neg == other.neg {
            return Big { neg: self.neg, mag: mag_add(&self.mag, &other.mag) };
        }
        match mag_cmp(&self.mag, &other.mag) {
            Ordering::Equal => Big { neg: false, mag: Vec::new() },
            Ordering::Greater => Big { neg: self.neg, mag: mag_sub(&self.mag, &other.mag) },
            Ordering::Less => Big { neg: other.neg, mag: mag_sub(&other.mag, &self.mag) },
        }
    }

    fn cmp(&self, other: &Big) -> Ordering {
        match (self.neg, other.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => mag_cmp(&self.mag, &other.mag),
            (true, true) => mag_cmp(&other.mag, &self.mag),
        }
    }

    /// The double nearest to `self × 10^q` (correctly rounded decimal parse).
    fn to_f64(&self, q: i32) -> f64 {
        let Some((top, rest)) = self.mag.split_last() else {
            return 0.0;
        };
        let mut s = String::with_capacity(self.mag.len() * 18 + 8);
        if self.neg {
            s.push('-');
        }
        s.push_str(&top.to_string());
        for limb in rest.iter().rev() {
            s.push_str(&format!("{limb:018}"));
        }
        s.push_str(&format!("e{q}"));
        s.parse::<f64>().unwrap_or(f64::NAN)
    }
}

fn mag_cmp(a: &[u64], b: &[u64]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn mag_add(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
    let mut carry = 0u64;
    for i in 0..a.len().max(b.len()) {
        let sum = a.get(i).copied().unwrap_or(0) + b.get(i).copied().unwrap_or(0) + carry; // < 2·10^18 + 1
        out.push(sum % BASE);
        carry = sum / BASE;
    }
    if carry > 0 {
        out.push(carry);
    }
    out
}

/// `a − b` for `a ≥ b`.
fn mag_sub(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0u64;
    for (i, &x) in a.iter().enumerate() {
        let y = b.get(i).copied().unwrap_or(0) + borrow;
        if x >= y {
            out.push(x - y);
            borrow = 0;
        } else {
            out.push(x + BASE - y);
            borrow = 1;
        }
    }
    while out.last() == Some(&0) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn big(neg: bool, digits: u64, exp: i32, q: i32) -> Big {
        Big::scaled(Dec { neg, digits, exp }, q)
    }

    #[test]
    fn big_arithmetic_is_exact() {
        let a = big(false, 1, 300, -300); // 1e300 in units of 1e-300
        let b = big(false, 1, -300, -300); // 1e-300
        let sum = a.add(&b);
        assert_eq!(sum.cmp(&a), Ordering::Greater);
        assert_eq!(sum.add(&b.negated()), a);
        assert_eq!(sum.to_f64(-300), 1e300);
        let m = big(true, 15, -1, -1); // -1.5
        assert_eq!(m.cmp(&b), Ordering::Less);
        assert_eq!(m.add(&big(false, 15, -1, -1)), Big { neg: false, mag: vec![] });
        assert_eq!(m.to_f64(-1), -1.5);
        assert_eq!(big(false, 99999999999999999, 17, 0).add(&big(false, 1, 0, 0)).to_f64(0), 1e34);
    }

    #[test]
    fn big_and_i128_paths_agree() {
        // [0.5..1e25, 1e24] needs a shift of 26 decimal places: the big path
        let r = decimal_range(0.5, 1e25, 1e24, true).unwrap();
        assert_eq!(r.len(), 10);
        assert!(matches!(r[1], Value::Dec(d) if d == 1e24 + 0.5));
        let r = decimal_range(1e300, 1e300, 1e-300, true).unwrap();
        assert_eq!(r.len(), 1);
        let r = decimal_range(1e300, 1e300 * 0.9999999, 1e-300, false).unwrap_err();
        assert_eq!(r, too_many());
    }
}
