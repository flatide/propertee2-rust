//! Per-fiber execution state (Java `interp/ExecContext`, design §5).
//!
//! Java carries the context in a `ScopedValue`; here every fiber future OWNS its context and
//! passes it down explicitly as `&mut ExecContext`, so concurrent `multi` workers can never see
//! each other's scopes.
//!
//! - `Normal` — the main program / a plain function call: the globals view is the live globals
//!   (owned by the ROOT fiber for the duration of a run, written back to the interpreter's store
//!   when the context is dropped — on every exit path, including aborts and debugger quits).
//! - `Worker` — a `multi` thread body: the globals view is a read-only snapshot taken at `multi`
//!   entry; `::`-writes are an error (purity); plain variables are local.
//! - `Monitor` — one watchdog iteration (spec v0.16.0): same purity as `Worker`.
//!
//! A scope is a map from names to values (an [`Obj`]); the values are the live ones (containers
//! are shared handles, see [`crate::value`]). A `multi` snapshot is a deep copy of the globals
//! made once per `multi` (Java `Values.deepCopy`), behind an `Arc` that every worker and the
//! monitor of that `multi` share, read-only.
//!
//! Module calls (Java `forModule`) do not create a new context: they swap in fresh frames and
//! switch the globals view to the module's own globals, keeping the setup builders, the call
//! stack and the scheduler/debugger state (see `Interp::call_user`).

use super::loops::LiveLoop;
use super::modules::ModuleInstance;
use super::multi::{MultiBuilder, MultiRun, WorkerSlot};
use super::DebugCallSite;
use crate::ast::Span;
use crate::builtin::ShellObserver;
use crate::coop::CoopHandle;
use super::core::Flow;
use crate::error::TeeError;
use crate::value::{Obj, Value};
use std::sync::{Arc, Mutex, PoisonError};

/// Java `ExecContext.Mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Normal,
    Worker,
    Monitor,
}

/// The globals a run leaves behind: the entry globals and those of every module instance of the
/// run (Java: `Interpreter.globals` + `modulesByIdentity` with each `ModuleInstance.globals`). The
/// root fiber takes them for the run and puts them back when its context is dropped.
#[derive(Default)]
pub(crate) struct GlobalsStore {
    pub(crate) root: Obj,
    pub(crate) modules: Vec<(Arc<ModuleInstance>, Obj)>,
}

/// Every module of the run with its globals, live or snapshots (Java `moduleGlobalsViews`): those
/// the entry imports and those only other modules import (spec v0.47.0).
pub(crate) type ModuleGlobals = Vec<(Arc<ModuleInstance>, Arc<Obj>)>;

/// The current module of a context: the instance and its slot in `module_globals`.
#[derive(Clone)]
pub(crate) struct ModuleRef {
    pub(crate) instance: Arc<ModuleInstance>,
    slot: usize,
}

/// Which scope a variable lives in (Java compares the scope maps themselves): the globals view,
/// or the frame at this index of the context's frames. Within one call level — the only place
/// two of them are compared — a frame keeps its index for as long as it lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScopeId {
    Globals,
    Frame(usize),
}

/// An open `otherwise` block that may set its statement's variable (Java
/// `Interpreter.SetTracker`). It does by assigning that variable itself — in its own code, a
/// `multi` setup in it included — not in a function it calls.
pub(crate) struct SetTracker {
    pub(crate) name: String,
    /// Where the variable lives: the globals, or the function's frame.
    pub(crate) scope: ScopeId,
    /// Calls running when the block started: a call it makes is one more.
    pub(crate) calls: u32,
    pub(crate) set: bool,
}

