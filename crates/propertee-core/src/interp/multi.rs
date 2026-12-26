//! `multi` / `thread` / `monitor` (Java `Interpreter.execSpawn` / `execMulti` / `runThreads` /
//! `monitorCollection` / `runMonitor` / `failureText`, `MultiBuilder`; LANGUAGE.md §Multi Blocks).
//!
//! Evaluation order, exactly Java's: the `limit` expression (before anything else), the monitor's
//! interval literal (spec v0.37.0: a block with an interval out of range starts no worker), the
//! multi-entry snapshot of the entry and module globals (taken BEFORE the setup phase — fixture
//! 121), the isolated setup phase collecting `thread` statements, the result collection
//! pre-filled with `running` entries in spawn order, then the run: worker ids are assigned in
//! spawn order, the first `limit` workers are spawned, then the monitor watchdog, and the parent
//! waits for all of them. Each worker is its own fiber over a `Worker` context that starts at the
//! call depth of its `multi` block; each finishing worker — normally, by error or by abort —
//! admits the next one on the baton before it signals the parent, so admission (and every fiber
//! id) is deterministic. A worker that gets the baton after the run was aborted (admitted by a
//! dying one, or spawned just before the abort) ends at the checkpoint ahead of its body, before
//! any of its statements run (Java 0.46.1).
//!
//! The monitor watchdog (spec v0.16.0) is one more fiber, spawned after the first batch: it
//! sleeps its interval, runs one iteration in a fresh `Monitor` context while workers remain,
//! stops mid-run iterations after a failed one, and always runs a final iteration once every
//! worker is done (unless the run is aborted). When the multi has a result variable, each
//! iteration's capture projects every worker's value to its thread information (spec v0.21.0,
//! [`WorkerShellObservation`]).
//!
//! Stopping a thread (spec v0.39.0, v0.40.0; Java `MultiRun` and `doStopThread`): `STOP_THREAD`
//! and `KILL_THREAD` in a worker or a monitor name workers of the block by key — one key or an
//! array of keys, stopped in one call — with an optional reason. A worker waiting for its turn
//! under `limit` ends at once — its entry reads `"stopped"`, it never starts and takes no slot, so
//! no other is admitted in its place; a running one is asked to stop through the scheduler
//! ([`CoopHandle::request_stop`]) and so are the workers of the `multi` blocks it runs, with the
//! same kind of stop, so a worker waiting at a block of its own ends once they have. Every stop
//! has a message: the reason, else who asked for it (`Stopped by thread 'k'`, `Stopped by the
//! monitor`, `Stopped by the host`, `Stopped because thread 'k' was stopped`); the first one a
//! worker gets stays. A worker that raises the stop ends with the entry `{status: "stopped", ok:
//! false, value}`: what its function's `onstop` block returned (see `call.rs`), else the stop's
//! message; nothing is reported.
//!
//! A thread's progress (spec v0.45.0; Java `doProgress`): `PROGRESS(value)` keeps a copy of the
//! value in the slot of the thread it is the progress of, in place of the one before — a worker's
//! own; in a monitor body the slot of the thread that runs the block, read on that thread when the
//! block starts, so a monitor inside a monitor gives the same thread's; on the main thread none,
//! and the value is kept nowhere. The monitor's capture copies a worker's into its thread
//! information as `progress`, `{}` until the worker has given one.
//!
//! A host's [`ThreadObserver`](super::ThreadObserver) (Java `threadObserver`) is told of each
//! worker as its block announces it — all of them, in spawn order, before any runs — and as it
//! ends, once, and of every `PROGRESS`, the main thread's as 0.

use super::context::{put, ExecContext, Mode, ModuleGlobals};
use super::eval::int_literal;
use super::modules::{lock, ModuleInstance};
use super::observation::WorkerShellObservation;
use super::{Flow, Interp, ThreadEnd, ThreadInfo, R};
use crate::ast::{Access, Block, Call, Expr, Ident, Monitor, Span, Stmt};
use crate::builtin::ShellObserver;
use crate::coop::{CoopHandle, FiberId};
use crate::error::{Signal, StopKind, TeeError};
use crate::value::format::display;
use crate::value::{result, Obj, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A captured `thread` statement (Java `MultiBuilder.Pending`): resolved key, function name,
/// target module, arguments evaluated at spawn time, and the call's position (dispatch errors and
/// the debugger's call stack point at the thread's call site).
pub(crate) struct Pending {
    pub(crate) key: String,
    pub(crate) func_name: String,
    pub(crate) module: Option<Arc<ModuleInstance>>,
    pub(crate) args: Vec<Value>,
    pub(crate) call_span: Span,
}

/// Java `MultiBuilder`: collects the `thread` statements of one setup phase. Named/dynamic keys
/// must be unique; unnamed (or empty-string) threads get `#1`, `#2`, … by position among the
/// unnamed ones only (51); an auto key colliding with an explicit one is its own error (61).
#[derive(Default)]
pub(crate) struct MultiBuilder {
    pub(crate) pending: Vec<Pending>,
    used_keys: HashSet<String>,
    unnamed: u32,
}

impl MultiBuilder {
    /// A named/dynamic-keyed thread; a duplicate explicit key fails at the thread statement.
    pub(crate) fn add_named(&mut self, key: String, p: PendingCall, line: i32, col: i32) -> Result<(), TeeError> {
        if !self.used_keys.insert(key.clone()) {
            return Err(TeeError::at(format!("Duplicate result key '{key}' in multi block"), line, col));
        }
        self.pending.push(p.with_key(key));
        Ok(())
    }

    /// An unnamed thread (`#N`); a collision with an explicit key fails at the function call.
    pub(crate) fn add_unnamed(&mut self, p: PendingCall, line: i32, col: i32) -> Result<(), TeeError> {
        self.unnamed += 1;
        let key = format!("#{}", self.unnamed);
        if !self.used_keys.insert(key.clone()) {
            return Err(TeeError::at(
                format!("Auto-generated key '{key}' conflicts with an explicit key in multi block"),
                line,
                col,
            ));
        }
        self.pending.push(p.with_key(key));
        Ok(())
    }
}

/// A [`Pending`] before its key is known.
pub(crate) struct PendingCall {
    pub(crate) func_name: String,
    pub(crate) module: Option<Arc<ModuleInstance>>,
    pub(crate) args: Vec<Value>,
    pub(crate) call_span: Span,
}

impl PendingCall {
    fn with_key(self, key: String) -> Pending {
        Pending { key, func_name: self.func_name, module: self.module, args: self.args, call_span: self.call_span }
    }
}

/// What the multi runner needs from the `multi` statement.
pub(crate) struct MultiPlan<'a> {
    pub(crate) result_var: Option<&'a Ident>,
    pub(crate) monitor: Option<&'a Arc<Monitor>>,
    /// The concurrency cap (`i32::MAX` without `limit`).
    pub(crate) limit: i32,
    /// The threads in spawn order.
    pub(crate) pending: Vec<Pending>,
    /// The result collection, pre-filled with `running` entries in spawn order.
    pub(crate) collection: Obj,
    /// The read-only multi-entry snapshot of the entry globals (Java `snapshot`).
    pub(crate) snapshot: Arc<Obj>,
    /// The multi-entry snapshots of every module's globals (Java `moduleSnapshots`).
    pub(crate) module_snapshots: ModuleGlobals,
    /// The module of the code executing the `multi` (the monitor runs in it).
    pub(crate) enclosing_module: Option<Arc<ModuleInstance>>,
    /// The monitor's interval in milliseconds (0 without a monitor).
    pub(crate) interval: i64,
}

