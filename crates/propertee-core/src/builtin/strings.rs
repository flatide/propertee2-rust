//! Type and string builtins (Java `Builtins.registerTypeAndString` and the literal half of
//! `registerStringMatching`): `TYPE_OF`, `TO_STRING`, `TO_NUMBER`, `LEN`, `UPPERCASE`,
//! `LOWERCASE`, `TRIM`, `SUBSTRING`, `SPLIT`, `WORDS`, `JOIN`, `CHARS`, `CONTAINS`,
//! `STARTS_WITH`, `ENDS_WITH`, `FIND`, `FIND_FIRST`, `FIND_LAST`, `REPLACE`.
//!
//! Lengths and positions count UTF-16 units, as Java's do (spec v0.29.0): a character outside the
//! Basic Multilingual Plane counts two, `CHARS` and `SUBSTRING` can give one of its halves, and
//! `REPLACE` with an empty target puts the replacement between them. A string holding such a half
//! (see [`Text`]) goes through the same operations on its UTF-16 units; ordinary strings are
//! searched as UTF-8, which finds the same occurrences (an ordinary string never starts or ends
//! with a half).

use super::args::{arg, array, count, size, span, string, text};
use super::jcase::{lowercase, uppercase};
use super::{Builtins, Kind};
use crate::error::TeeError;
use crate::value::format::{contains_scalar, display_into, display_text, values_equal};
use crate::value::text::{count_units, fits, is_high, is_low, PlainBuf, Sink, TextBuf, MAX_UNITS};
use crate::value::{fits_integer, ArrRef, Text, Value};

pub(super) fn register(b: &mut Builtins) {
    b.add("TYPE_OF", Kind::Pure, |a| Ok(Value::from(arg("TYPE_OF", a, 0)?.type_name())));
    b.add("TO_STRING", Kind::Pure, |a| Ok(Value::Str(display_text(arg("TO_STRING", a, 0)?)?)));
    b.add("TO_NUMBER", Kind::Pure, |a| to_number(string("TO_NUMBER", arg("TO_NUMBER", a, 0)?)?));
    b.add("LEN", Kind::Pure, len);
    b.add("UPPERCASE", Kind::Pure, |a| Ok(Value::Str(uppercase(text("UPPERCASE", arg("UPPERCASE", a, 0)?)?)?)));
    b.add("LOWERCASE", Kind::Pure, |a| Ok(Value::Str(lowercase(text("LOWERCASE", arg("LOWERCASE", a, 0)?)?)?)));
    b.add("TRIM", Kind::Pure, |a| Ok(Value::Str(trim(text("TRIM", arg("TRIM", a, 0)?)?))));
    b.add("SUBSTRING", Kind::Pure, substring);
    b.add("SPLIT", Kind::Pure, split);
    b.add("WORDS", Kind::Pure, words);
    b.add("JOIN", Kind::Pure, join);
    b.add("CHARS", Kind::Pure, |a| Ok(Value::array(chars(text("CHARS", arg("CHARS", a, 0)?)?))));

    b.add("CONTAINS", Kind::Pure, contains);
    b.add("STARTS_WITH", Kind::Pure, |a| {
        let (s, p) = text2("STARTS_WITH", a)?;
        Ok(Value::Bool(if ordinary(s, p) { s.starts_with(p.as_str()) } else { s.units().starts_with(&p.units()) }))
    });
    b.add("ENDS_WITH", Kind::Pure, |a| {
        let (s, p) = text2("ENDS_WITH", a)?;
        Ok(Value::Bool(if ordinary(s, p) { s.ends_with(p.as_str()) } else { s.units().ends_with(&p.units()) }))
    });
    b.add("FIND", Kind::Pure, find);
    b.add("FIND_FIRST", Kind::Pure, |a| {
        let (s, n) = find_args("FIND_FIRST", a)?;
        let found = if ordinary(s, n) { s.find(n.as_str()).map(|i| s.utf16_index(i)) } else { index_of(&s.units(), &n.units(), 0) };
        Ok(count(found.map_or(0, |i| i + 1)))
    });
    b.add("FIND_LAST", Kind::Pure, |a| {
        let (s, n) = find_args("FIND_LAST", a)?;
        let found = if ordinary(s, n) {
            s.rfind(n.as_str()).map(|i| s.utf16_index(i))
        } else {
            let n = n.units();
            s.units().windows(n.len()).rposition(|w| *w == *n)
        };
        Ok(count(found.map_or(0, |i| i + 1)))
    });
    b.add("REPLACE", Kind::Pure, |a| {
        let s = text("REPLACE", arg("REPLACE", a, 0)?)?;
        let target = text("REPLACE", arg("REPLACE", a, 1)?)?;
        let repl = text("REPLACE", arg("REPLACE", a, 2)?)?;
        Ok(Value::Str(replace(s, target, repl)?))
    });
}

