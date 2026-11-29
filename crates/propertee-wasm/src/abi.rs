//! The ABI boundary (ABI.md) — the only module of the crate with `unsafe` code
//! (docs/PORTING_PLAN.ko.md D7): the `#[no_mangle]` exports that JS calls with `(ptr, len)` pairs
//! into linear memory, and the `pt_host` imports, wrapped here in safe functions for the rest of
//! the crate.
//!
//! Every export converts its raw arguments and hands over to the safe layer (`crate::exports`);
//! nothing else touches pointers. Natively (the crate is also an `rlib`, for tests) the imports
//! are served by [`crate::native_host`] instead of JS.
//!
// wasm32 has no `native_host`: there the link goes to the crate docs.
#![cfg_attr(target_arch = "wasm32", doc = "[`crate::native_host`]: crate")]

#![allow(unsafe_code)]

use crate::exports;
use std::cell::RefCell;

// ---- the result buffer -----------------------------------------------------------------------

thread_local! {
    /// The last text result (`pt_result_ptr`/`pt_result_len`): valid until the next export that
    /// produces one. wasm32 has one thread, so this is one buffer per instance.
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Store a text result; returns its length for the export's return value.
fn set_result(text: String) -> i32 {
    let len = i32::try_from(text.len()).unwrap_or(i32::MAX);
    RESULT.with(|r| *r.borrow_mut() = text.into_bytes());
    len
}

// ---- input slices ----------------------------------------------------------------------------

/// The bytes JS wrote at `ptr` (a `pt_alloc` buffer of at least `len` bytes).
///
/// # Safety
/// `ptr..ptr + len` must be readable for the duration of the export call (JS allocates it with
/// `pt_alloc` and frees it only after the call returns).
unsafe fn input<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 || ptr.is_null() {
        return &[];
    }
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    unsafe { std::slice::from_raw_parts(ptr, len) }
}

/// UTF-8 text JS wrote at `ptr`, or `Err(message)` (text JS produces with `TextEncoder` is always
/// valid; anything else is the host's bug and is reported, never trusted).
///
/// # Safety
/// As [`input`].
unsafe fn input_str<'a>(ptr: *const u8, len: usize, what: &str) -> Result<&'a str, String> {
    // SAFETY: forwarded from the caller.
    let bytes = unsafe { input(ptr, len) };
    std::str::from_utf8(bytes).map_err(|e| format!("{what} is not valid UTF-8: {e}"))
}

// ---- exports ---------------------------------------------------------------------------------

/// Allocate `len` zeroed bytes for the host to write a string into; free with [`pt_free`].
/// Returns null when the memory cannot be had (more than `isize::MAX` bytes, or the instance's
/// memory cannot grow that far) — the instance stays usable.
#[no_mangle]
pub extern "C" fn pt_alloc(len: usize) -> *mut u8 {
    install_panic_hook();
    if len == 0 {
        return std::ptr::NonNull::<u8>::dangling().as_ptr(); // a `Box<[u8]>` of no bytes
    }
    let Ok(layout) = std::alloc::Layout::array::<u8>(len) else {
        return std::ptr::null_mut();
    };
    // SAFETY: `layout` has a non-zero size; the block is a `Box<[u8]>` of `len` bytes (the layout
    // `Box` deallocates with), which `pt_free` reclaims. Null on failure, never an abort.
    unsafe { std::alloc::alloc_zeroed(layout) }
}

/// Free a [`pt_alloc`] buffer.
///
/// # Safety
/// `ptr`/`len` must be exactly what one earlier `pt_alloc(len)` returned, freed once (a null
/// answer may be passed back; it is ignored).
#[no_mangle]
pub unsafe extern "C" fn pt_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: `ptr` and `len` describe a `Box<[u8]>` leaked by `pt_alloc`.
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
}

/// The last text result's address.
#[no_mangle]
pub extern "C" fn pt_result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

/// The last text result's length in bytes.
#[no_mangle]
pub extern "C" fn pt_result_len() -> usize {
    RESULT.with(|r| r.borrow().len())
}

