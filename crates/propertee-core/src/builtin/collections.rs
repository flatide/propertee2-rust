//! Array and object builtins (Java `Builtins.registerArray` + `registerObject`): `PUSH`, `POP`,
//! `CONCAT`, `SLICE`, `SORT`, `SORT_DESC`, `SORT_BY`, `SORT_BY_DESC`, `REVERSE`, `KEYS`, `VALUES`,
//! `HAS_KEY`, `GET`, `ENTRIES`, `MERGE`, `REMOVE_KEY`. Every result is a new value and the
//! arguments are never changed; the elements a result takes from an argument are deep copies
//! (`Values.deepCopy`) wherever Java makes them — which is everywhere here: `KEYS` holds strings,
//! and `GET` returns a copy of what it reached (spec v0.38.0).
//!
//! Sorting runs Java's TimSort ([`super::timsort`]) with Java's comparators:
//! `Double.compare` for numbers (`-0.0` before `0.0`, NaN after everything) and
//! `String.compareTo` (UTF-16 code unit order, unpaired surrogates included) for strings;
//! `SORT_DESC` sorts ascending and then
//! reverses (so equal elements come out in reverse order, as in Java), `SORT_BY_DESC` negates the
//! comparator (equal keys keep their order).

use super::args::{arg, array, copy_array, deep_copies, elements, is_whole, object, size, span, string};
use super::jstring::java_to_text;
use super::timsort::{self, CONTRACT_VIOLATION};
use super::{Builtins, Kind};
use crate::error::TeeError;
use crate::value::{format, result, Obj, ObjRef, Text, Value};
use std::cmp::Ordering;

pub(super) fn register(b: &mut Builtins) {
    b.add("PUSH", Kind::Pure, |a| {
        let mut out = copy_array("PUSH", arg("PUSH", a, 0)?)?;
        for item in a.iter().skip(1) {
            out.push(item.deep_copy()?);
        }
        Ok(Value::array(out))
    });
    b.add("POP", Kind::Pure, |a| {
        let mut out = copy_array("POP", arg("POP", a, 0)?)?;
        out.pop();
        Ok(Value::array(out))
    });
    b.add("CONCAT", Kind::Pure, |a| {
        let mut out = Vec::new();
        for v in a {
            out.extend(deep_copies(elements(array("CONCAT", v)?)?)?);
        }
        Ok(Value::array(out))
    });
    b.add("SLICE", Kind::Pure, slice);
    b.add("SORT", Kind::Pure, |a| sort_scalar("SORT", arg("SORT", a, 0)?, false));
    b.add("SORT_DESC", Kind::Pure, |a| sort_scalar("SORT_DESC", arg("SORT_DESC", a, 0)?, true));
    b.add("SORT_BY", Kind::Pure, |a| {
        let v = arg("SORT_BY", a, 0)?;
        sort_by(v, string("SORT_BY", arg("SORT_BY", a, 1)?)?, false)
    });
    b.add("SORT_BY_DESC", Kind::Pure, |a| {
        let v = arg("SORT_BY_DESC", a, 0)?;
        sort_by(v, string("SORT_BY_DESC", arg("SORT_BY_DESC", a, 1)?)?, true)
    });
    b.add("REVERSE", Kind::Pure, |a| {
        let mut out = copy_array("REVERSE", arg("REVERSE", a, 0)?)?; // no type restriction
        out.reverse();
        Ok(Value::array(out))
    });

    b.add("KEYS", Kind::Pure, |a| {
        let o = object("KEYS", arg("KEYS", a, 0)?)?;
        Ok(Value::array(o.keys().into_iter().map(|k| Value::Str(k.into())).collect()))
    });
    b.add("VALUES", Kind::Pure, |a| {
        let o = object("VALUES", arg("VALUES", a, 0)?)?;
        Ok(Value::array(deep_copies(o.values())?))
    });
    // HAS_KEY and GET follow their keys into nested data (spec v0.38.0): one asks, one reads.
    b.add("HAS_KEY", Kind::Pure, |a| Ok(Value::Bool(matches!(follow("HAS_KEY", a)?, Followed::There(_)))));
    b.add("GET", Kind::Pure, |a| {
        Ok(match follow("GET", a)? {
            Followed::There(v) => result::ok(v.deep_copy()?),
            Followed::Missing(place) => result::error(&format!("GET() {place} does not exist")),
        })
    });
    b.add("ENTRIES", Kind::Pure, |a| {
        let o = object("ENTRIES", arg("ENTRIES", a, 0)?)?;
        let entries = o.entries();
        let mut out = Vec::with_capacity(entries.len());
        for (k, v) in entries {
            let mut entry = Obj::with_capacity(2);
            entry.insert("key", Value::Str(k.into()));
            entry.insert("value", v.deep_copy()?);
            out.push(Value::object(entry));
        }
        Ok(Value::array(out))
    });
    b.add("MERGE", Kind::Pure, |a| {
        // a plain object: a genuine Result's brand is not merged into the copy
        let mut out = Obj::new();
        copy_into(&mut out, &*object("MERGE", arg("MERGE", a, 0)?)?)?;
        copy_into(&mut out, &*object("MERGE", arg("MERGE", a, 1)?)?)?; // the second overrides the first
        Ok(Value::object(out))
    });
    b.add("REMOVE_KEY", Kind::Pure, |a| {
        let src = object("REMOVE_KEY", arg("REMOVE_KEY", a, 0)?)?;
        let key = string("REMOVE_KEY", arg("REMOVE_KEY", a, 1)?)?;
        let entries = src.entries();
        let mut out = Obj::with_capacity(entries.len());
        for (k, v) in entries {
            if &*k != key {
                out.insert(k, v.deep_copy()?);
            }
        }
        Ok(Value::object(out))
    });
}

