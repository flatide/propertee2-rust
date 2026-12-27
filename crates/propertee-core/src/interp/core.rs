//! The interpreter's shared state (Java `Interpreter`'s fields): immutable per-run configuration
//! plus the few things every fiber of a run shares — the function table, the installed modules,
//! the output sinks, the debugger, the top-level return and the globals store. Everything is
//! `Send + Sync`; locks are held only for short synchronous sections, never across an `.await`.

use super::context::{ExecContext, GlobalsStore};
use super::debugger::DebugHub;
use super::modules::{is_reserved_name, lock, ModuleInstance, ModuleTable, UserFunction};
use super::{AsyncExternalFn, ExternalFn, Sink, INTERPRETER_DISPATCHED_NAMES};
use crate::ast::{Span, Stmt};
use crate::builtin::{Builtins, Kind};
use crate::error::{HandlerOutcome, Signal, StopKind, TeeError};
use crate::value::{adopt, Adopted, Obj, Value};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI32};
use std::sync::{Arc, Mutex, Weak};

/// Everything that unwinds the tree walk.
pub(crate) type R<T> = Result<T, Flow>;

/// [`Signal`] as the tree walk carries it: the error boxed, so `Result<Value, Flow>` is 32
/// bytes instead of 56 and `Result<(), Flow>` 24. The interpreter's futures hold many such
/// temporaries, and their poll frames are the native stack a nested user call costs.
#[derive(Debug)]
pub(crate) enum Flow {
    Return(Value),
    Error(Box<TeeError>),
    Break,
    Continue,
    Abort,
    DebugQuit,
    /// Another thread ended this worker (spec v0.39.0, [`Signal::ThreadStop`]).
    ThreadStop(StopKind),
}

impl Flow {
    /// An interpreter invariant broke (never expected to surface).
    pub(crate) fn internal(what: &str) -> Flow {
        Flow::Error(Box::new(TeeError::new(format!("internal interpreter error: {what}"))))
    }
}

impl From<Signal> for Flow {
    fn from(s: Signal) -> Flow {
        match s {
            Signal::Error(e) => Flow::Error(Box::new(e)),
            Signal::Return(v) => Flow::Return(v),
            Signal::Break => Flow::Break,
            Signal::Continue => Flow::Continue,
            Signal::Abort => Flow::Abort,
            Signal::DebugQuit => Flow::DebugQuit,
            Signal::ThreadStop(kind) => Flow::ThreadStop(kind),
        }
    }
}

impl From<TeeError> for Flow {
    fn from(e: TeeError) -> Flow {
        Flow::Error(Box::new(e))
    }
}

impl From<Flow> for Signal {
    fn from(f: Flow) -> Signal {
        match f {
            Flow::Error(e) => Signal::Error(*e),
            Flow::Return(v) => Signal::Return(v),
            Flow::Break => Signal::Break,
            Flow::Continue => Signal::Continue,
            Flow::Abort => Signal::Abort,
            Flow::DebugQuit => Signal::DebugQuit,
            Flow::ThreadStop(kind) => Signal::ThreadStop(kind),
        }
    }
}

/// A boxed, sendable interpreter future (recursion points).
pub(crate) type BoxFut<'a, T> = Pin<Box<dyn Future<Output = R<T>> + Send + 'a>>;

/// A host function (Java `ExternalFunction`): blocking (runs off the baton), pure (on the
/// baton), or completed by the host asynchronously.
#[derive(Clone)]
pub(crate) enum External {
    Blocking(ExternalFn),
    Pure(ExternalFn),
    Future(AsyncExternalFn),
}

/// The immutable configuration of one interpreter (one run or one session).
#[derive(Clone)]
pub(crate) struct Config {
    pub(crate) externals: HashMap<String, External>,
    pub(crate) hidden: HashSet<String>,
    pub(crate) ignored: HashSet<String>,
    /// Java `maxIterations`.
    pub(crate) max_iterations: u32,
    /// Java `loopLimitWarns`.
    pub(crate) loop_limit_warns: bool,
    /// The user-function call depth guard (Java has none: it dies with a StackOverflowError).
    pub(crate) max_call_depth: u32,
    /// Java `failureReporter`: where a failure is reported before the `onerror` handler runs
    /// (`None`: the error sink).
    pub(crate) failure_reporter: Option<super::FailureReporter>,
    /// Java `threadObserver`: who is told of the workers and of every `PROGRESS`.
    pub(crate) thread_observer: Option<std::sync::Arc<dyn super::ThreadObserver>>,
    /// The host registered builtins, which get live containers and may keep or change them.
    pub(crate) builtins_get_live: bool,
    /// [`crate::value::shared_copies`] before this interpreter had a value, its properties included.
    pub(crate) shared_copies: u64,
}

/// The two output channels (Java `out` / `err`).
pub(crate) struct Sinks {
    pub(crate) out: Sink,
    pub(crate) err: Sink,
}

