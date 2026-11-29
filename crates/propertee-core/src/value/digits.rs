//! A number as the decimal digits `PRINT` shows for it (Java `value/DecimalDigits`).
//!
//! `ROUND`/`FLOOR`/`CEIL`/`TRUNC` with a digits argument (spec v0.30.0) and the number patterns
//! of `TEXT` and `FORMAT` (spec v0.31.0) round these digits, not the binary value. So
//! `FLOOR(0.29, 2)` is 0.29 although the double nearest 0.29 is 0.28999…, and every runtime agrees
//! because they show the same digits.

use super::format::java_shortest;

/// Where the dropped digits send the kept ones (Java `DecimalDigits.Mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `ROUND` and number patterns: to the nearest, a tie away from zero.
    HalfUp,
    /// `FLOOR`: toward −∞.
    Floor,
    /// `CEIL`: toward +∞.
    Ceiling,
    /// `TRUNC`: toward zero.
    Down,
}

/// A finite number as the digits `PRINT` shows for it: the shortest round-trip digits of
/// ECMA-262 `Number::toString` (spec v0.14.0), read as `±0.digits × 10^exponent`. `digits` has no
/// leading or trailing zeros; zero has no digits and no sign.
///
/// ```
/// use propertee_core::value::digits::{DecimalDigits, Mode};
///
/// let d = DecimalDigits::of(-3.48).unwrap();
/// assert_eq!((d.negative(), d.digits(), d.exponent()), (true, "348", 1));
/// assert_eq!(d.round(1.0, Mode::Floor).to_f64(), -3.5);
/// assert_eq!(DecimalDigits::of(1234.5).unwrap().fixed(2), "1234.50");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecimalDigits {
    negative: bool,
    digits: String,
    exponent: i32,
}

impl DecimalDigits {
    /// Java `DecimalDigits.ZERO`.
    fn zero() -> DecimalDigits {
        DecimalDigits { negative: false, digits: String::new(), exponent: 0 }
    }

    /// The displayed digits of a finite `d`; −0 is zero (Java `DecimalDigits.of`, which takes
    /// them from `Double.toString`; here from the same shortest digits the number display
    /// writes). `None` for Infinity and NaN, which have no digits (Java fails there with a
    /// `StringIndexOutOfBoundsException`).
    pub fn of(d: f64) -> Option<DecimalDigits> {
        if !d.is_finite() {
            return None;
        }
        if d == 0.0 {
            return Some(DecimalDigits::zero());
        }
        let (digits, q) = java_shortest(d.abs());
        let digits = digits.to_string();
        let exponent = q + digits.len() as i32;
        Some(DecimalDigits { negative: d < 0.0, digits, exponent })
    }

    /// Below zero? Zero never is.
    pub fn negative(&self) -> bool {
        self.negative
    }

    /// The significant digits, without leading or trailing zeros (none for zero).
    pub fn digits(&self) -> &str {
        &self.digits
    }

    /// The power of ten of `0.digits`: the number is `±0.digits × 10^exponent`.
    pub fn exponent(&self) -> i32 {
        self.exponent
    }

    /// Java `isZero`.
    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// This number times 10^`power`, exactly: only the point moves (`TEXT`'s `%`).
    pub fn scaled(&self, power: i32) -> DecimalDigits {
        if self.digits.is_empty() {
            return self.clone();
        }
        DecimalDigits { negative: self.negative, digits: self.digits.clone(), exponent: self.exponent.wrapping_add(power) }
    }

    /// Rounded to `places` decimal places in the given direction; a negative `places` rounds to
    /// tens, hundreds, …. Places the digits do not reach change nothing; a unit above the number
    /// leaves zero or one unit.
    pub fn round(&self, places: f64, mode: Mode) -> DecimalDigits {
        let k = self.digits.len() as i32;
        if k == 0 || places >= f64::from(k.wrapping_sub(self.exponent)) {
            return self.clone(); // nothing to drop; covers any huge places
        }
        // Below this, places is a whole number under 400. A unit above 1e400 exceeds every double,
        // so clamping changes no result: zero stays zero and one unit still overflows to Infinity.
        // (Java `(int) Math.max(places, -400)`, where a NaN is 0.)
        let p = if places.is_nan() { 0 } else { places.max(-400.0) as i32 };
        let keep = self.exponent.wrapping_add(p); // leading digits at or above the unit 10^-p
        let bytes = self.digits.as_bytes();
        // A nonzero digit is always dropped: `keep < k` for the whole `places` Java's callers
        // pass. For any other (a fraction, NaN) Java may read past the digits and throw; here
        // nothing more is dropped.
        let up = match mode {
            Mode::HalfUp => usize::try_from(keep).ok().and_then(|i| bytes.get(i)).is_some_and(|&c| c >= b'5'),
            Mode::Down => false,
            Mode::Floor => self.negative,
            Mode::Ceiling => !self.negative,
        };
        if keep <= 0 {
            return if up {
                DecimalDigits { negative: self.negative, digits: "1".to_string(), exponent: 1i32.wrapping_sub(p) }
            } else {
                DecimalDigits::zero()
            };
        }
        let mut kept = bytes[..(keep as usize).min(bytes.len())].to_vec();
        let mut exponent = self.exponent;
        if up {
            match kept.iter().rposition(|&c| c != b'9') {
                Some(i) => {
                    kept[i] += 1;
                    kept[i + 1..].fill(b'0');
                }
                None => {
                    // 0.99… → 1.0: one more digit
                    kept.fill(b'0');
                    kept.insert(0, b'1');
                    exponent = exponent.wrapping_add(1);
                }
            }
        }
        while kept.len() > 1 && kept.last() == Some(&b'0') {
            kept.pop();
        }
        DecimalDigits { negative: self.negative, digits: kept.into_iter().map(char::from).collect(), exponent }
    }

    /// The nearest double; a value beyond the double range is ±Infinity, and zero is +0 (Java
    /// `toDouble`: `Double.parseDouble`, correctly rounded like Rust's parser).
    pub fn to_f64(&self) -> f64 {
        if self.digits.is_empty() {
            return 0.0;
        }
        let v = format!("0.{}E{}", self.digits, self.exponent).parse::<f64>().unwrap_or(f64::NAN);
        if v == 0.0 {
            0.0
        } else if self.negative {
            -v
        } else {
            v
        }
    }

    /// The integer digits [`DecimalDigits::fixed`] writes: one at least.
    pub(crate) fn whole_digits(&self) -> usize {
        usize::try_from(self.exponent).unwrap_or(0).max(1)
    }

    /// The unsigned plain text with exactly `places` decimals and no exponent — `1234.50`, `0.07`,
    /// `1000000000000000000000.00`. Round to `places` first; digits below them are not written.
    pub fn fixed(&self, places: usize) -> String {
        let bytes = self.digits.as_bytes();
        // the digit at 10^(exponent - 1 - at), a zero where the number has none
        let digit = |at: i64| usize::try_from(at).ok().and_then(|i| bytes.get(i)).map_or('0', |&c| char::from(c));
        let mut out = String::new();
        if self.exponent <= 0 {
            out.push('0');
        } else {
            out.extend((0..i64::from(self.exponent)).map(digit));
        }
        if places > 0 {
            out.push('.');
            out.extend((0..places as i64).map(|i| digit(i64::from(self.exponent) + i)));
        }
        out
    }
}
