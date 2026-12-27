//! The tree-walk interpreter and its host API (Java `interp/` — `Interpreter`, `Engine`,
//! `ExecContext`, `ModuleLoader`, `MultiBuilder`, `WorkerShellObservation`, debugger hooks).
//!
//! The interpreter is `async`: `exec`/`eval` are `async fn`s whose `.await` points are exactly
//! Java's interleaving points (statement-boundary `yield_now`, loop checkpoint `tick`, SLEEP,
//! blocking builtins/externals, multi joins). See docs/PORTING_PLAN.ko.md §3.5.
//!
//! Layout (private modules): `context` (per-fiber state), `core` (shared interpreter state),
//! `eval` (expressions), `exec` (statements, loops, assignment), `call` (function dispatch),
//! `modules` (imports), `multi` (`multi`/`thread`/`monitor`), `observation` (a monitored
//! worker's SHELL observation and thread information), `debugger` (breaks, stepping, frame
//! evaluation), `stack` (the stack guard: the dedicated native stack of the blocking entry points
//! and the stack budget of a poll).
//!
//! **Call depth and the native stack.** Script function calls nest [`MAX_CALL_DEPTH`] (64) deep,
//! as in Java since 0.47.0: the call that would be the 65th fails at its call site with
//! `Function calls exceeded maximum depth (64). Check for a function that calls itself without
//! end.` The count goes on into an imported function and into a `multi` worker, which starts at
//! the depth of its block; built-in and host functions do not count; the `onerror` handler
//! starts at 0. [`Engine::set_max_call_depth`] lets a host choose another limit (the error then
//! names it), which leaves the reference's behaviour.
//!
//! The tree walk polls nested state machines, so each nested call costs native stack, and the
//! more statement/expression nesting surrounds the recursive call, the more. The 64 levels need
//! (measured 2026-11-17 on aarch64 macOS, release / debug builds) 135 / 269 KiB for a plain
//! `return 1 + f(n - 1)`, 244 / 613 KiB for a call inside a loop, an `if` and an object literal,
//! 0.4 / 1.5 MiB for a call inside 10 nested `if` blocks, 1.2 / 5.2 MiB inside 40 and 3.5 /
//! 15.7 MiB inside 125, about as deep as the parser lets blocks nest. The blocking entry points
//! ([`Engine::run`], [`Engine::execute`], [`Execution::block_on`], [`Session::eval`],
//! [`Session::eval_with`]) execute on a dedicated thread whose stack is [`Engine::set_stack_size`]
//! (default [`DEFAULT_STACK_SIZE`], virtual memory only — pages are committed as the recursion
//! touches them), which holds the limit for every shape whatever thread the host calls from. On
//! that thread a second guard checks the stack actually left (one sixteenth of it, at least
//! 2 MiB, is kept in reserve): with a smaller stack, or a limit a host raised, a recursion that
//! would overflow it fails with the same error, naming the depth it reached, instead (Java
//! overflows its stack there).
//!
// wasm32 has none of the native-only entry points: there their links go to their types.
#![cfg_attr(target_arch = "wasm32", doc = "[`Engine::execute`]: Engine")]
#![cfg_attr(target_arch = "wasm32", doc = "[`Execution::block_on`]: Execution")]
#![cfg_attr(target_arch = "wasm32", doc = "[`Session::eval`]: Session")]
#![cfg_attr(target_arch = "wasm32", doc = "[`Session::eval_with`]: Session")]
//!
//! The poll-driven entry points ([`Execution::poll`], [`SessionEval::poll`]) run the script on the
//! polling thread, and natively nothing but the depth count guards that thread's stack unless the
//! run has a stack budget ([`Execution::set_stack_budget`], [`SessionEval::set_stack_budget`]; off
//! by default, [`DEFAULT_POLL_STACK_BUDGET`]). The count bounds ordinary recursion well inside a
//! 2 MiB thread, but not the heaviest shapes (see the figures above), nor a limit the host raised:
//! there a recursion can overflow the thread, and a stack overflow aborts the whole process. **A
//! host that polls on its own threads should set a budget**: the stack the thread has left where
//! it polls, minus a reserve for the deepest call level's own nesting and a debugger evaluating
//! code on top of it — 2 MiB covers the worst case in a debug build (a call nested as deeply as
//! the parser allows, evaluating equally nested code at a break: 1 MiB was the measured minimum),
//! 512 KiB in a release build (256 KiB measured). For example 6 MiB on an 8 MiB thread, or 1 MiB
//! on a 2 MiB thread in a release build. The budget then adds the same stack-address check,
//! relative to where each poll starts, and the run ends with the positioned depth error. There is
//! no non-zero native default: Rust cannot tell the size of the thread that polls, so any fixed
//! budget would either stop runs on big threads below the depths they reach now or still
//! overflow small ones.
//!
//! **wasm32.** The tree walk's recursion runs on the JS engine's call stack (about 984 KB in V8:
//! Node and Chrome's main thread), which a deep recursion overflows long before linear memory,
//! trapping the instance. There the stack budget is on by default
//! ([`DEFAULT_POLL_STACK_BUDGET`], 256 KiB): the address of a local is a shadow-stack address in
//! linear memory, and V8 uses about 1.2–2.5 times as much of its own stack per call level
//! (measured with `web/test/depth-probe.mjs` over recursion shapes from a plain call to a call
//! nested in the deepest nesting the parser accepts, in V8's default, baseline-only and
//! optimizing-only tiers, 2026-11-17). Every measured shape ends with the positioned depth error
//! rather than a trap up to a budget of at least 363 KiB on V8's default stack (the heaviest shape
//! in the lowest of 24 processes per tier — the limit varies by up to about 10% between
//! processes; the lightest shapes reach 1,219 KiB in some), so 256 KiB keeps
//! a 1.42x margin for the worst shape (129 nested blocks around the call, a debug run, optimizing
//! tier) and 2.06x or more for the six shapes of `tests/interp_stack.rs`; no run of 2,520 at the
//! defaults trapped. The depth limit is the same 64 there: within that budget each of those six
//! shapes reaches 149 levels or more (direct recursion in a Run: 380), and a call nested in 10
//! blocks 79 (debug) / 99 (Run), so recursion stops at the count, at the same N as natively;
//! only calls nested far more deeply per level meet the budget first (inside 64 nested blocks:
//! 16 / 21 levels).
//!
//! **Deviations from Java** (everything else — values, including which containers are shared and
//! where they are copied (see [`crate::value`]), errors, positions, output, evaluation order — is
//! Java's, checked against the reference jar):
//! - strings count UTF-16 units, as Java's do, and keep half of a surrogate pair as Java does, but
//!   an object key is ordinary text: half a character used as a key is the `?` it prints as (two
//!   different halves are one key here, two in Java), and so it is in an error's message; regular
//!   expressions see half a character as U+FFFF, and Java also searches between the two halves of
//!   a pair; a host reads such a string as the text Java's UTF-8 encoder writes for it;
//! - where the native stack would run out before the call depth limit — a small stack, a stack
//!   budget, a limit the host raised — the call fails with the depth error, naming the depth it
//!   reached (Java overflows its stack: the run ends through the host, or in a `multi` worker
//!   it is that thread's `Runtime Error: StackOverflowError`);
//! - input nested deeper than [`crate::parser::MAX_RULE_DEPTH`] parser rule levels (about 198
//!   parentheses or 132 blocks, a 398-term `+` chain at statement level) is a syntax error, where
//!   Java parses until its stack overflows (rejecting it still costs time and memory in proportion
//!   to the nesting, about 12 KB per level);
//! - where the jar dies of an uncaught JVM exception (a path containing NUL or half a character,
//!   a range too large for memory, `SORT_BY`'s TimSort contract violation, a value nested past
//!   Java's stack, an infinite number — which a script makes only with a decimal literal past the
//!   double range, read as Infinity by both — given to `ROUND`/`FLOOR`/`CEIL`/`TRUNC` with digits
//!   or used as a range bound or step, …), the script gets an ordinary runtime error or error
//!   `Result` here; a `multi` worker does not take the jar down: Java reports the failure as that
//!   thread's error without a position (`Runtime Error: <message>`, or the type of a Java
//!   `Error`, `Runtime Error: StackOverflowError`, since 0.47.0), while the worker here gets what
//!   the top level gets, with its position — so the outcomes differ in a worker too;
//! - a `multi` worker that hands the baton over deep in a recursion is re-polled down its whole
//!   chain of nested futures on each resumption, where the jar resumes a parked virtual thread in
//!   O(1): the cost per hand-off grows with the call depth. Under the limit of 64 it is bounded:
//!   four workers interleaving 400 calls of depth 60 each took 0.41–0.48 s against the jar's
//!   0.88–0.93 s at a load average of 5–6, about the same with every core busy (0.88–0.98 s
//!   against 0.89–1.02 s), and 3.6–4.0 s against 1.8–2.5 s in one run beside parallel builds
//!   (2026-11-17, the script's own timing of the `multi` block): the port's time depends more on
//!   the machine's load. With a limit the host raised it is quadratic in the depth (4 workers at
//!   depth 4,000 took 2.0 s, about 12 times the 0.35.0 jar's 0.16 s). The output is the same;
//! - an abort releases the fibers blocked in host work at once (natively a helper thread's work is
//!   detached and its result dropped, a host future is dropped), where Java waits until the host
//!   call returns;
//! - `FILE_LINES` reads outside a streaming loop (member access, display, `==`, the copy a pure
//!   external or a top-level `return` receives) happen on the baton, like the pure builtins'
//!   reads; Java releases the baton around each of them — only `multi` interleaving can differ;
//! - a value that contains itself (a script gets one only through the shallow copy Java makes of
//!   a loaded `FILE_LINES` array; a host can build one) fails every walk over it — display, JSON,
//!   `==`, a copy — with the runtime error `The value contains itself`, where Java overflows its
//!   stack; such a value is never freed;
//! - a value nested deeper than Java's stack allows is walked at any depth — display, JSON, `==`
//!   and the copies (every store, arguments, snapshots, `materialize`; Java's recursive
//!   `Values.deepCopy` overflows its stack at a few tens of thousands of nesting levels: 35,000–
//!   36,000 with the 0.47.0 jar; `a = [a]` repeated: a `StackOverflowError` at `Values.java:133`,
//!   exit 1);
//! - code evaluated from a debugger break runs with the world frozen: `SLEEP` sleeps the thread
//!   and a `multi` that would start a thread or a monitor is a runtime error once its `limit`,
//!   its monitor interval and its setup phase ran; Java lets the other fibers run meanwhile; a
//!   `multi` with neither runs as in Java;
//! - a host function that panics yields `Result.error(<panic message>)`, and a host builtin
//!   ([`Engine::register_builtin`]) that panics a runtime error at its call, Java's treatment of
//!   a `RuntimeException` in each;
//! - what the jar takes from its JVM's environment is not reproduced: natively, zone rules come
//!   from the operating system's tz database (the JVM uses the one bundled with the JDK, so
//!   `DATE`/`TIME` differ where the two versions do; the JDK's `SystemV/*` ids, which no OS
//!   database has any more, follow the JDK's own rules here too), `UPPERCASE`/`LOWERCASE` are
//!   locale-independent (the JVM's default locale changes Java's for Turkish, Azeri and
//!   Lithuanian), and the JVM's own messages (the warning for a three-letter zone id, the spawn
//!   helper's texts when a `SHELL` launch runs out of resources) do not appear; the JDK's texts
//!   are those of OpenJDK 25.0.3, the reference JDK (25.0.4.1, which the later checks ran on,
//!   appends ` (connect failed)` to a refused connection's `Connection refused`);
//! - a persistent session runs one snippet at a time;
//! - a chain of modules, each importing the next, loads whatever its length (Java loads imports by
//!   recursion: a chain of some thousands overflows its stack);
//! - failures that are a non-script exception in Java (an uncaught crash at the top level, e.g.
//!   SORT_BY's TimSort contract violation) are script errors here, with a position, so inside a
//!   `monitor` iteration they are reported as `[MONITOR ERROR]` (Java stops the mid-run ticks
//!   silently, and a stack overflow ends its monitor thread);
//! - a debugger quit from a worker of a `multi` nested in a `monitor` iteration ends the run as
//!   aborted (Java: the monitor fiber dies of the uncaught quit and the run of an uncaught abort);
//! - an unfinished run that is finished early ([`Execution::finish`] before `Step::Done`) or
//!   dropped is aborted (Java's `Coop.run` has no such exit: it blocks until every fiber ends);
//! - every abort of a run (a host abort, a session latch, an unfinished run finished early or
//!   dropped, a debugger quit from a `multi` worker) kills its running `SHELL` tasks, where Java
//!   never interrupts a blocked call and its aborted run waits for them; the kill is the jar's
//!   `killTask` (with `SimpleTaskRunner`, a SIGKILL to the task's `/bin/sh` and what it started —
//!   Java `destroyTree`, spec v0.39.0's jar);
//! - a debugger quit from a `multi` worker aborts the run the way a host abort does: siblings
//!   blocked in host work end at once and running `SHELL` tasks are killed (Java's quit only
//!   marks its scheduler aborted, so the run waits for those calls and the processes complete).

