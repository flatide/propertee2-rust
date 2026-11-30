//! Executor internals: Java `coop/Scheduler`'s fields and baton transitions, `Fiber` and
//! `FiberState`, re-expressed for boxed futures polled by one driver thread.
//!
//! Lock discipline (docs/PORTING_PLAN.ko.md §3.2): the `sched` mutex is held only for short state
//! transitions — never while a fiber future is polled, never while user code runs (fiber
//! bodies, `work` closures, `all_done`, clocks excepted), never while a future is dropped. On
//! wasm32 std's `Mutex` panics on re-entry, so a violation shows up at once.

use super::stop::{self, Requested, StopCell};
use super::{AbortHandle, BoxFuture, Clock, CoopHandle, FiberId};
use crate::error::StopKind;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};

/// Lock ignoring poisoning: a panic elsewhere must not turn every later lock into a panic.
pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Wakes a waiting driver (Java's `timerCond`/`doneCond` signals): blocking/host completions,
/// aborts, spawns and wakes bump `epoch`; `block_on` waits for it to change.
pub(super) struct RunSignal {
    epoch: Mutex<u64>,
    cond: Condvar,
    /// Some fiber's op signal fired since the last admission scan.
    dirty: AtomicBool,
}

impl RunSignal {
    pub(super) fn new() -> RunSignal {
        RunSignal { epoch: Mutex::new(0), cond: Condvar::new(), dirty: AtomicBool::new(false) }
    }

    pub(super) fn notify(&self) {
        {
            let mut e = lock(&self.epoch);
            *e = e.wrapping_add(1);
        }
        self.cond.notify_all();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn epoch(&self) -> u64 {
        *lock(&self.epoch)
    }

    pub(super) fn set_dirty(&self) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::SeqCst)
    }

    /// Wait until `epoch` differs from `seen` or `timeout` elapses (`None` = no timeout).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn wait(&self, seen: u64, timeout: Option<std::time::Duration>) {
        use std::time::Instant;
        let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
        let mut g = lock(&self.epoch);
        while *g == seen {
            match deadline {
                None => g = self.cond.wait(g).unwrap_or_else(PoisonError::into_inner),
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        break;
                    }
                    g = match self.cond.wait_timeout(g, dl - now) {
                        Ok((guard, _)) => guard,
                        Err(e) => e.into_inner().0,
                    };
                }
            }
        }
    }
}

/// The waker of one fiber poll. A fiber that suspends BLOCKED (blocking/host) or HELD (hold)
/// keeps the signal of the poll that suspended it; firing it makes the fiber eligible again.
/// Wakers of earlier polls point at signals nobody looks at any more, so a late or duplicate
/// wake can never make a fiber spuriously READY (which would perturb the round-robin).
pub(super) struct OpSignal {
    fired: AtomicBool,
    run: Arc<RunSignal>,
}

impl OpSignal {
    pub(super) fn new(run: Arc<RunSignal>) -> Arc<OpSignal> {
        Arc::new(OpSignal { fired: AtomicBool::new(false), run })
    }

    pub(super) fn fired(&self) -> bool {
        self.fired.load(Ordering::SeqCst)
    }
}

impl Wake for OpSignal {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.fired.store(true, Ordering::SeqCst);
        self.run.set_dirty();
        self.run.notify();
    }
}

/// Java `FiberState` (NEW is never observable: spawn makes a fiber READY at once; DONE fibers
/// are removed from the table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FState {
    Ready,
    /// Holds the baton (being polled).
    Running,
    Sleeping,
    /// Released the baton for `blocking`/`host` work (or a foreign pending future).
    Blocked,
    Waiting,
    /// Keeps the baton while a host future is pending (`hold`).
    Held,
}

/// Why a fiber's poll returned `Pending`, recorded by the `CoopHandle` op that suspended it.
pub(super) enum SuspendKind {
    Yield,
    /// Absolute monotonic deadline in ns.
    Sleep(u64),
    Wait,
    Blocked,
    Hold,
    /// The poll budget ran out while the fiber kept the baton: it is resumed first by the next
    /// `Run::poll`, with no pick — the order of execution is exactly that of an unsliced run.
    Slice,
}

