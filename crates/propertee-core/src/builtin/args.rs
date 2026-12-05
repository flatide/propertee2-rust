//! Argument helpers (Java `Builtins.arg` / `number` / `intArg` / `string` / `object` / `array` /
//! `copyArray` / `isWhole` / `isRangeInteger` / `span` / `position`). Every message is Java's,
//! positionless.

use crate::error::TeeError;
use crate::value::{ObjRef, Text, Value, MAX_INTEGER};
use std::borrow::Cow;

/// Java `arg(fn, args, i)`: `<fn>() missing argument <i+1>`.
pub(crate) fn arg<'a>(f: &str, args: &'a [Value], i: usize) -> Result<&'a Value, TeeError> {
    args.get(i).ok_or_else(|| TeeError::new(format!("{f}() missing argument {}", i + 1)))
}

/// Java `number(fn, v)` + `Values.toDouble`: `<fn>() requires numeric arguments`.
pub(crate) fn number(f: &str, v: &Value) -> Result<f64, TeeError> {
    v.as_f64().ok_or_else(|| TeeError::new(format!("{f}() requires numeric arguments")))
}

/// Java `intArg(fn, args, i)`: the double view of a numeric argument.
pub(crate) fn int_arg(f: &str, args: &[Value], i: usize) -> Result<f64, TeeError> {
    number(f, arg(f, args, i)?)
}

/// Java `isWhole(v)`: a finite number without a fraction (a whole decimal such as `2.0` will do
/// wherever an integer is required).
pub(crate) fn is_whole(v: &Value) -> bool {
    v.as_f64().is_some_and(|d| d == d.floor() && !d.is_infinite())
}

/// Java `isRangeInteger(d)`: a whole number inside the integer range (spec v0.33.0); NaN and the
/// infinities are not.
pub(crate) fn is_range_integer(d: f64) -> bool {
    d == d.floor() && d.abs() <= MAX_INTEGER as f64
}

/// Java `string(fn, v)`: `<fn>() requires a string argument`.
pub(crate) fn string<'a>(f: &str, v: &'a Value) -> Result<&'a str, TeeError> {
    v.as_str().ok_or_else(|| TeeError::new(format!("{f}() requires a string argument")))
}

/// [`string`] with the string's character count, for O(1) lengths and positions ([`Text`]).
pub(crate) fn text<'a>(f: &str, v: &'a Value) -> Result<&'a Text, TeeError> {
    v.as_text().ok_or_else(|| TeeError::new(format!("{f}() requires a string argument")))
}

/// Java `object(fn, v)`: `<fn>() argument must be an object` (a genuine Result is an object too,
/// and so is `null`, an empty one — spec v0.41.0). The live object (its handle), to read.
pub(crate) fn object<'a>(f: &str, v: &'a Value) -> Result<Cow<'a, ObjRef>, TeeError> {
    v.object_view().ok_or_else(|| TeeError::new(format!("{f}() argument must be an object")))
}

/// Java `array(fn, v)` — only the type check (`instanceof List`); a `FILE_LINES` array is not read.
pub(crate) fn array<'a>(f: &str, v: &'a Value) -> Result<&'a Value, TeeError> {
    if v.is_array() {
        Ok(v)
    } else {
        Err(TeeError::new(format!("{f}() requires an array argument")))
    }
}

/// The elements of an array value, as Java's `iterator()` sees them: a `FILE_LINES` array is
/// loaded (whole-use limit applies). The live elements (aliases); non-arrays have none.
pub(crate) fn elements(v: &Value) -> Result<Vec<Value>, TeeError> {
    Ok(v.as_array()?.unwrap_or_default())
}

/// The length of an array value, as Java's `size()` sees it: a `FILE_LINES` array is counted
/// (once, nothing kept), not loaded.
pub(crate) fn size(v: &Value) -> Result<usize, TeeError> {
    Ok(v.array_len()?.unwrap_or(0))
}

/// Java `copyArray(fn, v)`: `new ArrayList<>(src.size())` and then a deep copy of each element
/// (`Values.deepCopy`) — so a `FILE_LINES` array is counted first and then loaded, in that order
/// (which decides the error when it is both unreadable and too large to use as a whole).
pub(crate) fn copy_array(f: &str, v: &Value) -> Result<Vec<Value>, TeeError> {
    let v = array(f, v)?;
    size(v)?;
    deep_copies(elements(v)?)
}

/// `Values.deepCopy` of each value, in order (in place: a scalar is its own copy).
pub(crate) fn deep_copies(mut items: Vec<Value>) -> Result<Vec<Value>, TeeError> {
    for item in &mut items {
        if item.is_container() {
            *item = item.deep_copy()?;
        }
    }
    Ok(items)
}

/// Java `span(fn, args, countName, size)`: the from..to span of `SUBSTRING` and `SLICE` (spec
/// v0.34.0) — start must be an integer of 1 or more and the length or count one of 0 or more, but
/// past the end there is just less. Positions stay doubles until they are cut to the size, so one
/// past 32 bits — `SUBSTRING(s, 2, 3000000000)` — cannot wrap around.
pub(crate) fn span(f: &str, args: &[Value], count_name: &str, size: usize) -> Result<(usize, usize), TeeError> {
    let from = (position(f, args, 1, "start", 1)? - 1.0).min(size as f64) as usize;
    if args.len() <= 2 {
        return Ok((from, size));
    }
    let to = (from as f64 + position(f, args, 2, count_name, 0)?).min(size as f64) as usize;
    Ok((from, to))
}

/// Java `position(fn, args, i, name, min)`: `<fn>() <name> must be an integer of <min> or more`.
fn position(f: &str, args: &[Value], i: usize, name: &str, min: i32) -> Result<f64, TeeError> {
    let v = arg(f, args, i)?;
    match v.as_f64() {
        Some(d) if is_whole(v) && d >= f64::from(min) => Ok(d),
        _ => Err(TeeError::new(format!("{f}() {name} must be an integer of {min} or more"))),
    }
}

/// A count or 1-based position as a value: an integer.
pub(crate) fn count(n: usize) -> Value {
    Value::from_u64(n as u64)
}