pub mod debug;

mod call;
mod context;
mod core;
mod debugger;
mod eval;
mod exec;
mod loops;
mod modules;
mod multi;
mod observation;
mod otherwise;
mod stack;
#[cfg(test)]
mod sizes;

pub use debug::{
    BreakReason, BreakReply, Breakpoints, DebugCallSite, DebugCommand, DebugFrame, DebugHandler, DebugReturn, EvalError,
};

pub(crate) use self::core::{BoxFut, Flow, Interp, R};

use self::context::ExecContext;
use self::core::{builtin_props, Config, External, Sinks};
use self::modules::lock;
use crate::builtin::{AsyncBuiltinFn, BuiltinFn, Builtins, BuiltinsConfig, Kind};
use crate::coop::{AbortHandle, Clock, HostFuture, Run, Step};
use crate::error::{EngineError, StopKind, SyntaxError, TeeError};
use crate::host::PlatformProvider;
use crate::module::ModuleResolver;
use crate::task::TaskRunner;
use crate::value::{Obj, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

/// One line of output (no trailing newline) — PRINT on the out sink; `[THREAD ERROR]`,
/// `[MONITOR ERROR]` and loop-limit warnings on the err sink. The core never writes to the
/// process's stdout/stderr itself.
pub type Sink = Box<dyn FnMut(&str) + Send>;

/// A host function: the value becomes `Result.ok(value)`, `Err(message)` becomes
/// `Result.error(message)` (Java `ExternalFunction`). Arguments arrive materialized (plain
/// arrays) and the return value is copied, so both directions are isolated copies — except, as in
/// Java, below a loaded `FILE_LINES` array, whose copy is shallow (see [`crate::value`]).
pub type ExternalFn = Arc<dyn Fn(Vec<Value>) -> Result<Value, String> + Send + Sync>;

/// A host function completed asynchronously by the host (same Result wrapping).
pub type AsyncExternalFn = Arc<dyn Fn(Vec<Value>) -> HostFuture<Result<Value, String>> + Send + Sync>;

/// Where a run reports a failure before the script's `onerror` handler runs
/// ([`Engine::set_failure_reporter`]).
pub type FailureReporter = Arc<dyn Fn(&TeeError) + Send + Sync>;

/// Names the interpreter dispatches itself, not through the builtin catalog: `PRINT`/`PRINTF`
/// write to the output sink, `SLEEP` suspends, `FAIL`/`UNWRAP` raise errors at the call site's
/// position, `STOP_THREAD`/`KILL_THREAD` end threads of the caller's `multi` block (spec
/// v0.39.0), and `PROGRESS` gives the calling thread's progress (spec v0.45.0). Externals cannot
/// replace them.
pub const INTERPRETER_DISPATCHED_NAMES: [&str; 8] =
    ["PRINT", "PRINTF", "SLEEP", "FAIL", "UNWRAP", "STOP_THREAD", "KILL_THREAD", "PROGRESS"];

/// The default stack of the dedicated thread the blocking entry points run on (64 MiB).
pub const DEFAULT_STACK_SIZE: usize = 64 * 1024 * 1024;

/// The smallest stack [`Engine::set_stack_size`] accepts (4 MiB): the dedicated thread's guard
/// keeps at least 2 MiB in reserve below it (one call level's own nesting, builtins and a
/// debugger evaluating code at the deepest call), and the rest must stay usable.
pub const MIN_STACK_SIZE: usize = 4 * 1024 * 1024;

/// The default stack budget of a poll ([`Execution::set_stack_budget`]). Natively 0 (none): the
/// poll-driven entry points run on the caller's thread with the depth count as their only guard,
/// as they always did. On wasm32 256 KiB: the budget bounds the linear-memory shadow stack a poll
/// may use, and with it the JS engine's call stack, which grows in step — measured in V8's default
/// 984 KB stack with a margin of 1.42x for the heaviest recursion shape (see the module docs).
/// A host with a smaller JS stack lowers it (160 KiB holds every measured shape in a 500 KB V8
/// stack), one with a bigger stack may raise it.
#[cfg(not(target_arch = "wasm32"))]
pub const DEFAULT_POLL_STACK_BUDGET: usize = 0;
/// The default stack budget of a poll ([`Execution::set_stack_budget`]): on wasm32 256 KiB. The
/// budget bounds the linear-memory shadow stack a poll may use, and with it the JS engine's call
/// stack, which grows in step — measured in V8's default 984 KB stack with a margin of 1.42x for
/// the heaviest recursion shape (see the module docs). A host with a smaller JS stack lowers it
/// (160 KiB holds every measured shape in a 500 KB V8 stack), one with a bigger stack may raise
/// it. Natively the default is 0 (no budget).
#[cfg(target_arch = "wasm32")]
pub const DEFAULT_POLL_STACK_BUDGET: usize = 256 * 1024;

/// How many script function calls may be running inside one another (Java
/// `Interpreter.MAX_CALL_DEPTH`, 0.47.0): the call that would be the 65th is the runtime error
/// `Function calls exceeded maximum depth (64). Check for a function that calls itself without
/// end.` at that call. The count goes on into an imported function and into a `multi` worker,
/// which starts at the depth of its block; built-in and host functions do not count; the handler
/// of `onerror` starts at 0. The spec leaves the depth to the runtime, and a script should not
/// rely on a particular one.
pub const MAX_CALL_DEPTH: u32 = 64;

/// The default of [`Engine::set_max_call_depth`]: [`MAX_CALL_DEPTH`], the reference runtime's
/// fixed limit, on every target.
pub const DEFAULT_MAX_CALL_DEPTH: u32 = MAX_CALL_DEPTH;

/// Java `Engine.requireReplaceableName`.
pub fn require_replaceable_name(name: &str) -> Result<(), String> {
    if INTERPRETER_DISPATCHED_NAMES.contains(&name) {
        return Err(format!(
            "Cannot register an external function named '{name}': interpreter-dispatched names (PRINT, PRINTF, SLEEP, FAIL, UNWRAP, STOP_THREAD, KILL_THREAD, PROGRESS) cannot be replaced"
        ));
    }
    Ok(())
}

/// Stops or kills one `multi` worker of a running run from outside it (spec v0.39.0, Java
/// `Interpreter.stopThread`; TeeBox's thread table does this): the worker ends as the script's
/// `STOP_THREAD` or `KILL_THREAD` would end it — one waiting for its turn under `limit` never
/// starts, a running one ends at its next stop point, after its function's `onstop` block unless
/// it is killed; its entry reads `"stopped"`, its value the block's or the message `Stopped by the
/// host` (spec v0.40.0). Taken from [`Execution::thread_stop_handle`] or
/// [`SessionEval::thread_stop_handle`]; cheap to clone, callable from any thread, and it does not
/// keep the run alive.
///
/// A worker is named by its thread id: the workers of a run (or of a session) are numbered 1, 2, …
/// in the order their `multi` blocks announce them, each block's in spawn order (0 is the main
/// thread). The same id is [`DebugFrame::thread_id`] at a break in the worker, `id` in the
/// thread information a monitor sees (spec v0.21.0), and the id a [`ThreadObserver`] is told.
#[derive(Clone)]
pub struct ThreadStopHandle {
    interp: Weak<Interp>,
    baton: crate::coop::BatonHandle,
}

impl ThreadStopHandle {
    /// Stop (`StopKind::Stop`) or kill (`StopKind::Kill`) worker `thread_id`. The stop is carried
    /// out on the run's baton by a short-lived fiber, so it lands between the run's steps (a run
    /// driven by [`Execution::poll`] carries it out at its next poll). True when the request was
    /// taken; false when no worker of that id has yet to end — an ended one, the main thread (0),
    /// an unknown id — or the run is over. Stop the whole run with the abort handle.
    pub fn stop_thread(&self, thread_id: i32, kind: StopKind) -> bool {
        match self.interp.upgrade() {
            Some(interp) => interp.host_stop_thread(&self.baton, thread_id, kind),
            None => false,
        }
    }
}

impl fmt::Debug for ThreadStopHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThreadStopHandle").finish_non_exhaustive()
    }
}

