//! PT-JSON: how values and messages cross the ABI (ABI.md §Values).
//!
//! Rust → JS: [`to_json`] is `TeeFormat.json` (Java `JSON_FORMAT`, the CLI's `--result-only`)
//! byte for byte for every value it writes, objects in the script's key order; an integer (at
//! most ±(2^53 − 1), spec v0.33.0) is written in full, so `JSON.parse` reads it exactly.
//! `JSON.parse` does not keep that key order (it lists integer-like keys first), so hosts read the
//! texts (`resultJson`, `argsJson`, `snapshotJson`) or decode with the glue's `parsePtJson`
//! (ABI.md §Values). JSON has no non-finite numbers. Arithmetic never makes one (spec v0.36.0:
//! `Number overflow: …`), but a decimal literal past the double range reads as ±Infinity (Java
//! `DecimalAtom`), so an outcome, an external's arguments or a snapshot can hold ±Infinity, where
//! `JSON_FORMAT` refuses it: it is written `1e999`/`-1e999`, which `JSON.parse` reads back as
//! ±Infinity. No script value is NaN; one built outside a run is written `null`. `FILE_LINES`
//! arrays are read on the way (a host boundary materializes them, Java `Values.materialize`), so
//! encoding can fail with their read errors — except in a debugger snapshot, which reads no file
//! ([`write_json_unread`]).
//!
//! JS → Rust: replies and configuration are parsed with the core's `JsonParser` port
//! ([`propertee_core::value::json::parse`]), which reads JSON as RFC 8259 writes it, at most 1000
//! levels deep: a number without `.`/`e`/`E` inside the integer range (±(2^53 − 1)) is an
//! integer, anything else a decimal; `null` is the ProperTee `null`. `1e999` reads as Infinity:
//! that is how the glue sends a host's ±Infinity (`hostJson`), for the engine to refuse it where
//! a host value enters — props, an external's result (spec v0.36.0, Java `Values.hostNonFinite`:
//! `p is Infinity, which ProperTee numbers cannot represent`). JSON has no NaN, so the glue
//! refuses a host's NaN itself, in the same words.

use propertee_core::value::{format, json, Obj, Value};
use propertee_core::TeeError;
use std::fmt::Write as _;

/// Compact JSON of `v` (see the module docs).
///
/// ```
/// use propertee_core::Value;
/// use propertee_wasm::codec::to_json;
///
/// let v = Value::array(vec![Value::Int(1), Value::Dec(0.5), Value::Dec(f64::INFINITY)]);
/// assert_eq!(to_json(&v).unwrap(), "[1,0.5,1e999]");
/// assert_eq!(to_json(&Value::Dec(f64::NAN)).unwrap(), "null");
/// ```
pub fn to_json(v: &Value) -> Result<String, TeeError> {
    let mut out = String::new();
    write_json(v, &mut out)?;
    Ok(out)
}

/// [`to_json`] appended to `out`: the core's `TeeFormat.json` walk (iterative — values may nest
/// arbitrarily deep; a value that contains itself fails as it does there) with this encoding's
/// decimals.
pub fn write_json(root: &Value, out: &mut String) -> Result<(), TeeError> {
    format::json_with(root, out, number)
}

/// [`write_json`] for a debugger snapshot, which reads no file (ABI.md §Requests): a `FILE_LINES`
/// array not read yet is the string [`unread_marker`] of its path instead of its lines.
pub fn write_json_unread(root: &Value, out: &mut String) -> Result<(), TeeError> {
    format::json_with_unread(root, out, number, |path, out| quote(&unread_marker(path), out))
}

/// What stands for a `FILE_LINES` array not read yet in a debugger snapshot: `<lines of 'PATH',
/// not read yet>` (Java's `LazyLines.toString()` says `[lines of 'PATH']`).
///
/// ```
/// assert_eq!(propertee_wasm::codec::unread_marker("w.txt"), "<lines of 'w.txt', not read yet>");
/// ```
pub fn unread_marker(path: &str) -> String {
    format!("<lines of '{path}', not read yet>")
}