/// The runtime error for a `multi` evaluated from a debugger break that would start a thread or a
/// monitor: the world is frozen (the paused fiber keeps the baton and its code runs inline), so
/// they could never run. Raised where the multi would first have to wait — after its `limit` and
/// setup phase ran, as in Java, before any thread is announced (a multi with a monitor and no
/// thread checks the interval literal first, as Java does before starting the monitor); a multi
/// with neither threads nor a monitor never waits and runs as in Java. Java lets the world advance
/// for the duration of such an evaluation instead (documented deviation).
pub(crate) const MULTI_WHILE_PAUSED: &str = "multi cannot run while the program is paused in the debugger";

impl Interp {
    /// Java `execSpawn`: a `thread key: f(args)` statement, valid only while collecting a setup
    /// phase.
    pub(crate) async fn exec_spawn(&self, cx: &mut ExecContext, s: &Stmt, key: Option<&Access>, call: &Call) -> R<()> {
        self.require_keyword(cx, "thread", &s.span)?;
        if cx.setup_builders.is_empty() {
            return Err(cx.err("thread can only be used inside multi blocks", &s.span));
        }
        let module = self.resolve_call_module(cx, call)?;
        let mut args = Vec::with_capacity(call.args.len());
        for a in &call.args {
            // captured at spawn time: each one copied as soon as it is evaluated (Java)
            args.push(self.eval(cx, a).await?.into_copy()?);
        }
        // no key or "" -> unnamed (#N)
        let key = match key {
            Some(a) => {
                let raw = self.access_raw(cx, a).await?;
                self.object_key(cx, a, raw.as_ref())?.to_string()
            }
            None => String::new(),
        };
        let p = PendingCall { func_name: call.name.name.clone(), module, args, call_span: call.span.clone() };
        let Some(builder) = cx.setup_builders.last_mut() else {
            return Err(cx.err("thread can only be used inside multi blocks", &s.span));
        };
        let r = if key.is_empty() {
            // auto-key conflicts report at the function-call position (61_duplicate_auto_key)
            builder.add_unnamed(p, super::context::pos(call.span.line), super::context::pos(call.span.col))
        } else {
            builder.add_named(key, p, super::context::pos(s.span.line), super::context::pos(s.span.col))
        };
        r.map_err(Into::into)
    }

