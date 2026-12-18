//! The builtin function registry and catalog (Java `builtin/Builtins` + `builtin/Shell`;
//! LANGUAGE.md §Built-in Functions; value-model-and-builtins.md §9). OWNER: builtins agent.
//!
//! Every builtin is classified ([`Kind`]); the interpreter runs `Pure`/`Output` in place on the
//! baton, `HostGated`/`Blocking` through `CoopHandle::blocking` (off the baton natively), and
//! `Async` through `CoopHandle::host`. A builtin body raises its errors without a position; the
//! interpreter attaches the position of the call (spec v0.37.0; until then they were reported as
//! `Runtime Error: msg`). Error strings are Java's byte for byte. `PRINT`, `PRINTF`, `SLEEP`,
//! `FAIL` and `UNWRAP` are NOT here — the interpreter dispatches them itself.
//!
//! Ported semantics worth knowing (each pinned by a test in `tests/builtins_*.rs`):
//! - Strings are measured and indexed in UTF-16 units, as Java's are (`LEN`, `SUBSTRING`, `CHARS`,
//!   `FIND*`, `REPLACE` with an empty target): a character outside the Basic Multilingual Plane
//!   counts 2, and a string can hold half of one ([`crate::value::Text`]); an argument holding a
//!   half goes through the builtins' paths on units, which give Java's results.
//! - Positions and counts stay doubles until they are cut to a size, as in Java (spec v0.33.0,
//!   v0.34.0): `SUBSTRING("abc", 2, 3000000000)` is `"bc"`, and a `RANDOM` bound anywhere in the
//!   integer range is taken whole.
//! - A `FILE_LINES` argument is read exactly where Java's `LazyLines` is: `LEN` counts it, `JOIN`
//!   and `SLICE` count it before loading it, copying builtins (`PUSH`, `SORT`, …) count and then
//!   load it, `CONTAINS`/`CONCAT`/`WRITE_LINES` and `SUM`/`MAX`/`MIN` load it, and `FORMAT`'s `{}`
//!   and `ALIGN_*` show it as `PRINT` does.
//! - Sorting is a port of `java.util.TimSort`, so even `SORT_BY` over mixed numbers and strings —
//!   whose Java comparator is not a total order — gives Java's order, or its
//!   `Comparison method violates its general contract!` failure as a runtime error at the call
//!   (Java throws `IllegalArgumentException`: the same text, without a position, as a `multi`
//!   worker's error, a crash at the top level).
//! - `UPPERCASE`/`LOWERCASE` are Rust's full Unicode case mappings, which equal Java's ROOT-locale
//!   `toUpperCase`/`toLowerCase` (`İ`, `ß` → `SS`, …) for every code point except the few
//!   characters new in Unicode 17 (Rust 1.97's tables) that Java 25 (Unicode 16) does not map. A
//!   capital sigma follows Java's own final-sigma rule, decided by its word `BreakIterator`, not
//!   Unicode's (`jcase.rs`: `LOWERCASE("ΑΣ-Β")` is `ασ-β`, as in Java).
//! - `MATCHES`/`REGEX_FIND`/`REGEX_FIND_ALL` take Java `java.util.regex` patterns: `jregex.rs`
//!   ports Java's pattern parser and translates each construct to the `regex` crate (gaps are
//!   documented there).

pub mod docs;
mod docs_data;
pub mod http;

mod args;
mod collections;
mod files;
mod format;
mod jcase;
#[cfg(feature = "regex")]
mod jregex;
mod json;
mod jstring;
mod math;
mod rng;
mod shell;
mod strings;
mod time;
mod timsort;

pub(crate) use format::format;
pub use time::random;

/// A host builtin's return value as the script gets it (Java `Interpreter.addRawBuiltin`): a
/// copy, like an external's, in which a host integer outside the integer range is the nearest
/// decimal (spec v0.33.0); a value holding Infinity or NaN is a runtime error (spec v0.36.0).
pub(crate) fn host_result(name: &str, v: Value) -> Result<Value, TeeError> {
    match crate::value::adopt(v, &format!("{name}() result"))? {
        crate::value::Adopted::Value(v) => Ok(v),
        crate::value::Adopted::NonFinite(message) => Err(TeeError::new(message)),
    }
}

