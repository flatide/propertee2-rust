//! Native stand-in for the JS host (`cfg(not(target_arch = "wasm32"))`): lets the ABI logic —
//! handle table, platform, bridge, debugger, codecs — run under `cargo test` without a wasm
//! engine. The `pt_host` imports dispatch here by run handle; clock and randomness come from std.
//!
//! A test installs a [`NativeHost`] for the next run created on its thread
//! ([`set_next_host`]), or binds one to a handle directly ([`install`]). Hosts are kept per
//! handle in a process-wide map, so imports made from the executor's helper threads (natively,
//! host-gated builtins run off the baton) still reach the right host; run handles are unique
//! across threads for that reason (`runs`), so parallel tests never see each other's hosts.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The JS host's side of the imports (ABI.md §Imports), for one run.
pub trait NativeHost: Send + Sync {
    /// One PRINT line of the run (the `out` import; ignored by default).
    fn out(&self, line: &str) {
        let _ = line;
    }
    /// One diagnostic line of the run (`[THREAD ERROR] …`; the `err` import; ignored by default).
    fn err(&self, line: &str) {
        let _ = line;
    }
    /// A synchronous operation (`call` + `reply`): the reply bytes, or `None` for no reply.
    fn call(&self, request: &str) -> Option<Vec<u8>> {
        let _ = request;
        None
    }
    /// An asynchronous request; `false` refuses it.
    fn request(&self, req: u32, json: &str) -> bool {
        let _ = (req, json);
        false
    }
}

thread_local! {
    static NEXT: RefCell<Option<Arc<dyn NativeHost>>> = const { RefCell::new(None) };
}

static HOSTS: Mutex<BTreeMap<u32, Arc<dyn NativeHost>>> = Mutex::new(BTreeMap::new());

fn hosts() -> std::sync::MutexGuard<'static, BTreeMap<u32, Arc<dyn NativeHost>>> {
    HOSTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Serve the next run created on this thread (`pt_run_new`) with `host`.
pub fn set_next_host(host: Arc<dyn NativeHost>) {
    NEXT.with(|n| *n.borrow_mut() = Some(host));
}

/// Serve run `handle` with `host`.
pub fn install(handle: u32, host: Arc<dyn NativeHost>) {
    hosts().insert(handle, host);
}

/// Stop serving run `handle`.
pub fn remove(handle: u32) {
    hosts().remove(&handle);
}

/// `pt_run_new` reserved `handle`: give it the host set for this thread, if any.
pub(crate) fn bind(handle: u32) {
    if let Some(host) = NEXT.with(|n| n.borrow_mut().take()) {
        install(handle, host);
    }
}

fn host(handle: u32) -> Option<Arc<dyn NativeHost>> {
    hosts().get(&handle).cloned()
}

pub(crate) fn out(handle: u32, line: &str) {
    if let Some(h) = host(handle) {
        h.out(line);
    }
}

pub(crate) fn err(handle: u32, line: &str) {
    if let Some(h) = host(handle) {
        h.err(line);
    }
}

pub(crate) fn call(handle: u32, request: &str) -> Option<Vec<u8>> {
    host(handle)?.call(request)
}

pub(crate) fn request(handle: u32, req: u32, json: &str) -> bool {
    host(handle).is_some_and(|h| h.request(req, json))
}

pub(crate) fn now_ms() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static ANCHOR: OnceLock<Instant> = OnceLock::new();
    ANCHOR.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

pub(crate) fn wall_ms() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

pub(crate) fn tz_offset_min(epoch_ms: i64) -> i32 {
    let _ = epoch_ms;
    0
}

pub(crate) fn random() -> f64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(0x9E37_79B9_7F4A_7C15);
    (h.finish() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
}