/// Spec v0.24.0 whitespace (TRIM, WORDS, TO_NUMBER): exactly space, `\t`, `\n`, VT, `\f`, `\r`.
pub(crate) fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t'..='\r')
}

/// Java `trimWhitespace`.
pub(crate) fn trim_whitespace(s: &str) -> &str {
    s.trim_matches(is_whitespace)
}

/// Java `str2(fn, args)`: two string arguments, checked in order.
pub(crate) fn text2<'a>(f: &str, args: &'a [Value]) -> Result<(&'a Text, &'a Text), TeeError> {
    let left = text(f, arg(f, args, 0)?)?;
    let right = text(f, arg(f, args, 1)?)?;
    Ok((left, right))
}

/// Java `findArgs`: `str2` plus a non-empty search string.
fn find_args<'a>(f: &str, args: &'a [Value]) -> Result<(&'a Text, &'a Text), TeeError> {
    let (s, n) = text2(f, args)?;
    if n.is_empty() {
        return Err(TeeError::new(format!("{f}() requires a non-empty search string")));
    }
    Ok((s, n))
}

/// Neither string holds an unpaired surrogate: both can be searched as UTF-8.
fn ordinary(a: &Text, b: &Text) -> bool {
    !a.has_unpaired_surrogate() && !b.has_unpaired_surrogate()
}

/// Java `indexOf(needle, from)` over UTF-16 units.
fn index_of(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= hay.len()).then_some(from);
    }
    hay.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|i| from + i)
}

/// Java `LEN`: a string's length in UTF-16 units (O(1): counted when the string was made), an
/// array's size (a `FILE_LINES` array is counted, not kept), an object's entry count — `null`'s is
/// 0 (spec v0.7.0 #7: anything else is an error).
fn len(args: &[Value]) -> Result<Value, TeeError> {
    let v = arg("LEN", args, 0)?;
    match v {
        Value::Str(s) => Ok(count(s.len_utf16())),
        Value::Array(_) => Ok(count(size(v)?)),
        Value::Object(o) => Ok(count(o.len())),
        Value::Null => Ok(count(0)), // the empty object (spec v0.41.0)
        _ => Err(TeeError::new("LEN() requires a string, array, or object argument")),
    }
}

/// Java `TRIM`: [`trim_whitespace`]; an unpaired surrogate is no whitespace and stays.
fn trim(t: &Text) -> Text {
    let s = t.as_str();
    let start = s.len() - s.trim_start_matches(is_whitespace).len();
    let end = s.trim_end_matches(is_whitespace).len().max(start);
    if start == 0 && end == s.len() {
        return t.clone();
    }
    t.slice(start, end)
}

/// Java `SUBSTRING(s, start, [length])`: 1-based start, a LENGTH third argument — an integer of 1
/// or more and one of 0 or more (spec v0.34.0; [`span`]); past the end there is just less. Costs
/// O(result) for ASCII text and never scans the whole string ([`Text::substring`]).
fn substring(args: &[Value]) -> Result<Value, TeeError> {
    let s = text("SUBSTRING", arg("SUBSTRING", args, 0)?)?;
    let (from, to) = span("SUBSTRING", args, "length", s.len_utf16())?;
    Ok(Value::Str(s.substring(from, to)))
}

/// Java `CHARS`: one string for each UTF-16 unit (`String.valueOf(s.charAt(i))`), so a character
/// outside the BMP gives its two halves.
fn chars(s: &Text) -> Vec<Value> {
    if !s.has_unpaired_surrogate() && !s.has_pairs() {
        return s.chars().map(|c| Value::Str(Text::from(c))).collect();
    }
    s.utf16().map(|u| Value::Str(Text::from_utf16(&[u]))).collect()
}