/// Observes the threads of a run (Java `Interpreter.ThreadObserver`): the `multi` workers as their
/// blocks announce them and as they end, and every `PROGRESS` (spec v0.45.0), the main thread's
/// included — what a host that lists a run's threads shows. Installed with
/// [`Engine::set_thread_observer`]; every run and session of that engine reports to it.
///
/// Every method has a default that does nothing, so an observer implements what it needs. They
/// are called on the run's baton, between its steps, so they have to be quick and must not block;
/// a host that does more hands the event to a thread of its own. Ids are those of
/// [`ThreadStopHandle`]: workers 1, 2, … in the order their blocks announce them, the main thread
/// 0, which is never announced.
///
/// ```
/// use propertee_core::interp::{ThreadEnd, ThreadInfo, ThreadObserver};
/// use propertee_core::{Engine, Obj, Value};
/// use std::sync::{Arc, Mutex};
///
/// #[derive(Default)]
/// struct Log(Mutex<Vec<String>>);
/// impl ThreadObserver for Log {
///     fn created(&self, thread: &ThreadInfo) {
///         self.0.lock().unwrap().push(format!("{} {} {}", thread.id, thread.key, thread.function));
///     }
///     fn progress(&self, id: i32, value: &Value) {
///         self.0.lock().unwrap().push(format!("{id} at {}", value.as_str().unwrap_or("?")));
///     }
///     fn ended(&self, id: i32, end: &ThreadEnd) {
///         let done = matches!(end, ThreadEnd::Done(_));
///         self.0.lock().unwrap().push(format!("{id} ended, done {done}"));
///     }
/// }
///
/// let log = Arc::new(Log::default());
/// let mut engine = Engine::new();
/// engine.set_thread_observer(Some(log.clone()));
/// let src = "function copy() do\n    PROGRESS(\"half\")\n    return 1\nend\n\
///            PROGRESS(\"start\")\nmulti r do\n    thread photos: copy()\nend";
/// engine.run(src, &Obj::new()).unwrap();
/// assert_eq!(*log.0.lock().unwrap(), ["0 at start", "1 photos copy", "1 at half", "1 ended, done true"]);
/// ```
pub trait ThreadObserver: Send + Sync {
    /// A `multi` block announced a worker. A block announces all its workers, in spawn order,
    /// before any of them runs — a worker that waits for its turn under `limit` too.
    fn created(&self, thread: &ThreadInfo) {
        let _ = thread;
    }

    /// Worker `id` ended, as `end` says. Every announced worker ends once, unless the run is
    /// dropped before it ends.
    fn ended(&self, id: i32, end: &ThreadEnd) {
        let _ = (id, end);
    }

    /// `PROGRESS(value)` gave thread `id`'s progress (spec v0.45.0): a worker's, or 0 for the main
    /// thread — in a monitor body, the thread that runs the block. `value` is a copy of the
    /// observer's own, apart from the one a monitor's thread information is copied from: keep it
    /// or read it freely (reading a `FILE_LINES` array in it reads the file into this copy only;
    /// Java gives its observer the runtime's copy). Called at every call.
    fn progress(&self, id: i32, value: &Value) {
        let _ = (id, value);
    }
}

/// A `multi` worker as its block announces it to a [`ThreadObserver`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ThreadInfo {
    /// The worker's thread id (1, 2, …).
    pub id: i32,
    /// The thread that runs the block: 0 for the main thread, else the worker whose code — or
    /// whose block's monitor — runs it. (Java's observer is always given 0.)
    pub parent: i32,
    /// The name of the worker's function, as the `thread` statement wrote it, without a module
    /// alias.
    pub function: String,
    /// Its key in the block's result collection (`#1`, `#2`, … for a thread without one).
    pub key: String,
}

/// How a `multi` worker ended (Java `ThreadObserver.completed`, `error` and `stopped`). A value is
/// a copy of the entry's value, the observer's own: reading a `FILE_LINES` array in it reads the
/// file into that copy only, not into the entry the script reads after the block (Java gives its
/// observer the entry's value itself).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ThreadEnd {
    /// Its function returned this value, the value of its entry `{status: "done", ok: true}`.
    Done(Value),
    /// A runtime error ended it: the text of its entry, which `[THREAD ERROR]` reported.
    Error(String),
    /// Another thread, the monitor or the host stopped it (spec v0.39.0): its entry's value — what
    /// its `onstop` block returned, else the stop's message. A worker stopped while it waited for
    /// its turn under `limit` ends this way without having run.
    Stopped(Value),
    /// The run was aborted, or quit from the debugger, before the worker ended: it has no entry.
    Aborted,
}

/// What a completed run leaves for its host (Java `Engine.Outcome`).
#[derive(Clone, Debug)]
pub struct Outcome {
    /// The script ended with a top-level `return`.
    pub has_explicit_return: bool,
    /// The top-level `return` value (materialized), else `{}`. Its containers are shared by the
    /// `Outcome`'s clones and by what [`Outcome::result`] returns for it (see [`crate::value`] on
    /// aliasing).
    pub return_value: Value,
    /// The final globals: the run's own containers (a clone of the `Outcome` shares them; see
    /// [`crate::value`] on aliasing).
    pub globals: Obj,
}