    /// Java `execMulti`: limit, snapshot, setup phase, result collection, run, result variable.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn exec_multi(
        &self,
        cx: &mut ExecContext,
        s: &Stmt,
        result_var: Option<&Ident>,
        limit: Option<&Expr>,
        body: &Block,
        monitor: Option<&Arc<Monitor>>,
    ) -> R<()> {
        self.require_keyword(cx, "multi", &s.span)?;
        // 0. the optional concurrency cap (spec v0.19.0): evaluated once, in textual order, before
        //    the snapshot and the setup phase; nominal typing (`limit 2.0` is an error)
        let mut cap = i32::MAX;
        if let Some(le) = limit {
            match self.eval(cx, le).await? {
                Value::Int(i) if i > 0 => cap = i32::try_from(i).unwrap_or(i32::MAX),
                _ => return Err(cx.err("multi limit must be a positive integer", &le.span)),
            }
        }
        // The monitor interval is checked here too, before the setup and before the first worker
        // starts (spec v0.37.0): an INTEGER literal, by the literal's range rule.
        let interval = match monitor {
            Some(m) => int_literal(cx, &m.interval.digits, &m.span)?,
            None => 0,
        };
        // 1. the read-only snapshot all threads share, taken at multi ENTRY (before the setup
        //    phase): a deep copy of the entry globals and of every module's, so a `::` write in
        //    setup updates the real globals but stays invisible to the workers and the watchdog
        //    (fixture 121); every worker reads the same copy
        let snapshot = Arc::new(cx.root_globals.deep_copy()?);
        let mut module_snapshots = Vec::with_capacity(cx.module_globals.len());
        for (module, g) in &cx.module_globals {
            module_snapshots.push((Arc::clone(module), Arc::new(g.deep_copy()?)));
        }
        // 2. the setup phase: an isolated scope collecting thread statements
        cx.frames.push(Obj::new());
        cx.setup_builders.push(MultiBuilder::default());
        let setup = self.exec_block(cx, body).await;
        let builder = cx.setup_builders.pop().unwrap_or_default();
        cx.frames.pop();
        setup?;
        // code evaluated from a debugger break cannot let threads run (the world is frozen): fail
        // where the multi would first wait; one without threads or a monitor completes at once
        if cx.coop.is_inline() && (!builder.pending.is_empty() || monitor.is_some()) {
            return Err(cx.err(MULTI_WHILE_PAUSED, &s.span));
        }
        // 3. the result collection, pre-filled with "running" entries in spawn order
        let mut collection = Obj::with_capacity(builder.pending.len());
        for p in &builder.pending {
            collection.insert(p.key.as_str(), result::running());
        }
        // 4. spawn the workers (+ the monitor), wait for all of them
        let plan = MultiPlan {
            result_var,
            monitor,
            limit: cap,
            pending: builder.pending,
            collection,
            snapshot,
            module_snapshots,
            enclosing_module: cx.module_instance().cloned(),
            interval,
        };
        // boxed: the run's state (plan, waits) stays out of this statement's future
        let collection = Box::pin(self.run_threads(cx, plan)).await?;
        // 5. the result variable: global at top level, local in a function — the collection
        //    itself, whose entries hold the workers' return values uncopied (Java)
        if let Some(rv) = result_var {
            put(cx.current_scope_mut(), &rv.name, Value::object(collection));
        }
        Ok(())
    }

    /// Java `runThreads`: announce the workers (ids in spawn order), admit the first `limit` of
    /// them, spawn the monitor, and wait for all of them; the finished result collection.
    pub(crate) async fn run_threads(&self, cx: &mut ExecContext, plan: MultiPlan<'_>) -> R<Obj> {
        let Some(interp) = self.arc() else {
            return Err(Flow::internal("the interpreter is gone"));
        };
        let has_monitor = plan.monitor.is_some();
        let n = plan.pending.len();
        // every worker is announced up front, in spawn order: 1, 2, … (0 is the main thread); a
        // worker waiting for admission is indistinguishable from a running one
        let tids: Vec<i32> = (0..n).map(|_| self.worker_seq.fetch_add(1, Ordering::SeqCst).wrapping_add(1)).collect();
        // thread information for the monitor's projection: only when it can read the collection
        let observations = (has_monitor && plan.result_var.is_some()).then(|| {
            let clock = cx.coop.clock();
            plan.pending
                .iter()
                .zip(&tids)
                .map(|(p, tid)| Arc::new(WorkerShellObservation::new(*tid, &p.func_name, &p.key, Arc::clone(&clock))))
                .collect()
        });
        let keys: Vec<String> = plan.pending.iter().map(|p| p.key.clone()).collect();
        // what a thread observer is told of each worker, before the pending calls move on
        let announced: Option<Vec<String>> =
            self.cfg.thread_observer.as_ref().map(|_| plan.pending.iter().map(|p| p.func_name.clone()).collect());
        let run = Arc::new(MultiRun {
            interp,
            parent: cx.coop.id(),
            by_key: keys.iter().enumerate().map(|(i, k)| (k.clone(), i)).collect(),
            slots: (0..n).map(|_| Mutex::new(Slot::default())).collect(),
            keys,
            tids,
            observations,
            admission: Mutex::new(Admission { next: 0, queue: plan.pending.into() }),
            snapshot: plan.snapshot,
            module_snapshots: plan.module_snapshots,
            entry_source_id: Arc::clone(&cx.entry_source_id),
            // read here, on the parent: a later worker is admitted by a finishing one
            depth: cx.call_depth,
            collection: Mutex::new(plan.collection),
            remaining: AtomicUsize::new(n),
            parent_pending: AtomicUsize::new(n + usize::from(has_monitor)),
            debug_quit: AtomicBool::new(false),
        });
        // the admission gate (spec v0.19.0): the first `limit` workers start now; each finishing
        // worker admits the next one
        // a host can stop the workers by thread id until they end (spec v0.39.0, Java `liveSlots`)
        {
            let mut live = lock(&self.live_workers);
            for (i, tid) in run.tids.iter().enumerate() {
                live.insert(*tid, (Arc::downgrade(&run), i));
            }
        }
        // a thread observer is told of every worker up front, in spawn order (Java `created`), with
        // the thread that runs the block — the one a monitor's PROGRESS is the progress of
        if let (Some(observer), Some(functions)) = (&self.cfg.thread_observer, announced) {
            let parent = cx.progress_slot.as_ref().map_or(0, WorkerSlot::thread_id);
            for ((tid, key), function) in run.tids.iter().zip(&run.keys).zip(functions) {
                observer.created(&ThreadInfo { id: *tid, parent, function, key: key.clone() });
            }
        }
        // a worker running this block passes a stop it is given on to the block's threads
        // (spec v0.39.0), until the block ends — however it ends
        let _nested = cx.slot.as_ref().map(|owner| owner.run_nested(&run));
        let seats = n.min(usize::try_from(plan.limit).unwrap_or(usize::MAX));
        for _ in 0..seats {
            run.admit_next(&cx.coop);
        }
        if let Some(m) = plan.monitor {
            let watchdog = Watchdog {
                run: Arc::clone(&run),
                monitor: Arc::clone(m),
                interval: plan.interval,
                result_var: plan.result_var.map(|v| v.name.clone()),
                module: plan.enclosing_module,
                // a PROGRESS in the monitor body is the progress of the thread that runs this
                // block (spec v0.45.0) — read here, on that thread
                progress_owner: cx.progress_slot.clone(),
            };
            cx.coop.spawn("monitor", move |coop| Box::pin(watchdog.run(coop)));
        }
        let waiting = Arc::clone(&run);
        match cx.coop.await_children(move || waiting.parent_pending.load(Ordering::SeqCst) == 0).await {
            Ok(()) => {}
            // a worker's debugger quit aborted the run: the parent ends as that quit
            Err(Signal::Abort) if run.debug_quit.load(Ordering::SeqCst) => return Err(Flow::DebugQuit),
            Err(e) => return Err(e.into()),
        }
        let collection = std::mem::take(&mut *lock(&run.collection));
        Ok(collection)
    }

    /// Java `Interpreter.stopThread(threadId, kill)` (spec v0.39.0): a host stops worker
    /// `thread_id` of a run from outside it, as `STOP_THREAD`/`KILL_THREAD` would. The stop is
    /// carried out on the baton by a short-lived fiber; false when no worker of that id has yet to
    /// end — an ended one, the main thread (0), an unknown id — or the run is over.
    pub(crate) fn host_stop_thread(&self, baton: &crate::coop::BatonHandle, thread_id: i32, kind: StopKind) -> bool {
        let worker = lock(&self.live_workers).get(&thread_id).and_then(|(run, i)| Some((run.upgrade()?, *i)));
        let Some((run, i)) = worker else { return false };
        if run.slot_ended(i) {
            return false;
        }
        baton.run_on_baton(&format!("host-stop-{thread_id}"), move |coop| {
            Box::pin(async move {
                run.stop_thread(i, kind, "Stopped by the host", None, &coop);
            })
        })
    }

    /// `STOP_THREAD(keys, [reason])` / `KILL_THREAD(keys, [reason])` (spec v0.39.0, v0.40.0; Java
    /// `doStopThread`): end threads of the block the caller belongs to — a worker's own block, a
    /// monitor's. `keys` is one key or an array of keys, stopped in one call, all at the same
    /// moment; a key is a string, or an integer naming the thread whose key is its digits (as
    /// `thread 42:` makes them). Every key is checked before any thread is touched; the call
    /// returns `{}` at once, and each thread ends as the module docs say. The stop's message is
    /// the reason, written as `PRINT` writes it, else who asked for the stop.
    pub(crate) fn do_stop_thread(&self, cx: &ExecContext, name: &str, args: &[Value], span: &Span) -> R<Value> {
        let Some(block) = &cx.block else {
            return Err(cx.err(format!("{name}() can only be used in a multi worker or monitor"), span));
        };
        let Some(first) = args.first() else {
            return Err(cx.err(format!("{name}() requires a thread key or an array of keys"), span));
        };
        if args.len() > 2 {
            return Err(cx.err(format!("{name}() takes at most 2 arguments"), span));
        }
        let keys = match first {
            Value::Array(a) => a.to_vec()?,
            other => vec![other.clone()],
        };
        if keys.is_empty() {
            return Err(cx.err(format!("{name}() requires at least one thread key"), span));
        }
        let mut targets = Vec::with_capacity(keys.len());
        for a in &keys {
            let key = match a {
                Value::Str(_) | Value::Int(_) => display(a)?,
                _ => return Err(cx.err(format!("{name}() keys must be strings or integers"), span)),
            };
            let Some(&i) = block.by_key.get(&key) else {
                return Err(cx.err(format!("{name}() no thread '{key}' in this multi block"), span));
            };
            targets.push(i);
        }
        let kind = if name == "KILL_THREAD" { StopKind::Kill } else { StopKind::Stop };
        // the reason also reaches the threads of the blocks the named threads wait at; without
        // one, those say whose stop it was
        let reason = args.get(1).map(display).transpose()?;
        let message = match (&reason, cx.mode, &cx.slot) {
            (Some(r), _, _) => r.clone(),
            (None, Mode::Monitor, _) => "Stopped by the monitor".to_string(),
            (None, _, Some(slot)) => format!("Stopped by thread '{}'", slot.key()),
            (None, _, None) => "Stopped".to_string(),
        };
        for i in targets {
            block.stop_thread(i, kind, &message, reason.as_deref(), &cx.coop);
        }
        Ok(Value::empty_object())
    }

    /// `PROGRESS(value)` (spec v0.45.0, Java `doProgress`): how far the calling thread has come.
    /// The value is kept, as a copy, in place of the one before: a worker's is read by its
    /// block's monitor in the thread information; in a monitor body it is the progress of the
    /// thread that runs the block, which the watchdog watches for; the main thread's is kept
    /// nowhere (Java gives it to the façade's thread observer only, which is not ported). Exactly
    /// one argument; returns `{}`.
    pub(crate) fn do_progress(&self, cx: &ExecContext, args: Vec<Value>, span: &Span) -> R<Value> {
        let mut args = args.into_iter();
        let (Some(value), None) = (args.next(), args.next()) else {
            return Err(cx.err("PROGRESS() requires a value argument", span));
        };
        // the copy is made on every thread, the main thread's included (Java)
        let value = value.into_copy().map_err(|e| cx.at(e.into(), span))?;
        if let Some(slot) = &cx.progress_slot {
            slot.set_progress(value.clone());
        }
        // a host is told of every call, the main thread's as 0 (Java `threadObserver.progress`),
        // with a copy of its own: nothing it does with it — keep it, read a FILE_LINES array in it
        // — reaches the copy a monitor reads (Java gives its observer the runtime's copy)
        if let Some(observer) = &self.cfg.thread_observer {
            let own = value.deep_copy().map_err(|e| cx.at(e.into(), span))?;
            observer.progress(cx.progress_slot.as_ref().map_or(0, WorkerSlot::thread_id), &own);
        }
        Ok(Value::empty_object())
    }
}