/// A decimal: ECMA-262 `Number::toString` (Java `TeeFormat.formatDouble`) when finite.
fn number(d: f64, out: &mut String) {
    if d.is_nan() {
        out.push_str("null");
    } else if d.is_infinite() {
        out.push_str(if d > 0.0 { "1e999" } else { "-1e999" });
    } else {
        out.push_str(&format::number(d));
    }
}

/// A JSON string literal with `TeeFormat.json`'s escapes: `\" \\ \n \r \t \b \f`, other
/// characters below 0x20 as lowercase `\u00xx`, everything else verbatim.
pub fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `s` as a JSON string literal.
pub fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    quote(s, &mut out);
    out
}

/// A JSON array of strings.
pub fn string_array<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::from("[");
    for (i, s) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        quote(s, &mut out);
    }
    out.push(']');
    out
}

/// Parse a JSON document from the host (`JsonParser` semantics).
pub fn parse(text: &str) -> Result<Value, String> {
    json::parse(text).map_err(|e| e.message)
}

/// The kind of a JSON value from the host, for a message: the language's type name, except that
/// JSON `null` is `null` (to the language it is an object, spec v0.41.0).
pub fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        other => other.type_name(),
    }
}

/// Parse a JSON object from the host.
pub fn parse_object(text: &str, what: &str) -> Result<Obj, String> {
    match &parse(text)? {
        Value::Object(o) => Ok(o.snapshot()),
        other => Err(format!("{what} must be a JSON object, got {}", kind(other))),
    }
}

/// A typed view of one JSON object's fields (for configuration and host replies).
pub struct Fields<'a> {
    obj: &'a Obj,
    what: &'a str,
}

impl<'a> Fields<'a> {
    /// A view of `obj`, named `what` in error messages (`<what>.<key> must be …`).
    pub fn new(obj: &'a Obj, what: &'a str) -> Fields<'a> {
        Fields { obj, what }
    }

    /// The raw value; `None` when absent or `null`.
    pub fn value(&self, key: &str) -> Option<&'a Value> {
        match self.obj.get(key) {
            None | Some(Value::Null) => None,
            Some(v) => Some(v),
        }
    }

    fn wrong(&self, key: &str, expected: &str, got: &Value) -> String {
        format!("{}.{key} must be {expected}, got {}", self.what, kind(got))
    }

    /// A string field; `None` when absent or `null`, `Err` for another type.
    pub fn string(&self, key: &str) -> Result<Option<&'a str>, String> {
        match self.value(key) {
            None => Ok(None),
            Some(Value::Str(s)) => Ok(Some(s)),
            Some(v) => Err(self.wrong(key, "a string", v)),
        }
    }

    /// A boolean field; `None` when absent or `null`, `Err` for another type.
    pub fn boolean(&self, key: &str) -> Result<Option<bool>, String> {
        match self.value(key) {
            None => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(v) => Err(self.wrong(key, "a boolean", v)),
        }
    }

    /// A whole number (integer or integral decimal) within `i64`.
    pub fn integer(&self, key: &str) -> Result<Option<i64>, String> {
        match self.value(key) {
            None => Ok(None),
            Some(v) => whole(v).map(Some).ok_or_else(|| self.wrong(key, "a whole number", v)),
        }
    }

    /// A whole number in `0..=u32::MAX`.
    pub fn u32(&self, key: &str) -> Result<Option<u32>, String> {
        match self.integer(key)? {
            None => Ok(None),
            Some(n) => u32::try_from(n)
                .map(Some)
                .map_err(|_| format!("{}.{key} must be between 0 and {}, got {n}", self.what, u32::MAX)),
        }
    }

    /// The object's entries (a shallow copy).
    pub fn object(&self, key: &str) -> Result<Option<Obj>, String> {
        match self.value(key) {
            None => Ok(None),
            Some(Value::Object(o)) => Ok(Some(o.snapshot())),
            Some(v) => Err(self.wrong(key, "an object", v)),
        }
    }

    /// The array's elements (a `FILE_LINES` array, which no host JSON holds, would be read).
    pub fn array(&self, key: &str) -> Result<Option<Vec<Value>>, String> {
        match self.value(key) {
            None => Ok(None),
            Some(Value::Array(a)) => a.to_vec().map(Some).map_err(|e| e.message),
            Some(v) => Err(self.wrong(key, "an array", v)),
        }
    }

    /// An array of strings (absent = empty).
    pub fn strings(&self, key: &str) -> Result<Vec<String>, String> {
        let Some(items) = self.array(key)? else {
            return Ok(Vec::new());
        };
        items
            .iter()
            .map(|v| match v {
                Value::Str(s) => Ok(s.to_string()),
                other => Err(format!("{}.{key} must be an array of strings, got a {} element", self.what, kind(other))),
            })
            .collect()
    }

    /// An array of positive line numbers (absent = empty).
    pub fn lines(&self, key: &str) -> Result<Vec<u32>, String> {
        let Some(items) = self.array(key)? else {
            return Ok(Vec::new());
        };
        items
            .iter()
            .map(|v| {
                whole(v)
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| format!("{}.{key} must be an array of line numbers (>= 1)", self.what))
            })
            .collect()
    }
}