impl Outcome {
    /// The run's result as hosts report it (value-model §8): the top-level `return` value, else
    /// the final `result` global (materialized), else `{}`.
    pub fn result(&self) -> Result<Value, TeeError> {
        if self.has_explicit_return {
            return Ok(self.return_value.clone());
        }
        match self.globals.get("result") {
            Some(v) => v.materialize(),
            None => Ok(Value::empty_object()),
        }
    }
}

/// A catalog override registered on the engine (applied to every run's builtins, in order).
#[derive(Clone)]
enum BuiltinOverride {
    Sync(Kind, BuiltinFn),
    Async(AsyncBuiltinFn),
}

/// The top-level entry point (Java `interp/Engine`): host configuration, then runs. Each run gets
/// a fresh interpreter and executor; nothing is shared between runs.
///
/// ```
/// use propertee_core::{Engine, Obj};
///
/// let engine = Engine::new();
/// let out = engine.run("x = 10\nPRINT(x / 4)\nPRINT(x / 0)", &Obj::new()).unwrap();
/// assert_eq!(out, "2.5\nRuntime error: Runtime Error at line 3:7: Division by zero\n");
/// ```
#[derive(Clone)]
pub struct Engine {
    externals: HashMap<String, External>,
    hidden: HashSet<String>,
    ignored: HashSet<String>,
    task_runner: Arc<dyn TaskRunner>,
    module_resolver: Option<Arc<dyn ModuleResolver>>,
    source_id: String,
    file_lines_load_limit: u64,
    file_lines_max_line: usize,
    platform: Arc<dyn PlatformProvider>,
    clock: Arc<dyn Clock>,
    args: Vec<String>,
    loop_limit: u32,
    loop_limit_warns: bool,
    overrides: Vec<(String, BuiltinOverride)>,
    /// See [`Engine::set_builtins_leave_arguments`].
    builtins_leave_arguments: bool,
    stack_size: usize,
    max_call_depth: u32,
    failure_reporter: Option<FailureReporter>,
    thread_observer: Option<Arc<dyn ThreadObserver>>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new()
    }
}

impl Engine {
    /// Defaults: the target's default platform and clock, `UnsupportedTaskRunner`, no module
    /// resolver, source id `<memory>`, loop limit 1000 (error), FILE_LINES 64 MiB / 16 MiB,
    /// a 64 MiB dedicated stack and [`DEFAULT_MAX_CALL_DEPTH`]. The setters replace them:
    ///
    /// ```
    /// use propertee_core::coop::VirtualClock;
    /// use propertee_core::host::UnavailablePlatform;
    /// use propertee_core::module::{ModuleRequest, ModuleSource, ResolveError};
    /// use propertee_core::{Engine, Obj};
    /// use std::sync::Arc;
    ///
    /// let modules = |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
    ///     Ok((req.module_id == "lib").then(|| ModuleSource {
    ///         module_id: "lib".into(),
    ///         version: None,
    ///         source_id: "lib.tee".into(),
    ///         source: "function twice(x) do\n    return x * 2\nend".into(),
    ///     }))
    /// };
    /// let mut engine = Engine::new();
    /// engine
    ///     .set_platform(Arc::new(UnavailablePlatform)) // no ENV, files or HTTP
    ///     .set_clock(Arc::new(VirtualClock::new(0, 0))) // SLEEP takes no real time
    ///     .set_module_resolver(Some(Arc::new(modules)))
    ///     .set_args(vec!["a".into(), "b".into()])
    ///     .set_ignored_functions(["SHELL"]);
    /// let src = "import lib as l\nSLEEP(60000)\nPRINT(l::twice(LEN(_ARGS)))";
    /// assert_eq!(engine.run(src, &Obj::new()).unwrap(), "4\n");
    /// // a script naming SHELL anywhere would be rejected before it runs:
    /// let violations = engine.validate("if false then\n    SHELL(\"ls\")\nend").unwrap();
    /// assert_eq!(violations, ["line 2:5: 'SHELL' is not available in this environment"]);
    /// ```
    pub fn new() -> Engine {
        Engine {
            externals: HashMap::new(),
            hidden: HashSet::new(),
            ignored: HashSet::new(),
            task_runner: Arc::new(crate::task::UnsupportedTaskRunner),
            module_resolver: None,
            source_id: "<memory>".to_string(),
            file_lines_load_limit: crate::value::lines::DEFAULT_LOAD_LIMIT,
            file_lines_max_line: crate::value::lines::DEFAULT_MAX_LINE,
            platform: crate::host::default_platform(),
            clock: crate::coop::default_clock(),
            args: Vec::new(),
            loop_limit: 1000,
            loop_limit_warns: false,
            overrides: Vec::new(),
            builtins_leave_arguments: false,
            stack_size: DEFAULT_STACK_SIZE,
            max_call_depth: DEFAULT_MAX_CALL_DEPTH,
            failure_reporter: None,
            thread_observer: None,
        }
    }

    /// Where a failure is reported before the script's `onerror` handler runs (Java
    /// `Engine.setFailureReporter`, spec v0.37.0), so the handler's output follows the error.
    /// Without one, the line `Runtime error: <report>` goes to the error sink. Either way the
    /// run then fails with [`EngineError::Handled`], and a caller that prints errors itself
    /// skips that one. A failure no handler follows is not reported here: it is the run's
    /// [`EngineError::Runtime`].
    pub fn set_failure_reporter(&mut self, reporter: Option<FailureReporter>) -> &mut Self {
        self.failure_reporter = reporter;
        self
    }

    /// Who observes the threads of this engine's runs and sessions (Java
    /// `Interpreter.setThreadObserver`): the `multi` workers as they are announced and as they
    /// end, and every `PROGRESS` (spec v0.45.0) — see [`ThreadObserver`]. `None` (the default):
    /// no one.
    pub fn set_thread_observer(&mut self, observer: Option<Arc<dyn ThreadObserver>>) -> &mut Self {
        self.thread_observer = observer;
        self
    }

    /// FILE_LINES limits in bytes; non-positive keeps the current value.
    pub fn set_file_lines_limits(&mut self, load_limit_bytes: i64, max_line_bytes: i64) -> &mut Self {
        if load_limit_bytes > 0 {
            self.file_lines_load_limit = load_limit_bytes as u64;
        }
        if max_line_bytes > 0 {
            self.file_lines_max_line = usize::try_from(max_line_bytes).unwrap_or(usize::MAX);
        }
        self
    }

    /// The host resolver used by `import` (none by default: `import requires a module resolver`),
    /// in the script and in the modules it imports (spec v0.47.0). A run or a snippet asks it once
    /// for each module id and version requested, however many sources import it.
    pub fn set_module_resolver(&mut self, resolver: Option<Arc<dyn ModuleResolver>>) -> &mut Self {
        self.module_resolver = resolver;
        self
    }

    /// Stable identity of the entry source (blank → `<memory>`).
    pub fn set_source_id(&mut self, source_id: &str) -> &mut Self {
        // Java `String.isBlank`
        let blank = source_id.chars().all(debugger::java_is_whitespace);
        self.source_id = if blank { "<memory>".to_string() } else { source_id.to_string() };
        self
    }

    /// Process executor for SHELL (default: `UnsupportedTaskRunner`).
    pub fn set_task_runner(&mut self, runner: Arc<dyn TaskRunner>) -> &mut Self {
        self.task_runner = runner;
        self
    }

    /// ENV / file / HTTP provider (default: [`crate::host::default_platform`]).
    pub fn set_platform(&mut self, platform: Arc<dyn PlatformProvider>) -> &mut Self {
        self.platform = platform;
        self
    }

    /// Time source (default: [`crate::coop::default_clock`]).
    pub fn set_clock(&mut self, clock: Arc<dyn Clock>) -> &mut Self {
        self.clock = clock;
        self
    }

    /// `_ARGS` (spec v0.20.0); an `_ARGS` property injected via props wins.
    pub fn set_args(&mut self, args: Vec<String>) -> &mut Self {
        self.args = args;
        self
    }

    /// Max iterations of a non-`infinite` loop (default 1000; 0 keeps the current value).
    pub fn set_loop_limit(&mut self, limit: u32) -> &mut Self {
        if limit > 0 {
            self.loop_limit = limit;
        }
        self
    }

    /// v1 `iterationLimitBehavior="warn"`: on the limit, warn on the err sink and stop the loop.
    pub fn set_loop_limit_warns(&mut self, warns: bool) -> &mut Self {
        self.loop_limit_warns = warns;
        self
    }

