//! Display and JSON rendering (Java `value/TeeFormat`) and structural equality
//! (`Values.valuesEqual`).
//!
//! - Top-level strings display raw; strings inside containers display as `'…'` (no escaping).
//! - Text is written to a sink: a `String` takes it as Java's UTF-8 encoder writes it (an unpaired
//!   surrogate is `?`: output, messages), a string being built exactly (the string values of
//!   `TO_STRING`, `+`, `JOIN` and `JSON_FORMAT`, which keep the halves Java's strings keep).
//! - Objects `{ "k": 'v', "n": 1 }` (keys not escaped), arrays `[ 1, 2 ]`, empty ones `{}` / `[]`.
//! - Numbers follow ECMA-262 `Number::toString` (spec v0.14.0): `1`, `1.5`, `1e+21`, `1e-7`,
//!   `-0` displays `0`; integers display their digits; `NaN` / `Infinity` / `-Infinity`.
//! - JSON is compact; string escapes `\" \\ \n \r \t \b \f` and `\u00xx` below 0x20. JSON has no form
//!   for Infinity, -Infinity or NaN (spec v0.32.0): [`json`] fails at the first one, and
//!   [`first_non_finite`] says where it is.
//!
//! Containers are walked with an explicit stack of handles (no recursion), so a value nested
//! arbitrarily deep renders without exhausting the native stack; one container is locked at a
//! time, its scalar elements rendered under that lock, a nested container visited after it is
//! released. A container met again inside itself (see [`super::CONTAINS_ITSELF`]) ends the walk
//! with that error, where Java overflows its stack. A `FILE_LINES` array is read exactly where
//! Java reads it: display asks for its size first (Java `isEmpty()`, counted without keeping the
//! lines) and then loads it; JSON loads it; equality compares sizes, then loads.

use super::text::{too_long, Piece, PlainBuf, Sink, TextBuf};
use super::{ArrRef, ObjRef, Path, Text, Value};
use crate::error::TeeError;
use std::fmt::Write as _;
use std::sync::Arc;

/// `TeeFormat.display` — PRINT / string concatenation / TO_STRING rendering. Text longer than a
/// string can be ([`super::text::MAX_UNITS`]) is the error `String is too long: …`.
pub fn display(v: &Value) -> Result<String, TeeError> {
    if let Value::Str(s) = v {
        return Ok(s.to_string()); // top-level string: no quotes
    }
    let mut out = PlainBuf::new();
    render(v, &mut out)?;
    out.into_string()
}

/// [`display`] as a string value (Java's `TeeFormat.display` result, which `TO_STRING`, `+` and
/// `JOIN` keep): exact, where [`display`] writes an unpaired surrogate as `?`.
pub(crate) fn display_text(v: &Value) -> Result<Text, TeeError> {
    if let Value::Str(s) = v {
        return Ok(s.clone());
    }
    let mut plain = PlainBuf::new();
    render(v, &mut plain)?;
    if let Some(text) = plain.finish()? {
        return Ok(text);
    }
    let mut out = TextBuf::new(); // a string in it holds half a character
    render(v, &mut out)?;
    out.finish()
}

/// [`display`] appended to `out`. A scalar is written without walking or locking anything, so
/// the caller may hold a container's lock meanwhile (`JOIN` renders its scalar elements so).
pub(crate) fn display_into<S: Sink>(v: &Value, out: &mut S) -> Result<(), TeeError> {
    if v.is_container() {
        render(v, out)
    } else {
        render_scalar(v, false, out);
        Ok(())
    }
}

