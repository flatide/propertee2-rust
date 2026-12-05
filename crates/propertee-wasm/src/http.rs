//! `HTTP`, `HTTP_GET` and `HTTP_POST` as async builtins over host requests (Java
//! `Builtins.registerHttp`; docs/PORTING_PLAN.ko.md §3.4): the JS host performs the request
//! (`fetch` by default, so `https://` works too, subject to CORS) while the fiber is BLOCKED and
//! the other fibers keep the baton moving.
//!
//! Argument handling and Result shaping are the core's ([`propertee_core::builtin::http`]), so
//! the scripts see exactly the native builtins' values: invalid arguments are an error Result
//! returned without asking the host; a body that cannot be serialized — one holding a number JSON
//! has no form for (spec v0.32.0) included — is a runtime error, and the host is not asked either.
//!
//! Request: `{"kind":"http","method","url","headers":[[name,value],…],"body":null|"…","timeoutMs"}`
//! (`timeoutMs` already defaulted to 30 000). Completion: `{"status","body","headers"}` with
//! `headers` an object or an array of `[name, value]` pairs (order kept; a repeated name keeps its
//! first value, as Java's header map), or an error message (a transport failure —
//! `ok=false, value={status:0, body:"HTTP request failed: <message>"}`).

use crate::bridge::{Bridge, Completion};
use crate::codec::{self, quoted, Fields};
use propertee_core::builtin::http::{response_value, try_build_request};
use propertee_core::builtin::AsyncBuiltinFn;
use propertee_core::coop::HostFuture;
use propertee_core::host::{HttpRequest, HttpResponse};
use propertee_core::value::Value;
use propertee_core::TeeError;
use std::sync::Arc;

/// The names re-registered by [`builtin`].
pub const NAMES: [&str; 3] = ["HTTP", "HTTP_GET", "HTTP_POST"];

/// Java `HttpURLConnection` timeouts default to 30 s when a script gives none (`<= 0`).
pub const DEFAULT_TIMEOUT_MS: i32 = 30_000;

/// The request JSON of `req`.
pub fn request_json(req: &HttpRequest) -> String {
    let mut headers = String::from("[");
    for (i, (k, v)) in req.headers.iter().enumerate() {
        if i > 0 {
            headers.push(',');
        }
        headers.push('[');
        codec::quote(k, &mut headers);
        headers.push(',');
        codec::quote(v, &mut headers);
        headers.push(']');
    }
    headers.push(']');
    let body = req.body.as_deref().map_or_else(|| "null".to_string(), quoted);
    let timeout = if req.timeout_ms <= 0 { DEFAULT_TIMEOUT_MS } else { req.timeout_ms };
    format!(
        "{{\"kind\":\"http\",\"method\":{},\"url\":{},\"headers\":{headers},\"body\":{body},\"timeoutMs\":{timeout}}}",
        quoted(&req.method),
        quoted(&req.url)
    )
}

/// A completion as the response the builtins shape (`Err` = transport failure message).
pub fn response(done: Completion) -> Result<HttpResponse, String> {
    let payload = match done {
        Ok(payload) => payload,
        Err(message) => return Err(format!("HTTP request failed: {message}")),
    };
    let bad = |why: String| format!("HTTP request failed: malformed host response: {why}");
    let o = codec::parse_object(&codec::text(&payload), "response").map_err(bad)?;
    let f = Fields::new(&o, "response");
    let status = f.integer("status").map_err(bad)?.ok_or_else(|| bad("missing status".to_string()))?;
    let status = i32::try_from(status).map_err(|_| bad(format!("status {status} out of range")))?;
    let body = f.string("body").map_err(bad)?.unwrap_or_default().to_string();
    let mut headers = Vec::new();
    match f.value("headers") {
        None => {}
        Some(Value::Object(h)) => {
            for (k, v) in h.entries() {
                headers.push((k.to_string(), header_value(&v)));
            }
        }
        Some(Value::Array(pairs)) => {
            let mut seen = std::collections::HashSet::new();
            for pair in pairs.to_vec().map_err(|e| bad(e.message))? {
                let items = pair.as_array().ok().flatten();
                match items.as_deref() {
                    // Java's header map: the first value of a repeated (case-sensitive) name
                    Some([Value::Str(k), v]) => {
                        if seen.insert(k.to_string()) {
                            headers.push((k.to_string(), header_value(v)));
                        }
                    }
                    _ => return Err(bad("headers must be [name, value] pairs".to_string())),
                }
            }
        }
        Some(other) => return Err(bad(format!("headers must be an object or an array, got {}", codec::kind(other)))),
    }
    Ok(HttpResponse { status, body, headers })
}