/// The workers not yet admitted, in spawn order (Java `nextToAdmit` over `pending`).
struct Admission {
    next: usize,
    queue: VecDeque<Pending>,
}

/// What the workers, the monitor and the parent of one `multi` share (Java `runThreads`' locals,
/// and Java `MultiRun`: the block as `STOP_THREAD` and `KILL_THREAD` see it).
pub(crate) struct MultiRun {
    interp: Arc<Interp>,
    /// The waiting parent fiber.
    parent: FiberId,
    /// The result keys, in spawn order.
    keys: Vec<String>,
    /// Each key's worker (an index into `keys`, `tids` and `slots`).
    by_key: HashMap<String, usize>,
    /// Each worker's state as `STOP_THREAD` sees it, in spawn order.
    slots: Vec<Mutex<Slot>>,
    /// The worker thread ids, in spawn order.
    tids: Vec<i32>,
    /// One SHELL observation per worker, when the monitor projects thread information.
    observations: Option<Vec<Arc<WorkerShellObservation>>>,
    admission: Mutex<Admission>,
    /// The multi-entry snapshots every worker and the monitor read (shared; the maps are never
    /// written, and what a worker returns of them is copied into its entry).
    snapshot: Arc<Obj>,
    module_snapshots: ModuleGlobals,
    entry_source_id: Arc<str>,
    /// The call depth of the `multi` block: every worker and monitor iteration starts there, so
    /// a function cannot go deeper by starting itself as a thread.
    depth: u32,
    /// The result collection (workers write their entries, the monitor captures it).
    collection: Mutex<Obj>,
    /// Workers not finished yet (the monitor's loop condition).
    remaining: AtomicUsize,
    /// Workers plus the monitor not finished yet (the parent's wake condition).
    parent_pending: AtomicUsize,
    /// A worker quit from the debugger (the parent's abort becomes that quit).
    debug_quit: AtomicBool,
}