pub(super) struct FiberSlot {
    id: FiberId,
    #[allow(dead_code)] // kept for debugging (Java names vthreads `coop-<id>-<name>`)
    name: String,
    state: FState,
    /// `None` while the future is being polled.
    task: Option<BoxFuture<()>>,
    /// Valid while SLEEPING.
    deadline: u64,
    /// Valid while BLOCKED/HELD: the signal that makes the fiber eligible again.
    op: Option<Arc<OpSignal>>,
    /// Valid while BLOCKED: pending outside any op, so only its waker can resume it — an abort
    /// cannot (there is no op to fail with `Err(Abort)`; re-polling would spin).
    foreign: bool,
    /// Set by an op during the poll, consumed right after it.
    suspend: Option<SuspendKind>,
    /// A stop another fiber asked for (spec v0.39.0); shared with the fiber's handles.
    stop: Arc<StopCell>,
}

/// Java `Scheduler`'s mutable fields.
pub(super) struct Sched {
    /// Every live fiber, ascending id order (DONE fibers are removed, like Java's `fibers.remove`).
    fibers: Vec<FiberSlot>,
    /// `(deadline, id)` min-heap — Java's `PriorityQueue<Fiber>` with the same tie-break.
    sleepers: BinaryHeap<Reverse<(u64, FiberId)>>,
    last_run_id: i64,
    id_seq: FiberId,
    /// A fiber keeping the baton through `hold`.
    holder: Option<FiberId>,
    /// The fiber being polled (Java `current`).
    current: Option<FiberId>,
    /// The last `drive` ended idle: the next pick follows the prompt-timer rule.
    idle: bool,
}

impl Sched {
    pub(super) fn new() -> Sched {
        Sched {
            fibers: Vec::new(),
            sleepers: BinaryHeap::new(),
            last_run_id: -1,
            id_seq: 0,
            holder: None,
            current: None,
            idle: false,
        }
    }

    fn index_of(&self, id: FiberId) -> Option<usize> {
        self.fibers.binary_search_by_key(&id, |f| f.id).ok()
    }

    fn slot_mut(&mut self, id: FiberId) -> Option<&mut FiberSlot> {
        let i = self.index_of(id)?;
        self.fibers.get_mut(i)
    }

    fn insert(&mut self, slot: FiberSlot) {
        let pos = self.fibers.partition_point(|f| f.id < slot.id);
        self.fibers.insert(pos, slot);
    }

    fn remove(&mut self, id: FiberId) -> Option<FiberSlot> {
        let i = self.index_of(id)?;
        Some(self.fibers.remove(i))
    }

    /// Admit completed work (Java `reacquire`: BLOCKED → READY) and apply an abort (Java
    /// `abort()`: every sleeper READY; here also every fiber BLOCKED in an op, resumed with
    /// `Err(Abort)` by that op). HELD fibers and foreign-pending ones are never forced.
    fn admit(&mut self, aborted: bool, dirty: bool) {
        if aborted {
            while let Some(Reverse((deadline, id))) = self.sleepers.pop() {
                self.make_ready_if_sleeping(id, deadline);
            }
        }
        if aborted || dirty {
            for f in &mut self.fibers {
                let forced = aborted && !f.foreign;
                if f.state == FState::Blocked && (forced || f.op.as_ref().is_some_and(|o| o.fired())) {
                    f.state = FState::Ready;
                    f.op = None;
                }
            }
        }
    }

    /// Every due sleeper becomes READY in `(deadline, id)` order — Java's timer thread, made
    /// infinitely prompt: a sleeper whose deadline passed while the baton was held is READY by
    /// the time the holder releases it.
    fn fold_due(&mut self, now: u64) {
        while let Some(&Reverse((deadline, id))) = self.sleepers.peek() {
            if deadline > now {
                break;
            }
            self.sleepers.pop();
            self.make_ready_if_sleeping(id, deadline);
        }
    }

    /// The run was idle (baton free): Java's timer wakes the earliest sleeper and, the baton
    /// being free, hands it the baton at once — before the next due sleeper becomes READY.
    fn wake_earliest_due(&mut self, now: u64) {
        while let Some(&Reverse((deadline, id))) = self.sleepers.peek() {
            if deadline > now {
                return;
            }
            self.sleepers.pop();
            if self.make_ready_if_sleeping(id, deadline) {
                return;
            }
        }
    }