/// Java `SPLIT`: `s.split(Pattern.quote(delim), -1)` — every field kept, the delimiter literal
/// and non-empty (spec v0.24.0). Java's regex reads code points, so an occurrence of the
/// delimiter that would start or end between the two halves of a pair is no occurrence.
fn split(args: &[Value]) -> Result<Value, TeeError> {
    let s = text("SPLIT", arg("SPLIT", args, 0)?)?;
    let delim = text("SPLIT", arg("SPLIT", args, 1)?)?;
    if delim.is_empty() {
        return Err(TeeError::new("SPLIT() requires a non-empty delimiter"));
    }
    if ordinary(s, delim) {
        return Ok(Value::array(s.split(delim.as_str()).map(Value::from).collect()));
    }
    let (units, delim) = (s.units(), delim.units());
    let inside_pair = |i: usize| i > 0 && i < units.len() && is_high(units[i - 1]) && is_low(units[i]);
    let mut out = Vec::new();
    let (mut field, mut from) = (0, 0);
    while let Some(at) = index_of(&units, &delim, from) {
        let end = at + delim.len();
        if inside_pair(at) || inside_pair(end) {
            from = at + 1;
            continue;
        }
        out.push(Value::Str(Text::from_utf16(&units[field..at])));
        field = end;
        from = end;
    }
    out.push(Value::Str(Text::from_utf16(&units[field..])));
    Ok(Value::array(out))
}

/// Java `WORDS` (spec v0.24.0): the maximal runs of non-whitespace, in order.
fn words(args: &[Value]) -> Result<Value, TeeError> {
    let t = text("WORDS", arg("WORDS", args, 0)?)?;
    let s = t.as_str();
    if !t.has_unpaired_surrogate() {
        return Ok(Value::array(s.split(is_whitespace).filter(|w| !w.is_empty()).map(Value::from).collect()));
    }
    // an unpaired surrogate (a `?` in the text) belongs to its word
    let mut out = Vec::new();
    let (mut start, mut unit) = (None, 0);
    for c in s.chars() {
        match (is_whitespace(c), start) {
            (true, Some(from)) => {
                out.push(Value::Str(t.substring(from, unit)));
                start = None;
            }
            (false, None) => start = Some(unit),
            _ => {}
        }
        unit += c.len_utf16();
    }
    if let Some(from) = start {
        out.push(Value::Str(t.substring(from, unit)));
    }
    Ok(Value::array(out))
}

/// Java `JOIN(arr, [sep])`: elements displayed like `TO_STRING`, joined exactly (halves of a pair
/// that meet make the character again: when a piece holds one, the string is joined again in a
/// [`TextBuf`]). Java's loop asks `arr.size()` before the first `arr.get(0)`, so a `FILE_LINES`
/// array is counted and, only when it has lines, loaded.
fn join(args: &[Value]) -> Result<Value, TeeError> {
    let arr = array("JOIN", arg("JOIN", args, 0)?)?;
    let sep = if args.len() > 1 { Some(text("JOIN", arg("JOIN", args, 1)?)?) } else { None };
    let n = size(arr)?;
    if n == 0 {
        return Ok(Value::from(""));
    }
    let Some(handle) = arr.array_ref() else {
        return Ok(Value::from("")); // never: `array` checked the type
    };
    if let Some(sep) = sep {
        fits(sep.len_utf16().saturating_mul(n - 1))?; // the separators alone
    }
    let mut plain = PlainBuf::new();
    join_into(handle, sep, &mut plain)?;
    if let Some(joined) = plain.finish()? {
        return Ok(Value::Str(joined));
    }
    let mut exact = TextBuf::new();
    join_into(handle, sep, &mut exact)?;
    Ok(Value::Str(exact.finish()?))
}

/// [`join`] written to `out`. The array is read in place: scalar elements are written under its
/// lock, and a container element is rendered after the lock is released (the walk locks
/// containers, this one perhaps among them).
fn join_into<S: Sink>(handle: &ArrRef, sep: Option<&Text>, out: &mut S) -> Result<(), TeeError> {
    let mut i = 0;
    loop {
        let element = {
            let mut g = handle.lock();
            let items = g.load()?;
            loop {
                let Some(e) = items.get(i) else {
                    return Ok(());
                };
                if i > 0 {
                    match sep {
                        Some(sep) if !sep.has_unpaired_surrogate() => out.push_str(sep),
                        Some(sep) => out.push_text(sep),
                        None => {}
                    }
                }
                i += 1;
                if e.is_container() {
                    break e.clone();
                }
                display_into(e, out)?;
            }
        };
        display_into(&element, out)?;
    }
}