/// Java `ExecContext` (+ the per-fiber parts of `Interpreter` state).
pub(crate) struct ExecContext {
    /// This fiber's scheduler handle (swapped for an inline handle during debugger `eval`).
    pub(crate) coop: CoopHandle,
    pub(crate) mode: Mode,
    /// 0 main, positive `multi` worker, -1 monitor.
    pub(crate) thread_id: i32,
    pub(crate) thread_name: Arc<str>,
    /// The entry globals: live (root fiber) or a snapshot (worker/monitor) — Java `rootGlobalsView`.
    pub(crate) root_globals: Arc<Obj>,
    pub(crate) module_globals: ModuleGlobals,
    /// The module whose code is executing (`None` while entry code executes).
    pub(crate) module: Option<ModuleRef>,
    /// Local call frames, innermost LAST (Java's deque head is the innermost).
    pub(crate) frames: Vec<Obj>,
    /// Active `multi` setup phases (shared across module calls, like Java `forModule`).
    pub(crate) setup_builders: Vec<MultiBuilder>,
    /// Debugger `:where`, outermost first (only maintained while a handler is attached).
    pub(crate) call_stack: Vec<DebugCallSite>,
    /// A monitored worker's SHELL observation slot (Java `shellObservation`).
    pub(crate) shell_observation: Option<Arc<dyn ShellObserver>>,
    /// Script function calls running between the start of the run and here (Java `depth`): it
    /// carries on into a module and into a `multi` worker, so no route nests deeper than the
    /// limit.
    pub(crate) call_depth: u32,
    /// Open `otherwise` blocks that may set a variable, innermost last (Java `setTrackers`).
    pub(crate) set_trackers: Vec<SetTracker>,
    /// The loops running on this fiber that go over their collection where it is, innermost last
    /// (`interp/loops.rs`; Java: each has its copy).
    pub(crate) loops: Vec<LiveLoop>,
    /// Script function calls running on this fiber, for `set_trackers` (Java `calls`).
    pub(crate) calls: u32,
    /// The run's entry source id (Java `Interpreter.entrySourceId`): errors in this source are
    /// rendered without a source id.
    pub(crate) entry_source_id: Arc<str>,
    /// A worker's place in its `multi` block (spec v0.39.0, Java `slot`): its thread function's
    /// `onstop` block and the value it returns, and the blocks the worker runs.
    pub(crate) slot: Option<WorkerSlot>,
    /// The block whose threads `STOP_THREAD`/`KILL_THREAD` name (Java `block`): a worker's own, a
    /// monitor's; `None` on the main thread.
    pub(crate) block: Option<Arc<MultiRun>>,
    /// Whose progress `PROGRESS` gives here (spec v0.45.0, Java `progressSlot`): a worker's own
    /// slot; in a monitor the slot of the thread that runs the block; `None` for the main thread,
    /// in its own code and in the monitor of a block it runs.
    pub(crate) progress_slot: Option<WorkerSlot>,
    /// Root contexts only: where the globals go back when the context is dropped.
    writeback: Option<Arc<Mutex<GlobalsStore>>>,
}

impl ExecContext {
    /// Java `ExecContext.normal(globals, moduleGlobals)`: the root fiber of a run or snippet. The
    /// globals are taken from `store` and written back to it when this context is dropped.
    pub(crate) fn root(coop: CoopHandle, store: &Arc<Mutex<GlobalsStore>>, entry_source_id: Arc<str>) -> ExecContext {
        let (root_globals, module_globals) = {
            let mut s = store.lock().unwrap_or_else(PoisonError::into_inner);
            let modules = std::mem::take(&mut s.modules).into_iter().map(|(m, g)| (m, Arc::new(g))).collect();
            (Arc::new(std::mem::take(&mut s.root)), modules)
        };
        ExecContext {
            coop,
            mode: Mode::Normal,
            thread_id: 0,
            thread_name: Arc::from("main"),
            root_globals,
            module_globals,
            module: None,
            frames: Vec::new(),
            setup_builders: Vec::new(),
            call_stack: Vec::new(),
            shell_observation: None,
            call_depth: 0,
            set_trackers: Vec::new(),
            loops: Vec::new(),
            calls: 0,
            entry_source_id,
            slot: None,
            block: None,
            progress_slot: None,
            writeback: Some(Arc::clone(store)),
        }
    }