/// A whole number as `i64` (an integer, or a decimal without a fraction within range).
pub fn whole(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Dec(d) if d.is_finite() && d.fract() == 0.0 && d.abs() < 9.0e18 => Some(*d as i64),
        _ => None,
    }
}

/// Lossy UTF-8 (host payloads are produced by `TextEncoder`, so this never loses anything in
/// practice; a broken host cannot make Rust panic).
pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(entries: &[(&str, Value)]) -> Value {
        let mut o = Obj::new();
        for (k, v) in entries {
            o.insert(*k, v.clone());
        }
        Value::object(o)
    }

    #[test]
    fn scalars_and_containers_match_json_format() {
        let samples = [
            Value::Int(0),
            Value::Int(-2147483648),
            Value::Dec(2.5),
            Value::Dec(1e21),
            Value::Dec(0.1 + 0.2),
            Value::Dec(-0.0),
            Value::Dec(3.0),
            Value::Dec(1e-7),
            Value::from("plain"),
            Value::from("q\"b\\n\nr\rt\tb\u{8}f\u{c}\u{1}\u{1f}\u{7f}é한😀\u{2028}"),
            Value::Bool(true),
            Value::Null,
            Value::empty_object(),
            Value::array(vec![]),
            obj(&[("k", Value::from("v")), ("n", Value::Null), ("a", Value::array(vec![Value::Int(1), Value::Dec(2.5)]))]),
            propertee_core::value::result::ok(Value::Int(1)),
        ];
        for v in &samples {
            assert_eq!(to_json(v).unwrap(), format::json(v).unwrap(), "{v:?}");
        }
    }

    #[test]
    fn non_finite_numbers_stay_valid_json() {
        let v = Value::array(vec![Value::Dec(f64::INFINITY), Value::Dec(f64::NEG_INFINITY), Value::Dec(f64::NAN)]);
        assert_eq!(to_json(&v).unwrap(), "[1e999,-1e999,null]");
        // and the core parser reads them back as numbers / null
        let back = parse("[1e999,-1e999,null]").unwrap();
        let items = back.as_array().unwrap().unwrap();
        assert_eq!(items[0].as_f64(), Some(f64::INFINITY));
        assert_eq!(items[1].as_f64(), Some(f64::NEG_INFINITY));
        assert!(matches!(items[2], Value::Null));
    }

    #[test]
    fn deep_values_encode_iteratively() {
        let mut v = Value::Int(7);
        for i in 0..200_000 {
            v = if i % 2 == 0 { Value::array(vec![v]) } else { obj(&[("k", v)]) };
        }
        let s = to_json(&v).unwrap();
        assert_eq!(s.len(), 100_000 * 2 + 100_000 * 6 + 1);
        assert!(s.starts_with("{\"k\":[{\"k\":["));
    }

    #[test]
    fn strings_quote_like_the_core() {
        assert_eq!(quoted("a\"b"), "\"a\\\"b\"");
        assert_eq!(string_array(["x", "y\n"]), "[\"x\",\"y\\n\"]");
        assert_eq!(string_array(std::iter::empty::<&str>()), "[]");
    }

    #[test]
    fn host_json_follows_the_java_number_rules() {
        let v = parse("{\"i\": 5, \"d\": 5.0, \"e\": 1e2, \"big\": 3000000000, \"max\": 9007199254740991, \"past\": 9007199254740992, \"n\": null}").unwrap();
        let o = v.as_object().unwrap();
        assert!(matches!(o.get("i"), Some(Value::Int(5))));
        assert!(matches!(o.get("d"), Some(Value::Dec(_))));
        assert!(matches!(o.get("e"), Some(Value::Dec(_))));
        assert!(matches!(o.get("big"), Some(Value::Int(3_000_000_000)))); // past 32 bits, inside the range
        assert!(matches!(o.get("max"), Some(Value::Int(9_007_199_254_740_991))));
        assert!(matches!(o.get("past"), Some(Value::Dec(d)) if d == 9007199254740992.0));
        assert!(matches!(o.get("n"), Some(Value::Null)));
        assert!(parse("{").is_err());
        assert_eq!(parse("[01]").unwrap_err(), "Invalid JSON: expected ',' or ']' at position 2"); // strict JSON
        assert_eq!(parse_object("[1]", "cfg").unwrap_err(), "cfg must be a JSON object, got array");
    }

    #[test]
    fn typed_fields_report_their_path() {
        let o = parse_object(
            "{\"s\":\"x\",\"b\":true,\"n\":7,\"f\":2.0,\"neg\":-1,\"frac\":1.5,\"list\":[\"a\",\"b\"],\"bad\":[1],\"lines\":[3,4],\"o\":{}}",
            "cfg",
        )
        .unwrap();
        let f = Fields::new(&o, "cfg");
        assert_eq!(f.string("s").unwrap(), Some("x"));
        assert_eq!(f.string("missing").unwrap(), None);
        assert_eq!(f.string("b").unwrap_err(), "cfg.b must be a string, got boolean");
        assert_eq!(f.boolean("b").unwrap(), Some(true));
        assert_eq!(f.integer("n").unwrap(), Some(7));
        assert_eq!(f.integer("f").unwrap(), Some(2));
        assert_eq!(f.integer("frac").unwrap_err(), "cfg.frac must be a whole number, got number");
        assert_eq!(f.u32("neg").unwrap_err(), "cfg.neg must be between 0 and 4294967295, got -1");
        assert_eq!(f.strings("list").unwrap(), vec!["a".to_string(), "b".to_string()]);
        assert_eq!(f.strings("bad").unwrap_err(), "cfg.bad must be an array of strings, got a number element");
        assert_eq!(f.strings("missing").unwrap(), Vec::<String>::new());
        assert_eq!(f.lines("lines").unwrap(), vec![3, 4]);
        assert_eq!(f.lines("bad").unwrap(), vec![1]);
        assert!(f.lines("list").is_err());
        assert!(f.object("o").unwrap().is_some());
        assert_eq!(f.object("s").unwrap_err(), "cfg.s must be an object, got string");
    }

    #[test]
    fn lossy_text_never_panics() {
        assert_eq!(text(b"ok"), "ok");
        assert_eq!(text(&[0xff, b'a']), "\u{fffd}a");
    }
}