/// `TeeFormat.formatDouble` — ECMA-262 Number::toString of a double.
pub fn number(d: f64) -> String {
    if d.is_nan() {
        return "NaN".to_string();
    }
    if d.is_infinite() {
        return if d > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if d == 0.0 {
        return "0".to_string(); // +0.0 and -0.0 (ECMA String(-0) == "0")
    }
    let mut out = String::new();
    if d < 0.0 {
        out.push('-');
    }
    ecma(d.abs(), &mut out);
    out
}

/// `TeeFormat.json` — compact JSON (JSON_FORMAT, WRITE_JSON_FILE, HTTP bodies). JSON has no
/// form for Infinity, -Infinity or NaN (spec v0.32.0), so a value holding one is an error — the
/// message is [`NotJson`]'s, where Java throws `NotJsonException`; [`try_json`] keeps that failure
/// apart from the others and [`first_non_finite`] says where the number is.
///
/// ```
/// use propertee_core::value::format::json;
/// use propertee_core::Value;
///
/// let v = Value::array(vec![Value::Int(1), Value::Dec(2.5), Value::from("a\"b")]);
/// assert_eq!(json(&v).unwrap(), r#"[1,2.5,"a\"b"]"#);
/// let inf = Value::array(vec![Value::Dec(f64::INFINITY)]);
/// assert_eq!(json(&inf).unwrap_err().message, "JSON cannot represent Infinity");
/// ```
pub fn json(v: &Value) -> Result<String, TeeError> {
    try_json(v)?.map_err(|not_json| TeeError::new(not_json.to_string()))
}

/// [`json`] with Java's two failures kept apart: `Ok(Err(number))` for the first Infinity,
/// -Infinity or NaN in the order JSON is written (Java's `NotJsonException`, which
/// `Builtins.json` catches to name the path), `Err(error)` for a value that could not be read (a
/// `FILE_LINES` array's file, a value that contains itself). The walk stops at whichever comes
/// first.
pub fn try_json(v: &Value) -> Result<Result<String, NotJson>, TeeError> {
    match try_json_into(v, PlainBuf::new())? {
        Ok(plain) => Ok(Ok(plain.into_string()?)),
        Err(not_json) => Ok(Err(not_json)),
    }
}

/// [`try_json`] as a string value (`JSON_FORMAT`'s): exact, where [`try_json`] writes an
/// unpaired surrogate as `?`.
pub(crate) fn json_text(v: &Value) -> Result<Result<Text, NotJson>, TeeError> {
    match try_json_into(v, PlainBuf::new())? {
        Ok(plain) => match plain.finish()? {
            Some(text) => Ok(Ok(text)),
            // a string holds a half
            None => match try_json_into(v, TextBuf::new())? {
                Ok(exact) => Ok(Ok(exact.finish()?)),
                Err(not_json) => Ok(Err(not_json)),
            },
        },
        Err(not_json) => Ok(Err(not_json)),
    }
}

/// [`try_json`] written to `out`.
fn try_json_into<S: Sink>(v: &Value, mut out: S) -> Result<Result<S, NotJson>, TeeError> {
    let finite = |d: f64, out: &mut S| {
        if !d.is_finite() {
            return Err(NotJson(d));
        }
        out.push_str(&number(d));
        Ok(())
    };
    Ok(match json_into(v, &mut out, finite, None) {
        Ok(()) => Ok(out),
        Err(Stop::NotJson(not_json)) => Err(not_json),
        Err(Stop::Error(e)) => return Err(e),
    })
}

/// The first number [`json`] met that JSON has no form for: Infinity, -Infinity or NaN (Java
/// `TeeFormat.NotJsonException`). It displays as Java's message, `JSON cannot represent Infinity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NotJson(pub f64);

impl std::fmt::Display for NotJson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JSON cannot represent {}", number(self.0))
    }
}

/// [`json`] appended to `out`, with every decimal written by `decimal` (for a host encoding with
/// its own rule for the non-finite ones, which JSON lacks; the wasm bridge's PT-JSON).
pub fn json_with(v: &Value, out: &mut String, decimal: fn(f64, &mut String)) -> Result<(), TeeError> {
    let mut text = PlainBuf::appending_to(std::mem::take(out));
    json_into(v, &mut text, written(decimal), None).map_err(Stop::into_error)?;
    *out = text.into_string()?;
    Ok(())
}

/// [`json_with`] for a view that must read no file (the wasm debugger's snapshot of a paused
/// frame, which the host gets at every pause): a `FILE_LINES` array not read yet, at any depth,
/// stays unread — `unread` writes what stands for it, given its path — where JSON would read it
/// in full (and fail when the file changed). Everything else, a `FILE_LINES` array already read
/// included, is written as [`json_with`] writes it.
pub fn json_with_unread(
    v: &Value,
    out: &mut String,
    decimal: fn(f64, &mut String),
    unread: fn(&str, &mut String),
) -> Result<(), TeeError> {
    let mut text = PlainBuf::appending_to(std::mem::take(out));
    let unread = move |path: &str, out: &mut PlainBuf| out.write_with(|text| unread(path, text));
    json_into(v, &mut text, written(decimal), Some(&unread)).map_err(Stop::into_error)?;
    *out = text.into_string()?;
    Ok(())
}