/// One worker of a running block (spec v0.39.0, Java `MultiRun.Slot`). Touched on the baton,
/// except `ended`, which a host's stop also reads ([`Interp::host_stop_thread`]).
#[derive(Default)]
struct Slot {
    /// The worker's fiber once it is admitted (`None` while it waits for its turn).
    fiber: Option<FiberId>,
    /// Its entry is final: done, error or stopped.
    ended: bool,
    /// Its function's call has begun — the call its `onstop` block belongs to.
    entry_called: bool,
    /// What its `onstop` block returned.
    stop_value: Option<Value>,
    /// The stop's message (spec v0.40.0): the reason the first stop gave, or who asked for it.
    stop_message: Option<String>,
    /// What `PROGRESS` last gave for it (spec v0.45.0); `None` until it has. Kept once it has
    /// ended, for the monitor's final iteration.
    progress: Option<Value>,
    /// The `multi` blocks it is running.
    nested: Vec<Arc<MultiRun>>,
}

/// A worker's place in its block, held by its [`ExecContext`] (Java `ExecContext.slot`) — and,
/// as the slot its `PROGRESS` gives, by the monitor of a block it runs (Java `progressSlot`).
#[derive(Clone)]
pub(crate) struct WorkerSlot {
    run: Arc<MultiRun>,
    index: usize,
}

impl WorkerSlot {
    /// The block this worker belongs to (the one its `STOP_THREAD` names threads of).
    pub(crate) fn block(&self) -> &Arc<MultiRun> {
        &self.run
    }

    /// A worker's first script call is its thread's function, whose `onstop` block belongs to
    /// it: true for that call, once.
    pub(crate) fn claim_entry(&self) -> bool {
        let mut slot = lock(&self.run.slots[self.index]);
        !std::mem::replace(&mut slot.entry_called, true)
    }

    /// What the thread function's `onstop` block returned (`None`: nothing).
    pub(crate) fn set_stop_value(&self, value: Option<Value>) {
        lock(&self.run.slots[self.index]).stop_value = value;
    }

    /// The worker's thread id (Java `slot.tid`).
    pub(crate) fn thread_id(&self) -> i32 {
        self.run.tids.get(self.index).copied().unwrap_or(0)
    }

    /// The worker's key in its block's result collection (Java `ec().slot.key`).
    pub(crate) fn key(&self) -> &str {
        self.run.keys.get(self.index).map_or("", String::as_str)
    }

    /// The stop's message, once a stop has been asked for (spec v0.40.0).
    pub(crate) fn stop_message(&self) -> Option<String> {
        lock(&self.run.slots[self.index]).stop_message.clone()
    }

    /// `PROGRESS` gave `value` for the worker (spec v0.45.0): it replaces the one before.
    pub(crate) fn set_progress(&self, value: Value) {
        lock(&self.run.slots[self.index]).progress = Some(value);
    }

    /// Register `inner`, a block this worker runs, until the returned guard is dropped: a stop
    /// the worker is given goes on to its threads.
    fn run_nested(&self, inner: &Arc<MultiRun>) -> NestedGuard {
        lock(&self.run.slots[self.index]).nested.push(Arc::clone(inner));
        NestedGuard { owner: Arc::clone(&self.run), index: self.index, inner: Arc::clone(inner) }
    }
}

/// Unregisters a block a worker ran (Java's `finally { owner.nested.remove(run) }`).
struct NestedGuard {
    owner: Arc<MultiRun>,
    index: usize,
    inner: Arc<MultiRun>,
}

impl Drop for NestedGuard {
    fn drop(&mut self) {
        lock(&self.owner.slots[self.index]).nested.retain(|r| !Arc::ptr_eq(r, &self.inner));
    }
}

