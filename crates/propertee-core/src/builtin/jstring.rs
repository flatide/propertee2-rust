//! Java's `String.valueOf(Object)` for runtime values — the text Java code gets when it
//! concatenates or `toString()`s a value instead of going through `TeeFormat`. The catalog does
//! that in three places, so the port must too: `SORT_BY`/`SORT_BY_DESC` compare non-numeric keys
//! by it, `SHELL()` quotes a failed context's value with it, and HTTP header values are sent as it.
//!
//! - `Integer` → its digits; `Double` → `Double.toString` (`1.0`, `1.0E21`, `1.0E-4`, `-0.0`,
//!   `NaN`, `Infinity`); `String` as is; `Boolean`; `JsonNull` → `null`;
//! - a map → `AbstractMap.toString` (`{a=1, b=[1, x]}`), a list → `AbstractCollection.toString`
//!   (`[1, x]`), strings inside unquoted;
//! - a `FILE_LINES` array → `LazyLines.toString`: its lines once loaded, else
//!   `[lines of '<path>']` (never reads the file).
//!
//! Walked with an explicit stack of handles: arbitrarily deep values never exhaust the native
//! stack. A value that contains itself fails with [`crate::value::CONTAINS_ITSELF`] (Java
//! overflows its stack).

use crate::error::TeeError;
use crate::value::format::java_shortest;
use crate::value::text::{too_long, PlainBuf, Sink, TextBuf};
use crate::value::{ArrRef, ObjRef, Path, Text, Value};
use std::fmt::Write as _;

enum Open {
    Arr(ArrRef, usize),
    Obj(ObjRef, usize),
}

/// What the innermost open container asks for next.
enum Step {
    Child(Value),
    Close(char),
}

/// A scalar as Java's `String.valueOf` writes it.
fn scalar<S: Sink>(v: &Value, out: &mut S) {
    match v {
        Value::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Dec(d) => out.push_str(&java_double(*d)),
        Value::Str(s) => out.push_text(s),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Null => out.push_str("null"),
        Value::Object(_) | Value::Array(_) => {}
    }
}

/// Java `String.valueOf(v)`, as Java's UTF-8 encoder writes it (a command line, a header).
pub(crate) fn java_to_string(v: &Value) -> Result<String, TeeError> {
    java_to_string_into(v, PlainBuf::new())?.into_string()
}

/// Java `String.valueOf(v)` exactly (a `SORT_BY` key, compared by its UTF-16 units).
pub(crate) fn java_to_text(v: &Value) -> Result<Text, TeeError> {
    match java_to_string_into(v, PlainBuf::new())?.finish()? {
        Some(text) => Ok(text),
        None => java_to_string_into(v, TextBuf::new())?.finish(), // a string holds a half
    }
}

/// Java `String.valueOf(v)` written to `out`; text longer than a string can be is the error
/// `String is too long: …`.
fn java_to_string_into<S: Sink>(v: &Value, mut out: S) -> Result<S, TeeError> {
    let mut stack: Vec<Open> = Vec::new();
    let mut path: Path<usize> = Path::new();
    let mut next = Some(v.clone());
    loop {
        if out.over() {
            return Err(too_long());
        }
        if let Some(v) = next.take() {
            match &v {
                Value::Object(o) => {
                    out.push('{');
                    path.push(o.addr())?;
                    stack.push(Open::Obj(o.clone(), 0));
                }
                // `LazyLines.toString`: the lines once loaded, else the recipe (never read)
                Value::Array(a) => match a.lock().unread() {
                    Some(lazy) => {
                        let _ = write!(out, "[lines of '{}']", lazy.path());
                    }
                    None => {
                        out.push('[');
                        path.push(a.addr())?;
                        stack.push(Open::Arr(a.clone(), 0));
                    }
                },
                other => scalar(other, &mut out),
            }
        }
        let Some(top) = stack.last_mut() else {
            return Ok(out);
        };
        let step = match top {
            Open::Arr(a, i) => {
                let g = a.lock();
                let items = g.items().unwrap_or(&[]);
                let mut step = Step::Close(']');
                while let Some(v) = items.get(*i) {
                    if *i > 0 {
                        out.push_str(", ");
                    }
                    *i += 1;
                    if v.is_container() {
                        step = Step::Child(v.clone());
                        break;
                    }
                    scalar(v, &mut out);
                }
                step
            }
            Open::Obj(o, i) => {
                let g = o.lock();
                let mut step = Step::Close('}');
                while let Some((k, v)) = g.get_index(*i) {
                    if *i > 0 {
                        out.push_str(", ");
                    }
                    *i += 1;
                    out.push_str(k);
                    out.push('=');
                    if v.is_container() {
                        step = Step::Child(v.clone());
                        break;
                    }
                    scalar(v, &mut out);
                }
                step
            }
        };
        match step {
            Step::Child(v) => next = Some(v),
            Step::Close(c) => {
                out.push(c);
                stack.pop();
                path.pop();
            }
        }
    }
}

/// Java `Double.toString(d)` (JDK 19+): the shortest digits that round-trip, plain between
/// 10^-3 (inclusive) and 10^7 (exclusive) with at least one fraction digit (`100.0`, `0.001`),
/// computerized scientific notation otherwise (`1.0E7`, `1.234E-5`, `4.9E-324`).
pub(crate) fn java_double(d: f64) -> String {
    if d.is_nan() {
        return "NaN".to_string();
    }
    if d.is_infinite() {
        return if d > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if d == 0.0 {
        return if d.is_sign_negative() { "-0.0" } else { "0.0" }.to_string();
    }
    let mut out = String::new();
    if d < 0.0 {
        out.push('-');
    }
    let m = d.abs();
    let (digits, q) = java_shortest(m);
    let s = digits.to_string();
    let k = s.len() as i32;
    let n = q + k; // m = 0.s × 10^n
    if (1e-3..1e7).contains(&m) {
        if n <= 0 {
            out.push_str("0.");
            for _ in 0..-n {
                out.push('0');
            }
            out.push_str(&s);
        } else if n >= k {
            out.push_str(&s);
            for _ in 0..(n - k) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            let (int, frac) = s.split_at(n as usize);
            out.push_str(int);
            out.push('.');
            out.push_str(frac);
        }
    } else {
        let (first, rest) = s.split_at(1);
        out.push_str(first);
        out.push('.');
        out.push_str(if rest.is_empty() { "0" } else { rest });
        let _ = write!(out, "E{}", n - 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_double_to_string() {
        let cases: [(f64, &str); 22] = [
            (1.0, "1.0"),
            (-1.0, "-1.0"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.5, "1.5"),
            (100.0, "100.0"),
            (1234567.0, "1234567.0"),
            (1e7, "1.0E7"),
            (12345678.0, "1.2345678E7"),
            (0.001, "0.001"),
            (0.0001, "1.0E-4"),
            (1e21, "1.0E21"),
            (1e-7, "1.0E-7"),
            (0.1 + 0.2, "0.30000000000000004"),
            (100000000.0, "1.0E8"),
            (5e-324, "4.9E-324"),
            (f64::MAX, "1.7976931348623157E308"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (9999999.999999998, "9999999.999999998"),
            (2147483648.0, "2.147483648E9"),
        ];
        for (d, want) in cases {
            assert_eq!(java_double(d), want, "{d:e}");
        }
    }
}