/// Java `Interpreter` (shared part). One per run (`Engine`) or per session.
pub(crate) struct Interp {
    me: Weak<Interp>,
    pub(crate) cfg: Config,
    pub(crate) builtins: Arc<Builtins>,
    /// Java `builtinProps`: host properties, `_PROPS`, `_ARGS` (read-only to scripts).
    pub(crate) props: Obj,
    /// Whether a call to a reserved (ALL-CAPS) name can be evaluated without suspending:
    /// interpreter-dispatched names, externals and catalog builtins by kind, ignored names.
    sync_names: HashMap<String, bool>,
    /// Entry functions (module functions live in their [`ModuleInstance`]).
    functions: Mutex<HashMap<String, Arc<UserFunction>>>,
    pub(crate) modules: Mutex<ModuleTable>,
    sinks: Mutex<Sinks>,
    pub(crate) debug: DebugHub,
    /// Java `hasExplicitReturn` / `returnValue`.
    outcome: Mutex<(bool, Value)>,
    /// How the `onerror` handler of the run (or snippet) that just failed ended (Java
    /// `TeeError.handler()`), until the host takes it with the error.
    handled: Mutex<Option<HandlerOutcome>>,
    /// The globals between runs/snippets (the root fiber owns them during a run).
    pub(crate) store: Arc<Mutex<GlobalsStore>>,
    /// A session snippet is running (see `Session::start_eval`).
    pub(crate) busy: AtomicBool,
    /// Java `workerIdSeq` (0 is the main thread).
    pub(crate) worker_seq: AtomicI32,
    /// Java `liveSlots` (spec v0.39.0): the `multi` workers that have not ended, by thread id, for
    /// a host's stop. Weak: a run dropped half-way leaves no cycle behind.
    pub(crate) live_workers: Mutex<HashMap<i32, (Weak<super::multi::MultiRun>, usize)>>,
    /// The host may hold containers of the script ([`Interp::note_host_holds`]). Never false again.
    pub(crate) host_holds: AtomicBool,
}

impl Interp {
    pub(crate) fn new(cfg: Config, builtins: Arc<Builtins>, props: Obj, sinks: Sinks) -> Arc<Interp> {
        let sync_names = sync_names(&cfg, &builtins);
        let host_holds = cfg.builtins_get_live;
        Arc::new_cyclic(|me| Interp {
            me: me.clone(),
            cfg,
            builtins,
            props,
            sync_names,
            functions: Mutex::new(HashMap::new()),
            modules: Mutex::new(ModuleTable::default()),
            sinks: Mutex::new(sinks),
            debug: DebugHub::new(),
            outcome: Mutex::new((false, Value::empty_object())),
            handled: Mutex::new(None),
            store: Arc::new(Mutex::new(GlobalsStore::default())),
            busy: AtomicBool::new(false),
            worker_seq: AtomicI32::new(0),
            live_workers: Mutex::new(HashMap::new()),
            host_holds: AtomicBool::new(host_holds),
        })
    }

    /// This interpreter as an `Arc` (for futures that must own it, e.g. `multi` workers).
    pub(crate) fn arc(&self) -> Option<Arc<Interp>> {
        self.me.upgrade()
    }

    // ---- output ----------------------------------------------------------------------------

    /// One line on the out sink (PRINT).
    pub(crate) fn out_line(&self, line: &str) {
        (lock(&self.sinks).out)(line);
    }

    /// One line on the err sink (`[THREAD ERROR]`, `[MONITOR ERROR]`, loop-limit warnings).
    pub(crate) fn err_line(&self, line: &str) {
        (lock(&self.sinks).err)(line);
    }

    // ---- functions ---------------------------------------------------------------------------

    /// The function `name` as seen from the current module (Java `invokeNamed`'s lookup).
    pub(crate) fn function(&self, cx: &ExecContext, name: &str) -> Option<Arc<UserFunction>> {
        match cx.module_instance() {
            None => lock(&self.functions).get(name).cloned(),
            Some(m) => m.function(name),
        }
    }

    /// Java `defineFunction`'s store: entry or current-module table.
    pub(crate) fn define_function(&self, module: Option<&Arc<ModuleInstance>>, f: UserFunction) {
        match module {
            None => {
                lock(&self.functions).insert(f.name.clone(), Arc::new(f));
            }
            Some(m) => m.define(f),
        }
    }

    // ---- results -----------------------------------------------------------------------------

    /// A top-level `return` (Java `hasExplicitReturn = true; returnValue = ...`).
    pub(crate) fn set_return(&self, value: Value) {
        *lock(&self.outcome) = (true, value);
    }

    pub(crate) fn outcome(&self) -> (bool, Value) {
        lock(&self.outcome).clone()
    }