impl MultiRun {
    /// Java `admitNext`: spawn the next waiting worker, if any (on the baton, in spawn order). A
    /// worker stopped while it waited for its turn is skipped: it has ended.
    fn admit_next(self: &Arc<Self>, coop: &CoopHandle) {
        let (i, p) = loop {
            let mut a = lock(&self.admission);
            let Some(p) = a.queue.pop_front() else {
                return;
            };
            a.next += 1;
            let i = a.next - 1;
            drop(a);
            if !self.slots.get(i).is_some_and(|s| lock(s).ended) {
                break (i, p);
            }
        };
        let run = Arc::clone(self);
        let name = p.key.clone();
        let id = coop.spawn(&name, move |coop| Box::pin(run.worker(coop, i, p)));
        if let Some(slot) = self.slots.get(i) {
            lock(slot).fiber = Some(id);
        }
    }

    /// Java `stopThread` (spec v0.39.0, v0.40.0): end worker `i` of this block — at once when it
    /// waits for its turn; else the scheduler raises the stop on it at its next stop point, and
    /// the workers of the blocks it runs are stopped the same way. `message` is the stop's: the
    /// first one asked for stays. The workers of the blocks it runs get `reason` when one was
    /// given, else a message that says whose stop it was.
    fn stop_thread(self: &Arc<Self>, i: usize, kind: StopKind, message: &str, reason: Option<&str>, coop: &CoopHandle) {
        let Some(cell) = self.slots.get(i) else { return };
        let (fiber, nested) = {
            let slot = lock(cell);
            if slot.ended {
                return;
            }
            (slot.fiber, slot.nested.clone())
        };
        let Some(fiber) = fiber else {
            lock(cell).stop_message = Some(message.to_string());
            self.end_unstarted(i, coop);
            return;
        };
        if !coop.request_stop(fiber, kind) {
            return; // ended, or a stop as strong was asked for already
        }
        lock(cell).stop_message.get_or_insert_with(|| message.to_string());
        let key = self.keys.get(i).map_or("", String::as_str);
        let inner_message = match reason {
            Some(r) => r.to_string(),
            None => format!("Stopped because thread '{key}' was stopped"),
        };
        for inner in nested {
            for j in 0..inner.slots.len() {
                inner.stop_thread(j, kind, &inner_message, reason, coop);
            }
        }
    }

    /// Java `stoppedValue` (spec v0.40.0): a stopped worker's entry value — what its `onstop`
    /// block returned, unless that is nothing (`{}`, or `null`, the same empty object — spec
    /// v0.41.0), else the stop's message, as an error entry holds its error's message.
    fn stopped_value(&self, i: usize) -> Value {
        let Some(cell) = self.slots.get(i) else { return Value::from("Stopped") };
        let mut slot = lock(cell);
        if let Some(v) = slot.stop_value.take() {
            if !matches!(&v, Value::Null) && !matches!(&v, Value::Object(o) if o.is_empty()) {
                return v;
            }
        }
        Value::from(slot.stop_message.as_deref().unwrap_or("Stopped"))
    }

    /// A worker stopped while it waited for its turn (Java `endUnstarted`): its entry reads
    /// `"stopped"` and it never runs. It took no slot, so it admits no other.
    fn end_unstarted(&self, i: usize, coop: &CoopHandle) {
        self.end_slot(i);
        if let Some(key) = self.keys.get(i) {
            let value = self.stopped_value(i);
            self.set_entry(key, result::stopped(value.clone()));
            self.observe_end(i, &ThreadEnd::Stopped(value));
        }
        self.remaining.fetch_sub(1, Ordering::SeqCst);
        self.signal_parent(coop);
    }

    /// Tells the run's thread observer, if there is one, how worker `i` ended (Java `completed`,
    /// `error` and `stopped`), with a copy of the entry's value of its own: reading a `FILE_LINES`
    /// array in it does not read the one the script will (Java gives its observer the value).
    fn observe_end(&self, i: usize, end: &ThreadEnd) {
        let (Some(observer), Some(tid)) = (&self.interp.cfg.thread_observer, self.tids.get(i)) else {
            return;
        };
        // a value that contains itself cannot be copied (CONTAINS_ITSELF): the observer gets it
        let own = |v: &Value| v.deep_copy().unwrap_or_else(|_| v.clone());
        let end = match end {
            ThreadEnd::Done(v) => ThreadEnd::Done(own(v)),
            ThreadEnd::Stopped(v) => ThreadEnd::Stopped(own(v)),
            other => other.clone(),
        };
        observer.ended(*tid, &end);
    }