    fn make_ready_if_sleeping(&mut self, id: FiberId, deadline: u64) -> bool {
        match self.slot_mut(id) {
            Some(f) if f.state == FState::Sleeping && f.deadline == deadline => {
                f.state = FState::Ready;
                true
            }
            _ => false,
        }
    }

    fn any_ready(&self) -> bool {
        self.fibers.iter().any(|f| f.state == FState::Ready)
    }

    fn has_blocked(&self) -> bool {
        self.fibers.iter().any(|f| f.state == FState::Blocked)
    }

    /// Java `selectNext`: the first READY fiber with id > `last_run_id`, else the lowest-id READY.
    fn select_next(&self) -> Option<FiberId> {
        let mut first = None;
        for f in &self.fibers {
            if f.state != FState::Ready {
                continue;
            }
            if first.is_none() {
                first = Some(f.id);
            }
            if i64::from(f.id) > self.last_run_id {
                return Some(f.id);
            }
        }
        first
    }

    /// Java `scheduleNext`'s hand-over: RUNNING, `current`, `lastRunId`.
    fn start(&mut self, id: FiberId) -> Option<BoxFuture<()>> {
        self.current = Some(id);
        self.last_run_id = i64::from(id);
        let f = self.slot_mut(id)?;
        f.state = FState::Running;
        f.task.take()
    }

    fn earliest_deadline(&mut self) -> Option<u64> {
        while let Some(&Reverse((deadline, id))) = self.sleepers.peek() {
            let valid = self
                .index_of(id)
                .and_then(|i| self.fibers.get(i))
                .is_some_and(|f| f.state == FState::Sleeping && f.deadline == deadline);
            if valid {
                return Some(deadline);
            }
            self.sleepers.pop();
        }
        None
    }

    /// Some fiber has not finished (DONE fibers are removed).
    pub(super) fn has_fibers(&self) -> bool {
        !self.fibers.is_empty()
    }

    /// Take every fiber future out (run teardown).
    pub(super) fn drain(&mut self) -> Vec<BoxFuture<()>> {
        self.holder = None;
        self.current = None;
        self.sleepers.clear();
        self.fibers.drain(..).filter_map(|f| f.task).collect()
    }
}

/// How `drive` stopped.
pub(super) enum Idle {
    /// No fiber is left.
    Done,
    /// Nothing READY; the earliest sleeper is due at this monotonic ns.
    Sleep(u64),
    /// Nothing READY and no sleeper: waiting for blocking/host work or a holder.
    WaitHost,
    /// The poll budget ran out ([`Shared::slice_tick`]): return to the host, poll again at once.
    Slice,
}

/// `Run::set_poll_budget`: how many statement/loop steps one `Run::poll` may run before it
/// returns to the host. Lock-free: `yield_now`/`tick` count on the hot path.
#[derive(Default)]
pub(super) struct PollBudget {
    /// 0 = unlimited (the default).
    budget: AtomicU32,
    used: AtomicU32,
}

/// Everything a run's fibers and handles share (one `Scheduler` + its `Coop` latch).
pub(super) struct Shared {
    pub(super) sched: Mutex<Sched>,
    pub(super) signal: Arc<RunSignal>,
    /// This run's own abort (Java `Scheduler.abort()`).
    pub(super) own_abort: AbortHandle,
    /// A session latch (Java `Coop.abortRequested`), when the run was made `with_abort`.
    pub(super) latch: Option<AbortHandle>,
    /// Triggers `own_abort` when the latch fires; unregistered when the run is dropped.
    pub(super) _latch_chain: Option<super::AbortHook>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) budget: PollBudget,
    /// Some fiber was ever asked to stop (spec v0.39.0, Java `stopsRequested`): until then a
    /// checkpoint looks at no fiber's stop.
    pub(super) stops_requested: AtomicBool,
}

impl Shared {
    pub(super) fn set_poll_budget(&self, steps: u32) {
        self.budget.budget.store(steps, Ordering::Relaxed);
        self.budget.used.store(0, Ordering::Relaxed);
    }

    /// Count one step; true when the budget is used up. The count restarts when `drive`
    /// returns to the host ([`Idle::Slice`]).
    pub(super) fn slice_tick(&self) -> bool {
        let budget = self.budget.budget.load(Ordering::Relaxed);
        if budget == 0 {
            return false;
        }
        let used = self.budget.used.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        used >= budget
    }

