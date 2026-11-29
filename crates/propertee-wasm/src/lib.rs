//! ProperTee for browsers and Node: `propertee-core` built for `wasm32-unknown-unknown` behind a
//! small C ABI (no wasm-bindgen — docs/PORTING_PLAN.ko.md D6), driven by the dependency-free ES
//! module `web/propertee.js`. The ABI is specified in `ABI.md` next to this crate.
//!
//! Shape (docs/PORTING_PLAN.ko.md §3.8):
//! - [`abi`] — the `#[no_mangle]` exports and the `pt_host` imports; the only `unsafe` code;
//! - `exports` — the safe side of every export: engine assembly, poll codes, outcome JSON;
//! - `runs` — the run handle table;
//! - [`platform`] — [`platform::WebPlatform`] (ENV and file I/O through synchronous host calls
//!   over the host's virtual file system), [`platform::WebResolver`] (`import`) and
//!   [`platform::HostClock`];
//! - `bridge` — asynchronous host requests (`HostFuture`s completed by `pt_host_complete`),
//!   used by `http` (`fetch`), `externals` (host functions) and `debugger` (pauses);
//! - `random` — `RANDOM` seeded from the host's `crypto`;
//! - `validate` — `pt_validate` (syntax, restrictions, unknown-function lint);
//! - [`codec`] / `config` — PT-JSON values and the run configuration.
//!
//! **Traps.** The wasm profile builds with `panic = "abort"`: a panic (or V8's call-stack limit)
//! traps the whole instance and leaves its memory unusable. The glue therefore gives every run its
//! own instance of the compiled module (compiled once) and discards it afterwards; a separate
//! instance answers `pt_version`/`pt_validate` and is replaced after a trap. Within one instance
//! the handle table still keeps runs apart, so an embedder may multiplex runs if it accepts the
//! shared fate. A panic hook reports the message through `pt_host.panic` before the trap, and the
//! wasm32 global allocator reports a failed allocation the same way (an out-of-memory abort runs
//! no panic hook). A deep recursion does not reach V8's limit: the call depth and every poll's
//! stack budget end it with the positioned depth error first (`config.rs`).
//!
//! Natively (`rlib`, tests) the imports are served by [`native_host`].
//!
// wasm32 has no `native_host`: there the link goes to the ABI module.
#![cfg_attr(target_arch = "wasm32", doc = "[`native_host`]: abi")]
#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod abi;
mod bridge;
pub mod codec;
mod config;
mod debugger;
mod exports;
mod externals;
mod http;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_host;
pub mod platform;
mod random;
mod runs;
mod validate;

#[cfg(test)]
mod run_tests;
