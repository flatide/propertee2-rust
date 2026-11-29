//! `FORMAT` / `PRINTF` text, `TEXT` and `ALIGN_LEFT` / `ALIGN_RIGHT` / `ALIGN_CENTER` (Java
//! `Builtins.format`, `text`, `align`; spec v0.30.0, v0.31.0).
//!
//! A number pattern draws how a number is written, as a spreadsheet's number format does: `0` is
//! a digit always written, `#` a digit written only when there is one, `.` the decimal point, a
//! `,` in the integer part groups the digits by three, and a final `%` writes the number times
//! 100. The integer part is `#`s then `0`s, a single comma allowed between any two of them; the
//! decimals are `0`s then `#`s — `(#(,?#)*(,?0)*|0(,?0)*)(\.(0+#*|#+))?%?` as a regex. Spec
//! v0.30.0's Python-style `{:spec}` was replaced as hard to read (v0.31.0).
//!
//! The text made is exact, as Java's is: an unpaired surrogate in the format or a value stays one
//! (and meets its other half again if that comes next).

use super::args::{arg, is_whole};
use super::{Builtins, Kind};
use crate::error::TeeError;
use crate::value::digits::{DecimalDigits, Mode};
use crate::value::format::{display_into, display_text, number};
use crate::value::text::{fits, TextBuf};
use crate::value::{width, Text, Value};

pub(super) fn register(b: &mut Builtins) {
    b.add("FORMAT", Kind::Pure, |a| Ok(Value::Str(format("FORMAT", a)?)));
    b.add("TEXT", Kind::Pure, text);
    b.add("ALIGN_LEFT", Kind::Pure, |a| align("ALIGN_LEFT", a));
    b.add("ALIGN_RIGHT", Kind::Pure, |a| align("ALIGN_RIGHT", a));
    b.add("ALIGN_CENTER", Kind::Pure, |a| align("ALIGN_CENTER", a));
}

/// A parsed number pattern: how many integer digits and decimals it always writes, and at most
/// (Java `Builtins.NumberPattern`).
struct NumberPattern {
    min_int: usize,
    group: bool,
    min_frac: usize,
    max_frac: usize,
    percent: bool,
}

impl NumberPattern {
    /// The pattern, or `None` if `text` is not one. A plain scan, as in Java (whose regex
    /// overflowed the stack on a pattern of a few thousand symbols — 152_text has one of 4,096).
    fn parse(text: &str) -> Option<NumberPattern> {
        let b = text.as_bytes();
        let n = b.len();
        let mut i = 0;
        let mut digits = 0;
        let mut zeros = 0;
        let mut group = false;
        let mut comma = false; // the last symbol was a comma
        while i < n {
            match b[i] {
                b',' => {
                    if digits == 0 || comma {
                        return None; // a comma first, or two in a row
                    }
                    group = true;
                    comma = true;
                }
                c @ (b'0' | b'#') => {
                    if c == b'#' && zeros > 0 {
                        return None; // a # after a 0
                    }
                    if c == b'0' {
                        zeros += 1;
                    }
                    digits += 1;
                    comma = false;
                }
                _ => break,
            }
            i += 1;
        }
        if digits == 0 || comma {
            return None; // no digit, or a comma last
        }
        let mut min_frac = 0;
        let mut max_frac = 0;
        if i < n && b[i] == b'.' {
            i += 1;
            while i < n && (b[i] == b'0' || b[i] == b'#') {
                if b[i] == b'0' {
                    if max_frac > min_frac {
                        return None; // a 0 after a #
                    }
                    min_frac += 1;
                }
                max_frac += 1;
                i += 1;
            }
            if max_frac == 0 {
                return None; // a point with no decimal after it
            }
        }
        let percent = i < n && b[i] == b'%';
        if percent {
            i += 1;
        }
        (i == n).then_some(NumberPattern { min_int: zeros, group, min_frac, max_frac, percent })
    }
}

/// A piece of a format: literal text, or a placeholder — `{}` (no pattern) or `{pattern}` — with
/// its text as written (Java `Builtins.Placeholder`).
enum Part<'a> {
    Literal(Text),
    Placeholder { text: &'a str, pattern: Option<NumberPattern> },
}