    /// The last finisher among the workers and the monitor wakes the parent.
    fn signal_parent(&self, coop: &CoopHandle) {
        if self.parent_pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            coop.wake(self.parent);
        }
    }

    /// One worker fiber: the call over a `Worker` context, its result entry (or
    /// `[THREAD ERROR]`), then — whatever happened — the next admission and the parent signal.
    async fn worker(self: Arc<Self>, coop: CoopHandle, i: usize, p: Pending) {
        let observation =
            self.observations.as_ref().and_then(|o| o.get(i)).map(|o| Arc::clone(o) as Arc<dyn ShellObserver>);
        let mut cx = ExecContext::worker(
            coop,
            Arc::clone(&self.snapshot),
            self.module_snapshots.clone(),
            p.module.clone(),
            self.tids.get(i).copied().unwrap_or(0),
            Arc::from(p.func_name.as_str()),
            observation,
            Arc::clone(&self.entry_source_id),
            self.depth,
            WorkerSlot { run: Arc::clone(&self), index: i },
        );
        // A worker that gets the baton after the run was aborted must not start: without this
        // checkpoint its first statement — a SLEEP, a SHELL — would run in full first. So must one
        // stopped since it was admitted: it ends before its function begins, without `onstop`.
        let r = match cx.coop.checkpoint() {
            Ok(()) => self.interp.invoke_named(&mut cx, &p.func_name, p.args, &p.call_span).await,
            Err(e) => Err(e.into()),
        };
        // Java `stopPoint()` after `invokeNamed` (spec v0.40.0, Java `634443f`): a built-in as the
        // thread's function — `thread a: STOP_THREAD("a")` — ends stopped too, and what it
        // returned is dropped (a script function's end is one already: `call_user`)
        let r = r.and_then(|v| cx.coop.stop_point().map(|()| v).map_err(Flow::from));
        // Java `Values.deepCopy(r)` (0.63.0): the entry's value is its own — what a thread returns
        // may be the snapshot's (`return ::list`), a property or another entry's
        let r = r.and_then(|v| v.into_copy().map_err(Flow::from));
        let end = match r {
            Ok(v) => {
                self.set_entry(&p.key, result::ok(v.clone()));
                ThreadEnd::Done(v)
            }
            // the host aborted the run: no message, no entry (the run is unwinding)
            Err(Flow::Abort) => ThreadEnd::Aborted,
            // a debugger quit ends the WHOLE run: abort this run only (a session stays usable);
            // the parent turns its abort back into the quit
            Err(Flow::DebugQuit) => {
                self.debug_quit.store(true, Ordering::SeqCst);
                cx.coop.abort_run();
                ThreadEnd::Aborted
            }
            // a script error or a stray control-flow signal: never leave the entry "running"
            Err(Flow::Error(e)) => self.fail_entry(&p.key, e.positioned()),
            Err(Flow::Break) => self.fail_entry(&p.key, failure_text("Break")),
            Err(Flow::Continue) => self.fail_entry(&p.key, failure_text("Continue")),
            Err(Flow::Return(_)) => self.fail_entry(&p.key, failure_text("Return")),
            // another thread ended this one (spec v0.39.0): not an error, nothing reported; the
            // value is what its `onstop` block returned (`call_user` ran it), else the stop's
            // message (spec v0.40.0) — a copy too
            Err(Flow::ThreadStop(_)) => match self.stopped_value(i).into_copy() {
                Ok(value) => {
                    self.set_entry(&p.key, result::stopped(value.clone()));
                    ThreadEnd::Stopped(value)
                }
                Err(e) => self.fail_entry(&p.key, e.positioned()),
            },
        };
        self.end_slot(i);
        self.observe_end(i, &end);
        self.remaining.fetch_sub(1, Ordering::SeqCst);
        self.admit_next(&cx.coop); // free the slot before releasing the parent
        self.signal_parent(&cx.coop);
    }

    /// Worker `i`'s entry is final: nothing stops it any more, neither a script nor the host.
    fn end_slot(&self, i: usize) {
        if let Some(slot) = self.slots.get(i) {
            lock(slot).ended = true;
        }
        if let Some(tid) = self.tids.get(i) {
            lock(&self.interp.live_workers).remove(tid);
        }
    }

    /// Whether worker `i` has ended (or is no worker of this block).
    fn slot_ended(&self, i: usize) -> bool {
        self.slots.get(i).is_none_or(|s| lock(s).ended)
    }

    fn set_entry(&self, key: &str, value: Value) {
        put(&mut lock(&self.collection), key, value);
    }

    /// A failed worker: `[THREAD ERROR] <text>` on the err sink, and an error Result entry; how
    /// it ended, for a thread observer.
    fn fail_entry(&self, key: &str, text: String) -> ThreadEnd {
        self.interp.err_line(&format!("[THREAD ERROR] {text}"));
        self.set_entry(key, result::error(&text));
        ThreadEnd::Error(text)
    }

    /// Java `monitorCollection`: the watchdog's capture — a deep copy of the collection whose
    /// entries stay genuine Results, each copied entry's `value` replaced by the worker's thread
    /// information when the multi projects it (the live collection is never touched), the
    /// worker's progress included (spec v0.45.0).
    fn monitor_collection(&self) -> Result<Obj, TeeError> {
        let snapshot = lock(&self.collection).clone();
        let capture = snapshot.deep_copy()?;
        let Some(observations) = &self.observations else {
            return Ok(capture);
        };
        for ((key, observation), slot) in self.keys.iter().zip(observations).zip(&self.slots) {
            let Some(Value::Object(entry)) = capture.get(key) else {
                continue;
            };
            let (status, return_value) = (entry.get("status"), entry.get("value").unwrap_or(Value::Null));
            let state = status.map(|s| status_text(&s)).unwrap_or_else(|| "null".to_string());
            let progress = lock(slot).progress.clone();
            entry.put("value", observation.monitor_value(&state, progress, return_value)?);
        }
        Ok(capture)
    }
}

/// Java `String.valueOf(entry.get("status"))` for a Result's status.
fn status_text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.to_string(),
        other => crate::value::format::display(other).unwrap_or_default(),
    }
}

/// Java `failureText` for a failure that is not a script error: `Runtime Error: ` with the
/// exception's simple class name (Java's message-less control-flow signals `Break`, `Continue`
/// and `Return` escaping the thread's function).
fn failure_text(simple_name: &str) -> String {
    format!("Runtime Error: {simple_name}")
}

/// The monitor watchdog of one `multi` (spec v0.16.0): its own fiber, exempt from `limit`.
struct Watchdog {
    run: Arc<MultiRun>,
    monitor: Arc<Monitor>,
    interval: i64,
    result_var: Option<String>,
    module: Option<Arc<ModuleInstance>>,
    /// Whose progress a `PROGRESS` in the monitor body gives (spec v0.45.0, Java
    /// `progressOwner`): the progress slot of the context that runs the block — a worker's own;
    /// in a monitor body that monitor's, so a monitor inside a monitor gives the same thread's;
    /// `None` on the main thread.
    progress_owner: Option<WorkerSlot>,
}