    /// The budget is used up (by any fiber, e.g. during hand-offs between fibers).
    fn slice_spent(&self) -> bool {
        let budget = self.budget.budget.load(Ordering::Relaxed);
        budget != 0 && self.budget.used.load(Ordering::Relaxed) >= budget
    }

    pub(super) fn is_aborted(&self) -> bool {
        self.own_abort.is_aborted() || self.latch.as_ref().is_some_and(AbortHandle::is_aborted)
    }

    pub(super) fn stops_requested(&self) -> bool {
        self.stops_requested.load(Ordering::SeqCst)
    }

    /// Java `requestStop` (spec v0.39.0), called on the baton: ask fiber `target` to stop — it
    /// raises [`crate::error::Signal::ThreadStop`] at its next stop point. A sleeping fiber is woken
    /// at once (its entry in the sleepers heap is stale from then on); the interrupter of a wait it
    /// is in off the baton runs on a thread of its own. False when the fiber has ended or a stop as
    /// strong was asked for already.
    pub(super) fn request_stop(&self, target: FiberId, kind: StopKind) -> bool {
        let interrupter = {
            let mut s = lock(&self.sched);
            let Some(f) = s.slot_mut(target) else {
                return false;
            };
            let interrupter = match f.stop.request(kind) {
                Requested::Already => return false,
                Requested::Asked(interrupter) => interrupter,
            };
            if f.state == FState::Sleeping {
                f.state = FState::Ready;
            }
            interrupter
        };
        self.stops_requested.store(true, Ordering::SeqCst);
        if let Some(interrupter) = interrupter {
            stop::interrupt(interrupter);
        }
        self.signal.notify();
        true
    }

    /// Java `anotherReady`, with due sleepers and completed work admitted first.
    pub(super) fn another_ready(&self, me: FiberId) -> bool {
        let aborted = self.is_aborted();
        let dirty = self.signal.take_dirty();
        let mut s = lock(&self.sched);
        s.admit(aborted, dirty);
        if !s.sleepers.is_empty() {
            let now = self.clock.monotonic_ns();
            s.fold_due(now);
        }
        s.fibers.iter().any(|f| f.id != me && f.state == FState::Ready)
    }

    /// Record why the fiber being polled (normally `me`) is about to return `Pending`. The
    /// polled fiber wins: a handle of another fiber awaited inside this poll suspends this one.
    pub(super) fn set_suspend(&self, me: FiberId, kind: SuspendKind) {
        let mut s = lock(&self.sched);
        let target = s.current.unwrap_or(me);
        if let Some(f) = s.slot_mut(target) {
            f.suspend = Some(kind);
        }
    }