use crate::coop::{Clock, HostFuture, StopArm};
use crate::error::TeeError;
use crate::host::PlatformProvider;
use crate::task::{Task, TaskRequest, TaskRunner};
use crate::value::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// Java `Builtins.Kind` plus `Async` (host-completed builtins such as wasm `fetch` HTTP).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Non-blocking, evaluated in place while holding the baton.
    Pure,
    /// Output (kept for parity with Java's classification).
    Output,
    /// ENV and file I/O through the [`PlatformProvider`] (disk I/O may block).
    HostGated,
    /// SHELL, HTTP.
    Blocking,
    /// Completed by the host asynchronously ([`Builtins::invoke_async`]).
    Async,
}

/// A synchronous builtin body (positionless errors). Like Java's raw builtins it gets the live
/// arguments, not copies — a write into one is the script's own container changing — and its
/// result is used as it is (see [`crate::value`] on aliasing).
pub type BuiltinFn = Arc<dyn Fn(Vec<Value>) -> Result<Value, TeeError> + Send + Sync>;

/// A host-completed builtin body.
pub type AsyncBuiltinFn = Arc<dyn Fn(Vec<Value>) -> HostFuture<Result<Value, TeeError>> + Send + Sync>;

/// Progress seam for a SHELL call made by a monitored `multi` worker (Java
/// `Builtins.ShellObserver`). Called off the baton from the blocking SHELL call.
pub trait ShellObserver: Send + Sync {
    /// Before the task starts; may fill in the request (the worker's thread id and name).
    fn starting(&self, request: &mut TaskRequest) {
        let _ = request;
    }
    /// The runner started the task.
    fn started(&self, task: &Task) {
        let _ = task;
    }
    /// After each 100 ms slice of the wait, the last one included: the task's state and the tail
    /// of its output (at most 64 KiB).
    fn progress(&self, task: &Task, bounded_output: &str) {
        let _ = (task, bounded_output);
    }
    /// The call is over: the task (`None` when the runner refused it), SHELL's result and the
    /// tail of the output.
    fn completed(&self, task: Option<&Task>, result: &Value, bounded_output: &str) {
        let _ = (task, result, bounded_output);
    }
}

/// What the host-gated/blocking part of the catalog runs against.
#[derive(Clone)]
pub struct BuiltinsConfig {
    /// ENV, the file builtins (`FILE_LINES` included) and HTTP.
    pub platform: Arc<dyn PlatformProvider>,
    /// The process runner of SHELL.
    pub task_runner: Arc<dyn TaskRunner>,
    /// MILTIME, DATE and TIME (on wasm32 also RANDOM's seed).
    pub clock: Arc<dyn Clock>,
    /// Tags each SHELL `TaskRequest` so a host can group tasks by run.
    pub run_id: Option<String>,
    /// FILE_LINES whole-use limit in bytes (default 64 MiB; 0 also means the default, as Java's
    /// `setFileLinesLimits` keeps the current value for a non-positive one).
    pub file_lines_load_limit: u64,
    /// FILE_LINES longest line in bytes (default 16 MiB; 0 also means the default).
    pub file_lines_max_line: usize,
    /// The run's abort handle ([`crate::coop::Run::abort_handle`]). When set, an abort kills the
    /// SHELL tasks still running (`TaskRunner::kill_task`: `SimpleTaskRunner` kills each task's
    /// `/bin/sh` and what that shell started). This is a deliberate
    /// deviation: Java never interrupts a blocked call on abort, so its aborted run waits for
    /// the SHELL processes, which complete.
    pub abort: Option<crate::coop::AbortHandle>,
}

impl Default for BuiltinsConfig {
    fn default() -> BuiltinsConfig {
        BuiltinsConfig {
            platform: crate::host::default_platform(),
            task_runner: Arc::new(crate::task::UnsupportedTaskRunner),
            clock: crate::coop::default_clock(),
            run_id: None,
            file_lines_load_limit: crate::value::lines::DEFAULT_LOAD_LIMIT,
            file_lines_max_line: crate::value::lines::DEFAULT_MAX_LINE,
            abort: None,
        }
    }
}

/// A registered body: synchronous, or completed by the host.
#[derive(Clone)]
enum Body {
    Sync(BuiltinFn),
    Async(AsyncBuiltinFn),
}

#[derive(Clone)]
struct Entry {
    kind: Kind,
    body: Body,
}

/// The registry (Java `Builtins`). One per run (it owns the per-run FILE_LINES rewrite counters).
pub struct Builtins {
    registry: HashMap<String, Entry>,
    /// The monitor observation seam: the original TaskRunner-backed SHELL (Java `Builtins.shell`).
    shell: Option<Arc<shell::Shell>>,
}