/// Java `CONTAINS`: array membership by `==` (deep), or substring search; both arguments are
/// required before the type is looked at. The array is read in place, as in [`join`]: a scalar
/// needle is compared with each element under the array's lock; a container needle can only
/// equal a container element (or, an object, `null`), which is compared after the lock is
/// released — and so is a container a `null` needle meets.
fn contains(args: &[Value]) -> Result<Value, TeeError> {
    let coll = arg("CONTAINS", args, 0)?;
    let needle = arg("CONTAINS", args, 1)?;
    if let Some(arr) = coll.array_ref() {
        let mut next = 0;
        loop {
            let element = {
                let mut g = arr.lock();
                let rest = g.load()?.get(next..).unwrap_or_default();
                if let Some(found) = contains_scalar(rest, needle) {
                    return Ok(Value::Bool(found));
                }
                // an object needle may equal `null` too, the empty object (spec v0.41.0)
                let object = matches!(needle, Value::Object(_));
                match rest.iter().position(|e| e.is_container() || (object && matches!(e, Value::Null))) {
                    Some(at) => {
                        next += at + 1;
                        rest[at].clone()
                    }
                    None => return Ok(Value::Bool(false)),
                }
            };
            if values_equal(&element, needle)? {
                return Ok(Value::Bool(true));
            }
        }
    }
    if let Value::Str(s) = coll {
        let n = text("CONTAINS", needle)?;
        let found = if ordinary(s, n) { s.contains(n.as_str()) } else { index_of(&s.units(), &n.units(), 0).is_some() };
        return Ok(Value::Bool(found));
    }
    Err(TeeError::new("CONTAINS() requires a string or array as its first argument"))
}

/// Java `FIND` (spec v0.17.0): every 1-based start position, overlapping occurrences included
/// (the search resumes one unit after each match start).
fn find(args: &[Value]) -> Result<Value, TeeError> {
    let (s, needle) = find_args("FIND", args)?;
    let mut out = Vec::new();
    if !ordinary(s, needle) {
        let (units, needle) = (s.units(), needle.units());
        let mut from = 0;
        while let Some(at) = index_of(&units, &needle, from) {
            out.push(count(at + 1));
            from = at + 1;
        }
        return Ok(Value::array(out));
    }
    let (s, needle) = (s.as_str(), needle.as_str());
    let mut from = 0; // byte offset where the next search starts
    let mut units_before = 0; // units before `from`
    while let Some(off) = s[from..].find(needle) {
        let at = from + off;
        units_before += count_units(&s[from..at]).0;
        out.push(count(units_before + 1));
        // one unit further: an ordinary needle cannot start inside the character found
        let c = s[at..].chars().next().unwrap_or(' ');
        from = at + c.len_utf8();
        units_before += c.len_utf16();
    }
    Ok(Value::array(out))
}

/// Java `s.replace(target, repl)`: every occurrence, left to right, of a literal target; an empty
/// target puts `repl` before every unit and at the end. Like Java's, the result's length is known
/// before it is made: one longer than a string can be is the error `String is too long: …` (Java:
/// `OutOfMemoryError: Required length exceeds implementation limit`).
fn replace(s: &Text, target: &Text, repl: &Text) -> Result<Text, TeeError> {
    fits_replaced(s, target, repl)?;
    let all_ordinary = ordinary(s, target) && !repl.has_unpaired_surrogate();
    if all_ordinary && !(target.is_empty() && s.has_pairs()) {
        return Ok(Text::from(s.replace(target.as_str(), repl.as_str())));
    }
    if target.is_empty() {
        let mut out = TextBuf::with_capacity(s.len());
        out.push_text(repl);
        for u in s.utf16() {
            out.push_unit(u);
            out.push_text(repl);
        }
        return out.finish();
    }
    let (units, target, repl) = (s.units(), target.units(), repl.units());
    let mut out = Vec::with_capacity(units.len());
    let mut from = 0;
    while let Some(at) = index_of(&units, &target, from) {
        out.extend_from_slice(&units[from..at]);
        out.extend_from_slice(&repl);
        from = at + target.len();
    }
    out.extend_from_slice(&units[from..]);
    Ok(Text::from_utf16(&out))
}