fn header_value(v: &Value) -> String {
    match v {
        Value::Str(s) => s.to_string(),
        other => codec::to_json(other).unwrap_or_default(),
    }
}

/// The async builtin `name` (one of [`NAMES`]) over `bridge`.
pub fn builtin(name: &'static str, bridge: Arc<Bridge>) -> AsyncBuiltinFn {
    Arc::new(move |args: Vec<Value>| -> HostFuture<Result<Value, TeeError>> {
        let request = match try_build_request(name, &args) {
            Err(runtime) => return Box::pin(std::future::ready(Err(runtime))),
            Ok(Err(invalid)) => return Box::pin(std::future::ready(Ok(invalid))),
            Ok(Ok(request)) => request,
        };
        let reply = bridge.request("http", &request_json(&request));
        Box::pin(async move { Ok(response_value(response(reply.await))) })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::lock;
    use crate::bridge::tests::{poll_once, test_handle, Recorder};
    use crate::native_host;
    use propertee_core::value::{format, Obj};
    use std::task::Poll;

    fn display(v: &Value) -> String {
        format::display(v).unwrap()
    }

    fn run_now(f: &mut HostFuture<Result<Value, TeeError>>) -> Poll<Result<Value, TeeError>> {
        poll_once(f).0
    }

    #[test]
    fn invalid_arguments_never_reach_the_host() {
        let h = test_handle();
        let host = Arc::new(Recorder::default());
        native_host::install(h, host.clone());
        let bridge = Bridge::new(h);
        for (name, args, want) in [
            ("HTTP", vec![Value::Int(1)], "HTTP() requires (method, url, [options])"),
            ("HTTP_GET", vec![], "HTTP_GET() requires (url, [options])"),
            ("HTTP_POST", vec![Value::from("http://x")], "HTTP_POST() requires (url, body, [options])"),
        ] {
            let mut f = builtin(name, bridge.clone())(args);
            match run_now(&mut f) {
                Poll::Ready(Ok(v)) => {
                    assert!(v.is_result());
                    assert_eq!(display(&v), format!("{{ \"status\": 'error', \"ok\": false, \"value\": '{want}' }}"));
                }
                other => panic!("{name}: {other:?}"),
            }
        }
        assert!(lock(&host.requests).is_empty());
        native_host::remove(h);
    }

    /// Java `FacadeHttpBuiltinTest.bodyJsonCannotHoldIsARuntimeErrorAndNothingIsSent` (its
    /// messages are those of Java 0.41.0–0.44.0, when a script could still make such a number).
    #[test]
    fn a_body_json_cannot_hold_never_reaches_the_host() {
        let h = test_handle();
        let host = Arc::new(Recorder::default());
        native_host::install(h, host.clone());
        let bridge = Bridge::new(h);
        let rows = Value::array(vec![Value::Int(1), Value::Dec(f64::NAN)]);
        let mut body = Obj::new();
        body.insert("rows", rows);
        let mut opts = Obj::new();
        opts.insert("body", Value::array(vec![Value::Dec(f64::NEG_INFINITY)]));
        for (name, args, want) in [
            ("HTTP_POST", vec![Value::from("http://x/echo"), Value::object(body)], "HTTP_POST() body.rows.2 is NaN, which JSON cannot represent"),
            ("HTTP", vec![Value::from("PUT"), Value::from("http://x/echo"), Value::object(opts)], "HTTP() body.1 is -Infinity, which JSON cannot represent"),
        ] {
            let mut f = builtin(name, bridge.clone())(args);
            match run_now(&mut f) {
                Poll::Ready(Err(e)) => assert_eq!(e.message, want),
                other => panic!("{name}: {other:?}"),
            }
        }
        assert!(lock(&host.requests).is_empty());
        native_host::remove(h);
    }

    #[test]
    fn requests_carry_method_url_headers_body_and_timeout() {
        let h = test_handle();
        let host = Arc::new(Recorder::default());
        native_host::install(h, host.clone());
        let bridge = Bridge::new(h);
        let mut headers = Obj::new();
        headers.insert("X-Token", Value::from("abc"));
        headers.insert("X-N", Value::Int(5));
        let mut opts = Obj::new();
        opts.insert("headers", Value::object(headers));
        opts.insert("timeout", Value::Int(1500));
        let mut body = Obj::new();
        body.insert("a", Value::Int(1));
        let mut f = builtin("HTTP_POST", bridge.clone())(vec![Value::from("https://api.example/x"), Value::object(body), Value::object(opts)]);
        assert!(run_now(&mut f).is_pending());
        let mut g = builtin("HTTP_GET", bridge.clone())(vec![Value::from("http://h/")]);
        assert!(run_now(&mut g).is_pending());
        let reqs = lock(&host.requests).clone();
        assert_eq!(
            reqs[0].1,
            r#"{"kind":"http","method":"POST","url":"https://api.example/x","headers":[["X-Token","abc"],["X-N","5"]],"body":"{\"a\":1}","timeoutMs":1500}"#
        );
        assert_eq!(reqs[1].1, r#"{"kind":"http","method":"GET","url":"http://h/","headers":[],"body":null,"timeoutMs":30000}"#);
        native_host::remove(h);
    }

    #[test]
    fn responses_become_the_builtin_results() {
        let h = test_handle();
        native_host::install(h, Arc::new(Recorder::default()));
        let bridge = Bridge::new(h);
        let call = |payload: Result<&str, &str>| -> String {
            let mut f = builtin("HTTP_GET", bridge.clone())(vec![Value::from("http://x/")]);
            assert!(run_now(&mut f).is_pending());
            let req = *bridge.pending().last().unwrap();
            match payload {
                Ok(p) => bridge.complete(req, true, p.as_bytes()),
                Err(m) => bridge.complete(req, false, m.as_bytes()),
            };
            match run_now(&mut f) {
                Poll::Ready(Ok(v)) => {
                    assert!(v.is_result());
                    display(&v)
                }
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            call(Ok(r#"{"status":200,"body":"hi","headers":{"Content-Type":"text/plain","X-B":"2"}}"#)),
            "{ \"status\": 'done', \"ok\": true, \"value\": { \"status\": 200, \"body\": 'hi', \"headers\": { \"Content-Type\": 'text/plain', \"X-B\": '2' } } }"
        );
        assert_eq!(
            call(Ok(r#"{"status":404,"body":"nope","headers":[["b","1"],["a","2"]]}"#)),
            "{ \"status\": 'error', \"ok\": false, \"value\": { \"status\": 404, \"body\": 'nope', \"headers\": { \"b\": '1', \"a\": '2' } } }"
        );
        assert_eq!(
            call(Err("connection refused")),
            "{ \"status\": 'error', \"ok\": false, \"value\": { \"status\": 0, \"body\": 'HTTP request failed: connection refused', \"headers\": {} } }"
        );
        assert_eq!(
            call(Ok("{\"body\":\"x\"}")),
            "{ \"status\": 'error', \"ok\": false, \"value\": { \"status\": 0, \"body\": 'HTTP request failed: malformed host response: missing status', \"headers\": {} } }"
        );
        native_host::remove(h);
    }

    #[test]
    fn response_decoding_edges() {
        assert_eq!(response(Ok(b"{\"status\":201}".to_vec())).unwrap(), HttpResponse { status: 201, body: String::new(), headers: vec![] });
        assert!(response(Ok(b"{\"status\":200,\"headers\":7}".to_vec())).is_err());
        assert!(response(Ok(b"{\"status\":200,\"headers\":[[1,2]]}".to_vec())).is_err());
        assert!(response(Ok(b"{\"status\":99999999999}".to_vec())).is_err());
        assert!(response(Ok(b"[]".to_vec())).is_err());
        let r = response(Ok(br#"{"status":200,"headers":{"n":3}}"#.to_vec())).unwrap();
        assert_eq!(r.headers, vec![("n".to_string(), "3".to_string())]);
    }

    /// Java's header map keeps the first value of a repeated (case-sensitive) name — what the jar
    /// and the native platform show for two `Set-Cookie` lines; fetch lists them separately.
    #[test]
    fn repeated_header_names_keep_the_first_value() {
        let r = response(Ok(br#"{"status":200,"headers":[["set-cookie","a=1"],["x","1"],["set-cookie","b=2"],["X","2"]]}"#.to_vec())).unwrap();
        let pairs: Vec<(&str, &str)> = r.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(pairs, vec![("set-cookie", "a=1"), ("x", "1"), ("X", "2")]);
    }
}