impl Builtins {
    fn empty() -> Builtins {
        Builtins { registry: HashMap::new(), shell: None }
    }

    /// The full catalog — PURE + ENV/file I/O/FILE_LINES + HTTP + SHELL/SHELL_CTX + timing
    /// (Java `Builtins.standard(platform, taskRunner, runId)`).
    ///
    /// ```
    /// use propertee_core::builtin::{Builtins, BuiltinsConfig, Kind};
    /// use propertee_core::host::UnavailablePlatform;
    /// use propertee_core::Value;
    /// use std::sync::Arc;
    ///
    /// let platform = Arc::new(UnavailablePlatform);
    /// let builtins = Builtins::standard(BuiltinsConfig { platform, ..BuiltinsConfig::default() });
    /// assert_eq!(builtins.kind_of("ENV"), Some(Kind::HostGated));
    /// assert!(matches!(builtins.invoke("LEN", vec![Value::from("héllo")]), Ok(Value::Int(5))));
    /// let home = builtins.invoke("ENV", vec![Value::from("HOME"), Value::from("unset")]).unwrap();
    /// assert_eq!(home.as_str(), Some("unset")); // this platform has no environment
    /// ```
    pub fn standard(config: BuiltinsConfig) -> Builtins {
        let mut b = Builtins::empty();
        // Java `standard()`: the pure catalog, in Java's registration order.
        math::register(&mut b);
        strings::register(&mut b);
        format::register(&mut b);
        register_string_matching(&mut b);
        collections::register(&mut b);
        register_json(&mut b);
        time::register(&mut b, &config);
        register_result(&mut b);
        // Java `standard(platform, taskRunner, runId)`: the host-backed builtins.
        files::register(&mut b, &config);
        http::register(&mut b, &config.platform);
        shell::register(&mut b, &config);
        b
    }

    /// Add or replace a synchronous builtin (Java `register`; replacing SHELL retires the
    /// monitor observation seam).
    pub fn register(&mut self, name: &str, kind: Kind, f: BuiltinFn) {
        if name == "SHELL" {
            self.shell = None;
        }
        self.registry.insert(name.to_string(), Entry { kind, body: Body::Sync(f) });
    }

    /// Add or replace a host-completed builtin (kind [`Kind::Async`]).
    pub fn register_async(&mut self, name: &str, f: AsyncBuiltinFn) {
        if name == "SHELL" {
            self.shell = None;
        }
        self.registry.insert(name.to_string(), Entry { kind: Kind::Async, body: Body::Async(f) });
    }

    /// Replace the abort handle whose trigger kills still-running SHELL tasks (see
    /// [`BuiltinsConfig::abort`]): a session keeps one catalog across snippets, each snippet being
    /// its own run with its own handle. No effect once SHELL was replaced by the host.
    pub fn set_abort_handle(&self, abort: Option<crate::coop::AbortHandle>) {
        if let Some(shell) = &self.shell {
            shell.set_abort(abort);
        }
    }

    /// Whether `name` is registered.
    pub fn has(&self, name: &str) -> bool {
        self.registry.contains_key(name)
    }

    /// The kind `name` was registered with (`None` if it is not).
    pub fn kind_of(&self, name: &str) -> Option<Kind> {
        self.registry.get(name).map(|e| e.kind)
    }

