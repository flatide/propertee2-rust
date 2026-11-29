//! The shown digits of a number and rounding them (Java `value/DecimalDigits`; spec v0.30.0,
//! 145_round_digits, 148_format).
//!
//! The first five tests are Java `DecimalDigitsTest`, one to one. The rest pin what Java's own
//! callers rely on — the digits are the ones `PRINT` shows (`TeeFormat.ecma` reads them from
//! `DecimalDigits.of`) — and that no `places` makes the port panic where Java throws.

use propertee_core::value::digits::{DecimalDigits, Mode};
use propertee_core::value::format::number;

const MODES: [Mode; 4] = [Mode::HalfUp, Mode::Floor, Mode::Ceiling, Mode::Down];

/// The digits of a finite number.
fn of(d: f64) -> DecimalDigits {
    DecimalDigits::of(d).expect("a finite number")
}

fn digits(d: f64) -> String {
    let dd = of(d);
    format!("{}0.{}e{}", if dd.negative() { "-" } else { "" }, dd.digits(), dd.exponent())
}

// ---- DecimalDigitsTest ------------------------------------------------------------------------

#[test]
fn shown_digits() {
    assert_eq!(digits(123.45), "0.12345e3");
    assert_eq!(digits(-0.29), "-0.29e0"); // not 0.28999…
    assert_eq!(digits(0.0001), "0.1e-3");
    assert_eq!(digits(1e21), "0.1e22");
    assert_eq!(digits(0.1 + 0.2), "0.30000000000000004e0");
    assert_eq!(digits(-0.0), "0.e0"); // zero: no digits, no sign
}

#[test]
fn rounds_in_each_direction() {
    // HALF_UP, FLOOR, CEILING, DOWN
    let positive = [3.5, 3.4, 3.5, 3.4];
    let negative = [-3.5, -3.5, -3.4, -3.4];
    for (i, mode) in MODES.into_iter().enumerate() {
        assert_eq!(of(3.48).round(1.0, mode).to_f64(), positive[i], "{mode:?}");
        assert_eq!(of(-3.48).round(1.0, mode).to_f64(), negative[i], "{mode:?}");
    }
}

#[test]
fn places_beyond_the_digits_and_units_above_the_number() {
    let d = of(3.48);
    assert_eq!(d, d.round(2.0, Mode::Floor));
    assert_eq!(d, d.round(400.0, Mode::Floor));
    assert_eq!(d.round(-5.0, Mode::HalfUp).to_f64(), 0.0);
    assert_eq!(d.round(-5.0, Mode::Ceiling).to_f64(), 100000.0);
    assert_eq!(d.round(-1e9, Mode::Ceiling).to_f64(), f64::INFINITY);
    assert_eq!(of(9.96).round(1.0, Mode::HalfUp).to_f64(), 10.0); // carry
}

#[test]
fn fixed_text() {
    assert_eq!(of(3.4).round(2.0, Mode::HalfUp).fixed(2), "3.40");
    assert_eq!(of(0.07).fixed(2), "0.07");
    assert_eq!(of(1e21).fixed(2), "1000000000000000000000.00");
    assert_eq!(of(0.0004).round(3.0, Mode::HalfUp).fixed(3), "0.000");
}

#[test]
fn scaled_moves_only_the_point() {
    // TEXT's % (spec v0.31.0)
    assert_eq!(of(14.5), of(0.145).scaled(2)); // 0.145 * 100 is 14.499999999999998
    assert_eq!(of(-0.0), of(0.0).scaled(2));
}

// ---- beyond the Java test ---------------------------------------------------------------------

/// Java `TeeFormat.ecma`, which reads the digits `DecimalDigits.of` gives.
fn ecma(d: f64) -> String {
    if d == 0.0 {
        return "0".to_string();
    }
    let dd = of(d);
    let (s, k, n) = (dd.digits(), dd.digits().len() as i32, dd.exponent());
    let body = if k <= n && n <= 21 {
        format!("{s}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &s[..n as usize], &s[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{s}", "0".repeat(-n as usize))
    } else {
        let mantissa = if k == 1 { s.to_string() } else { format!("{}.{}", &s[..1], &s[1..]) };
        let e = n - 1;
        format!("{mantissa}e{}{}", if e >= 0 { "+" } else { "-" }, e.abs())
    };
    if dd.negative() {
        format!("-{body}")
    } else {
        body
    }
}