    /// Java `wake`: WAITING → READY, a no-op in any other state.
    pub(super) fn wake(&self, id: FiberId) {
        let changed = {
            let mut s = lock(&self.sched);
            match s.slot_mut(id) {
                Some(f) if f.state == FState::Waiting => {
                    f.state = FState::Ready;
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.signal.notify();
        }
    }

    /// The baton loop: hand the baton round-robin until nothing is READY.
    pub(super) fn drive(self: &Arc<Self>) -> Idle {
        let mut prompt = std::mem::take(&mut lock(&self.sched).idle);
        loop {
            let (id, mut task) = match self.next_to_run(&mut prompt) {
                Ok(next) => next,
                Err(idle) => return idle,
            };
            let op = OpSignal::new(Arc::clone(&self.signal));
            let waker = Waker::from(Arc::clone(&op));
            let mut cx = Context::from_waker(&waker);
            let mut guard = PollGuard { shared: self, id, armed: true };
            let res = task.as_mut().poll(&mut cx);
            guard.armed = false;
            drop(waker);
            // Between two picks: returning to the host here changes nothing about the order.
            if self.after_poll(id, task, res, op) || self.slice_spent() {
                self.budget.used.store(0, Ordering::Relaxed);
                return Idle::Slice;
            }
        }
    }

    /// Pick the next fiber to poll (Java `scheduleNext`), or report why the run is idle.
    fn next_to_run(&self, prompt: &mut bool) -> Result<(FiberId, BoxFuture<()>), Idle> {
        let mut s = lock(&self.sched);
        loop {
            if let Some(h) = s.holder {
                let held =
                    s.index_of(h).and_then(|i| s.fibers.get(i)).map(|f| (f.state, f.op.as_ref().map(|o| o.fired())));
                match held {
                    Some((FState::Held, fired)) => {
                        if fired != Some(false) {
                            s.holder = None;
                            *prompt = false;
                            // the holder keeps the baton: no pick, `last_run_id` unchanged
                            s.current = Some(h);
                            let task = s.slot_mut(h).and_then(|f| {
                                f.state = FState::Running;
                                f.op = None;
                                f.task.take()
                            });
                            match task {
                                Some(t) => return Ok((h, t)),
                                None => {
                                    s.current = None;
                                    s.remove(h);
                                    continue;
                                }
                            }
                        }
                        s.idle = true;
                        return Err(Idle::WaitHost);
                    }
                    _ => s.holder = None,
                }
            }

            let aborted = self.is_aborted();
            let dirty = self.signal.take_dirty();
            s.admit(aborted, dirty);
            if !s.sleepers.is_empty() {
                let now = self.clock.monotonic_ns();
                if *prompt && !s.any_ready() {
                    s.wake_earliest_due(now);
                } else {
                    s.fold_due(now);
                }
            }
            *prompt = false;

            if let Some(id) = s.select_next() {
                match s.start(id) {
                    Some(task) => return Ok((id, task)),
                    None => {
                        // a slot without a future cannot run: retire it
                        s.current = None;
                        s.remove(id);
                        continue;
                    }
                }
            }
            if s.fibers.is_empty() {
                return Err(Idle::Done);
            }
            if let Some(deadline) = s.earliest_deadline() {
                // Only sleepers can move the run on: a virtual clock jumps to the deadline (time
                // stands still while blocking/host work is in flight, so never jump past it). A
                // clock that claims a jump without reaching the deadline would spin this loop.
                if !s.has_blocked() && self.clock.advance_idle(deadline) && self.clock.monotonic_ns() >= deadline {
                    *prompt = true;
                    continue;
                }
                s.idle = true;
                return Err(Idle::Sleep(deadline));
            }
            s.idle = true;
            return Err(Idle::WaitHost);
        }
    }

    /// Apply the outcome of one fiber poll (Java `complete` / the op's state transition).
    /// True when the fiber paused for the poll budget (`drive` must return to the host).
    fn after_poll(&self, id: FiberId, task: BoxFuture<()>, res: Poll<()>, op: Arc<OpSignal>) -> bool {
        let mut s = lock(&self.sched);
        s.current = None;
        if res.is_ready() {
            // DONE: removed; the next pick keeps this id as `last_run_id`
            let slot = s.remove(id);
            drop(s);
            drop(slot);
            drop(task);
            return false;
        }
        let Some(i) = s.index_of(id) else {
            drop(s);
            drop(task);
            return false;
        };
        let kind = s.fibers[i].suspend.take();
        let sliced = matches!(kind, Some(SuspendKind::Slice));
        let state = match kind {
            Some(SuspendKind::Yield) => FState::Ready,
            Some(SuspendKind::Sleep(deadline)) => {
                s.fibers[i].deadline = deadline;
                s.sleepers.push(Reverse((deadline, id)));
                FState::Sleeping
            }
            Some(SuspendKind::Wait) => FState::Waiting,
            Some(SuspendKind::Hold) => {
                s.holder = Some(id);
                s.fibers[i].op = Some(Arc::clone(&op));
                FState::Held
            }
            // Held with no op: the next `next_to_run` resumes it at once, before any pick.
            Some(SuspendKind::Slice) => {
                s.holder = Some(id);
                s.fibers[i].op = None;
                FState::Held
            }
            Some(SuspendKind::Blocked) => {
                s.fibers[i].op = Some(Arc::clone(&op));
                s.fibers[i].foreign = false;
                FState::Blocked
            }
            // A future pending outside any CoopHandle op waits for its waker like `host`.
            None => {
                s.fibers[i].op = Some(Arc::clone(&op));
                s.fibers[i].foreign = true;
                FState::Blocked
            }
        };
        s.fibers[i].state = state;
        s.fibers[i].task = Some(task);
        drop(s);
        if op.fired() {
            // completed while still being polled: make sure the next admission scan sees it
            self.signal.set_dirty();
        }
        sliced
    }
}

/// Retires a fiber whose poll unwound (a panic resumed from blocking work, or an interpreter
/// bug), so the run stays consistent and can still finish.
struct PollGuard<'a> {
    shared: &'a Shared,
    id: FiberId,
    armed: bool,
}

impl Drop for PollGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let slot = {
                let mut s = lock(&self.shared.sched);
                s.current = None;
                if s.holder == Some(self.id) {
                    s.holder = None;
                }
                s.remove(self.id)
            };
            drop(slot);
        }
    }
}

