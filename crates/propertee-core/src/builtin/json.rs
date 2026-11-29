//! What the JSON builtins share (Java `Builtins.parsedJson` and `Builtins.json`): `JSON_PARSE` and
//! `READ_JSON_FILE` read a text the same way, and `JSON_FORMAT`, `WRITE_JSON_FILE` and a non-string
//! HTTP body are written the same way.

use crate::error::TeeError;
use crate::value::format::NotJson;
use crate::value::{format, json, result, Text, Value};

/// Java `parsedJson(fn, text)`: `JSON_PARSE`'s and `READ_JSON_FILE`'s Result for `text`. A numeral
/// too large to represent, which the parser reads as Infinity, is an error naming the first one
/// and where it is (spec v0.35.0): `JSON_PARSE() value.rows.2.size is a number too large to
/// represent`. JSON has no NaN to read.
pub(super) fn parsed_json(name: &str, text: &str) -> Value {
    checked_json(name, json::parse(text))
}

/// [`parsed_json`] of a string value: a string in the JSON text keeps the unpaired surrogates the
/// value holds there.
pub(super) fn parsed_json_text(name: &str, text: &Text) -> Value {
    checked_json(name, json::parse_text(text))
}

/// The Result for a parse.
fn checked_json(name: &str, parsed: Result<Value, TeeError>) -> Value {
    let v = match parsed {
        Ok(v) => v,
        Err(e) => return result::error(&e.message),
    };
    match format::first_non_finite(&v, "value") {
        Ok(None) => result::ok(v),
        Ok(Some(big)) => result::error(&format!("{name}() {} is a number too large to represent", big.path)),
        Err(e) => result::error(&e.message), // never: a value just parsed does not contain itself
    }
}

/// Java `json(fn, name, v)`: `v` as JSON text for the builtin `name`, which calls it `what`
/// (`value`, `body`). JSON has no form for Infinity, -Infinity or NaN (spec v0.32.0), so a value
/// holding one is an error naming the first and the path a script reaches it by:
/// `JSON_FORMAT() value.list.2 is NaN, which JSON cannot represent`. As in Java the writer runs
/// first and the path is looked for only when it met such a number, so a `FILE_LINES` array that
/// cannot be read before the number is that read's error.
pub(super) fn json(name: &str, what: &str, v: &Value) -> Result<String, TeeError> {
    written(name, what, v, format::try_json(v)?)
}

/// [`json()`] as a string value: exact, where [`json()`] writes an unpaired surrogate as `?` (Java's
/// result keeps it: `JSON_FORMAT`, and the text `WRITE_JSON_FILE` cannot encode).
pub(super) fn json_text(name: &str, what: &str, v: &Value) -> Result<Text, TeeError> {
    written(name, what, v, format::json_text(v)?)
}

/// The text the writer made, or the error naming the number it stopped at.
fn written<T>(name: &str, what: &str, v: &Value, text: Result<T, NotJson>) -> Result<T, TeeError> {
    match text {
        Ok(text) => Ok(text),
        Err(not_json) => Err(TeeError::new(match format::first_non_finite(v, what)? {
            Some(found) => format!("{name}() {} is {}, which JSON cannot represent", found.path, found.number),
            None => format!("{name}() {not_json}"), // not found again: still name the number
        })),
    }
}