/// A fixed sequence of doubles of every magnitude (xorshift over the bit patterns).
fn doubles(n: usize) -> impl Iterator<Item = f64> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    std::iter::repeat_with(move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        f64::from_bits(x)
    })
    .filter(|d| d.is_finite())
    .take(n)
}

#[test]
fn the_digits_are_the_ones_print_shows() {
    let tie = 1125899906842624.0 + 0.25; // 2^50 + 1/4: halfway between two shortest decimals (Java takes …624.2)
    let fixed = [5e-324, 1e-323, 2.2250738585072014e-308, f64::MAX, -f64::MAX, 1e21, 1e-7, 123456789012345680000.0, 0.000001, tie];
    for d in doubles(20_000).chain(fixed) {
        assert_eq!(ecma(d), number(d), "{d:e}");
        // no leading or trailing zeros, and the digits read back as the number
        let dd = of(d);
        assert!(!dd.digits().starts_with('0') && !dd.digits().ends_with('0'), "{d:e}");
        assert_eq!(dd.to_f64(), d, "{d:e}");
        assert_eq!(dd.negative(), d < 0.0);
        assert!(!dd.is_zero());
    }
    for zero in [0.0, -0.0] {
        let dd = of(zero);
        assert!(dd.is_zero() && !dd.negative() && dd.digits().is_empty() && dd.exponent() == 0);
        assert!(dd.to_f64().is_sign_positive());
        assert_eq!(dd.fixed(0), "0");
        assert_eq!(dd.fixed(3), "0.000");
        for mode in MODES {
            assert_eq!(dd.round(-3.0, mode), dd);
        }
    }
}

#[test]
fn infinity_and_nan_have_no_digits() {
    // Java fails there (StringIndexOutOfBoundsException); its callers never pass one
    for d in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(DecimalDigits::of(d), None);
    }
}

#[test]
fn rounding_carries_and_units() {
    let r = |d: f64, places: f64, mode: Mode| digits_of(&of(d).round(places, mode));
    // a carry adds a digit and drops the zeros it leaves
    assert_eq!(r(9.96, 1.0, Mode::HalfUp), "0.1e2");
    assert_eq!(r(99.5, 0.0, Mode::HalfUp), "0.1e3");
    assert_eq!(r(0.9999, 2.0, Mode::Ceiling), "0.1e1");
    assert_eq!(r(-0.9999, 2.0, Mode::Floor), "-0.1e1");
    assert_eq!(r(1299.0, -2.0, Mode::Floor), "0.12e4");
    assert_eq!(r(1250.0, -2.0, Mode::HalfUp), "0.13e4");
    // the first digit at the place just below the unit decides a tie; further below it is zero
    assert_eq!(r(0.5, 0.0, Mode::HalfUp), "0.1e1");
    assert_eq!(r(0.49, 0.0, Mode::HalfUp), "0.e0");
    assert_eq!(r(0.05, 0.0, Mode::HalfUp), "0.e0");
    assert_eq!(r(-0.05, 0.0, Mode::Floor), "-0.1e1");
    assert_eq!(r(-0.05, 0.0, Mode::Ceiling), "0.e0"); // zero has no sign
    assert_eq!(r(-0.05, 0.0, Mode::Down), "0.e0");
    // one unit of a place above the number: 10^-places
    assert_eq!(r(3.48, -5.0, Mode::Ceiling), "0.1e6");
    assert_eq!(r(3.48, -400.0, Mode::Ceiling), "0.1e401");
    assert_eq!(r(3.48, -401.0, Mode::Ceiling), "0.1e401"); // clamped: past every double either way
    assert_eq!(r(3.48, f64::NEG_INFINITY, Mode::Ceiling), "0.1e401");
    assert_eq!(r(3.48, f64::INFINITY, Mode::Ceiling), "0.348e1");
    // the largest double: one unit of 1e308 stays, two overflow
    assert_eq!(of(f64::MAX).round(-308.0, Mode::Floor).to_f64(), 1e308);
    assert_eq!(of(f64::MAX).round(-308.0, Mode::Ceiling).to_f64(), f64::INFINITY);
    assert_eq!(of(-f64::MAX).round(-308.0, Mode::Floor).to_f64(), f64::NEG_INFINITY);
    assert_eq!(of(5e-324).round(323.0, Mode::Ceiling).to_f64(), 1e-323);
    assert_eq!(of(5e-324).round(322.0, Mode::Ceiling).to_f64(), 1e-322);
    assert_eq!(of(5e-324).round(323.0, Mode::Floor).to_f64(), 0.0);
}

