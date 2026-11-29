//! Stack-depth probe for V8 (driven by `web/test/depth-probe.mjs`): how deep can a value nest, and
//! how many nested future polls fit, before the JS engine's call stack (not wasm linear memory)
//! overflows? Each export builds one shape at the requested depth inside a fresh instance; a trap
//! ("Maximum call stack size exceeded") answers the question.
//!
//! Build: `cargo build -p propertee-wasm --example depth_probe --target
//! wasm32-unknown-unknown --profile wasm` (a separate cdylib: the shipped `propertee.wasm`
//! carries no probe code).

use propertee_core::value::{format, json, Obj, Value};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

/// A value nested `depth` levels deep: arrays and objects alternate around an integer.
fn nested(depth: u32) -> Value {
    let mut v = Value::Int(7);
    for i in 0..depth {
        v = if i % 2 == 0 {
            Value::array(vec![Value::Int(1), v])
        } else {
            let mut o = Obj::new();
            o.insert("k", v);
            Value::object(o)
        };
    }
    v
}

/// `[[[…]]]` nested `depth` levels.
fn nested_json(depth: u32) -> String {
    let d = depth as usize;
    let mut s = String::with_capacity(2 * d + 1);
    s.push_str(&"[".repeat(d));
    s.push('1');
    s.push_str(&"]".repeat(d));
    s
}

/// One `Pending` before completing (so the whole chain is polled twice, like a suspended fiber).
struct YieldOnce(bool);

impl Future for YieldOnce {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

/// `n` nested boxed futures, each awaiting the next — one poll frame per level, the shape of the
/// interpreter's `Box::pin` recursion points.
fn nest(n: u32) -> Pin<Box<dyn Future<Output = u32>>> {
    Box::pin(async move {
        if n == 0 {
            YieldOnce(false).await;
            0
        } else {
            nest(n - 1).await + 1
        }
    })
}

fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Run probe `kind` at `depth`: 0 ok, 1 the operation reported an error (e.g. the JSON depth
/// cap), 2 a wrong result. A stack overflow traps instead of returning.
#[no_mangle]
pub extern "C" fn probe(kind: u32, depth: u32) -> u32 {
    match kind {
        // build + drop (Value's Drop is iterative)
        0 => {
            drop(nested(depth));
            0
        }
        // two independent deep values: equality, then drop both
        1 => {
            let (a, b) = (nested(depth), nested(depth));
            match format::values_equal(&a, &b) {
                Ok(true) => 0,
                Ok(false) => 2,
                Err(_) => 1,
            }
        }
        // display (PRINT)
        2 => u32::from(format::display(&nested(depth)).is_err()),
        // JSON_FORMAT
        3 => u32::from(format::json(&nested(depth)).is_err()),
        // the ABI encoder (outcome results, external arguments)
        4 => u32::from(propertee_wasm::codec::to_json(&nested(depth)).is_err()),
        // materialize (host boundary)
        5 => u32::from(nested(depth).materialize().is_err()),
        // JSON_PARSE of `depth` nested arrays, then drop (capped by json::MAX_DEPTH)
        6 => u32::from(json::parse(&nested_json(depth)).is_err()),
        // `depth` nested future polls
        7 => u32::from(block_on(nest(depth)) != depth) * 2,
        _ => 2,
    }
}

/// The JSON nesting cap of this build (`json::MAX_DEPTH`).
#[no_mangle]
pub extern "C" fn probe_json_max_depth() -> u32 {
    json::MAX_DEPTH as u32
}