/// `{"version","specVersion","javaBaseline","abi"}` → result buffer; returns its length.
#[no_mangle]
pub extern "C" fn pt_version() -> i32 {
    install_panic_hook();
    set_result(exports::version())
}

/// Validate `source` (syntax, host restrictions, unknown ALL-CAPS functions) under `cfg`;
/// the report → result buffer (returns its length), or `-8` with a message there (malformed input).
///
/// # Safety
/// `src`/`cfg` must point at `src_len`/`cfg_len` readable bytes (`cfg_len` may be 0).
#[no_mangle]
pub unsafe extern "C" fn pt_validate(src: *const u8, src_len: usize, cfg: *const u8, cfg_len: usize) -> i32 {
    install_panic_hook();
    // SAFETY: forwarded from the caller.
    let (source, cfg) = unsafe { (input_str(src, src_len, "source"), input_str(cfg, cfg_len, "cfg")) };
    let report = source.and_then(|s| cfg.and_then(|c| exports::validate(s, c)));
    match report {
        Ok(json) => set_result(json),
        Err(message) => {
            set_result(message);
            exports::ERR_INPUT
        }
    }
}

/// Create a run of `source` under `cfg` (ABI.md §Config). Returns its handle (> 0), or 0 with a
/// message in the result buffer (malformed input). Syntax errors, load-time rejections and import
/// failures are not failures here: the run finishes at its first poll with that outcome.
///
/// # Safety
/// `src`/`cfg` must point at `src_len`/`cfg_len` readable bytes (`cfg_len` may be 0).
#[no_mangle]
pub unsafe extern "C" fn pt_run_new(src: *const u8, src_len: usize, cfg: *const u8, cfg_len: usize) -> u32 {
    install_panic_hook();
    // SAFETY: forwarded from the caller.
    let (source, cfg) = unsafe { (input_str(src, src_len, "source"), input_str(cfg, cfg_len, "cfg")) };
    match source.and_then(|s| cfg.and_then(|c| exports::run_new(s, c))) {
        Ok(handle) => handle,
        Err(message) => {
            set_result(message);
            0
        }
    }
}

/// Advance a run (ABI.md §Poll): `0` done, `> 0` sleep that many ms, `-1` wait for a host
/// completion, `-2` done (aborted), `-3` poll again after yielding to the event loop, `-4` unknown
/// handle, `-5` busy (re-entrant call).
#[no_mangle]
pub extern "C" fn pt_run_poll(handle: u32) -> i32 {
    exports::run_poll(handle)
}

/// A finished run's outcome JSON → result buffer; returns its length, or `-4` (unknown handle) /
/// `-6` (not finished).
#[no_mangle]
pub extern "C" fn pt_run_outcome(handle: u32) -> i32 {
    match exports::run_outcome(handle) {
        Ok(json) => set_result(json),
        Err(code) => code,
    }
}

/// Complete host request `req` of a run: `ok != 0` with its payload, else with an error message.
/// Returns 1 when delivered, 0 when the request is unknown (completed, cancelled, or never
/// issued), `-4` for an unknown handle.
///
/// # Safety
/// `payload` must point at `len` readable bytes (`len` may be 0).
#[no_mangle]
pub unsafe extern "C" fn pt_host_complete(handle: u32, req: u32, ok: i32, payload: *const u8, len: usize) -> i32 {
    // SAFETY: forwarded from the caller.
    let bytes = unsafe { input(payload, len) };
    exports::host_complete(handle, req, ok != 0, bytes)
}

/// Abort a run (any time, also re-entrantly from a host callback); the next polls unwind it and
/// it ends with code `-2`. Returns 1, or `-4` for an unknown handle.
#[no_mangle]
pub extern "C" fn pt_run_abort(handle: u32) -> i32 {
    exports::run_abort(handle)
}

/// Free a run (finished or not). Returns 1, or `-4` for an unknown handle.
#[no_mangle]
pub extern "C" fn pt_run_free(handle: u32) -> i32 {
    exports::run_free(handle)
}