/// Where the keys of `HAS_KEY`/`GET` led (Java `Followed`): the value reached (the live one, an
/// alias), or the place of the first step that is not there.
enum Followed {
    There(Value),
    Missing(String),
}

/// Java `Builtins.follow(fn, args)`: follows the keys `args[1..]` from `args[0]`, one step for
/// each (spec v0.38.0). A string key names a member of an object; an integer key — a whole
/// number, `2.0` too ([`is_whole`]) — is a position in an array, from 1, and on an object the
/// member of that number, as `obj.1` is. A step is not there when the member or the position is
/// missing, a string key meets an array, or the value reached is neither an object nor an array —
/// a string is not looked into.
///
/// The arguments are checked before the first step, so a wrong one is an error whatever the data
/// holds. The place of a step not there is written as a `JSON_PARSE` place is (`b."unit price".2`,
/// [`format::member`]). On an array Java asks `size()` and then `get(i)`, so a `FILE_LINES` array
/// is counted first and loaded only for a position inside it.
fn follow(f: &str, args: &[Value]) -> Result<Followed, TeeError> {
    let mut at = arg(f, args, 0)?.clone();
    if !at.is_object() && !at.is_array() {
        return Err(TeeError::new(format!("{f}() argument must be an object or an array")));
    }
    arg(f, args, 1)?;
    let keys = &args[1..];
    if keys.iter().any(|key| !matches!(key, Value::Str(_)) && !is_whole(key)) {
        return Err(TeeError::new(format!("{f}() keys must be strings or integers")));
    }
    let mut place = String::new();
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            place.push('.');
        }
        let next = match key {
            Value::Str(s) => {
                place.push_str(&format::member(s.as_str())?);
                match &at {
                    Value::Object(o) => o.get(s.as_str()),
                    _ => None, // a string key meets an array, or a value that has no members
                }
            }
            _ => {
                let name = format::display(key)?;
                place.push_str(&name);
                let d = key.as_f64().unwrap_or(f64::NAN);
                match &at {
                    Value::Object(o) => o.get(&name),
                    // Java `d >= 1 && d <= array.size()`, then `array.get((int) d - 1)`
                    Value::Array(a) if d >= 1.0 && d <= a.len()? as f64 => a.get(d as usize - 1)?,
                    _ => None,
                }
            }
        };
        match next {
            Some(v) => at = v,
            None => return Ok(Followed::Missing(place)),
        }
    }
    Ok(Followed::There(at))
}

