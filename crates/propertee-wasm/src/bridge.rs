//! Asynchronous host requests of one run (ABI.md §Requests): the `request` import plus
//! `pt_host_complete`, turned into [`HostReply`] futures — the `HostFuture`s behind `fetch`
//! HTTP, host externals and debugger pauses (`BreakReply::Later`).
//!
//! Request ids are allocated here (per run, never 0) and the pending slot is registered BEFORE the
//! import is called, so a completion can never arrive for an id Rust does not know yet. A
//! completion wakes the waiting fiber through the executor's waker (`Step::WaitHost` → the host
//! completes → the next `pt_run_poll` admits it). Dropping a pending reply (an aborted run drops
//! its host futures) forgets the request: a late completion is answered with 0 ("unknown").
//!
//! Everything here is plain Rust data (`Arc<Mutex<_>>`), so the futures are `Send` as
//! `HostFuture` requires — no JS objects ever live on the Rust side.

use crate::abi;
use crate::codec;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll, Waker};

/// Lock ignoring poisoning (a panic aborts the instance on wasm anyway; natively a failed test
/// must not cascade).
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A completion: the payload bytes, or the host's error message.
pub(crate) type Completion = Result<Vec<u8>, String>;

#[derive(Default)]
struct Slot {
    done: Option<Completion>,
    waker: Option<Waker>,
}

#[derive(Default)]
struct Inner {
    last: u32,
    pending: BTreeMap<u32, Arc<Mutex<Slot>>>,
}

/// One run's request table.
pub(crate) struct Bridge {
    handle: u32,
    inner: Mutex<Inner>,
}

impl Bridge {
    pub(crate) fn new(handle: u32) -> Arc<Bridge> {
        Arc::new(Bridge { handle, inner: Mutex::new(Inner::default()) })
    }

    /// Issue a request (`json` is its JSON text; `kind` its `"kind"`, used in the refusal
    /// message). A refused request completes at once with an error.
    pub(crate) fn request(self: &Arc<Self>, kind: &str, json: &str) -> HostReply {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let req = {
            let mut inner = lock(&self.inner);
            let mut req = inner.last;
            loop {
                req = req.wrapping_add(1);
                if req != 0 && !inner.pending.contains_key(&req) {
                    break;
                }
            }
            inner.last = req;
            inner.pending.insert(req, Arc::clone(&slot));
            req
        };
        if !abi::host_request(self.handle, req, json) {
            self.complete(req, false, format!("{kind} requests are not supported by this host").as_bytes());
        }
        HostReply { bridge: Arc::downgrade(self), req, slot }
    }