/// Replace a debug run's live breakpoints with `{"breakpoints":[..], "sourceBreakpoints":{..}}`.
/// Returns 1, `-8` (malformed JSON, message in the result buffer), `-4` (unknown handle), `-5`
/// (busy) or `-7` (not a debug run / already finished).
///
/// # Safety
/// `json` must point at `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn pt_run_breakpoints(handle: u32, json: *const u8, len: usize) -> i32 {
    // SAFETY: forwarded from the caller.
    let text = unsafe { input_str(json, len, "breakpoints") };
    match text.and_then(|t| exports::run_breakpoints(handle, t)) {
        Ok(code) => code,
        Err(message) => {
            set_result(message);
            exports::ERR_INPUT
        }
    }
}

/// Diagnostic (wasm32 only, where the global allocator keeps the count): the bytes allocated and
/// not yet freed — the sizes of the live allocations, [`pt_alloc`] buffers included; free blocks
/// and the allocator's own bookkeeping are not counted. An instance that repeats the same work
/// ends it with the same count however its free blocks lie, which the page count of linear
/// memory cannot promise: the exact leak check of `web/test/abi-fuzz.mjs`.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn pt_heap_live() -> usize {
    reporting_alloc::live()
}

// ---- imports (module `pt_host`) --------------------------------------------------------------

#[cfg(target_arch = "wasm32")]
mod sys {
    #[link(wasm_import_module = "pt_host")]
    unsafe extern "C" {
        /// Monotonic milliseconds (`performance.now()`).
        pub safe fn now_ms() -> f64;
        /// Epoch milliseconds (`Date.now()`).
        pub safe fn wall_ms() -> f64;
        /// The local UTC offset in minutes at `epoch_ms` (`-new Date(ms).getTimezoneOffset()`).
        pub safe fn tz_offset_min(epoch_ms: f64) -> i32;
        /// A uniform double in [0, 1) (`crypto.getRandomValues`, else `Math.random`).
        pub safe fn random() -> f64;
        /// One output line (UTF-8, no newline) of run `handle` (the JS side only reads it).
        pub safe fn out(handle: u32, ptr: *const u8, len: usize);
        /// One diagnostic line of run `handle` (`[THREAD ERROR]`, loop-limit warnings).
        pub safe fn err(handle: u32, ptr: *const u8, len: usize);
        /// A synchronous host operation (JSON request): the reply's length, kept pending in JS
        /// for [`reply`], or a negative value for no reply.
        pub safe fn call(handle: u32, ptr: *const u8, len: usize) -> i32;
        /// Copy the pending reply of the last `call` to `dst` (exactly the length `call` returned).
        pub fn reply(dst: *mut u8);
        /// An asynchronous host request `req` (JSON), completed later via `pt_host_complete`.
        /// Returns 1 when accepted, 0 when refused.
        pub safe fn request(handle: u32, req: u32, ptr: *const u8, len: usize) -> i32;
        /// The message of a panic, right before the instance traps (`panic = "abort"`), or of a
        /// failed allocation (a trap follows unless the caller could do without the memory).
        pub safe fn panic(ptr: *const u8, len: usize);
    }
}

/// Monotonic host time in milliseconds.
pub(crate) fn host_now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        sys::now_ms()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::native_host::now_ms()
    }
}

/// Host wall-clock time in epoch milliseconds.
pub(crate) fn host_wall_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        sys::wall_ms()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::native_host::wall_ms()
    }
}

/// The host's local UTC offset in minutes at `epoch_ms`.
pub(crate) fn host_tz_offset_min(epoch_ms: i64) -> i32 {
    #[cfg(target_arch = "wasm32")]
    {
        sys::tz_offset_min(epoch_ms as f64)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::native_host::tz_offset_min(epoch_ms)
    }
}

/// A host random double in [0, 1).
pub(crate) fn host_random() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        sys::random()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::native_host::random()
    }
}

/// One output line of run `handle`.
pub(crate) fn host_out(handle: u32, line: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        sys::out(handle, line.as_ptr(), line.len());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::native_host::out(handle, line);
    }
}

