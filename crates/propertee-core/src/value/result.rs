//! The v1 Result shape `{status, ok, value}` (Java `value/Result`), always carrying the
//! genuine-Result brand. Key order is `status`, `ok`, `value`.

use super::{Obj, Value};

fn of(status: &str, ok: bool, value: Value) -> Value {
    let mut m = Obj::new_result();
    m.insert("status", Value::string(status));
    m.insert("ok", Value::Bool(ok));
    m.insert("value", value);
    Value::object(m)
}

/// `{status:"running", ok:false, value:{}}` — a multi result entry before its worker finishes.
pub fn running() -> Value {
    of("running", false, Value::empty_object())
}

/// `{status:"done", ok:true, value}`.
pub fn ok(value: Value) -> Value {
    of("done", true, value)
}

/// `{status:"error", ok:false, value:message}`.
pub fn error(message: &str) -> Value {
    of("error", false, Value::string(message))
}

/// `{status:"stopped", ok:false, value}` — a worker another thread ended (spec v0.39.0): what
/// its `onstop` block returned, else the stop's message (spec v0.40.0).
pub fn stopped(value: Value) -> Value {
    of("stopped", false, value)
}

/// `ERR(value)` — an error Result whose value may be any type (structured errors).
pub fn error_value(value: Value) -> Value {
    of("error", false, value)
}