/// `Values.valuesEqual`: identity first (Java `a == b`), then numbers by value (`1 == 1.0`),
/// objects deeply and order-insensitively — `null` is the empty object, so `null == {}` (spec
/// v0.41.0) — arrays deeply in order, everything else by type and value.
///
/// Java's identity test holds for a container compared with itself — also deep inside two
/// values, `[g] == [g]` — which is then equal without being read (a `FILE_LINES` array too large
/// to use as a whole included). For numbers it matters only for NaN: a NaN equals itself when it
/// is the same boxed value (`y = x - x; y == y` is true). Rust has no identity for numbers, so two
/// NaNs are equal when their bit patterns are (documented deviation: two NaNs computed separately
/// compare equal here, not in Java).
pub fn values_equal(a: &Value, b: &Value) -> Result<bool, TeeError> {
    let mut stack: Vec<EqFrame> = Vec::new();
    let mut path: Path<(usize, usize)> = Path::new();
    let mut pair = Some((a.clone(), b.clone()));
    loop {
        if let Some((x, y)) = pair.take() {
            match shallow_equal(&x, &y)? {
                Shallow::Equal => {}
                Shallow::NotEqual => return Ok(false),
                Shallow::Descend(frame) => {
                    path.push(frame.key())?;
                    stack.push(frame);
                }
            }
        }
        let Some(top) = stack.last_mut() else {
            return Ok(true);
        };
        match top {
            EqFrame::Arr(xs, ys, i, n) => {
                if *i >= *n {
                    stack.pop();
                    path.pop();
                    continue;
                }
                // Java: `la.get(i)` then `lb.get(i)` (a FILE_LINES array loads on its first get)
                let x = xs.get(*i)?;
                let y = ys.get(*i)?;
                *i += 1;
                match (x, y) {
                    (Some(x), Some(y)) => pair = Some((x, y)),
                    _ => return Ok(false), // never: both sizes were checked
                }
            }
            EqFrame::Obj(xo, yo, i) => {
                // Java: `!mb.containsKey(k)` → false, else `valuesEqual(v, mb.get(k))`
                let entry = xo.lock().get_index(*i).map(|(k, v)| (Arc::clone(k), v.clone()));
                match entry {
                    None => {
                        stack.pop();
                        path.pop();
                    }
                    Some((k, x)) => match yo.get(&k) {
                        None => return Ok(false),
                        Some(y) => {
                            *i += 1;
                            pair = Some((x, y));
                        }
                    },
                }
            }
        }
    }
}

/// Whether `items` holds an element [`values_equal`] to the scalar `needle` (`None` when `needle`
/// is a container, or `null` and a container comes before any `null`): one comparison per element,
/// specialized to the needle's type, that walks and locks nothing (a container element never
/// equals a scalar other than `null`), so the caller may hold the array's lock meanwhile
/// (`CONTAINS` scans its array so, and compares a container it is left with after releasing it).
/// The cases are [`shallow_equal`]'s.
pub(crate) fn contains_scalar(items: &[Value], needle: &Value) -> Option<bool> {
    Some(match needle {
        Value::Int(n) => {
            let d = *n as f64;
            items.iter().any(|e| match e {
                Value::Int(a) => a == n,
                Value::Dec(a) => *a == d,
                _ => false,
            })
        }
        Value::Dec(d) => items.iter().any(|e| match e {
            Value::Int(a) => *a as f64 == *d,
            Value::Dec(a) => a == d || (a.is_nan() && d.is_nan() && a.to_bits() == d.to_bits()),
            _ => false,
        }),
        Value::Str(s) => items.iter().any(|e| matches!(e, Value::Str(a) if a.ptr_eq(s) || a == s)),
        Value::Bool(b) => items.iter().any(|e| matches!(e, Value::Bool(a) if a == b)),
        // `null` is the empty object (spec v0.41.0): it equals another `null`, and an object that
        // is empty, which only the object's lock tells — so a container met first is the caller's
        Value::Null => match items.iter().find(|e| matches!(e, Value::Null) || e.is_container()) {
            Some(Value::Null) => true,
            Some(_) => return None,
            None => false,
        },
        Value::Object(_) | Value::Array(_) => return None,
    })
}

// ---- numbers ----------------------------------------------------------------------------------

/// Exact powers of ten representable as doubles (Clinger's fast path in [`decimal_to_f64`]).
const POW10: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17,
    1e18, 1e19, 1e20, 1e21, 1e22,
];

/// `TeeFormat.ecma` — ECMA-262 Number::toString of a finite `d > 0`, from the significant digits
/// `s` (k of them) and the exponent `n` such that `d = 0.s × 10^n`.
fn ecma(d: f64, out: &mut String) {
    let (digits, q) = java_shortest(d);
    let s = digits.to_string();
    let k = s.len() as i32;
    let n = q + k;
    if k <= n && n <= 21 {
        // integer, no point: 6000000000
        out.push_str(&s);
        push_zeros(out, n - k);
    } else if 0 < n && n <= 21 {
        // point inside: 15000000.5
        let (int, frac) = s.split_at(n as usize);
        out.push_str(int);
        out.push('.');
        out.push_str(frac);
    } else if -6 < n && n <= 0 {
        // leading zeros: 0.0001
        out.push_str("0.");
        push_zeros(out, -n);
        out.push_str(&s);
    } else {
        // exponential: 1e+21 / 1e-7 / 1.5e+300
        let (first, rest) = s.split_at(1);
        out.push_str(first);
        if !rest.is_empty() {
            out.push('.');
            out.push_str(rest);
        }
        let e = n - 1;
        out.push('e');
        out.push(if e >= 0 { '+' } else { '-' });
        let _ = write!(out, "{}", e.unsigned_abs());
    }
}

fn push_zeros(out: &mut String, n: i32) {
    for _ in 0..n {
        out.push('0');
    }
}

