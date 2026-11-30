//! ProperTee runtime — a Rust port of `propertee2-java` (Release 0.50.0 and the spec v0.39.0 work
//! after it, spec v0.39.0).
//!
//! The crate mirrors the Java packages one to one:
//!
//! | module      | Java package / class                         |
//! |-------------|----------------------------------------------|
//! | [`ast`]     | the ANTLR parse tree (`ProperTeeParser.*Context`) |
//! | [`parser`]  | `Parsing` + the generated lexer/parser (hand-written here) |
//! | [`value`]   | `value/` (`Values`, `TeeFormat`, `JsonParser`, `Result`, `LazyLines`, …) |
//! | [`builtin`] | `builtin/` (`Builtins`, `Shell`)             |
//! | [`coop`]    | `coop/` (`Scheduler`, `Coop`) — single-baton cooperative executor |
//! | [`interp`]  | `interp/` (`Interpreter`, `Engine`, `Validator`, `ModuleLoader`, debugger) |
//! | [`host`]    | `host/` (`PlatformProvider`, `DefaultPlatformProvider`) |
//! | [`task`]    | `task/` (`TaskRunner`, `SimpleTaskRunner`, `UnsupportedTaskRunner`) |
//! | [`module`]  | `module/` (`ModuleResolver`, `ModuleRequest`, `ModuleSource`) |
//!
//! Execution model (docs/PORTING_PLAN.ko.md §3.2): every logical thread is an `async` task polled
//! by a single-threaded executor that hands one baton around in deterministic round-robin order —
//! the Java runtime's scheduling rules, with compiler-generated state machines instead of virtual
//! threads, so the same code runs natively and on `wasm32-unknown-unknown`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod ast;
pub mod builtin;
pub mod coop;
pub mod error;
pub mod host;
pub mod interp;
pub mod module;
pub mod parser;
pub mod task;
pub mod value;

pub use error::{EngineError, HandlerOutcome, Signal, StopKind, SyntaxError, TeeError};
pub use interp::{Engine, Outcome, Session};
pub use value::{Obj, Value};

/// This crate's version (`propertee2 --version`, embedding hosts' About screens).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The ProperTee language specification version this runtime implements.
pub const SPEC_VERSION: &str = "0.39.0";

/// The `propertee2-java` release this port tracks (behavioral baseline). Spec v0.39.0 follows the
/// Java runtime's unreleased work after this release (2026-11-30).
pub const JAVA_BASELINE: &str = "0.50.0";