/// Java `copyInto`: each entry of `src`, its value deep-copied, put into `dst` in order.
fn copy_into(dst: &mut Obj, src: &ObjRef) -> Result<(), TeeError> {
    for (k, v) in src.entries() {
        dst.insert(k, v.deep_copy()?);
    }
    Ok(())
}

/// Java `SLICE(arr, start, [count])` (spec v0.7.0 #6): 1-based start, a COUNT third argument —
/// an integer of 1 or more and one of 0 or more (spec v0.34.0; [`span`]); past the end there is
/// just less. Java reads `arr.size()` before it checks them and `arr.get(i)` only for a non-empty
/// range, so a `FILE_LINES` array is counted first and, only if needed, loaded.
fn slice(args: &[Value]) -> Result<Value, TeeError> {
    let arr = array("SLICE", arg("SLICE", args, 0)?)?;
    let n = size(arr)?;
    let (from, to) = span("SLICE", args, "count", n)?;
    if from >= to {
        return Ok(Value::array(Vec::new()));
    }
    // Java `arr.get(i)` for the range only (the first one loads a FILE_LINES array)
    let range = match arr.array_ref() {
        Some(a) => {
            let mut g = a.lock();
            let items = g.load()?;
            let to = to.min(items.len());
            items.get(from.min(to)..to).map(<[Value]>::to_vec).unwrap_or_default()
        }
        None => Vec::new(),
    };
    Ok(Value::array(deep_copies(range)?))
}

/// Java `Double.compare`: a total order — `-0.0 < 0.0`, every NaN equal and above `+Infinity`.
pub(crate) fn java_double_compare(a: f64, b: f64) -> Ordering {
    if a < b {
        return Ordering::Less;
    }
    if a > b {
        return Ordering::Greater;
    }
    // doubleToLongBits: NaN canonical, then compare as signed longs
    let bits = |d: f64| if d.is_nan() { 0x7ff8_0000_0000_0000i64 } else { d.to_bits() as i64 };
    bits(a).cmp(&bits(b))
}

/// Java `String.compareTo`: lexicographic over UTF-16 code units.
pub(crate) fn java_string_compare(a: &Text, b: &Text) -> Ordering {
    if a.has_unpaired_surrogate() || b.has_unpaired_surrogate() {
        return a.utf16().cmp(b.utf16());
    }
    java_str_compare(a, b)
}

/// [`java_string_compare`] of ordinary text, which differs from code point (= UTF-8 byte) order
/// only between a supplementary character and one in U+E000..U+FFFF.
fn java_str_compare(a: &str, b: &str) -> Ordering {
    for (x, y) in a.chars().zip(b.chars()) {
        if x != y {
            return utf16_key(x).cmp(&utf16_key(y));
        }
    }
    // equal up to the shorter: the shorter (in characters ⇔ in units) comes first
    a.len().cmp(&b.len())
}

/// A key ordering characters as their UTF-16 encodings compare: surrogate pairs
/// (0xD800–0xDBFF first unit) sort between U+D7FF and U+E000.
fn utf16_key(c: char) -> u32 {
    let c = c as u32;
    if c < 0xD800 {
        c
    } else if c >= 0x10000 {
        0xD800 + (c - 0x10000) // keeps supplementary order, below every U+E000..
    } else {
        0xD800 + 0x10_0000 + (c - 0xE000)
    }
}

/// Java `sortScalar(fn, v, desc)`.
fn sort_scalar(f: &str, v: &Value, desc: bool) -> Result<Value, TeeError> {
    if !v.is_array() {
        return Err(TeeError::new(format!("{f}() requires an array argument")));
    }
    let mut out = copy_array(f, v)?;
    if out.is_empty() {
        return Ok(Value::array(out));
    }
    let all_num = out.iter().all(Value::is_number);
    let all_str = out.iter().all(|e| matches!(e, Value::Str(_)));
    if !all_num && !all_str {
        // Java names SORT here for SORT_DESC too
        return Err(TeeError::new("SORT() requires all elements to be the same type (number or string)"));
    }
    let mut idx: Vec<usize> = (0..out.len()).collect();
    let result = if all_num {
        let keys: Vec<f64> = out.iter().map(|e| e.as_f64().unwrap_or(f64::NAN)).collect();
        timsort::sort(&mut idx, |&x, &y| java_double_compare(keys[x], keys[y]))
    } else {
        let empty = Text::default();
        let keys: Vec<&Text> = out.iter().map(|e| e.as_text().unwrap_or(&empty)).collect();
        timsort::sort(&mut idx, |&x, &y| java_string_compare(keys[x], keys[y]))
    };
    result.map_err(|()| TeeError::new(CONTRACT_VIOLATION))?;
    let mut sorted = permute(&mut out, &idx);
    if desc {
        sorted.reverse();
    }
    Ok(Value::array(sorted))
}