    /// Keywords made unavailable (`if`, `loop`, `function`, `multi`, `thread`, `debug`).
    pub fn set_hidden_keywords<I, S>(&mut self, keywords: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.hidden = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Function names made unavailable.
    pub fn set_ignored_functions<I, S>(&mut self, functions: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.ignored = functions.into_iter().map(Into::into).collect();
        self
    }

    /// A host function that may block: runs off the baton (Java `registerExternal`).
    ///
    /// ```
    /// use propertee_core::{Engine, Obj, Value};
    ///
    /// let mut engine = Engine::new();
    /// engine
    ///     .register_external("GREET", |args| match args.first().and_then(Value::as_str) {
    ///         Some(name) => Ok(Value::from(format!("hello, {name}"))),
    ///         None => Err("GREET needs a name".to_string()),
    ///     })
    ///     .unwrap();
    /// let src = "r = GREET(\"tee\")\nPRINT(r.ok, r.value)\nPRINT(GREET(1).value)";
    /// assert_eq!(engine.run(src, &Obj::new()).unwrap(), "true hello, tee\nGREET needs a name\n");
    /// // the interpreter dispatches PRINT, PRINTF, SLEEP, FAIL, UNWRAP, STOP_THREAD, KILL_THREAD and
    /// // PROGRESS itself
    /// assert!(engine.register_external("PRINT", |_| Ok(Value::Null)).is_err());
    /// ```
    pub fn register_external<F>(&mut self, name: &str, f: F) -> Result<&mut Self, String>
    where
        F: Fn(Vec<Value>) -> Result<Value, String> + Send + Sync + 'static,
    {
        require_replaceable_name(name)?;
        self.externals.insert(name.to_string(), External::Blocking(Arc::new(f)));
        Ok(self)
    }

    /// Java alias of [`Engine::register_external`] (both honor the blocking contract).
    pub fn register_external_async<F>(&mut self, name: &str, f: F) -> Result<&mut Self, String>
    where
        F: Fn(Vec<Value>) -> Result<Value, String> + Send + Sync + 'static,
    {
        self.register_external(name, f)
    }

    /// A host function the host guarantees never blocks: runs on the baton (Java `registerPure`).
    pub fn register_pure<F>(&mut self, name: &str, f: F) -> Result<&mut Self, String>
    where
        F: Fn(Vec<Value>) -> Result<Value, String> + Send + Sync + 'static,
    {
        require_replaceable_name(name)?;
        self.externals.insert(name.to_string(), External::Pure(Arc::new(f)));
        Ok(self)
    }

    /// A host function completed asynchronously (wasm hosts, async embedders). Its arguments
    /// are materialized on the baton; the baton is released until the future completes.
    pub fn register_external_future(&mut self, name: &str, f: AsyncExternalFn) -> Result<&mut Self, String> {
        require_replaceable_name(name)?;
        self.externals.insert(name.to_string(), External::Future(f));
        Ok(self)
    }

    /// Add or replace a catalog builtin whose return value is used without a Result wrapper
    /// (Java `Interpreter.addRawBuiltin`; e.g. a host's own SHELL). It gets the live arguments
    /// ([`BuiltinFn`]); its value is copied like an external's — an integer outside the integer
    /// range comes back as the nearest decimal (spec v0.33.0), a value holding Infinity or NaN
    /// is a runtime error (spec v0.36.0) — and its error, or panic, is a runtime error at the
    /// call (spec v0.37.0), so the script's `onerror` sees it.
    ///
    /// ```
    /// use propertee_core::builtin::Kind;
    /// use propertee_core::{Engine, Obj, TeeError, Value};
    /// use std::sync::Arc;
    ///
    /// let mut engine = Engine::new();
    /// let twice = |args: Vec<Value>| match args.first() {
    ///     Some(Value::Int(n)) => Ok(Value::Int(n * 2)),
    ///     _ => Err(TeeError::new("TWICE() requires an integer")), // the call's position is added
    /// };
    /// engine.register_builtin("TWICE", Kind::Pure, Arc::new(twice)).unwrap();
    /// let out = engine.run("PRINT(TWICE(21))\nPRINT(TWICE(\"x\"))", &Obj::new()).unwrap();
    /// assert_eq!(out, "42\nRuntime error: Runtime Error at line 2:7: TWICE() requires an integer\n");
    /// ```
    pub fn register_builtin(&mut self, name: &str, kind: Kind, f: BuiltinFn) -> Result<&mut Self, String> {
        require_replaceable_name(name)?;
        self.overrides.push((name.to_string(), BuiltinOverride::Sync(kind, f)));
        Ok(self)
    }

    /// Add or replace a catalog builtin completed by the host (the wasm playground's `fetch`
    /// HTTP), return value used as-is.
    pub fn register_builtin_async(&mut self, name: &str, f: AsyncBuiltinFn) -> Result<&mut Self, String> {
        require_replaceable_name(name)?;
        self.overrides.push((name.to_string(), BuiltinOverride::Async(f)));
        Ok(self)
    }

    /// The builtins registered on this engine neither change the arrays and objects they are given
    /// nor keep them: loops need not copy their collections against that (`interp/loops.rs`). For
    /// `propertee-wasm`, whose `RANDOM` and HTTP functions only read theirs.
    #[doc(hidden)]
    pub fn set_builtins_leave_arguments(&mut self, leave: bool) -> &mut Self {
        self.builtins_leave_arguments = leave;
        self
    }

    /// The stack of the dedicated thread the blocking entry points run on (default
    /// [`DEFAULT_STACK_SIZE`], at least [`MIN_STACK_SIZE`]: a smaller value is raised to it;
    /// ignored on wasm32, which has no threads). A smaller stack does not change the depth limit;
    /// a deep recursion just ends earlier with the same positioned depth error.
    pub fn set_stack_size(&mut self, bytes: usize) -> &mut Self {
        self.stack_size = bytes.max(MIN_STACK_SIZE);
        self
    }

    /// The script function call depth limit (default [`DEFAULT_MAX_CALL_DEPTH`], the reference
    /// runtime's fixed 64; at least 1). A host that changes it leaves the reference's behaviour:
    /// the error then names the limit in effect.
    pub fn set_max_call_depth(&mut self, depth: u32) -> &mut Self {
        self.max_call_depth = depth.max(1);
        self
    }

    /// Opt-in static validation (Java `Engine.validate`): one
    /// `line L:C: 'X' is not available in this environment` per violation, dead branches included.
    pub fn validate(&self, source: &str) -> Result<Vec<String>, SyntaxError> {
        let program = crate::parser::parse(source, &self.source_id)?;
        Ok(crate::parser::validate::violations(&program, &self.hidden, &self.ignored)
            .iter()
            .map(|v| v.describe())
            .collect())
    }

    /// Check a script without running it (Java `Engine.check`, 0.54.0; the CLI's `--check`):
    /// what [`Engine::start`] does before the first statement — parse, the load-time
    /// rejection gate, and the imports, resolved, parsed and checked as a run's are. `Ok` when a
    /// run would start; otherwise the error that run would be refused with: a syntax error as
    /// [`EngineError::Syntax`], anything else as [`EngineError::Runtime`].
    ///
    /// Nothing runs: no statement, no host function, no module's top level (which never runs
    /// anyway). Errors only running finds — an unknown function, an all-uppercase function
    /// name, a type error — are not looked for, and no props are involved.
    ///
    /// ```
    /// use propertee_core::{Engine, EngineError};
    ///
    /// let engine = Engine::new();
    /// assert!(engine.check("PRINT(\"never printed\")").is_ok());
    /// assert!(matches!(engine.check("x = (1 +"), Err(EngineError::Syntax(_))));
    /// let refused = engine.check("function f() do\n    return\n        1\nend\n").unwrap_err();
    /// assert_eq!(refused.to_string(), "Runtime Error at line 2:5: The value of 'return' must start on the same line");
    /// ```
    pub fn check(&self, source: &str) -> Result<(), EngineError> {
        stack::on_big_stack(self.stack_size, || {
            let program = crate::parser::parse(source, &self.source_id)?;
            self.load_gate(&program)?;
            modules::load(&program, self.module_resolver.as_ref(), &self.hidden, &self.ignored, HashMap::new())?;
            Ok(())
        })
    }

    /// Buffered conformance mode (Java `Engine.run(source, props, platform)`): both sinks merged
    /// in order into one string; a runtime error is appended as `Runtime error: <positioned>\n`
    /// — one the script's `onerror` handler followed was reported there before the handler ran.
    /// Syntax errors, aborts and debugger quits are returned as `Err`.
    pub fn run(&self, source: &str, props: &Obj) -> Result<String, EngineError> {
        stack::on_big_stack(self.stack_size, || {
            let buffer = Arc::new(Mutex::new(String::new()));
            let (b1, b2) = (Arc::clone(&buffer), Arc::clone(&buffer));
            let sink = move |b: Arc<Mutex<String>>| -> Sink {
                Box::new(move |line: &str| {
                    let mut s = lock(&b);
                    s.push_str(line);
                    s.push('\n');
                })
            };
            let r = self.start(source, props, sink(b1), sink(b2)).and_then(drive_here);
            let mut out = std::mem::take(&mut *lock(&buffer));
            match r {
                Ok(_) => Ok(out),
                Err(EngineError::Runtime(e)) => {
                    out.push_str("Runtime error: ");
                    out.push_str(&e.positioned());
                    out.push('\n');
                    Ok(out)
                }
                // an error the handler followed was reported before it ran, on the same buffer
                Err(EngineError::Handled { .. }) => Ok(out),
                Err(e) => Err(e),
            }
        })
    }

    /// Parse, apply the load-time rejection gate, resolve imports, and start the run without
    /// executing anything yet (the parse runs on the calling thread). Drive it with
    /// [`Execution::block_on`] natively — on the dedicated thread, guarded like [`Engine::execute`]
    /// — or with [`Execution::poll`], which runs the script on the polling thread: natively that
    /// thread's stack is guarded only with a stack budget ([`Execution::set_stack_budget`], see the
    /// module docs), and without one a deep recursion can overflow it and abort the process.
    ///
    // wasm32 has none of the native-only entry points: there their links go to their types.
    #[cfg_attr(target_arch = "wasm32", doc = "[`Execution::block_on`]: Execution")]
    #[cfg_attr(target_arch = "wasm32", doc = "[`Engine::execute`]: Engine")]
    pub fn start(&self, source: &str, props: &Obj, out: Sink, err: Sink) -> Result<Execution, EngineError> {
        crate::coop::prewarm_helpers();
        let program = crate::parser::parse(source, &self.source_id)?;
        self.load_gate(&program)?;
        let run = Run::new(Arc::clone(&self.clock));
        let builtins = self.builtins(Some(run.abort_handle()));
        let interp = Interp::new(self.config(), builtins, builtin_props(props, &self.args)?, Sinks { out, err });
        interp.resolve_modules(&program, self.module_resolver.as_ref())?;
        interp.debug.reset_for_run(false);
        Ok(Execution::spawn(run, interp, program, false, self.stack_size))
    }

    /// Run to completion with live sinks (Java `Engine.execute`), on the dedicated stack.
    ///
    /// ```
    /// use propertee_core::value::format::json;
    /// use propertee_core::{Engine, Obj};
    /// use std::sync::{Arc, Mutex};
    ///
    /// let printed = Arc::new(Mutex::new(Vec::new()));
    /// let lines = Arc::clone(&printed);
    /// let out = Box::new(move |line: &str| lines.lock().unwrap().push(line.to_string()));
    /// let src = "PRINT(\"working\")\nreturn {\"answer\": 42}";
    /// let outcome = Engine::new().execute(src, &Obj::new(), out, Box::new(|_| {})).unwrap();
    /// assert_eq!(*printed.lock().unwrap(), ["working"]);
    /// assert_eq!(json(&outcome.result().unwrap()).unwrap(), r#"{"answer":42}"#);
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    pub fn execute(&self, source: &str, props: &Obj, out: Sink, err: Sink) -> Result<Outcome, EngineError> {
        stack::on_big_stack(self.stack_size, || self.start(source, props, out, err)?.drive_here())
    }

    /// An interactive session (Java `Engine.Session`): one persistent interpreter whose globals,
    /// functions and imports accumulate across snippets; each snippet is its own root fiber.
    ///
    /// Importing a module again under the alias it is bound to loads its current source, with
    /// empty module globals, and the modules of the session that import it use the new one from
    /// then on (spec v0.47.0); the modules it imports are loaded again only when nothing else in
    /// the session still uses them.
    ///
    /// A property holding Infinity or NaN is refused (spec v0.36.0): every evaluation of such a
    /// session fails with that error, where Java's constructor throws it.
    pub fn session(&self, props: &Obj, out: Sink, err: Sink) -> Session {
        let (config, builtins) = (self.config(), self.builtins(None));
        let (props, refused) = match builtin_props(props, &self.args) {
            Ok(props) => (props, None),
            Err(e) => (Obj::new(), Some(e)),
        };
        let interp = Interp::new(config, builtins, props, Sinks { out, err });
        Session { engine: self.clone(), interp, latch: AbortHandle::new(), refused }
    }

    /// Java `Engine.refuseAtLoad` — the load-time rejection (spec v0.14.0, v0.37.0): a script
    /// that names any blocked construct, dead branches included, or breaks a load-time rule does
    /// not run at all — the first violation in document order, at its position (no source id).
    fn load_gate(&self, program: &crate::ast::Program) -> Result<(), TeeError> {
        match crate::parser::load_checks::first_violation_with(program, &self.hidden, &self.ignored) {
            Some(refused) => Err(refused),
            None => Ok(()),
        }
    }

    fn config(&self) -> Config {
        Config {
            externals: self.externals.clone(),
            hidden: self.hidden.clone(),
            ignored: self.ignored.clone(),
            max_iterations: self.loop_limit,
            loop_limit_warns: self.loop_limit_warns,
            max_call_depth: self.max_call_depth,
            failure_reporter: self.failure_reporter.clone(),
            thread_observer: self.thread_observer.clone(),
            builtins_get_live: !self.overrides.is_empty() && !self.builtins_leave_arguments,
            shared_copies: crate::value::shared_copies(),
        }
    }

    /// One run's (or session's) catalog with the engine's overrides applied.
    fn builtins(&self, abort: Option<AbortHandle>) -> Arc<Builtins> {
        let mut b = Builtins::standard(BuiltinsConfig {
            platform: Arc::clone(&self.platform),
            task_runner: Arc::clone(&self.task_runner),
            clock: Arc::clone(&self.clock),
            run_id: None,
            file_lines_load_limit: self.file_lines_load_limit,
            file_lines_max_line: self.file_lines_max_line,
            abort,
        });
        for (name, o) in &self.overrides {
            match o {
                BuiltinOverride::Sync(kind, f) => b.register(name, *kind, host_builtin(name, f)),
                BuiltinOverride::Async(f) => b.register_async(name, Arc::clone(f)),
            }
        }
        Arc::new(b)
    }
}

/// Java `addRawBuiltin`'s wrapper around a host builtin: its panic is a runtime error (Java: a
/// `RuntimeException`'s message), its value is adopted ([`crate::builtin::host_result`]).
fn host_builtin(name: &str, f: &BuiltinFn) -> BuiltinFn {
    let (name, f) = (name.to_string(), Arc::clone(f));
    Arc::new(move |args: Vec<Value>| {
        #[cfg(not(target_arch = "wasm32"))]
        let r = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(args))) {
            Ok(r) => r,
            Err(panic) => Err(TeeError::new(self::core::panic_message(panic.as_ref()))),
        };
        #[cfg(target_arch = "wasm32")]
        let r = f(args);
        crate::builtin::host_result(&name, r?)
    })
}