/// Java `Builtins.format(fn, args)`: `FORMAT(format, values...)` — also `PRINTF`'s text, under
/// `PRINTF`'s name. Each `{}` or `{pattern}` takes the next value; `{{` and `}}` are literal
/// braces. The format is checked whole before any value is used: an invalid format, then a count
/// mismatch, then a value that is not a number under a pattern.
pub(crate) fn format(f: &str, args: &[Value]) -> Result<Text, TeeError> {
    let Value::Str(format) = arg(f, args, 0)? else {
        return Err(TeeError::new(format!("{f}() requires a string format")));
    };
    let parts = parse_format(f, format)?;
    let placeholders = parts.iter().filter(|part| matches!(part, Part::Placeholder { .. })).count();
    let values = &args[1..];
    if placeholders != values.len() {
        return Err(TeeError::new(format!(
            "{f}() format has {}, got {}",
            count(placeholders, "placeholder"),
            count(values.len(), "value")
        )));
    }
    let mut out = TextBuf::new();
    let mut values = values.iter();
    for part in &parts {
        match part {
            Part::Literal(literal) => out.push_text(literal),
            Part::Placeholder { text, pattern } => {
                if let Some(v) = values.next() {
                    format_value(f, text, pattern.as_ref(), v, &mut out)?;
                }
            }
        }
    }
    out.finish()
}

/// Java `count(n, noun)`: `1 value`, `2 values`.
fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

/// Java `parseFormat`: the format as literal text and placeholders, in order. The format is read
/// as written out (an unpaired surrogate is a `?` there, never a brace); its literal text is
/// taken from the string itself.
fn parse_format<'a>(f: &str, source: &'a Text) -> Result<Vec<Part<'a>>, TeeError> {
    let format = source.as_str();
    let b = format.as_bytes();
    let mut parts = Vec::new();
    let mut literal = TextBuf::new();
    let mut plain = 0; // start of the literal text not yet in `literal`
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if (c == b'{' || c == b'}') && b.get(i + 1) == Some(&c) {
            // `{{` and `}}`: one literal brace
            literal.push_slice(source, plain, i + 1);
            i += 2;
            plain = i;
        } else if c == b'}' {
            return Err(TeeError::new(format!("{f}() invalid format: unmatched }}")));
        } else if c == b'{' {
            let Some(close) = format[i + 1..].find('}').map(|at| i + 1 + at) else {
                return Err(TeeError::new(format!("{f}() invalid format: unclosed {{")));
            };
            let text = &format[i..=close];
            let inner = &format[i + 1..close];
            let pattern = if inner.is_empty() {
                None
            } else {
                match NumberPattern::parse(inner) {
                    Some(pattern) => Some(pattern),
                    None => return Err(TeeError::new(format!("{f}() invalid format: {text}"))),
                }
            };
            literal.push_slice(source, plain, i);
            if !literal.is_empty() {
                parts.push(Part::Literal(std::mem::take(&mut literal).finish()?));
            }
            parts.push(Part::Placeholder { text, pattern });
            i = close + 1;
            plain = i;
        } else {
            i += 1;
        }
    }
    literal.push_slice(source, plain, format.len());
    if !literal.is_empty() {
        parts.push(Part::Literal(literal.finish()?));
    }
    Ok(parts)
}

/// Java `formatValue`: one value under its placeholder — `{}` is the value as `PRINT` shows it.
fn format_value(f: &str, text: &str, pattern: Option<&NumberPattern>, v: &Value, out: &mut TextBuf) -> Result<(), TeeError> {
    let Some(pattern) = pattern else {
        return display_into(v, out);
    };
    let Some(n) = v.as_f64() else {
        return Err(TeeError::new(format!("{f}() {text} requires a number, got {}", v.type_name())));
    };
    out.push_str(&shape(n, pattern)?);
    Ok(())
}

/// Java `shape(n, pattern)`: `n` written as the pattern draws it. The digits `PRINT` shows are
/// rounded to the pattern's decimals as `ROUND(n, decimals)` rounds them, a tie away from zero,
/// after a `%` moves the point two places — so 0.145 is 15%, where the binary value times 100
/// would give 14%. The integer digits are never cut and at least one is written; zeros fill up to
/// the pattern's `0`s, after the sign. A `#` decimal drops a trailing zero, and the point goes
/// when no decimal is left. A value rounded to zero has no sign, and no exponent is ever written.
/// Infinity and NaN are written as `PRINT` shows them. Java makes, in turn, the decimals' text
/// with all of the pattern's decimals, the whole part with its zeros and its commas, and the
/// result; one longer than a string can be ([`MAX_UNITS`](crate::value::text::MAX_UNITS)) is an
/// error, found before it is made.
fn shape(n: f64, p: &NumberPattern) -> Result<String, TeeError> {
    let Some(mut d) = DecimalDigits::of(n) else {
        return Ok(number(n));
    };
    if p.percent {
        d = d.scaled(2);
    }
    let d = d.round(p.max_frac as f64, Mode::HalfUp);
    fits(d.whole_digits() + if p.max_frac > 0 { 1 + p.max_frac } else { 0 })?;
    let text = d.fixed(p.max_frac);
    let (whole, frac) = text.split_once('.').unwrap_or((&text, ""));
    let zeros = p.min_int.saturating_sub(whole.len());
    let kept = frac.trim_end_matches('0').len().max(p.min_frac);
    let padded = zeros + whole.len();
    let grouped = if p.group { padded + (padded - 1) / 3 } else { padded };
    let negative = d.negative() && !d.is_zero();
    fits(usize::from(negative) + grouped + if kept > 0 { 1 + kept } else { 0 } + usize::from(p.percent))?;
    let mut out = String::with_capacity(zeros + text.len() + (zeros + whole.len()) / 3 + 2);
    if negative {
        out.push('-');
    }
    if p.group {
        group_thousands(zeros, whole, &mut out);
    } else {
        out.extend(std::iter::repeat_n('0', zeros));
        out.push_str(whole);
    }
    if kept > 0 {
        out.push('.');
        out.push_str(&frac[..kept]);
    }
    if p.percent {
        out.push('%');
    }
    Ok(out)
}