/// The significant digits Java's `Double.toString` (JDK 19+) gives a finite `d > 0`, as
/// `(digits, q)` with `d ≈ digits × 10^q` and no trailing zeros in `digits` — the decimal that
/// `BigDecimal.valueOf(d)` holds and `TeeFormat.ecma` reformats.
///
/// Rust's `{:e}` yields the shortest round-tripping digits, closest to `d`, like Java. Two rules
/// of the JDK specification differ and are applied on top:
/// - when the shortest decimal has ONE digit, Java takes the closest decimal of one OR two digits
///   (`4.9E-324`, not `5e-324`) — relevant only for subnormals;
/// - between two equally close shortest decimals Java takes the one with the even last digit,
///   Rust the upper one (`1125899906842624.25` → Java `…624.2`, Rust `…624.3`).
pub(crate) fn java_shortest(d: f64) -> (u64, i32) {
    let (mut digits, mut q) = parse_exp_digits(&format!("{d:e}"));
    if digits < 10 {
        // The closest two-digit decimal (correctly rounded); it is Java's choice when it
        // still rounds to `d`. For normal doubles it equals the one-digit decimal.
        let (d2, q2) = parse_exp_digits(&format!("{d:.1e}"));
        if round_trips(d2, q2, d) {
            (digits, q) = strip_zeros(d2, q2);
        }
    } else if !digits.is_multiple_of(2) {
        if is_midpoint(d, digits - 1, q) && round_trips(digits - 1, q, d) {
            digits -= 1;
        } else if is_midpoint(d, digits, q) && round_trips(digits + 1, q, d) {
            digits += 1;
        }
        (digits, q) = strip_zeros(digits, q);
    }
    (digits, q)
}