/// One diagnostic line of run `handle`.
pub(crate) fn host_err(handle: u32, line: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        sys::err(handle, line.as_ptr(), line.len());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::native_host::err(handle, line);
    }
}

/// A synchronous host operation: the reply bytes (status byte + payload), `None` without one.
pub(crate) fn host_call(handle: u32, request: &str) -> Option<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    {
        let n = sys::call(handle, request.as_ptr(), request.len());
        let n = usize::try_from(n).ok()?;
        let mut buf = vec![0u8; n];
        // SAFETY: `buf` holds exactly the `n` bytes the host announced; `reply` writes them and
        // nothing else (ABI.md §call).
        unsafe { sys::reply(buf.as_mut_ptr()) };
        Some(buf)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::native_host::call(handle, request)
    }
}

/// Issue asynchronous host request `req`; false when the host refused it.
pub(crate) fn host_request(handle: u32, req: u32, json: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        sys::request(handle, req, json.as_ptr(), json.len()) == 1
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::native_host::request(handle, req, json)
    }
}

/// wasm32's global allocator: the system allocator, reporting a failed allocation through
/// `pt_host.panic` ("memory allocation of N bytes failed", what Rust prints natively). std's
/// out-of-memory path (`handle_alloc_error`) aborts without running the panic hook, so the trap
/// that follows would otherwise come with no message at all. A fallible caller (`try_reserve`,
/// `pt_alloc`) gets its null and goes on; the glue only shows the report if a trap follows. It
/// also counts the live bytes ([`pt_heap_live`]).
#[cfg(target_arch = "wasm32")]
mod reporting_alloc {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    struct Reporting;

    /// The bytes allocated and not yet freed: the sizes of the allocations that succeeded, less
    /// those freed (wasm32 runs one thread; the atomic only makes the static `Sync`).
    static LIVE: AtomicUsize = AtomicUsize::new(0);

    /// [`LIVE`]'s count.
    pub(super) fn live() -> usize {
        LIVE.load(Relaxed)
    }

    /// The report, built in a stack buffer: nothing may be allocated here.
    fn report(size: usize) {
        const PREFIX: &[u8] = b"memory allocation of ";
        const SUFFIX: &[u8] = b" bytes failed";
        let mut digits = [0u8; 20];
        let mut d = digits.len();
        let mut v = size;
        loop {
            d -= 1;
            digits[d] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 || d == 0 {
                break;
            }
        }
        let mut msg = [0u8; 64];
        let mut n = 0;
        for &b in PREFIX.iter().chain(&digits[d..]).chain(SUFFIX) {
            msg[n] = b;
            n += 1;
        }
        super::sys::panic(msg.as_ptr(), n);
    }

    // SAFETY: every method forwards to `System` unchanged; reporting and counting read no
    // allocator state.
    unsafe impl GlobalAlloc for Reporting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            // SAFETY: the caller's contract, forwarded.
            let p = unsafe { System.alloc(layout) };
            if p.is_null() {
                report(layout.size());
            } else {
                LIVE.fetch_add(layout.size(), Relaxed);
            }
            p
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            // SAFETY: the caller's contract, forwarded.
            let p = unsafe { System.alloc_zeroed(layout) };
            if p.is_null() {
                report(layout.size());
            } else {
                LIVE.fetch_add(layout.size(), Relaxed);
            }
            p
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: the caller's contract, forwarded.
            unsafe { System.dealloc(ptr, layout) };
            LIVE.fetch_sub(layout.size(), Relaxed);
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // SAFETY: the caller's contract, forwarded.
            let p = unsafe { System.realloc(ptr, layout, new_size) };
            if p.is_null() {
                report(new_size); // the old block stays allocated
            } else {
                LIVE.fetch_sub(layout.size(), Relaxed);
                LIVE.fetch_add(new_size, Relaxed);
            }
            p
        }
    }

    #[global_allocator]
    static GLOBAL: Reporting = Reporting;
}