/// `Ok` when [`replace`]'s result fits in a string. Its length is `s`'s, plus the replacement's
/// for every unit and one more when the target is empty, else plus the difference for each
/// occurrence — counted only when even the most occurrences `s` could hold would not fit.
fn fits_replaced(s: &Text, target: &Text, repl: &Text) -> Result<(), TeeError> {
    let (n, t, r) = (s.len_utf16() as u128, target.len_utf16() as u128, repl.len_utf16() as u128);
    let Some(most_occurrences) = n.checked_div(t) else {
        return fits((n + (n + 1) * r).try_into().unwrap_or(usize::MAX)); // an empty target
    };
    if n + most_occurrences * r.saturating_sub(t) <= MAX_UNITS as u128 {
        return Ok(());
    }
    let occurrences = if ordinary(s, target) {
        s.matches(target.as_str()).count()
    } else {
        let (units, target) = (s.units(), target.units());
        let (mut count, mut from) = (0, 0);
        while let Some(at) = index_of(&units, &target, from) {
            count += 1;
            from = at + target.len();
        }
        count
    };
    fits((n + occurrences as u128 * r.saturating_sub(t)).try_into().unwrap_or(usize::MAX))
}

/// Java `toNumber` (spec v0.25.0): exactly a decimal numeral — `[+-]?(?:[0-9]+(?:\.[0-9]*)?|
/// \.[0-9]+)(?:[eE][+-]?[0-9]+)?` — inside the TRIM whitespace. Integer text inside the integer
/// range is an integer (Java `Long.parseLong` + `Values.fitsInteger`, spec v0.33.0); anything else
/// is the correctly rounded double (Java `Double.parseDouble`, like Rust's parser), and an
/// infinite one is out of range.
fn to_number(s: &str) -> Result<Value, TeeError> {
    let t = trim_whitespace(s);
    if !is_decimal_numeral(t) {
        return Err(TeeError::new(format!("TO_NUMBER() cannot convert '{s}' to number")));
    }
    let fractional = t.contains(['.', 'e', 'E']);
    if !fractional {
        if let Some(i) = t.parse::<i64>().ok().filter(|i| fits_integer(*i)) {
            return Ok(Value::Int(i));
        }
        // integer text beyond the integer range is a decimal (spec v0.13.0, v0.33.0)
    }
    match t.parse::<f64>() {
        Ok(d) if d.is_infinite() => Err(TeeError::new(format!("TO_NUMBER() value out of range: '{s}'"))),
        Ok(d) => Ok(Value::Dec(d)),
        Err(_) => Err(TeeError::new(format!("TO_NUMBER() cannot convert '{s}' to number"))),
    }
}

/// Java's `DECIMAL_NUMERAL.matcher(t).matches()`, as a scanner.
fn is_decimal_numeral(t: &str) -> bool {
    let b = t.as_bytes();
    let digits = |mut i: usize| {
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let int_end = digits(i);
    let int_digits = int_end - i;
    i = int_end;
    if i < b.len() && b[i] == b'.' {
        let frac_end = digits(i + 1);
        if int_digits == 0 && frac_end == i + 1 {
            return false; // "." alone: neither alternative
        }
        i = frac_end;
    } else if int_digits == 0 {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp_end = digits(j);
        if exp_end == j {
            return false;
        }
        i = exp_end;
    }
    i == b.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::text::too_long;

    #[test]
    fn a_replacement_is_measured_before_it_is_made() {
        let (x, y, half) = (Text::from("x"), Text::from("y"), Text::from_utf16(&[0xD800]));
        let zs = |n: usize| Text::from("z".repeat(n));
        let ys = |n: usize| "y".repeat(n);
        // 32,768 targets in 65,535 units, each becoming 65,535 units: 2,147,483,647 units exactly
        let s = Text::from("x".repeat(32_768) + &ys(32_767));
        assert!(fits_replaced(&s, &x, &zs(65_535)).is_ok());
        assert!(fits_replaced(&s, &y, &zs(65_535)).is_ok()); // fewer targets
        let one_more = Text::from("x".repeat(32_768) + &ys(32_768));
        assert_eq!(fits_replaced(&one_more, &x, &zs(65_535)).unwrap_err().message, too_long().message);
        // the same with halves, which are found by their units
        let mut units = vec![0xD800; 32_768];
        units.extend(std::iter::repeat_n(u16::from(b'y'), 32_767));
        assert!(fits_replaced(&Text::from_utf16(&units), &half, &zs(65_535)).is_ok());
        units.push(u16::from(b'y'));
        assert!(fits_replaced(&Text::from_utf16(&units), &half, &zs(65_535)).is_err());
        // an empty target: the replacement before every unit and after the last
        let s = Text::from(ys(65_535));
        assert!(fits_replaced(&s, &Text::from(""), &zs(32_767)).is_ok());
        assert!(fits_replaced(&s, &Text::from(""), &zs(32_768)).is_err());
    }
}