    /// Registered names, sorted (host-side validation/linting).
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.registry.keys().cloned().collect();
        names.sort();
        names
    }

    /// Invoke a synchronous builtin of any kind (Java `invokeRaw`); the caller does the baton
    /// gating. Unknown name → `Unknown function '<name>'`. A builtin registered with
    /// [`Builtins::register_async`] cannot run synchronously:
    /// `'<name>' must be invoked through the Coop runtime` (Java `Builtins.call`'s gating error).
    pub fn invoke(&self, name: &str, args: Vec<Value>) -> Result<Value, TeeError> {
        let Some(e) = self.registry.get(name) else {
            return Err(TeeError::new(format!("Unknown function '{name}'")));
        };
        match &e.body {
            Body::Sync(f) => f(args),
            Body::Async(_) => Err(TeeError::new(format!("'{name}' must be invoked through the Coop runtime"))),
        }
    }

    /// Invoke with SHELL monitor observation (Java `invokeRaw(name, args, observer)`): only the
    /// original TaskRunner-backed SHELL observes; every other name behaves like [`Self::invoke`].
    pub fn invoke_observed(&self, name: &str, args: Vec<Value>, observer: Option<Arc<dyn ShellObserver>>) -> Result<Value, TeeError> {
        self.invoke_shell_aware(name, args, observer, None)
    }

    /// [`Self::invoke_observed`], and the original TaskRunner-backed SHELL also arms the kill of its
    /// command with `stop`, so a thread stopped while the command runs ends at once (spec
    /// v0.39.0, Java `Builtins.Interrupts`).
    pub(crate) fn invoke_shell_aware(
        &self,
        name: &str,
        args: Vec<Value>,
        observer: Option<Arc<dyn ShellObserver>>,
        stop: Option<StopArm>,
    ) -> Result<Value, TeeError> {
        if name == "SHELL" && (observer.is_some() || stop.is_some()) {
            if let Some(shell) = &self.shell {
                return Ok(shell.run(&args, observer.as_deref(), stop.as_ref()));
            }
        }
        self.invoke(name, args)
    }

    /// Start an [`Kind::Async`] builtin; `None` if `name` is not an async builtin. A synchronous
    /// body registered with `Kind::Async` runs at once and its result is returned as a ready future.
    pub fn invoke_async(&self, name: &str, args: Vec<Value>) -> Option<HostFuture<Result<Value, TeeError>>> {
        let e = self.registry.get(name)?;
        if e.kind != Kind::Async {
            return None;
        }
        match &e.body {
            Body::Async(f) => Some(f(args)),
            Body::Sync(f) => Some(Box::pin(std::future::ready(f(args)))),
        }
    }

    /// Register a body that only reads its arguments.
    fn add(&mut self, name: &str, kind: Kind, f: fn(&[Value]) -> Result<Value, TeeError>) {
        self.register(name, kind, Arc::new(move |args: Vec<Value>| f(&args)));
    }

    /// Register a closure (captured host state) that only reads its arguments.
    fn add_with<F>(&mut self, name: &str, kind: Kind, f: F)
    where
        F: Fn(&[Value]) -> Result<Value, TeeError> + Send + Sync + 'static,
    {
        self.register(name, kind, Arc::new(move |args: Vec<Value>| f(&args)));
    }
}

/// Java `registerStringMatching`'s regex half: `MATCHES`, `REGEX_FIND` and `REGEX_FIND_ALL` (the
/// literal half — `CONTAINS`, `FIND`, … — lives in [`strings`]). Without the `regex` feature they
/// validate their arguments and then fail with `<NAME>() is not available in this environment`.
fn register_string_matching(b: &mut Builtins) {
    #[cfg(feature = "regex")]
    jregex::register(b);
    #[cfg(not(feature = "regex"))]
    {
        fn unavailable(name: &str, args: &[Value]) -> Result<Value, TeeError> {
            args::string(name, args::arg(name, args, 0)?)?;
            args::string(name, args::arg(name, args, 1)?)?;
            Err(TeeError::new(format!("{name}() is not available in this environment")))
        }
        b.add("MATCHES", Kind::Pure, |a| unavailable("MATCHES", a));
        b.add("REGEX_FIND", Kind::Pure, |a| unavailable("REGEX_FIND", a));
        b.add("REGEX_FIND_ALL", Kind::Pure, |a| unavailable("REGEX_FIND_ALL", a));
    }
}

/// Java `registerJson`.
fn register_json(b: &mut Builtins) {
    b.add("JSON_FORMAT", Kind::Pure, |a| Ok(Value::Str(json::json_text("JSON_FORMAT", "value", args::arg("JSON_FORMAT", a, 0)?)?)));
    b.add("JSON_PARSE", Kind::Pure, |a| Ok(json::parsed_json_text("JSON_PARSE", args::text("JSON_PARSE", args::arg("JSON_PARSE", a, 0)?)?)));
}

/// Java `registerResult` (spec v0.10.0): genuine-Result constructors and the brand observer.
fn register_result(b: &mut Builtins) {
    b.add("OK", Kind::Pure, |a| Ok(crate::value::result::ok(a.first().cloned().unwrap_or_else(Value::empty_object))));
    b.add("ERR", Kind::Pure, |a| Ok(crate::value::result::error_value(a.first().cloned().unwrap_or_else(Value::empty_object))));
    b.add("IS_RESULT", Kind::Pure, |a| Ok(Value::Bool(a.first().is_some_and(Value::is_result))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registries_cross_threads() {
        // the interpreter runs HOST_GATED/BLOCKING builtins on helper threads
        fn shared<T: Send + Sync + 'static>() {}
        shared::<Builtins>();
        shared::<BuiltinsConfig>();
    }
}