/// Drive a started run to completion on this thread (native: block between steps; wasm32: poll —
/// a run that waits for the host cannot complete synchronously there and is aborted).
fn drive_here(exec: Execution) -> Result<Outcome, EngineError> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        exec.drive_here()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let mut exec = exec;
        loop {
            match exec.poll() {
                Step::Done => return exec.finish(),
                Step::Sleep(_) => {}
                Step::WaitHost => exec.abort_handle().abort(),
            }
        }
    }
}

/// What the root fiber leaves: the echo value (sessions), or the run's unwinding signal.
type RootSlot = Arc<Mutex<Option<R<Option<Value>>>>>;

/// A started run (see [`Engine::start`]).
///
/// A host that drives it itself polls until [`Step::Done`]:
///
/// ```
/// use propertee_core::coop::Step;
/// use propertee_core::{Engine, Obj, Value};
/// use std::time::Duration;
///
/// let src = "total = 0\nloop i in [1..500] do\n    total = total + i\nend\nreturn total";
/// let mut exec =
///     Engine::new().start(src, &Obj::new(), Box::new(|_| {}), Box::new(|_| {})).unwrap();
/// exec.set_stack_budget(1 << 20); // polls run on this thread: bound the stack they may use
/// exec.set_poll_budget(100); // return after about 100 statements or loop iterations
/// let mut polls = 0;
/// loop {
///     polls += 1;
///     match exec.poll() {
///         Step::Done => break,
///         Step::Sleep(ms) => std::thread::sleep(Duration::from_millis(ms)), // 0: poll again
///         Step::WaitHost => std::thread::sleep(Duration::from_millis(1)), // host work pending
///     }
/// }
/// assert!(polls > 5);
/// let outcome = exec.finish().unwrap();
/// assert!(matches!(outcome.return_value, Value::Int(125250)));
/// ```
pub struct Execution {
    run: Run,
    interp: Arc<Interp>,
    slot: RootSlot,
    /// [`Execution::set_stack_budget`].
    stack_budget: usize,
    /// The engine's [`Engine::set_stack_size`]: [`Execution::block_on`]'s dedicated thread.
    ///
    // wasm32 has none of the native-only entry points: there their links go to their types.
    #[cfg_attr(target_arch = "wasm32", doc = "[`Execution::block_on`]: Execution")]
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    stack_size: usize,
}