fn digits_of(dd: &DecimalDigits) -> String {
    format!("{}0.{}e{}", if dd.negative() { "-" } else { "" }, dd.digits(), dd.exponent())
}

#[test]
fn no_places_make_rounding_panic() {
    // Java's callers pass a whole `places`; with a fraction or NaN Java may read past the digits
    // and throw. Here every input gives digits again.
    let odd = [f64::NAN, 0.5, -0.5, 1.5, -1.5, 16.5, -16.5, 1e300, -1e300, f64::INFINITY, f64::NEG_INFINITY, -399.5, -400.5, 2147483648.0, -2147483649.0];
    for d in doubles(300).chain([50.0, 5.0, 0.5, 99.0, -99.9, 1e300, 5e-324, f64::MAX]) {
        for places in odd.into_iter().chain((-30..30).map(f64::from)) {
            for mode in MODES {
                let r = of(d).round(places, mode);
                assert!(r.digits().bytes().all(|c| c.is_ascii_digit()), "{d:e} {places} {mode:?}");
                assert!(r.is_zero() || (!r.digits().starts_with('0') && r.negative() == (d < 0.0)), "{d:e} {places} {mode:?}");
                // a whole number of places never moves the number past the next unit
                if places.fract() == 0.0 && (-300.0..300.0).contains(&places) && d.abs() < 1e290 && d.abs() > 1e-290 {
                    let unit = 10f64.powf(-places);
                    assert!((r.to_f64() - d).abs() <= unit * 1.0000001, "{d:e} {places} {mode:?}");
                }
            }
        }
    }
    // a NaN is 0 places, as Java's `(int) Math.max(NaN, -400)` is
    assert_eq!(of(3.48).round(f64::NAN, Mode::HalfUp), of(3.0));
    assert_eq!(of(100000.0).round(f64::NAN, Mode::Floor), of(100000.0));
}

#[test]
fn fixed_writes_every_digit_and_no_exponent() {
    assert_eq!(of(1234.5).fixed(2), "1234.50");
    assert_eq!(of(1234.5).fixed(0), "1234"); // digits below the places are not written
    assert_eq!(of(0.000123).fixed(8), "0.00012300");
    assert_eq!(of(0.000123).fixed(4), "0.0001");
    assert_eq!(of(123456789012345680000.0).fixed(0), "123456789012345680000");
    assert_eq!(of(1e-7).fixed(9), "0.000000100");
    let max = of(f64::MAX).fixed(1);
    assert_eq!(max.len(), 311);
    assert!(max.starts_with("17976931348623157000") && max.ends_with("000.0"));
    let tiny = of(5e-324).fixed(325);
    assert_eq!(tiny.len(), 327);
    assert!(tiny.starts_with("0.000") && tiny.ends_with("0049"));
    // the percent of the largest number: two more digits
    assert_eq!(of(f64::MAX).scaled(2).fixed(0).len(), 311);
    assert_eq!(of(0.5).scaled(-3).fixed(5), "0.00050");
}