impl Sched {
    /// The next fiber id. After 2^32 spawns the counter wraps: ids still in use are skipped, so
    /// two live fibers never share one (Java's `int` counter goes negative instead; either way
    /// the order is moot).
    fn next_id(&mut self) -> FiberId {
        let mut id = self.id_seq;
        while self.index_of(id).is_some() {
            id = id.wrapping_add(1);
        }
        self.id_seq = id.wrapping_add(1);
        id
    }
}

/// A new fiber's table entry, READY.
fn new_slot(id: FiberId, name: &str, task: BoxFuture<()>, stop: Arc<StopCell>) -> FiberSlot {
    FiberSlot {
        id,
        name: name.to_string(),
        state: FState::Ready,
        task: Some(task),
        deadline: 0,
        op: None,
        foreign: false,
        suspend: None,
        stop,
    }
}

/// Java `Scheduler.spawn`: a READY fiber with the next id. The body runs without the lock
/// (it only builds the future); the slot is inserted in id order.
pub(super) fn spawn_fiber<F>(shared: &Arc<Shared>, name: &str, body: F) -> FiberId
where
    F: FnOnce(CoopHandle) -> BoxFuture<()>,
{
    let id = lock(&shared.sched).next_id();
    let stop = StopCell::new();
    let task = body(CoopHandle { shared: Arc::clone(shared), id, inline: false, stop: Arc::clone(&stop) });
    lock(&shared.sched).insert(new_slot(id, name, task, stop));
    shared.signal.notify();
    id
}

/// Java `Scheduler.runOnBaton` (spec v0.39.0): [`spawn_fiber`] for work from outside the run,
/// unless the run is over — no fiber is left — when the fiber would be inserted. `None` then (the
/// future is dropped unpolled, after the lock).
pub(super) fn spawn_fiber_if_running<F>(shared: &Arc<Shared>, name: &str, body: F) -> Option<FiberId>
where
    F: FnOnce(CoopHandle) -> BoxFuture<()>,
{
    let id = {
        let mut s = lock(&shared.sched);
        if !s.has_fibers() {
            return None;
        }
        s.next_id()
    };
    let stop = StopCell::new();
    let task = body(CoopHandle { shared: Arc::clone(shared), id, inline: false, stop: Arc::clone(&stop) });
    let left = {
        let mut s = lock(&shared.sched);
        if s.has_fibers() {
            s.insert(new_slot(id, name, task, stop));
            None
        } else {
            Some(task)
        }
    };
    if left.is_some() {
        return None;
    }
    shared.signal.notify();
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::super::{Run, Step, VirtualClock};
    use super::*;
    use std::sync::Mutex as StdMutex;

    /// After the id counter wraps, a new fiber must not reuse the id of a live one (two slots
    /// with one id would let `remove` retire the wrong fiber and strand the run).
    #[test]
    fn fiber_ids_skip_live_ids_after_wrapping() {
        let mut run = Run::new(Arc::new(VirtualClock::new(0, 0)));
        let ran = Arc::new(StdMutex::new(Vec::new()));
        let r0 = Arc::clone(&ran);
        assert_eq!(run.spawn_root("root", move |_| Box::pin(async move { r0.lock().unwrap().push(0u32) })), 0);
        lock(&run.shared.sched).id_seq = u32::MAX;
        let mut ids = Vec::new();
        for _ in 0..2 {
            let r = Arc::clone(&ran);
            let id = spawn_fiber(&run.shared, "w", move |h| {
                Box::pin(async move {
                    let _ = h.yield_now().await;
                    r.lock().unwrap().push(h.id());
                })
            });
            ids.push(id);
        }
        assert_eq!(ids, [u32::MAX, 1], "the wrapped counter skips the root's id 0");
        assert_eq!(run.poll(), Step::Done);
        let mut ran = ran.lock().unwrap().clone();
        ran.sort_unstable();
        assert_eq!(ran, [0, 1, u32::MAX], "every fiber ran to completion");
    }
}