/// A `SORT_BY` key: Java compares two keys numerically when both are numbers, else by
/// `String.valueOf` — which it computes inside the comparator, so the text is made here on the
/// key's first such comparison (and kept: a key cannot change during the sort).
struct ByKey {
    value: Value,
    number: Option<f64>,
    text: Option<Text>,
}

impl ByKey {
    /// Make the key's `String.valueOf` text if it is not made yet (a string is its own text). It
    /// fails only for a key that contains itself ([`crate::value::CONTAINS_ITSELF`]; Java
    /// overflows its stack there).
    fn make_text(&mut self) -> Result<(), TeeError> {
        if self.text.is_none() && !matches!(self.value, Value::Str(_)) {
            self.text = Some(java_to_text(&self.value)?);
        }
        Ok(())
    }

    /// The text [`ByKey::make_text`] made.
    fn text(&self) -> &Text {
        static EMPTY: std::sync::OnceLock<Text> = std::sync::OnceLock::new();
        match (&self.value, &self.text) {
            (Value::Str(s), _) | (_, Some(s)) => s,
            _ => EMPTY.get_or_init(Text::default),
        }
    }
}

/// Java `sortBy(v, key, desc)`: every element must be an object holding `key`; the error names
/// `SORT_BY` for both directions. The check runs over every element before any comparison, and
/// a key's text is made only for a comparison of keys that are not both numbers, as in Java: a
/// key whose text cannot be made (it contains itself) fails the sort only when such a comparison
/// reaches it, and the first failure is the error.
fn sort_by(v: &Value, key: &str, desc: bool) -> Result<Value, TeeError> {
    if !v.is_array() {
        return Err(TeeError::new("SORT_BY() requires an array argument"));
    }
    let mut out = copy_array("SORT_BY", v)?;
    let mut keys = Vec::with_capacity(out.len());
    for (i, e) in out.iter().enumerate() {
        match e.as_object().and_then(|o| o.get(key)) {
            Some(k) => keys.push(ByKey { number: k.as_f64(), value: k, text: None }),
            None => {
                return Err(TeeError::new(format!("Property '{key}' does not exist in array element at index {}", i + 1)));
            }
        }
    }
    let mut idx: Vec<usize> = (0..out.len()).collect();
    let mut failed: Option<TeeError> = None;
    let sorted = timsort::sort(&mut idx, |&x, &y| {
        if failed.is_some() {
            return Ordering::Equal; // the sort is failing: the rest of it is never seen
        }
        let cmp = match (keys[x].number, keys[y].number) {
            (Some(p), Some(q)) => java_double_compare(p, q),
            _ => {
                // Java: `String.valueOf(ka).compareTo(String.valueOf(kc))`, left key first
                if let Err(e) = keys[x].make_text().and_then(|()| keys[y].make_text()) {
                    failed = Some(e);
                    return Ordering::Equal;
                }
                java_string_compare(keys[x].text(), keys[y].text())
            }
        };
        if desc {
            cmp.reverse()
        } else {
            cmp
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    sorted.map_err(|()| TeeError::new(CONTRACT_VIOLATION))?;
    Ok(Value::array(permute(&mut out, &idx)))
}

/// The elements of `items` in the order `idx` gives (each index once).
fn permute(items: &mut [Value], idx: &[usize]) -> Vec<Value> {
    idx.iter().map(|&i| std::mem::replace(&mut items[i], Value::Null)).collect()
}