    /// Deliver a completion; false when `req` is not pending (unknown, done or cancelled).
    pub(crate) fn complete(&self, req: u32, ok: bool, payload: &[u8]) -> bool {
        let Some(slot) = lock(&self.inner).pending.remove(&req) else {
            return false;
        };
        let waker = {
            let mut s = lock(&slot);
            s.done = Some(if ok { Ok(payload.to_vec()) } else { Err(codec::text(payload)) });
            s.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
        true
    }

    /// Requests issued and not yet completed or cancelled.
    #[cfg(test)]
    pub(crate) fn pending(&self) -> Vec<u32> {
        lock(&self.inner).pending.keys().copied().collect()
    }
}

/// The future of one request.
pub(crate) struct HostReply {
    bridge: Weak<Bridge>,
    req: u32,
    slot: Arc<Mutex<Slot>>,
}

impl HostReply {
    #[cfg(test)]
    pub(crate) fn id(&self) -> u32 {
        self.req
    }
}

impl Future for HostReply {
    type Output = Completion;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Completion> {
        let mut s = lock(&self.slot);
        if let Some(done) = s.done.take() {
            return Poll::Ready(done);
        }
        s.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl Drop for HostReply {
    fn drop(&mut self) {
        if let Some(bridge) = self.bridge.upgrade() {
            lock(&bridge.inner).pending.remove(&self.req);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::native_host::{self, NativeHost};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::task::Wake;

    /// Handles for tests that bind a host without creating a run (never reached by the table).
    pub(crate) fn test_handle() -> u32 {
        static NEXT: AtomicU32 = AtomicU32::new(3_000_000_000);
        NEXT.fetch_add(1, Ordering::SeqCst)
    }

    /// Records every request; accepts them unless told otherwise.
    #[derive(Default)]
    pub(crate) struct Recorder {
        pub(crate) requests: Mutex<Vec<(u32, String)>>,
        pub(crate) refuse: bool,
    }

    impl NativeHost for Recorder {
        fn request(&self, req: u32, json: &str) -> bool {
            lock(&self.requests).push((req, json.to_string()));
            !self.refuse
        }
    }

    pub(crate) struct Flag(pub(crate) std::sync::atomic::AtomicBool);

    impl Wake for Flag {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// Poll once with a waker that records wakes.
    pub(crate) fn poll_once<F: Future + Unpin>(f: &mut F) -> (Poll<F::Output>, Arc<Flag>) {
        let flag = Arc::new(Flag(std::sync::atomic::AtomicBool::new(false)));
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = Context::from_waker(&waker);
        (Pin::new(f).poll(&mut cx), flag)
    }

    #[test]
    fn request_then_complete_wakes_and_delivers() {
        let h = test_handle();
        let host = Arc::new(Recorder::default());
        native_host::install(h, host.clone());
        let bridge = Bridge::new(h);
        let mut reply = bridge.request("external", "{\"kind\":\"external\"}");
        assert_eq!(lock(&host.requests).as_slice(), &[(reply.id(), "{\"kind\":\"external\"}".to_string())]);
        let (first, flag) = poll_once(&mut reply);
        assert!(first.is_pending());
        assert_eq!(bridge.pending(), vec![reply.id()]);
        assert!(bridge.complete(reply.id(), true, b"42"));
        assert!(flag.0.load(Ordering::SeqCst), "completion wakes the fiber");
        assert!(!bridge.complete(reply.id(), true, b"again"), "a request completes once");
        assert_eq!(poll_once(&mut reply).0, Poll::Ready(Ok(b"42".to_vec())));
        assert!(bridge.pending().is_empty());
        native_host::remove(h);
    }

    #[test]
    fn errors_ids_and_cancellation() {
        let h = test_handle();
        native_host::install(h, Arc::new(Recorder::default()));
        let bridge = Bridge::new(h);
        let a = bridge.request("http", "{}");
        let mut b = bridge.request("http", "{}");
        assert_ne!(a.id(), b.id());
        assert!(a.id() != 0 && b.id() != 0);
        // out of order, with an error message
        assert!(bridge.complete(b.id(), false, "boom: ü".as_bytes()));
        assert_eq!(poll_once(&mut b).0, Poll::Ready(Err("boom: ü".to_string())));
        // dropping a pending reply cancels it: a late completion is unknown
        let a_id = a.id();
        drop(a);
        assert!(!bridge.complete(a_id, true, b"late"));
        assert!(bridge.pending().is_empty());
        assert!(!bridge.complete(9_999, true, b""), "never issued");
        native_host::remove(h);
    }

    #[test]
    fn refused_requests_fail_at_once() {
        let h = test_handle();
        native_host::install(h, Arc::new(Recorder { refuse: true, ..Recorder::default() }));
        let bridge = Bridge::new(h);
        let mut r = bridge.request("debug", "{}");
        assert_eq!(poll_once(&mut r).0, Poll::Ready(Err("debug requests are not supported by this host".to_string())));
        // no host at all behaves the same
        let bridge = Bridge::new(test_handle());
        let mut r = bridge.request("external", "{}");
        assert!(matches!(poll_once(&mut r).0, Poll::Ready(Err(_))));
        native_host::remove(h);
    }

    #[test]
    fn replies_are_send() {
        fn check<T: Send + 'static>() {}
        check::<HostReply>();
    }
}