impl Execution {
    /// Spawn the root fiber of a run (`snippet`: Java `runSnippet`, else `run`).
    fn spawn(mut run: Run, interp: Arc<Interp>, program: crate::ast::Program, snippet: bool, stack_size: usize) -> Execution {
        let slot: RootSlot = Arc::new(Mutex::new(None));
        // a handler outcome nobody took (a failed snippet dropped unfinished) is not this run's
        drop(interp.take_handled());
        let (i, s) = (Arc::clone(&interp), Arc::clone(&slot));
        let entry: Arc<str> = Arc::from(program.file.id.as_str());
        run.spawn_root(if snippet { "repl" } else { "main" }, move |coop| {
            Box::pin(async move {
                let mut cx = ExecContext::root(coop, &i.store, entry);
                let r = if snippet {
                    let r = i.exec_snippet(&mut cx, &program.stmts).await;
                    i.debug.clear_entry_pause();
                    r
                } else {
                    i.exec_program(&mut cx, &program.stmts).await.map(|()| None)
                };
                *lock(&s) = Some(r);
            })
        });
        Execution { run, interp, slot, stack_budget: DEFAULT_POLL_STACK_BUDGET, stack_size }
    }

    /// Advance the run on this thread (never blocks). Natively only a stack budget
    /// ([`Execution::set_stack_budget`]) guards this thread's stack: without one, a deep recursion
    /// can overflow it and abort the process (see the module docs).
    pub fn poll(&mut self) -> Step {
        let _budget = stack::Budget::enter(self.stack_budget);
        self.run.poll()
    }

    /// Bound the stack the run may use below the point where it is polled (or driven by
    /// [`Execution::block_on`]): a user-function call made once the stack has grown more than
    /// `bytes` below that point fails at its call site with the positioned runtime error
    /// `Function calls exceeded maximum depth (N). Check for a function that calls itself without
    /// end.` (N = the depth reached) instead of
    /// overflowing the thread's stack. `0` = no budget, only the depth count
    /// ([`Engine::set_max_call_depth`]) guards. Default [`DEFAULT_POLL_STACK_BUDGET`]: 0
    /// natively, on wasm32 a measured share of the JS engine's stack.
    ///
    /// An embedder that polls from its own thread natively must set one, or a deep recursion can
    /// overflow that thread and abort the process: the stack the thread has left where it polls,
    /// minus a reserve for the deepest call level's own nesting, builtins and a debugger
    /// evaluating code on top of the paused frame — 2 MiB in debug builds, 512 KiB in release
    /// builds (measured, see the module docs): e.g. 6 MiB on an 8 MiB thread. The check runs at
    /// every user-function call. Natively the blocking entry points ([`Engine::run`],
    /// [`Engine::execute`], [`Execution::block_on`], [`Session::eval`]) have their own guard, the
    /// dedicated thread's; on wasm32 [`Engine::run`] polls its run, with the default budget.
    ///
    // wasm32 has none of the native-only entry points: there their links go to their types.
    #[cfg_attr(target_arch = "wasm32", doc = "[`Execution::block_on`]: Execution")]
    #[cfg_attr(target_arch = "wasm32", doc = "[`Engine::execute`]: Engine")]
    #[cfg_attr(target_arch = "wasm32", doc = "[`Session::eval`]: Session")]
    pub fn set_stack_budget(&mut self, bytes: usize) {
        self.stack_budget = bytes;
    }

    /// Cancel the run from any thread (Java `Coop.abort`): it ends with [`EngineError::Aborted`].
    pub fn abort_handle(&self) -> AbortHandle {
        self.run.abort_handle()
    }

    /// Stop or kill one `multi` worker of this run from any thread (spec v0.39.0):
    /// [`ThreadStopHandle`].
    pub fn thread_stop_handle(&self) -> ThreadStopHandle {
        ThreadStopHandle { interp: Arc::downgrade(&self.interp), baton: self.run.baton_handle() }
    }

    /// Bound the work of one [`Execution::poll`]: after about `steps` statements or loop
    /// iterations it returns `Step::Sleep(0)` ("poll again"), so an event loop stays responsive
    /// and can deliver an abort during a long computation. `0` (the default) = unlimited. The
    /// pauses never change the order in which the program's threads run
    /// ([`crate::coop::Run::set_poll_budget`]).
    pub fn set_poll_budget(&mut self, steps: u32) {
        self.run.set_poll_budget(steps);
    }

    /// The run's outcome; call after [`Execution::poll`] returned [`Step::Done`] (an unfinished
    /// run is aborted — its running `SHELL` tasks are killed — dropped, and reported as aborted).
    pub fn finish(self) -> Result<Outcome, EngineError> {
        let interp = Arc::clone(&self.interp);
        self.root_result()?;
        let (has_explicit_return, return_value) = interp.outcome();
        // the run is over and its interpreter is not reused: take the final globals
        let globals = std::mem::take(&mut lock(&interp.store).root);
        Ok(Outcome { has_explicit_return, return_value, globals })
    }

    /// Drop the run (its fibers, and so the root context's globals write-back) and report how the
    /// root fiber ended.
    fn root_result(self) -> Result<Option<Value>, EngineError> {
        drop(self.run);
        let r = lock(&self.slot).take();
        match r {
            Some(Ok(echo)) => Ok(echo),
            Some(Err(Flow::Error(e))) => Err(match self.interp.take_handled() {
                Some(handler) => EngineError::Handled { error: *e, handler },
                None => EngineError::Runtime(*e),
            }),
            Some(Err(Flow::DebugQuit)) => Err(EngineError::DebugQuit),
            // control flow never escapes the root (caught there)
            Some(Err(Flow::Return(_) | Flow::Break | Flow::Continue)) => Ok(None),
            // aborted, or dropped before the root fiber finished; the main thread is never
            // stopped (STOP_THREAD names workers only)
            Some(Err(Flow::Abort | Flow::ThreadStop(_))) | None => Err(EngineError::Aborted),
        }
    }

    /// Drive to completion, then [`Execution::finish`]. The run executes on a dedicated thread with
    /// the engine's stack ([`Engine::set_stack_size`]) and its stack guard, as [`Engine::execute`]
    /// does, whatever thread calls this; this thread waits. A stack budget, if one is set, applies
    /// there too (the stricter limit wins).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn block_on(self) -> Result<Outcome, EngineError> {
        let stack_size = self.stack_size;
        stack::on_big_stack(stack_size, move || self.drive_here())
    }

    /// [`Execution::block_on`] on this thread (already a dedicated one).
    #[cfg(not(target_arch = "wasm32"))]
    fn drive_here(mut self) -> Result<Outcome, EngineError> {
        {
            let _budget = stack::Budget::enter(self.stack_budget);
            self.run.block_on();
        }
        self.finish()
    }
}

/// An interactive session (see [`Engine::session`]).
pub struct Session {
    engine: Engine,
    interp: Arc<Interp>,
    latch: AbortHandle,
    /// The properties were refused ([`Engine::session`]): what every evaluation fails with.
    refused: Option<TeeError>,
}

impl Session {
    /// Evaluate one snippet. `Ok(Some(v))` = the value to echo (a trailing bare expression's, or
    /// a top-level `return`'s); `Ok(None)` = nothing to echo. Runtime errors leave the session
    /// usable (statements that ran keep their effects).
    ///
    /// ```
    /// use propertee_core::{Engine, Obj, Value};
    ///
    /// let mut session = Engine::new().session(&Obj::new(), Box::new(|_| {}), Box::new(|_| {}));
    /// assert!(session.eval("x = 20").unwrap().is_none()); // nothing to echo
    /// assert!(matches!(session.eval("x + 1").unwrap(), Some(Value::Int(21))));
    /// // a runtime error: the statements that ran keep their effects, the session stays usable
    /// assert!(session.eval("y = 1\nx = x / 0").is_err());
    /// assert!(matches!(session.eval("x + y").unwrap(), Some(Value::Int(21))));
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    pub fn eval(&mut self, source: &str) -> Result<Option<Value>, EngineError> {
        self.eval_with(source, false)
    }