    /// Java `ExecContext.worker(...)`: a `multi` thread body over the multi-entry snapshots.
    /// `depth`: the call depth of the `multi` block that starts this worker.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn worker(
        coop: CoopHandle,
        root_snapshot: Arc<Obj>,
        module_snapshots: ModuleGlobals,
        module: Option<Arc<ModuleInstance>>,
        thread_id: i32,
        thread_name: Arc<str>,
        shell_observation: Option<Arc<dyn ShellObserver>>,
        entry_source_id: Arc<str>,
        depth: u32,
        slot: WorkerSlot,
    ) -> ExecContext {
        let block = Some(Arc::clone(slot.block()));
        let progress_slot = Some(slot.clone());
        let mut cx = ExecContext {
            coop,
            mode: Mode::Worker,
            thread_id,
            thread_name,
            root_globals: root_snapshot,
            module_globals: module_snapshots,
            module: None,
            frames: Vec::new(),
            setup_builders: Vec::new(),
            call_stack: Vec::new(),
            shell_observation,
            call_depth: depth,
            set_trackers: Vec::new(),
            loops: Vec::new(),
            calls: 0,
            entry_source_id,
            slot: Some(slot),
            block,
            progress_slot,
            writeback: None,
        };
        cx.module = module.map(|m| cx.module_ref(m));
        cx
    }

    /// Java `ExecContext.monitor(...)`: one watchdog iteration over the multi-entry snapshots
    /// (the caller pushes the iteration's base frame). `depth`, as for a worker: the call depth
    /// of the `multi` block; `block`: that block, whose workers the monitor can stop; `owner`:
    /// the progress slot of the thread that runs the block, whose progress the monitor's
    /// `PROGRESS` gives (spec v0.45.0).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn monitor(
        coop: CoopHandle,
        root_snapshot: Arc<Obj>,
        module_snapshots: ModuleGlobals,
        module: Option<Arc<ModuleInstance>>,
        entry_source_id: Arc<str>,
        depth: u32,
        block: Arc<MultiRun>,
        owner: Option<WorkerSlot>,
    ) -> ExecContext {
        let mut cx = ExecContext {
            coop,
            mode: Mode::Monitor,
            thread_id: -1,
            thread_name: Arc::from("monitor"),
            root_globals: root_snapshot,
            module_globals: module_snapshots,
            module: None,
            frames: Vec::new(),
            setup_builders: Vec::new(),
            call_stack: Vec::new(),
            shell_observation: None,
            call_depth: depth,
            set_trackers: Vec::new(),
            loops: Vec::new(),
            calls: 0,
            entry_source_id,
            slot: None,
            block: Some(block),
            progress_slot: owner,
            writeback: None,
        };
        cx.module = module.map(|m| cx.module_ref(m));
        cx
    }

    /// The slot of `instance`'s globals (created empty if missing — Java fails with an
    /// `IllegalStateException` there, which no script can reach).
    pub(crate) fn module_ref(&mut self, instance: Arc<ModuleInstance>) -> ModuleRef {
        let slot = match self.module_globals.iter().position(|(m, _)| Arc::ptr_eq(m, &instance)) {
            Some(i) => i,
            None => {
                self.module_globals.push((Arc::clone(&instance), Arc::new(Obj::new())));
                self.module_globals.len() - 1
            }
        };
        ModuleRef { instance, slot }
    }

    /// The current module instance (`None` for entry code).
    pub(crate) fn module_instance(&self) -> Option<&Arc<ModuleInstance>> {
        self.module.as_ref().map(|m| &m.instance)
    }

    /// Java `globalsView`: the entry globals, or the current module's.
    pub(crate) fn globals_view(&self) -> &Obj {
        match &self.module {
            None => &self.root_globals,
            Some(m) => &self.module_globals[m.slot].1,
        }
    }

    /// The globals view for writing (only a root context writes: workers and the monitor read a
    /// shared snapshot, which `Arc::make_mut` would copy first).
    pub(crate) fn globals_view_mut(&mut self) -> &mut Obj {
        match &self.module {
            None => Arc::make_mut(&mut self.root_globals),
            Some(m) => Arc::make_mut(&mut self.module_globals[m.slot].1),
        }
    }

    /// Java `currentScope()`: the innermost frame inside a function, the globals view outside.
    pub(crate) fn current_scope_mut(&mut self) -> &mut Obj {
        if !self.frames.is_empty() {
            let last = self.frames.len() - 1;
            return &mut self.frames[last];
        }
        self.globals_view_mut()
    }

    /// The scope [`ExecContext::current_scope_mut`] gives, as an identity.
    pub(crate) fn current_scope_id(&self) -> ScopeId {
        match self.frames.len() {
            0 => ScopeId::Globals,
            n => ScopeId::Frame(n - 1),
        }
    }

    /// Java `noteSet`: mark the open `otherwise` blocks this assignment sets — the same
    /// variable, assigned by the block itself, not by a call it made.
    #[inline]
    pub(crate) fn note_set(&mut self, name: &str, scope: ScopeId) {
        if self.set_trackers.is_empty() {
            return;
        }
        let calls = self.calls;
        for t in &mut self.set_trackers {
            if t.calls == calls && t.scope == scope && t.name == name {
                t.set = true;
            }
        }
    }

    /// Java `Interpreter.err(message, ctx)`: a positioned error whose source id is omitted for
    /// the entry source (v1-compatible rendering) and kept for imported sources.
    pub(crate) fn err(&self, message: impl Into<String>, span: &Span) -> Flow {
        Flow::Error(Box::new(self.error(message, span)))
    }

    pub(crate) fn error(&self, message: impl Into<String>, span: &Span) -> TeeError {
        TeeError::at_source(message, self.source_of(span), pos(span.line), pos(span.col))
    }

    /// The source id an error at `span` carries: none for the entry source.
    fn source_of(&self, span: &Span) -> Option<String> {
        let id = span.source_id();
        if id == &*self.entry_source_id {
            None
        } else {
            Some(id.to_string())
        }
    }

    /// Java `Interpreter.at(e, ctx)`: an error that has no position gets `span`'s (spec v0.37.0:
    /// every runtime error has one — a built-in's is its call's); anything else passes as it is.
    pub(crate) fn at(&self, flow: Flow, span: &Span) -> Flow {
        match flow {
            Flow::Error(e) if !e.has_position() => {
                Flow::Error(Box::new(e.with_source_position(self.source_of(span), pos(span.line), pos(span.col))))
            }
            other => other,
        }
    }
}

impl Drop for ExecContext {
    /// A root context hands the live globals back to the interpreter's store on every exit path
    /// (normal end, error, abort, debugger quit, or the run being dropped mid-way), so a session
    /// keeps the effects of the statements that ran.
    fn drop(&mut self) {
        if let Some(store) = self.writeback.take() {
            let owned = |g: Arc<Obj>| Arc::try_unwrap(g).unwrap_or_else(|shared| (*shared).clone());
            let mut s = store.lock().unwrap_or_else(PoisonError::into_inner);
            s.root = owned(std::mem::take(&mut self.root_globals));
            s.modules = std::mem::take(&mut self.module_globals).into_iter().map(|(m, g)| (m, owned(g))).collect();
        }
    }
}

/// A 1-based line / 0-based column as Java's `int`.
pub(crate) fn pos(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// `Obj.put` without allocating a new key when the name is already bound.
pub(crate) fn put(obj: &mut Obj, name: &str, value: Value) {
    match obj.get_mut(name) {
        Some(slot) => *slot = value,
        None => {
            obj.insert(name, value);
        }
    }
}
