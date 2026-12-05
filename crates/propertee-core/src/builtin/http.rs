//! The HTTP builtins' argument handling and Result shaping, shared by the blocking catalog
//! entries (`HTTP`, `HTTP_GET`, `HTTP_POST` over `PlatformProvider::http_request`) and by hosts
//! that re-register them as async builtins (the wasm playground's `fetch`). OWNER: builtins agent.
//! Java `Builtins.registerHttp`.
//!
//! - `HTTP(method, url, [options])`, `HTTP_GET(url, [options])`, `HTTP_POST(url, body, [options])`;
//!   wrong arguments are an error Result (`HTTP() requires (method, url, [options])`, …), not a
//!   runtime error.
//! - `options` (ignored unless an object): `headers` (or the v1 alias `header`, used when
//!   `headers` is not an object) — values sent as Java's `String.valueOf` of them; `timeout` (ms,
//!   Java `(int)` of a number); `body` (for `HTTP`).
//! - A string body is sent as is; any other value as its `JSON_FORMAT` text. `HTTP_POST` always
//!   sends a body (possibly empty); `HTTP` only with `options.body`; `HTTP_GET` never. A body JSON
//!   cannot hold (spec v0.32.0) is a runtime error naming the number —
//!   `HTTP_POST() body.rows.2.rate is Infinity, which JSON cannot represent` — and nothing is sent.
//! - The Result: `value = {status, body, headers}`, `ok` only for a 2xx status; a transport
//!   failure is `ok=false, value={status:0, body:<message>, headers:{}}`.

use super::json::json;
use super::jstring::java_to_string;
use super::{Builtins, Kind};
use crate::error::TeeError;
use crate::host::{HttpRequest, HttpResponse, PlatformProvider};
use crate::value::{result, Obj, ObjRef, Value};
use std::borrow::Cow;
use std::sync::Arc;

/// Validate `name(args…)` and build the request. `Err(result)` is the Result value the builtin
/// returns as-is for invalid arguments. A body that cannot be serialized (a `FILE_LINES` array
/// too large to use as a whole, or unreadable; a number JSON has no form for) is a runtime error
/// in Java; here it becomes an error Result with that message — [`try_build_request`] keeps
/// Java's runtime error.
pub fn build_request(name: &str, args: &[Value]) -> Result<HttpRequest, Value> {
    match try_build_request(name, args) {
        Ok(r) => r,
        Err(e) => Err(result::error(&e.message)),
    }
}

/// [`build_request`] with Java's error split: `Ok(Err(result))` for invalid arguments (returned
/// as the builtin's value), `Err(error)` for a runtime error while serializing the body.
pub fn try_build_request(name: &str, args: &[Value]) -> Result<Result<HttpRequest, Value>, TeeError> {
    match name {
        "HTTP" => {
            let (Some(Value::Str(method)), Some(Value::Str(url))) = (args.first(), args.get(1)) else {
                return Ok(Err(result::error("HTTP() requires (method, url, [options])")));
            };
            let options = options(args, 2);
            let headers = options_headers(options)?;
            let body = match options.and_then(|o| o.get("body")) {
                Some(b) => Some(coerce_body(name, &b)?),
                None => None,
            };
            let timeout_ms = options_timeout(options);
            Ok(Ok(HttpRequest { method: method.to_string(), url: url.to_string(), headers, body, timeout_ms }))
        }
        "HTTP_GET" => {
            let Some(Value::Str(url)) = args.first() else {
                return Ok(Err(result::error("HTTP_GET() requires (url, [options])")));
            };
            let options = options(args, 1);
            let headers = options_headers(options)?;
            let timeout_ms = options_timeout(options);
            Ok(Ok(HttpRequest { method: "GET".to_string(), url: url.to_string(), headers, body: None, timeout_ms }))
        }
        "HTTP_POST" => {
            let (Some(Value::Str(url)), Some(body)) = (args.first(), args.get(1)) else {
                return Ok(Err(result::error("HTTP_POST() requires (url, body, [options])")));
            };
            let options = options(args, 2);
            let body = coerce_body(name, body)?;
            let headers = options_headers(options)?;
            let timeout_ms = options_timeout(options);
            Ok(Ok(HttpRequest { method: "POST".to_string(), url: url.to_string(), headers, body: Some(body), timeout_ms }))
        }
        _ => Ok(Err(result::error(&format!("Unknown function '{name}'")))),
    }
}

/// Shape a response (or a transport failure message) into the builtin's Result value:
/// `ok` only for 2xx; `value = {status, body, headers}`; a transport failure is
/// `ok=false, value={status:0, body:<message>, headers:{}}`.
pub fn response_value(response: Result<HttpResponse, String>) -> Value {
    let mut value = Obj::with_capacity(3);
    match response {
        Ok(resp) => {
            value.insert("status", Value::from_long(i64::from(resp.status)));
            value.insert("body", Value::from(resp.body));
            let mut headers = Obj::with_capacity(resp.headers.len());
            for (k, v) in resp.headers {
                headers.insert(k, Value::from(v));
            }
            value.insert("headers", Value::object(headers));
            // via the Result factory, so HTTP results carry the genuine-Result brand
            if (200..300).contains(&resp.status) {
                result::ok(Value::object(value))
            } else {
                result::error_value(Value::object(value))
            }
        }
        Err(message) => {
            value.insert("status", Value::Int(0));
            value.insert("body", Value::from(message));
            value.insert("headers", Value::empty_object());
            result::error_value(Value::object(value))
        }
    }
}

/// The blocking catalog entries over `PlatformProvider::http_request`.
pub(super) fn register(b: &mut Builtins, platform: &Arc<dyn PlatformProvider>) {
    for name in ["HTTP", "HTTP_GET", "HTTP_POST"] {
        let p = Arc::clone(platform);
        b.add_with(name, Kind::Blocking, move |a| {
            Ok(match try_build_request(name, a)? {
                Ok(request) => response_value(p.http_request(&request)),
                Err(invalid) => invalid,
            })
        });
    }
}

/// Java `options(args, index)`: the argument at `index` when it is an object. `null` is one, with
/// no entries (spec v0.41.0): the same as no options, so it is left out here.
fn options(args: &[Value], index: usize) -> Option<&ObjRef> {
    args.get(index).and_then(Value::as_object)
}

/// Java `optionsHeaders`: `headers`, else `header`, when it is an object (`null` is an empty one,
/// spec v0.41.0: `"headers": null` sends none, and `header` is not looked at); each value as
/// `String.valueOf` of it.
fn options_headers(options: Option<&ObjRef>) -> Result<Vec<(String, String)>, TeeError> {
    let Some(options) = options else {
        return Ok(Vec::new());
    };
    let object = |key: &str| options.get(key).as_ref().and_then(Value::object_view).map(Cow::into_owned);
    let Some(h) = object("headers").or_else(|| object("header")) else {
        return Ok(Vec::new());
    };
    h.entries().into_iter().map(|(k, v)| Ok((k.to_string(), java_to_string(&v)?))).collect()
}

/// Java `optionsTimeout`: `(int)` of a number, else 0 (the provider's default).
fn options_timeout(options: Option<&ObjRef>) -> i32 {
    options.and_then(|o| o.get("timeout")).and_then(|t| t.as_f64()).map_or(0, |t| t as i32)
}

/// Java `coerceBody(fn, body)`: a string as is, anything else as JSON (`name()`'s `body`).
fn coerce_body(name: &str, body: &Value) -> Result<String, TeeError> {
    match body {
        Value::Str(s) => Ok(s.to_string()),
        other => json(name, "body", other),
    }
}