    /// A session's snippet starts (Java `runSnippet`, 0.58.0): a top-level `return` is the
    /// snippet's own, and one an earlier snippet hit says nothing about how this one ends.
    pub(crate) fn reset_return(&self) {
        *lock(&self.outcome) = (false, Value::empty_object());
    }

    /// Java `TeeError.handled(outcome)`: how the `onerror` handler ended.
    pub(crate) fn set_handled(&self, outcome: HandlerOutcome) {
        *lock(&self.handled) = Some(outcome);
    }

    /// The failed run's handler outcome, once (`None`: no handler ran).
    pub(crate) fn take_handled(&self) -> Option<HandlerOutcome> {
        lock(&self.handled).take()
    }

    // ---- errors ------------------------------------------------------------------------------

    /// Java `requireKeyword`: a hidden keyword is a runtime error at its token (a backstop: the
    /// load-time gate rejects such scripts; debugger `eval` text reaches it).
    pub(crate) fn require_keyword(&self, cx: &ExecContext, keyword: &str, at: &Span) -> R<()> {
        if self.cfg.hidden.contains(keyword) {
            return Err(cx.err(format!("'{keyword}' is not available in this environment"), at));
        }
        Ok(())
    }

    /// Java `loopLimitExceeded`: warn and stop (warn mode), else fail at the loop.
    pub(crate) fn loop_limit_exceeded(&self, cx: &ExecContext, s: &Stmt) -> R<bool> {
        let max = self.cfg.max_iterations;
        if self.cfg.loop_limit_warns {
            self.err_line(&format!("Warning: Loop exceeded maximum iterations ({max}), stopping loop"));
            return Ok(true);
        }
        // every loop suggests the same form (spec v0.35.0)
        Err(cx.err(
            format!("Loop exceeded maximum iterations ({max}). Use 'loop ... infinite do' if you need unlimited iterations."),
            &s.span,
        ))
    }

    /// Can a call to `name` (no module alias) complete without suspending? Only reserved names
    /// qualify: a mixed/lower-case name may be a user function, which always runs async.
    pub(crate) fn call_is_sync(&self, name: &str) -> bool {
        if !is_reserved_name(name) {
            return self.cfg.ignored.contains(name);
        }
        self.sync_names.get(name).copied().unwrap_or(true)
    }
}

/// The sync/async classification of every reserved name a call can reach (in Java's dispatch
/// order: ignored → interpreter-dispatched → externals → catalog builtins → unknown).
fn sync_names(cfg: &Config, builtins: &Builtins) -> HashMap<String, bool> {
    let mut m = HashMap::new();
    for name in builtins.names() {
        let sync = matches!(builtins.kind_of(&name), Some(Kind::Pure | Kind::Output));
        m.insert(name, sync);
    }
    for (name, ext) in &cfg.externals {
        m.insert(name.clone(), matches!(ext, External::Pure(_)));
    }
    for name in INTERPRETER_DISPATCHED_NAMES {
        m.insert(name.to_string(), name != "SLEEP");
    }
    for name in &cfg.ignored {
        m.insert(name.clone(), true);
    }
    m
}

/// Java `Interpreter`'s constructor + `setArgs`: deep copies of the host properties (the host's
/// values are never shared with the run), `_PROPS` (all inputs as one object, copied again)
/// unless supplied, `_ARGS` unless supplied. The properties are read-only to scripts, but they
/// are live objects: a value a script gets from one (`return ::cfg` in a `multi` worker) is the
/// property itself, as in Java. A property holding Infinity or NaN is refused (spec v0.36.0),
/// and an integer outside the integer range comes in as a decimal ([`adopt`]). A host value that
/// contains itself cannot be copied and is shared instead (Java overflows its stack).
pub(crate) fn builtin_props(props: &Obj, args: &[String]) -> Result<Obj, TeeError> {
    let copy = |k: &str, v: &Value| match adopt(v.clone(), k) {
        Ok(Adopted::Value(copy)) => Ok(copy),
        Ok(Adopted::NonFinite(message)) => Err(TeeError::new(message)),
        Err(_) => Ok(v.clone()),
    };
    let mut bp = Obj::with_capacity(props.len() + 2);
    for (k, v) in props.iter() {
        bp.insert(Arc::clone(k), copy(k, v)?);
    }
    if !bp.contains_key("_PROPS") {
        let mut all = Obj::with_capacity(props.len());
        for (k, v) in props.iter() {
            all.insert(Arc::clone(k), copy(k, v)?);
        }
        bp.insert("_PROPS", Value::object(all));
    }
    if !bp.contains_key("_ARGS") {
        bp.insert("_ARGS", Value::array(args.iter().map(|a| Value::from(a.as_str())).collect()));
    }
    Ok(bp)
}

/// A host panic's message (Java: `e.getMessage()`, else the exception's simple class name).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = panic.downcast_ref::<&str>() {
        return (*s).to_string();
    }
    if let Some(s) = panic.downcast_ref::<String>() {
        return s.clone();
    }
    "panic".to_string()
}