/// Java `groupThousands`: `zeros` zeros and then `whole`, in groups of three — "1234567" →
/// "1,234,567".
fn group_thousands(zeros: usize, whole: &str, out: &mut String) {
    let len = zeros + whole.len();
    for (i, c) in std::iter::repeat_n('0', zeros).chain(whole.chars()).enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
}

/// Java `Builtins.text`: `TEXT(n, pattern)` — one number written as the pattern draws it, what
/// `{pattern}` writes in a format. Like a format, the pattern is checked before the value.
fn text(args: &[Value]) -> Result<Value, TeeError> {
    if args.len() > 2 {
        return Err(TeeError::new("TEXT() takes at most 2 arguments"));
    }
    let n = arg("TEXT", args, 0)?;
    let Value::Str(text) = arg("TEXT", args, 1)? else {
        return Err(TeeError::new("TEXT() requires a string pattern"));
    };
    let Some(pattern) = NumberPattern::parse(text) else {
        return Err(TeeError::new(format!("TEXT() invalid pattern: '{text}'")));
    };
    let Some(n) = n.as_f64() else {
        return Err(TeeError::new(format!("TEXT() requires a number, got {}", n.type_name())));
    };
    Ok(Value::from(shape(n, &pattern)?))
}

/// Java `Builtins.align`: `ALIGN_LEFT`/`ALIGN_RIGHT`/`ALIGN_CENTER(value, width)` — the value as
/// `PRINT` shows it, padded with spaces to `width` columns; a Hangul syllable or another wide
/// character takes two ([`width`]), an unpaired surrogate one (as its `?` does). Longer text is
/// not cut, and centering puts an odd space on the right. A third argument is an error, so a fill
/// character can be added later.
fn align(f: &str, args: &[Value]) -> Result<Value, TeeError> {
    if args.len() > 2 {
        return Err(TeeError::new(format!("{f}() takes at most 2 arguments")));
    }
    let text = display_text(arg(f, args, 0)?)?;
    let columns = arg(f, args, 1)?;
    let columns = match columns.as_f64() {
        Some(w) if is_whole(columns) && (0.0..=999.0).contains(&w) => w as usize,
        _ => return Err(TeeError::new(format!("{f}() width must be an integer from 0 to 999"))),
    };
    let fill = columns.saturating_sub(width::of(&text));
    fits(text.len_utf16() + fill)?;
    let (left, right) = match f {
        "ALIGN_LEFT" => (0, fill),
        "ALIGN_RIGHT" => (fill, 0),
        _ => (fill / 2, fill - fill / 2),
    };
    let mut out = TextBuf::with_capacity(text.len() + fill);
    out.push_str(&" ".repeat(left));
    out.push_text(&text);
    out.push_str(&" ".repeat(right));
    Ok(Value::Str(out.finish()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::text::{too_long, MAX_UNITS};

    #[test]
    fn a_shape_longer_than_a_string_is_measured_before_it_is_made() {
        let pattern = |min_int, group, max_frac| NumberPattern { min_int, group, min_frac: 0, max_frac, percent: false };
        let too_long = Err(too_long().message);
        let shaped = |n, p: &NumberPattern| shape(n, p).map_err(|e| e.message);
        // the decimals' text: its integer digits, the point and every decimal of the pattern
        assert_eq!(shaped(1.5, &pattern(1, false, MAX_UNITS - 1)), too_long);
        assert_eq!(shaped(10.5, &pattern(1, false, MAX_UNITS - 2)), too_long);
        // the whole part, its zeros and its commas: 1,610,612,737 digits take 536,870,912 commas
        assert_eq!(shaped(1.0, &pattern(1_610_612_737, true, 0)), too_long);
        assert_eq!(shaped(-1.0, &pattern(MAX_UNITS, false, 0)), too_long); // and the sign
        assert_eq!(shaped(f64::INFINITY, &pattern(MAX_UNITS, true, MAX_UNITS)), Ok("Infinity".to_string()));
        assert_eq!(shaped(-1234.5, &pattern(6, true, 2)), Ok("-001,234.5".to_string()));
    }
}