/// Splits Rust's `{:e}` / `{:.Ne}` rendering (`4.9e-324`, `1e21`) into `(digits, q)` with
/// `value = digits × 10^q`.
fn parse_exp_digits(s: &str) -> (u64, i32) {
    let (mant, exp) = s.split_once('e').unwrap_or((s, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let mut digits: u64 = 0;
    let mut k: i32 = 0;
    for b in mant.bytes().filter(u8::is_ascii_digit) {
        digits = digits.saturating_mul(10).saturating_add(u64::from(b - b'0'));
        k += 1;
    }
    (digits, exp - (k - 1))
}

fn strip_zeros(mut digits: u64, mut q: i32) -> (u64, i32) {
    while digits != 0 && digits.is_multiple_of(10) {
        digits /= 10;
        q += 1;
    }
    (digits, q)
}

/// Does `digits × 10^q` parse back (round to nearest) to `d`?
fn round_trips(digits: u64, q: i32, d: f64) -> bool {
    format!("{digits}e{q}").parse::<f64>().is_ok_and(|v| v == d)
}

/// Is `d` exactly halfway between `a × 10^q` and `(a + 1) × 10^q`?
///
/// With `d = m × 2^e` (m odd after removing `t` trailing zero bits) the midpoint condition
/// `2d = (2a + 1) × 10^q` holds iff `t + e + 1 == q` and `m_odd × 5^-q == 2a + 1` (q < 0) or
/// `m_odd == (2a + 1) × 5^q` (q ≥ 0) — both sides odd, so the powers of two must match.
fn is_midpoint(d: f64, a: u64, q: i32) -> bool {
    let bits = d.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (m, e) = if biased == 0 { (frac, -1074) } else { (frac | (1u64 << 52), biased - 1075) };
    if m == 0 {
        return false;
    }
    let t = m.trailing_zeros() as i32;
    let m_odd = u128::from(m >> t);
    if t + e + 1 != q {
        return false;
    }
    let p = 2 * u128::from(a) + 1;
    let pow5 = |k: u32| (0..k).try_fold(1u128, |acc, _| acc.checked_mul(5));
    if q < 0 {
        pow5(q.unsigned_abs()).and_then(|f| m_odd.checked_mul(f)) == Some(p)
    } else {
        pow5(q.unsigned_abs()).and_then(|f| p.checked_mul(f)) == Some(m_odd)
    }
}

/// The double nearest to `v × 10^q` (Java `BigDecimal.doubleValue`, correctly rounded): exact
/// operands in one IEEE operation when they fit (Clinger's fast path), else Rust's correctly
/// rounded decimal parser.
pub(crate) fn decimal_to_f64(v: i128, q: i32) -> f64 {
    if v.unsigned_abs() <= (1u128 << 53) && (-22..=22).contains(&q) {
        let m = v as f64; // exact: |v| ≤ 2^53
        let p = POW10[q.unsigned_abs() as usize];
        return if q >= 0 { m * p } else { m / p };
    }
    format!("{v}e{q}").parse::<f64>().unwrap_or(f64::NAN)
}

// ---- display ----------------------------------------------------------------------------------

/// A container being walked: its handle and the index of the next element.
enum Open {
    Arr(ArrRef, usize),
    Obj(ObjRef, usize),
}

/// What the innermost open container asks for next.
enum Step {
    /// Visit this nested container.
    Child(Value),
    /// Close the container (with this text).
    Close(&'static str),
}

/// A scalar's display text: a string inside a container (`element`) quoted, else bare.
fn render_scalar<S: Sink>(v: &Value, element: bool, out: &mut S) {
    match v {
        Value::Str(s) if element => out.push_quoted(s, '\''),
        Value::Str(s) => out.push_text(s),
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Dec(d) => out.push_str(&number(*d)),
        Value::Object(_) | Value::Array(_) => {}
    }
}

/// `TeeFormat.render` / `renderElement`: the root renders like `render` (a string bare — only
/// reachable through [`display`], which handles it first), every element like `renderElement`.
fn render<S: Sink>(root: &Value, out: &mut S) -> Result<(), TeeError> {
    let mut stack: Vec<Open> = Vec::new();
    let mut path: Path<usize> = Path::new();
    let mut next = Some(root.clone());
    loop {
        if out.over() {
            return Err(too_long());
        }
        if let Some(v) = next.take() {
            match &v {
                Value::Object(o) => {
                    if o.is_empty() {
                        out.push_str("{}");
                    } else {
                        out.push_str("{ ");
                        path.push(o.addr())?;
                        stack.push(Open::Obj(o.clone(), 0));
                    }
                }
                Value::Array(a) => {
                    // Java: `list.isEmpty()` (a FILE_LINES array is counted, nothing kept), then
                    // the iterator (which loads it)
                    if a.is_empty()? {
                        out.push_str("[]");
                    } else {
                        a.lock().load()?;
                        out.push_str("[ ");
                        path.push(a.addr())?;
                        stack.push(Open::Arr(a.clone(), 0));
                    }
                }
                scalar => render_scalar(scalar, !stack.is_empty(), out),
            }
        }
        let Some(top) = stack.last_mut() else {
            return Ok(());
        };
        let step = match top {
            Open::Arr(a, i) => {
                let g = a.lock();
                let items = g.items().unwrap_or(&[]);
                let mut step = Step::Close(" ]");
                while let Some(v) = items.get(*i) {
                    if *i > 0 {
                        out.push_str(", ");
                    }
                    *i += 1;
                    if v.is_container() {
                        step = Step::Child(v.clone());
                        break;
                    }
                    render_scalar(v, true, out);
                }
                step
            }
            Open::Obj(o, i) => {
                let g = o.lock();
                let mut step = Step::Close(" }");
                while let Some((k, v)) = g.get_index(*i) {
                    if *i > 0 {
                        out.push_str(", ");
                    }
                    *i += 1;
                    out.push('"');
                    out.push_str(k);
                    out.push_str("\": ");
                    if v.is_container() {
                        step = Step::Child(v.clone());
                        break;
                    }
                    render_scalar(v, true, out);
                }
                step
            }
        };
        match step {
            Step::Child(v) => next = Some(v),
            Step::Close(text) => {
                out.push_str(text);
                stack.pop();
                path.pop();
            }
        }
    }
}

// ---- JSON -------------------------------------------------------------------------------------

/// What ends a JSON walk early.
enum Stop {
    /// A number the writer of decimals has no form for.
    NotJson(NotJson),
    /// The value could not be read.
    Error(TeeError),
}

impl Stop {
    /// As one error, with [`NotJson`]'s message.
    fn into_error(self) -> TeeError {
        match self {
            Stop::NotJson(not_json) => TeeError::new(not_json.to_string()),
            Stop::Error(e) => e,
        }
    }
}

impl From<NotJson> for Stop {
    fn from(not_json: NotJson) -> Stop {
        Stop::NotJson(not_json)
    }
}

impl From<TeeError> for Stop {
    fn from(e: TeeError) -> Stop {
        Stop::Error(e)
    }
}

/// A host's writer of decimals, which has a text for every one, as the walk takes it.
fn written(decimal: fn(f64, &mut String)) -> impl Fn(f64, &mut PlainBuf) -> Result<(), NotJson> {
    move |d, out| {
        out.write_with(|text| decimal(d, text));
        Ok(())
    }
}

/// What writes a `FILE_LINES` array not read yet, given its path ([`json_with_unread`]).
type Unread<S> = dyn Fn(&str, &mut S);

/// A scalar's JSON text.
fn json_scalar<S: Sink, D>(v: &Value, out: &mut S, decimal: &D) -> Result<(), NotJson>
where
    D: Fn(f64, &mut S) -> Result<(), NotJson>,
{
    match v {
        Value::Str(s) => json_text_string(s, out),
        Value::Null => out.push_str("null"), // spec v0.8.0: lossless round-trip
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Dec(d) => decimal(*d, out)?,
        Value::Object(_) | Value::Array(_) => {}
    }
    Ok(())
}

/// `TeeFormat.json(Object, StringBuilder)`, unrolled: the walk ends at the first decimal that
/// `decimal` refuses or the first read that fails, whichever comes first in document order.
fn json_into<S: Sink, D>(root: &Value, out: &mut S, decimal: D, unread: Option<&Unread<S>>) -> Result<(), Stop>
where
    D: Fn(f64, &mut S) -> Result<(), NotJson>,
{
    let mut stack: Vec<Open> = Vec::new();
    let mut path: Path<usize> = Path::new();
    let mut next = Some(root.clone());
    loop {
        if out.over() {
            return Err(Stop::Error(too_long()));
        }
        if let Some(v) = next.take() {
            match &v {
                Value::Object(o) => {
                    out.push('{');
                    path.push(o.addr())?;
                    stack.push(Open::Obj(o.clone(), 0));
                }
                Value::Array(a) => match unread.and_then(|write| Some((write, a.unread_lines()?))) {
                    // a view that reads no file ([`json_with_unread`])
                    Some((write, lazy)) => write(lazy.path(), out),
                    None => {
                        // Java iterates the list directly: a FILE_LINES array is loaded
                        a.lock().load()?;
                        out.push('[');
                        path.push(a.addr())?;
                        stack.push(Open::Arr(a.clone(), 0));
                    }
                },
                scalar => json_scalar(scalar, out, &decimal)?,
            }
        }
        let Some(top) = stack.last_mut() else {
            return Ok(());
        };
        let step = match top {
            Open::Arr(a, i) => {
                let g = a.lock();
                let items = g.items().unwrap_or(&[]);
                let mut step = Step::Close("]");
                while let Some(v) = items.get(*i) {
                    if *i > 0 {
                        out.push(',');
                    }
                    *i += 1;
                    if v.is_container() {
                        step = Step::Child(v.clone());
                        break;
                    }
                    json_scalar(v, out, &decimal)?;
                }
                step
            }
            Open::Obj(o, i) => {
                let g = o.lock();
                let mut step = Step::Close("}");
                while let Some((k, v)) = g.get_index(*i) {
                    if *i > 0 {
                        out.push(',');
                    }
                    *i += 1;
                    json_string(k, out);
                    out.push(':');
                    if v.is_container() {
                        step = Step::Child(v.clone());
                        break;
                    }
                    json_scalar(v, out, &decimal)?;
                }
                step
            }
        };
        match step {
            Step::Child(v) => next = Some(v),
            Step::Close(text) => {
                out.push_str(text);
                stack.pop();
                path.pop();
            }
        }
    }
}

/// `TeeFormat.jsonString` of a string value: [`json_string`], an unpaired surrogate verbatim too.
fn json_text_string<S: Sink>(t: &Text, out: &mut S) {
    if !t.has_unpaired_surrogate() {
        return json_string(t, out);
    }
    out.push('"');
    for piece in t.pieces() {
        match piece {
            Piece::Str(s) => json_escaped(s, out),
            Piece::Unpaired(u) => out.push_unit(u),
        }
    }
    out.push('"');
}

/// `TeeFormat.jsonString`: `"`-quoted, `\" \\ \n \r \t \b \f` escaped, other control characters
/// below 0x20 as lowercase `\u00xx`; everything else (DEL, non-ASCII) verbatim.
fn json_string<S: Sink>(s: &str, out: &mut S) {
    out.push('"');
    json_escaped(s, out);
    out.push('"');
}

/// The inside of [`json_string`].
fn json_escaped<S: Sink>(s: &str, out: &mut S) {
    let mut plain = 0; // start of the pending run of verbatim bytes
    for (i, b) in s.bytes().enumerate() {
        let esc = match b {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            0x08 => "\\b",
            0x0c => "\\f",
            0x00..=0x1f => "",
            _ => continue,
        };
        out.push_str(&s[plain..i]);
        if esc.is_empty() {
            let _ = write!(out, "\\u{b:04x}");
        } else {
            out.push_str(esc);
        }
        plain = i + 1;
    }
    out.push_str(&s[plain..]);
}

// ---- numbers JSON cannot hold -------------------------------------------------------------------

/// A number JSON has no form for, as `PRINT` shows it (`Infinity`, `-Infinity`, `NaN`), and the
/// path a script reaches it by (Java `TeeFormat.NonFinite`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NonFinite {
    /// The caller's word for the value, then one member at a time, 1-based: `value.list.2`.
    pub path: String,
    /// The number as `PRINT` shows it.
    pub number: String,
}

/// `TeeFormat.firstNonFinite(value, name)`: the first Infinity, -Infinity or NaN in `v`, in the
/// order [`json`] writes, or `None` when there is none. The path starts at `name`, the caller's
/// word for the value, and goes down one member at a time, 1-based: `value.list.2`. A key that
/// is a plain name (`[A-Za-z_][A-Za-z0-9_]*`) is written as it is, any other key as JSON writes a
/// string: `value."my key".1`. A `FILE_LINES` array still unread holds only its file's lines,
/// which are strings: it is not walked, so the file is not read. A container met again inside
/// itself ends the walk with [`super::CONTAINS_ITSELF`], where Java overflows its stack.
pub fn first_non_finite(v: &Value, name: &str) -> Result<Option<NonFinite>, TeeError> {
    /// A container being walked, the next child to look at, and the member the walk went into.
    struct Frame {
        open: Open,
        member: String,
    }
    let found = |stack: &[Frame], last: Option<String>, d: f64| {
        let mut path = name.to_string();
        for member in stack.iter().map(|f| f.member.as_str()).chain(last.as_deref()) {
            path.push('.');
            path.push_str(member);
        }
        NonFinite { path, number: number(d) }
    };
    let mut stack: Vec<Frame> = Vec::new();
    let mut path: Path<usize> = Path::new();
    let mut next = Some(v.clone());
    loop {
        if let Some(v) = next.take() {
            match &v {
                Value::Dec(d) if !d.is_finite() => return Ok(Some(found(&stack, None, *d))),
                Value::Object(o) => {
                    path.push(o.addr())?;
                    stack.push(Frame { open: Open::Obj(o.clone(), 0), member: String::new() });
                }
                // once loaded — always so after a script changed it — it is walked
                Value::Array(a) if a.unread_lines().is_none() => {
                    path.push(a.addr())?;
                    stack.push(Frame { open: Open::Arr(a.clone(), 0), member: String::new() });
                }
                _ => {}
            }
        }
        let Some(top) = stack.last_mut() else {
            return Ok(None);
        };
        // the next child that is a container, or the first number that is not finite
        let mut child = None;
        let mut bad = None;
        match &mut top.open {
            Open::Arr(a, i) => {
                let g = a.lock();
                while let Some(v) = g.items().unwrap_or(&[]).get(*i) {
                    *i += 1;
                    match v {
                        Value::Dec(d) if !d.is_finite() => bad = Some((i.to_string(), *d)),
                        Value::Object(_) | Value::Array(_) => {
                            top.member = i.to_string();
                            child = Some(v.clone());
                        }
                        _ => continue,
                    }
                    break;
                }
            }
            Open::Obj(o, i) => {
                let g = o.lock();
                while let Some((k, v)) = g.get_index(*i) {
                    *i += 1;
                    match v {
                        Value::Dec(d) if !d.is_finite() => bad = Some((member(k)?, *d)),
                        Value::Object(_) | Value::Array(_) => {
                            top.member = member(k)?;
                            child = Some(v.clone());
                        }
                        _ => continue,
                    }
                    break;
                }
            }
        }
        if let Some((last, d)) = bad {
            // the frames above the top one lead to it; the top one's member is the number's
            let (above, _) = stack.split_at(stack.len() - 1);
            return Ok(Some(found(above, Some(last), d)));
        }
        match child {
            Some(v) => next = Some(v),
            None => {
                stack.pop();
                path.pop();
            }
        }
    }
}

/// An object key as a path member (Java `TeeFormat.member`, public since Java 0.50.0): a plain
/// name — ASCII letters, `_`, and digits after the first character — as it is, any other key as
/// JSON writes a string. How `JSON_PARSE`, `-p` and `GET` write a place: `b."unit price".2`.
pub fn member(key: &str) -> Result<String, TeeError> {
    let plain = !key.is_empty()
        && key.bytes().enumerate().all(|(i, c)| c == b'_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit()));
    if plain {
        return Ok(key.to_string());
    }
    let mut out = PlainBuf::new();
    json_string(key, &mut out);
    out.into_string()
}

/// `Values.hostNonFinite(value, name)`: the error for a host value holding Infinity or NaN, or
/// `None` when it holds none (spec v0.36.0) — a script's numbers are finite, so one cannot come
/// in from the host either. `name` is how the script reaches the value: a property's name,
/// `FN() result`.
pub fn host_non_finite(v: &Value, name: &str) -> Result<Option<String>, TeeError> {
    Ok(first_non_finite(v, name)?.map(|f| format!("{} is {}, which ProperTee numbers cannot represent", f.path, f.number)))
}

// ---- equality ---------------------------------------------------------------------------------

/// A pair of containers being compared element by element (Java's recursion, unrolled): the
/// arrays with the next index and their (equal) size, or the objects with the next entry of the
/// left one.
enum EqFrame {
    Arr(ArrRef, ArrRef, usize, usize),
    Obj(ObjRef, ObjRef, usize),
}

impl EqFrame {
    /// The pair's identity on the walk's path.
    fn key(&self) -> (usize, usize) {
        match self {
            EqFrame::Arr(x, y, ..) => (x.addr(), y.addr()),
            EqFrame::Obj(x, y, _) => (x.addr(), y.addr()),
        }
    }
}

enum Shallow {
    Equal,
    NotEqual,
    Descend(EqFrame),
}

fn shallow_equal(x: &Value, y: &Value) -> Result<Shallow, TeeError> {
    let eq = |b: bool| if b { Shallow::Equal } else { Shallow::NotEqual };
    Ok(match (x, y) {
        (Value::Int(a), Value::Int(b)) => eq(a == b),
        (Value::Int(a), Value::Dec(b)) => eq(*a as f64 == *b),
        (Value::Dec(a), Value::Int(b)) => eq(*a == *b as f64),
        (Value::Dec(a), Value::Dec(b)) => eq(a == b || (a.is_nan() && b.is_nan() && a.to_bits() == b.to_bits())),
        (Value::Str(a), Value::Str(b)) => eq(a.ptr_eq(b) || a == b),
        (Value::Bool(a), Value::Bool(b)) => eq(a == b),
        // `null` is the empty object (spec v0.41.0): Java compares two maps with no entries
        (Value::Null, Value::Null) => Shallow::Equal,
        (Value::Null, Value::Object(o)) | (Value::Object(o), Value::Null) => eq(o.is_empty()),
        // Java `a == b`: the same container is equal to itself, unread
        (Value::Object(a), Value::Object(b)) if a.ptr_eq(b) => Shallow::Equal,
        (Value::Array(a), Value::Array(b)) if a.ptr_eq(b) => Shallow::Equal,
        (Value::Object(a), Value::Object(b)) => {
            let (la, lb) = (a.len(), b.len());
            if la != lb {
                Shallow::NotEqual
            } else if la == 0 {
                Shallow::Equal
            } else {
                Shallow::Descend(EqFrame::Obj(a.clone(), b.clone(), 0))
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            // Java: `la.size() != lb.size()` (a FILE_LINES array is counted, not loaded), then
            // `la.get(0)` / `lb.get(0)` load the left array, then the right one
            let (la, lb) = (a.len()?, b.len()?);
            if la != lb {
                Shallow::NotEqual
            } else if la == 0 {
                Shallow::Equal
            } else {
                Shallow::Descend(EqFrame::Arr(a.clone(), b.clone(), 0, la))
            }
        }
        _ => Shallow::NotEqual,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortest_matches_jdk_on_ties_and_subnormals() {
        // verified against JDK 25 Double.toString
        let tie = 1125899906842624.0 + 0.25; // 2^50 + 1/4: exactly halfway between …624.2 and …624.3
        assert_eq!(java_shortest(tie), (11258999068426242, -1));
        assert_eq!(java_shortest(tie + 0.5), (11258999068426248, -1));
        assert_eq!(java_shortest(5e-324), (49, -325));
        assert_eq!(java_shortest(1e-323), (99, -325));
        assert_eq!(java_shortest(2e-323), (2, -323));
        assert_eq!(java_shortest(1e21), (1, 21));
        assert_eq!(java_shortest(0.30000000000000004), (30000000000000004, -17));
    }

    #[test]
    fn midpoint_detection_is_exact() {
        let tie = 1125899906842624.0 + 0.25;
        assert!(is_midpoint(tie, 11258999068426242, -1));
        assert!(!is_midpoint(tie, 11258999068426243, -1));
        assert!(is_midpoint(2.5, 2, 0));
        assert!(!is_midpoint(2.5, 2, -1));
        assert!(is_midpoint(1500.0, 1, 3));
        assert!(!is_midpoint(0.1, 0, 0));
    }

    #[test]
    fn contains_scalar_agrees_with_values_equal() {
        let shared = Value::from("shared");
        let nan = f64::NAN;
        let other_nan = f64::from_bits(nan.to_bits() ^ 1);
        let mut values = vec![
            Value::Int(0),
            Value::Int(1),
            Value::Int(-1),
            Value::from(i32::MAX),
            Value::Dec(0.0),
            Value::Dec(-0.0),
            Value::Dec(1.0),
            Value::Dec(1.5),
            Value::Dec(f64::from(i32::MAX)),
            Value::Dec(nan),
            Value::Dec(other_nan),
            Value::Dec(f64::INFINITY),
            Value::from(""),
            Value::from("1"),
            Value::from("shared"),
            shared.clone(),
            Value::from("한"),
            Value::Bool(true),
            Value::Bool(false),
            Value::Null,
        ];
        let scalars = values.len();
        values.push(Value::array(vec![Value::Int(1)]));
        values.push(Value::empty_object());
        for needle in &values[..scalars] {
            for e in &values {
                let want = values_equal(e, needle).expect("scalar comparison");
                // `null` equals an empty object: a container is left to the caller
                let left = matches!(needle, Value::Null) && e.is_container();
                let got = contains_scalar(std::slice::from_ref(e), needle);
                assert_eq!(got, if left { None } else { Some(want) }, "{e:?} vs {needle:?}");
            }
            let want = values.iter().any(|e| values_equal(e, needle).expect("scalar comparison"));
            assert_eq!(contains_scalar(&values, needle), Some(want), "{needle:?}");
            assert_eq!(contains_scalar(&[], needle), Some(false));
        }
        assert_eq!(contains_scalar(&values, &values[scalars]), None, "a container needle needs the walk");
    }

    #[test]
    fn decimal_to_f64_rounds_correctly() {
        assert_eq!(decimal_to_f64(3, -1), 0.3);
        assert_eq!(decimal_to_f64(-15, 0), -15.0);
        assert_eq!(decimal_to_f64(0, -5), 0.0);
        assert_eq!(decimal_to_f64(49, -325), 5e-324);
        assert_eq!(decimal_to_f64(17976931348623157, 292), f64::MAX);
        assert_eq!(decimal_to_f64(1, 400), f64::INFINITY);
    }
}