/// Report a panic message to the host before the instance traps (wasm32 only: natively the
/// default hook prints it).
fn install_panic_hook() {
    #[cfg(target_arch = "wasm32")]
    {
        static HOOK: std::sync::Once = std::sync::Once::new();
        HOOK.call_once(|| {
            std::panic::set_hook(Box::new(|info| {
                let message = info.to_string();
                sys::panic(message.as_ptr(), message.len());
            }));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impossible_sizes_are_null_not_a_trap() {
        for len in [usize::MAX, isize::MAX as usize + 1] {
            assert!(pt_alloc(len).is_null(), "{len}");
            // SAFETY: a null pointer is ignored.
            unsafe { pt_free(pt_alloc(len), len) };
        }
    }

    #[test]
    fn alloc_free_round_trip() {
        for len in [0usize, 1, 7, 4096] {
            let p = pt_alloc(len);
            assert!(!p.is_null());
            // SAFETY: `p` points at `len` writable bytes from `pt_alloc`.
            unsafe {
                for i in 0..len {
                    *p.add(i) = (i % 251) as u8;
                }
                assert_eq!(input(p, len).len(), len);
                pt_free(p, len);
            }
        }
        // SAFETY: a null pointer is ignored.
        unsafe { pt_free(std::ptr::null_mut(), 3) };
    }

    #[test]
    fn version_lands_in_the_result_buffer() {
        let n = pt_version();
        assert!(n > 0);
        assert_eq!(pt_result_len(), n as usize);
        // SAFETY: the result buffer holds `pt_result_len()` bytes until the next result.
        let text = unsafe { std::str::from_utf8(input(pt_result_ptr(), pt_result_len())).unwrap().to_string() };
        assert!(text.starts_with("{\"version\":\""), "{text}");
    }

    #[test]
    fn invalid_utf8_input_is_reported_not_trusted() {
        let bad = [0xffu8, 0xfe];
        // SAFETY: `bad` is readable for its length.
        let code = unsafe { pt_validate(bad.as_ptr(), bad.len(), std::ptr::null(), 0) };
        assert_eq!(code, exports::ERR_INPUT);
        // SAFETY: as above.
        let text = unsafe { std::str::from_utf8(input(pt_result_ptr(), pt_result_len())).unwrap().to_string() };
        assert!(text.starts_with("source is not valid UTF-8"), "{text}");
        // SAFETY: as above.
        let handle = unsafe { pt_run_new(bad.as_ptr(), bad.len(), std::ptr::null(), 0) };
        assert_eq!(handle, 0);
    }

    #[test]
    fn validate_through_the_buffers() {
        let src = "PRINT(1)\nif x then";
        let cfg = "{}";
        // SAFETY: both strings are readable for their lengths.
        let n = unsafe { pt_validate(src.as_ptr(), src.len(), cfg.as_ptr(), cfg.len()) };
        assert!(n > 0);
        // SAFETY: the result buffer holds `n` bytes.
        let text = unsafe { std::str::from_utf8(input(pt_result_ptr(), n as usize)).unwrap().to_string() };
        assert!(text.contains("\"kind\":\"syntax\""), "{text}");
    }

    #[test]
    fn unknown_handles_are_rejected() {
        assert_eq!(pt_run_poll(0), exports::ERR_HANDLE);
        assert_eq!(pt_run_poll(u32::MAX), exports::ERR_HANDLE);
        assert_eq!(pt_run_outcome(4_000_000_000), exports::ERR_HANDLE);
        assert_eq!(pt_run_abort(4_000_000_001), exports::ERR_HANDLE);
        assert_eq!(pt_run_free(4_000_000_002), exports::ERR_HANDLE);
        // SAFETY: an empty payload.
        assert_eq!(unsafe { pt_host_complete(4_000_000_003, 1, 1, std::ptr::null(), 0) }, exports::ERR_HANDLE);
        let bp = "{}";
        // SAFETY: readable for its length.
        assert_eq!(unsafe { pt_run_breakpoints(4_000_000_004, bp.as_ptr(), bp.len()) }, exports::ERR_HANDLE);
    }
}
