//! Host functions served by the JS host (`cfg.externals`), registered as async externals
//! (`Engine::register_external_future`): each call is an `external` host request and the fiber
//! is BLOCKED until the host answers — Java `registerExternal`'s blocking contract, with the
//! host's Promise as the blocking work.
//!
//! Request: `{"kind":"external","name","args":[…]}` (arguments as PT-JSON, materialized).
//! Completion: the return value as JSON (it becomes `Result.ok(value)`), or an error message
//! (`Result.error(message)`) — the interpreter does the Result wrapping, exactly as for native
//! externals.

use crate::bridge::Bridge;
use crate::codec::{self, quoted};
use propertee_core::coop::HostFuture;
use propertee_core::interp::AsyncExternalFn;
use propertee_core::value::Value;
use std::sync::Arc;

/// The request JSON of a call of `name` with `args`; `Err` when an argument cannot be read.
pub fn request_json(name: &str, args: &[Value]) -> Result<String, String> {
    let mut json = format!("{{\"kind\":\"external\",\"name\":{},\"args\":[", quoted(name));
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        codec::write_json(a, &mut json).map_err(|e| e.message)?;
    }
    json.push_str("]}");
    Ok(json)
}

/// The external `name` over `bridge`.
pub fn external(name: &str, bridge: Arc<Bridge>) -> AsyncExternalFn {
    let name = name.to_string();
    Arc::new(move |args: Vec<Value>| -> HostFuture<Result<Value, String>> {
        let json = match request_json(&name, &args) {
            Ok(json) => json,
            Err(message) => return Box::pin(std::future::ready(Err(message))),
        };
        let reply = bridge.request("external", &json);
        Box::pin(async move {
            match reply.await {
                Ok(payload) => codec::parse(&codec::text(&payload)).map_err(|e| format!("invalid result from the host: {e}")),
                Err(message) => Err(message),
            }
        })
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

    #[test]
    fn calls_round_trip() {
        let h = test_handle();
        let host = Arc::new(Recorder::default());
        native_host::install(h, host.clone());
        let bridge = Bridge::new(h);
        let f = external("GET_BALANCE", bridge.clone());
        let mut o = Obj::new();
        o.insert("k", Value::Dec(1.5));
        let mut call = f(vec![Value::from("alice"), Value::Int(3), Value::object(o), Value::Null]);
        assert!(poll_once(&mut call).0.is_pending());
        let (req, json) = lock(&host.requests)[0].clone();
        assert_eq!(json, r#"{"kind":"external","name":"GET_BALANCE","args":["alice",3,{"k":1.5},null]}"#);
        bridge.complete(req, true, br#"{"balance":3000,"tags":["a"],"ratio":0.5,"none":null}"#);
        match poll_once(&mut call).0 {
            Poll::Ready(Ok(v)) => assert_eq!(format::display(&v).unwrap(), "{ \"balance\": 3000, \"tags\": [ 'a' ], \"ratio\": 0.5, \"none\": null }"),
            other => panic!("{other:?}"),
        }
        // integers stay integers, `{}` is the "no value" sentinel
        let mut call = f(vec![]);
        assert!(poll_once(&mut call).0.is_pending());
        let req = bridge.pending()[0];
        bridge.complete(req, true, b"5");
        assert!(matches!(poll_once(&mut call).0, Poll::Ready(Ok(Value::Int(5)))));
        // errors carry the host's message
        let mut call = f(vec![]);
        assert!(poll_once(&mut call).0.is_pending());
        let req = bridge.pending()[0];
        bridge.complete(req, false, b"account not found");
        assert_eq!(poll_once(&mut call).0.map(|r| r.map(|_| ())), Poll::Ready(Err("account not found".to_string())));
        // a malformed payload is an error, never a panic
        let mut call = f(vec![]);
        assert!(poll_once(&mut call).0.is_pending());
        let req = bridge.pending()[0];
        bridge.complete(req, true, b"{oops");
        match poll_once(&mut call).0 {
            Poll::Ready(Err(m)) => assert!(m.starts_with("invalid result from the host: Invalid JSON"), "{m}"),
            other => panic!("{other:?}"),
        }
        native_host::remove(h);
    }
}