    /// [`Session::eval`] with an optional entry pause (0.31.0): with a debug handler attached,
    /// stop before the snippet's first root statement.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn eval_with(&mut self, source: &str, pause_at_entry: bool) -> Result<Option<Value>, EngineError> {
        self.eval_snippet(Snippet::Source(source), pause_at_entry)
    }

    /// Parse a snippet exactly as [`Session::eval`] does (with the engine's source id), for a host
    /// that looks at the parse first — the REPL parses each input to find where it ends, as
    /// Java's does — and then runs the tree with [`Session::eval_parsed`].
    ///
    // wasm32 has none of the native-only entry points: there their links go to their types.
    #[cfg_attr(target_arch = "wasm32", doc = "[`Session::eval`]: Session")]
    #[cfg_attr(target_arch = "wasm32", doc = "[`Session::eval_parsed`]: Session")]
    pub fn parse(&self, source: &str) -> Result<crate::ast::Program, SyntaxError> {
        crate::parser::parse(source, &self.engine.source_id)
    }

    /// [`Session::eval_with`] for a snippet parsed with [`Session::parse`], without parsing it
    /// again.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn eval_parsed(&mut self, program: crate::ast::Program, pause_at_entry: bool) -> Result<Option<Value>, EngineError> {
        self.eval_snippet(Snippet::Parsed(program), pause_at_entry)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn eval_snippet(&mut self, snippet: Snippet<'_>, pause_at_entry: bool) -> Result<Option<Value>, EngineError> {
        let stack_size = self.engine.stack_size;
        stack::on_big_stack(stack_size, || {
            let mut e = self.start_snippet(snippet, pause_at_entry)?;
            e.exec.run.block_on();
            e.finish()
        })
    }

    /// Start a snippet without driving it (wasm / poll-driven hosts). Only one snippet runs at a
    /// time; the session's state returns to it when the [`SessionEval`] finishes. Its polls run the
    /// snippet on the polling thread: natively give it a stack budget
    /// ([`SessionEval::set_stack_budget`], see the module docs), or a deep recursion can overflow
    /// that thread's stack and abort the process; [`Session::eval`] needs none.
    ///
    // wasm32 has none of the native-only entry points: there their links go to their types.
    #[cfg_attr(target_arch = "wasm32", doc = "[`Session::eval`]: Session")]
    pub fn start_eval(&mut self, source: &str, pause_at_entry: bool) -> Result<SessionEval, EngineError> {
        self.start_snippet(Snippet::Source(source), pause_at_entry)
    }

    fn start_snippet(&mut self, snippet: Snippet<'_>, pause_at_entry: bool) -> Result<SessionEval, EngineError> {
        if let Some(e) = &self.refused {
            return Err(EngineError::Runtime(e.clone()));
        }
        if self.interp.busy.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Err(EngineError::Runtime(TeeError::new("Another snippet of this session is still running")));
        }
        let busy = Busy(Arc::clone(&self.interp));
        crate::coop::prewarm_helpers();
        let program = match snippet {
            Snippet::Source(source) => crate::parser::parse(source, &self.engine.source_id)?,
            Snippet::Parsed(program) => program,
        };
        self.engine.load_gate(&program)?;
        self.interp.resolve_modules(&program, self.engine.module_resolver.as_ref())?;
        let run = Run::with_abort(Arc::clone(&self.engine.clock), self.latch.clone());
        self.interp.builtins.set_abort_handle(Some(run.abort_handle()));
        self.interp.debug.reset_for_run(pause_at_entry);
        self.interp.reset_return();
        let exec = Execution::spawn(run, Arc::clone(&self.interp), program, true, self.engine.stack_size);
        Ok(SessionEval { exec, _busy: busy })
    }

    /// The session's globals between snippets (read/inject): a shallow copy of the map whose
    /// values alias the session's live containers, as Java's live map does — a write into one
    /// changes the session (adding a key to the copy does not; [`Session::set_global`] does). A
    /// host that wants a copy apart from the session calls [`Obj::deep_copy`] (or
    /// [`Value::deep_copy`] on one value). The echo of a trailing expression is live too; a
    /// top-level `return`'s is materialized (see [`crate::value`] on aliasing).
    pub fn globals(&self) -> Obj {
        let globals = lock(&self.interp.store).root.clone();
        if globals.values().any(Value::is_container) {
            self.interp.note_host_holds();
        }
        globals
    }

    /// What the last snippet left for its host, as [`Outcome::result`] gives it for a whole run
    /// (Java `Engine.Session.result()`, 0.58.0 — `--show-result` in the REPL and under `--dap`):
    /// the snippet's top-level `return` value, else the session's `result` global (materialized),
    /// else `{}`. A `return` is the snippet's own: one an earlier snippet hit does not count, and
    /// a snippet that failed returned nothing. Not the value [`Session::eval`] gives to echo,
    /// which is also a trailing bare expression's. `Err` is a `result` global that cannot be read
    /// (a `FILE_LINES` array whose file is gone).
    ///
    /// ```
    /// use propertee_core::{Engine, Obj, Value};
    ///
    /// let mut session = Engine::new().session(&Obj::new(), Box::new(|_| {}), Box::new(|_| {}));
    /// session.eval("x = 5\nx").unwrap(); // echoed, but no result
    /// assert!(matches!(session.result(), Ok(Value::Object(ref o)) if o.is_empty()));
    /// session.eval("return 7").unwrap();
    /// assert!(matches!(session.result(), Ok(Value::Int(7))));
    /// session.eval("result = 2").unwrap(); // the earlier return is not this snippet's
    /// assert!(matches!(session.result(), Ok(Value::Int(2))));
    /// ```
    ///
    // wasm32 has none of the native-only entry points: there the link goes to the type.
    #[cfg_attr(target_arch = "wasm32", doc = "[`Session::eval`]: Session")]
    pub fn result(&self) -> Result<Value, TeeError> {
        let (has_explicit_return, return_value) = self.interp.outcome();
        if has_explicit_return {
            return Ok(return_value);
        }
        // read outside the store's lock: a FILE_LINES array reads its file
        let result = lock(&self.interp.store).root.get("result").cloned();
        match result {
            Some(v) => v.materialize(),
            None => Ok(Value::empty_object()),
        }
    }

    /// Replace/inject a global between snippets. The value is stored as it is: the host keeps an
    /// alias of its containers (deep-copy it to keep it apart).
    pub fn set_global(&mut self, name: &str, value: Value) {
        if value.is_container() {
            self.interp.note_host_holds();
        }
        context::put(&mut lock(&self.interp.store).root, name, value);
    }

    /// Attach (or detach) a debugger: `debug` statements, line breakpoints and stepping become
    /// active on the main thread and `multi` workers (never monitor iterations).
    pub fn set_debug_handler(&mut self, handler: Option<Box<dyn DebugHandler>>) -> &mut Self {
        if handler.is_some() {
            self.interp.note_host_holds(); // the scopes it is shown are live
        }
        self.interp.debug.set_handler(handler);
        self
    }

    /// Live, mutable 1-based line breakpoints of the entry source/snippets.
    pub fn debug_breakpoints(&self) -> Breakpoints {
        self.interp.debug.breakpoints()
    }

    /// Live breakpoints of one imported source id.
    pub fn debug_breakpoints_for(&self, source_id: &str) -> Breakpoints {
        self.interp.debug.breakpoints_for(source_id)
    }

    /// The session's abort latch: a triggered latch aborts the running snippet and every later
    /// one (Java `Coop.abort`). A debugger quit does not latch.
    pub fn abort_handle(&self) -> AbortHandle {
        self.latch.clone()
    }
}

/// A snippet to start: its source, or its tree from [`Session::parse`].
enum Snippet<'a> {
    Source(&'a str),
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // only `Session::eval_parsed` (native)
    Parsed(crate::ast::Program),
}

/// A started snippet (see [`Session::start_eval`]). Dropping it unfinished aborts and drops the
/// snippet's run (its running `SHELL` tasks are killed; statements that ran keep their effects);
/// the session stays usable.
pub struct SessionEval {
    exec: Execution,
    /// Released after `exec` (fields drop in order): the run's globals are back by then.
    _busy: Busy,
}

/// Marks a session's snippet as running (one at a time: they share the session's globals).
struct Busy(Arc<Interp>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

impl SessionEval {
    /// Advance the snippet on this thread (never blocks; see [`Execution::poll`]: natively only a
    /// stack budget guards this thread's stack).
    pub fn poll(&mut self) -> Step {
        self.exec.poll()
    }

    /// Aborts this snippet only (the session stays usable; see [`Session::abort_handle`] for
    /// the latching abort).
    pub fn abort_handle(&self) -> AbortHandle {
        self.exec.abort_handle()
    }

    /// Stop or kill one `multi` worker of this snippet from any thread (spec v0.39.0):
    /// [`ThreadStopHandle`].
    pub fn thread_stop_handle(&self) -> ThreadStopHandle {
        self.exec.thread_stop_handle()
    }

    /// See [`Execution::set_poll_budget`].
    pub fn set_poll_budget(&mut self, steps: u32) {
        self.exec.set_poll_budget(steps);
    }

    /// See [`Execution::set_stack_budget`].
    pub fn set_stack_budget(&mut self, bytes: usize) {
        self.exec.set_stack_budget(bytes);
    }

    /// The echo value; call after [`SessionEval::poll`] returned [`Step::Done`].
    pub fn finish(self) -> Result<Option<Value>, EngineError> {
        let SessionEval { exec, _busy } = self;
        let r = exec.root_result();
        if matches!(&r, Ok(Some(echo)) if echo.is_container()) {
            _busy.0.note_host_holds(); // the echo of `list` is the session's own array
        }
        drop(_busy);
        r
    }
}