impl Watchdog {
    /// The monitor fiber: the loop, then — however it ended — the parent signal.
    async fn run(self, coop: CoopHandle) {
        // an abort ends the watchdog quietly (Java: the fiber dies of AbortError)
        let _ = self.watch(&coop).await;
        self.run.signal_parent(&coop);
    }

    /// Java `runMonitor` (v1's observed tick counts): a mid-run tick fires only if workers remain
    /// after each sleep; after a failed tick mid-run ticks stop, but one final tick still runs once
    /// every worker is done (so a failing monitor reports exactly twice — 32). An aborted run
    /// skips the final tick.
    async fn watch(&self, coop: &CoopHandle) -> R<()> {
        let mut failed = false;
        while self.run.remaining.load(Ordering::SeqCst) > 0 {
            coop.sleep(self.interval).await?;
            if self.run.remaining.load(Ordering::SeqCst) == 0 {
                break;
            }
            if !failed {
                match self.tick(coop).await {
                    Ok(()) => {}
                    Err(f @ (Flow::Abort | Flow::DebugQuit | Flow::ThreadStop(_))) => return Err(f),
                    // a script error (already reported) or a stray control-flow signal
                    Err(_) => failed = true,
                }
            }
        }
        coop.checkpoint()?;
        match self.tick(coop).await {
            Err(f @ (Flow::Abort | Flow::DebugQuit | Flow::ThreadStop(_))) => Err(f),
            _ => Ok(()),
        }
    }

    /// One watchdog iteration: a fresh `Monitor` context whose base frame holds the capture of
    /// the result collection under the result variable; a script error is reported as
    /// `[MONITOR ERROR]` (then still fails the tick).
    async fn tick(&self, coop: &CoopHandle) -> R<()> {
        let run = &self.run;
        let mut cx = ExecContext::monitor(
            coop.clone(),
            Arc::clone(&run.snapshot),
            run.module_snapshots.clone(),
            self.module.clone(),
            Arc::clone(&run.entry_source_id),
            run.depth,
            Arc::clone(run),
            self.progress_owner.clone(),
        );
        let mut scope = Obj::new();
        if let Some(name) = &self.result_var {
            match run.monitor_collection() {
                Ok(capture) => {
                    scope.insert(name.as_str(), Value::object(capture));
                }
                Err(e) => {
                    run.interp.err_line(&format!("[MONITOR ERROR] {}", e.positioned()));
                    return Err(e.into());
                }
            }
        }
        cx.frames.push(scope);
        match run.interp.exec_block(&mut cx, &self.monitor.body).await {
            // a return ends this iteration, as it ends a function (spec v0.37.0)
            Err(Flow::Return(_)) => Ok(()),
            Err(Flow::Error(e)) => {
                run.interp.err_line(&format!("[MONITOR ERROR] {}", e.positioned()));
                Err(Flow::Error(e))
            }
            r => r,
        }
    }
}

/// The sizes of the `multi` futures (see `sizes.rs`): the statement, its run (the parent's wait),
/// a worker fiber, one watchdog iteration and the monitor fiber.
#[cfg(test)]
pub(crate) fn future_sizes(interp: &Arc<Interp>, cx: &mut ExecContext, s: &Stmt) -> Vec<(&'static str, usize)> {
    let crate::ast::StmtKind::Multi { result_var, limit, body, monitor } = &s.kind else {
        return Vec::new();
    };
    let Some(m) = monitor else {
        return Vec::new();
    };
    let mut out = vec![(
        "stmt: multi",
        std::mem::size_of_val(&interp.exec_multi(cx, s, result_var.as_ref(), limit.as_ref(), body, monitor.as_ref())),
    )];
    let plan = MultiPlan {
        result_var: result_var.as_ref(),
        monitor: monitor.as_ref(),
        limit: 1,
        pending: Vec::new(),
        collection: Obj::new(),
        snapshot: Arc::new(Obj::new()),
        module_snapshots: Vec::new(),
        enclosing_module: None,
        interval: 1,
    };
    out.push(("multi run", std::mem::size_of_val(&interp.run_threads(cx, plan))));
    let run = Arc::new(MultiRun {
        interp: Arc::clone(interp),
        parent: cx.coop.id(),
        keys: Vec::new(),
        by_key: HashMap::new(),
        slots: Vec::new(),
        tids: Vec::new(),
        observations: None,
        admission: Mutex::new(Admission { next: 0, queue: VecDeque::new() }),
        snapshot: Arc::new(Obj::new()),
        module_snapshots: Vec::new(),
        entry_source_id: Arc::clone(&cx.entry_source_id),
        depth: 0,
        collection: Mutex::new(Obj::new()),
        remaining: AtomicUsize::new(0),
        parent_pending: AtomicUsize::new(0),
        debug_quit: AtomicBool::new(false),
    });
    let pending = Pending { key: String::new(), func_name: String::new(), module: None, args: Vec::new(), call_span: s.span.clone() };
    out.push(("worker fiber", std::mem::size_of_val(&Arc::clone(&run).worker(cx.coop.clone(), 0, pending))));
    let watchdog =
        Watchdog { run, monitor: Arc::clone(m), interval: 1, result_var: None, module: None, progress_owner: None };
    out.push(("monitor tick", std::mem::size_of_val(&watchdog.tick(&cx.coop))));
    out.push(("monitor fiber", std::mem::size_of_val(&watchdog.run(cx.coop.clone()))));
    out
}
