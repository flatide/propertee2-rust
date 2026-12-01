//! The single-baton cooperative executor (Java `coop/Scheduler` + `coop/Coop`; design
//! `../propertee2-java/docs/java25-vthread-runtime-design-ko.md`, docs/PORTING_PLAN.ko.md §3.2).
//!
//! Every ProperTee logical thread (the root program, each `multi` worker, the monitor) is a
//! *fiber*: a boxed `Send + 'static` future. [`Run::poll`] is the baton loop. At most one fiber
//! runs at a time; it runs until it reaches an explicit suspension point (`.await` on one of the
//! [`CoopHandle`] operations below) and the baton passes on in deterministic round-robin order.
//!
//! **Java rules reproduced exactly** (`Scheduler.java`):
//! - ids are assigned in spawn order starting at 0 (the root);
//! - next holder = the first READY fiber with id > `last_run_id`, else the lowest-id READY fiber;
//! - sleepers wake in `(deadline, id)` order; a due sleeper becomes READY before the next pick
//!   (Java's timer thread does this asynchronously — here it is folded into every pick and into
//!   `yield_now`'s "is another fiber READY?" test, i.e. an infinitely prompt timer). When the run
//!   was idle (baton free), the earliest due sleeper gets the baton alone first, exactly as
//!   Java's timer hands a free baton to the sleeper it wakes;
//! - `yield_now` = checkpoint, then hand off only if another fiber is READY (else keep running);
//!   a fiber resumed after a hand-off does not check abort again (Java `yield_`);
//! - `sleep(ms)` always releases the baton, even for `ms <= 0` (deadline = now + ms, the
//!   product wrapping like Java's `long`);
//! - `blocking`/`host` release the baton and re-acquire it through the normal pick (READY when
//!   the work completes), then check abort (Java `reacquire` → `pollAbort`). Java runs blocking
//!   work at once on the releasing fiber's own virtual thread, while the next holder still has to
//!   be scheduled, so fast work is done before that fiber's first statement boundary; natively
//!   the helper gets the same head start (see Platforms);
//! - `await_children` returns at once if the condition already holds, else WAITING until `wake`;
//! - a finished fiber is DONE and removed; the pick that follows uses its id as `last_run_id`;
//! - abort: every fiber gets `Err(Signal::Abort)` at its next checkpoint (statement-boundary
//!   `yield_now`, loop-iteration `checkpoint`, sleep wake, blocking/host return, children wake);
//!   sleepers are force-woken. Fibers suspended in `blocking`/`host` are resumed at once with
//!   `Err(Signal::Abort)`: the helper thread's work is detached (its result dropped) and a host
//!   future is dropped. WAITING parents are woken by their dying children (Java); a `hold` is
//!   never interrupted (its host must complete it, e.g. with a debugger Quit), nor is a fiber
//!   pending outside any op (no op can fail it, so it resumes when its own waker fires — Java's
//!   BLOCKED fiber at the host call's return);
//! - stopping one fiber (spec v0.39.0, [`CoopHandle::request_stop`]): it gets
//!   `Err(Signal::ThreadStop)` at the same checkpoints, after the abort check, and also when it
//!   gets the baton back after a yield (Java `yield_` → `pollStop`). A sleeper is woken at once; a
//!   fiber in `blocking`/`host` is not resumed early — its call finishes, unless the call armed an
//!   interrupt ([`StopArm`]) — and raises the stop when it returns, its result dropped. A `Kill`
//!   asked for after a `Stop` is raised again.
//!
//! **Deviations from Java** (deliberate): a SLEEP that starts after the abort returns at once
//! (Java drains its sleeper queue once, so such a sleep ran its full length); fibers BLOCKED in
//! `blocking`/`host` resume at the abort rather than when the host call returns (see above).
//! A panic inside `blocking` work stands for Java's exception: it is re-raised on the fiber at
//! re-acquire, except on an aborted run, where the abort wins (Java's `finally { reacquire }`).
//!
//! **Suspension protocol.** A fiber is polled only while it holds the baton. Each [`CoopHandle`]
//! operation that gives the baton away records why (yield, sleep deadline, children wait,
//! blocking/host completion, hold) in the fiber's table entry and returns `Pending` once; the
//! baton loop applies the matching Java state transition. Every poll gets a fresh waker; a
//! BLOCKED/HELD fiber keeps the one of the poll that suspended it, so only the completion it
//! waits for can make it eligible again (late or duplicate wakes never perturb the
//! round-robin). A fiber future that returns `Pending` outside any op is treated as BLOCKED on
//! its waker. Ops are awaited one at a time (never raced with `join`/`select`).
//!
//! **Platforms.** Natively, `blocking` runs its closure on a helper OS thread (a process-wide
//! pool kept warm: every run starts one helper ahead) while other fibers keep the baton moving
//! (so `SHELL`/`HTTP`/slow externals in `multi` workers overlap), and [`Run::block_on`] waits on a
//! condvar between steps. When another fiber is READY, the driver first gives the helper a short
//! head start (200 µs): work done by then passes the baton once and the fiber is READY at once,
//! exactly as on wasm32; slower work suspends the fiber BLOCKED. On `wasm32` there are no
//! threads: `blocking` runs the closure inline and then passes the baton once (identical
//! observable order for instantaneous work); the embedder drives [`Run::poll`] from JavaScript
//! (`Step::Sleep(ms)` → `setTimeout`, `Step::WaitHost` → after a host completion), and `host`
//! futures complete when the JS host answers a request.
//!
// wasm32 has no `Run::block_on`: there the link goes to the type.
#![cfg_attr(target_arch = "wasm32", doc = "[`Run::block_on`]: Run")]
//!
//! All time comes from a [`Clock`] — `std::time::Instant`/`SystemTime` panic on wasm32 and a
//! [`VirtualClock`] makes SLEEP-heavy tests deterministic and instant: [`Run::poll`] calls
//! [`Clock::advance_idle`] whenever only sleepers can move the run on (no blocking/host work in
//! flight — such work takes no virtual time), so a virtual clock never makes a driver wait.

mod sched;
mod stop;

#[cfg(not(target_arch = "wasm32"))]
mod pool;
#[cfg(not(target_arch = "wasm32"))]
mod tz;

use crate::error::{Signal, StopKind, TeeError};
use sched::{lock, Idle, OpSignal, RunSignal, Sched, Shared, SuspendKind};
use stop::StopCell;
pub use stop::{StopArm, StopDisarm};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};

/// Logical-thread id (0 = the root fiber).
pub type FiberId = u32;

/// A boxed, sendable future (fiber bodies, host work).
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Work completed by the host asynchronously (wasm host requests, async externals, async
/// debugger pauses). Its waker must be honored: when it completes, the fiber becomes READY.
pub type HostFuture<T> = BoxFuture<T>;

/// The single source of time for a run (SLEEP deadlines, MILTIME, DATE/TIME).
pub trait Clock: Send + Sync {
    /// Monotonic nanoseconds (Java `System.nanoTime()`).
    fn monotonic_ns(&self) -> u64;
    /// Epoch milliseconds (Java `System.currentTimeMillis()`).
    fn wall_ms(&self) -> i64;
    /// The local UTC offset in minutes at `epoch_ms` (e.g. `540` for Asia/Seoul) — JVM default
    /// time zone semantics for DATE/TIME.
    fn local_offset_minutes(&self, epoch_ms: i64) -> i32;
    /// Called when the run is idle except for sleepers. A virtual clock jumps to `deadline_ns`
    /// and returns `true` (the driver re-polls at once); a real clock returns `false` (the driver
    /// waits until the deadline).
    fn advance_idle(&self, deadline_ns: u64) -> bool {
        let _ = deadline_ns;
        false
    }
}

/// The real clock (native only): `Instant` for SLEEP, `SystemTime` for MILTIME, and the local
/// zone from `TZ` / `/etc/localtime` (TZif v1–v3 incl. the POSIX footer rule), UTC as fallback.
///
/// The zone follows the JVM's default-zone rules (see [`SystemClock::local_offset_minutes_with_tz`]);
/// each distinct `TZ` value is resolved once per process and cached, as the JVM resolves its
/// default zone once. `monotonic_ns` counts from a process-wide anchor `Instant` taken at first
/// use.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

#[cfg(not(target_arch = "wasm32"))]
impl SystemClock {
    /// [`Clock::local_offset_minutes`] for an explicit `TZ` environment value (`None` = unset),
    /// resolved like the JVM's default zone: unset/empty → `/etc/localtime` (Linux: Debian's
    /// `/etc/timezone` first); a leading `:` ignored; Java custom ids (`GMT+5` = UTC+5, unlike
    /// POSIX); the JDK's `SystemV/*` ids (its rules: the OS databases dropped them); Java's
    /// three-letter ids (`JST` → Asia/Tokyo); zoneinfo names or absolute paths
    /// (TZif v1–v4, footer rule beyond the last transition); POSIX TZ strings (`KST-9`,
    /// `EST5EDT,M3.2.0,M11.1.0`); anything else UTC. Rounded to the nearest minute.
    pub fn local_offset_minutes_with_tz(tz: Option<&str>, epoch_ms: i64) -> i32 {
        tz::local_offset_minutes(tz, epoch_ms)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Clock for SystemClock {
    fn monotonic_ns(&self) -> u64 {
        use std::sync::OnceLock;
        use std::time::Instant;
        static ANCHOR: OnceLock<Instant> = OnceLock::new();
        let anchor = *ANCHOR.get_or_init(Instant::now);
        u64::try_from(Instant::now().saturating_duration_since(anchor).as_nanos()).unwrap_or(u64::MAX)
    }

    fn wall_ms(&self) -> i64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
            Err(e) => i64::try_from(e.duration().as_millis()).map_or(i64::MIN, |ms| -ms),
        }
    }

    fn local_offset_minutes(&self, epoch_ms: i64) -> i32 {
        let tz = std::env::var_os("TZ");
        // a non-UTF-8 value names no zone the JVM could know: UTC
        let tz = tz.as_ref().map(|v| v.to_str().unwrap_or("\u{0}"));
        tz::local_offset_minutes(tz, epoch_ms)
    }
}

/// A deterministic clock: time stands still while fibers run and jumps to the next deadline
/// when only sleepers remain. `wall_ms` = `wall_base_ms` + elapsed virtual time; the local
/// offset is fixed.
pub struct VirtualClock {
    now_ns: AtomicU64,
    wall_base_ms: i64,
    offset_minutes: i32,
}

impl VirtualClock {
    /// A clock at virtual time 0 whose wall clock starts at `wall_base_ms` (epoch millis), in a
    /// zone `local_offset_minutes` from UTC.
    pub fn new(wall_base_ms: i64, local_offset_minutes: i32) -> VirtualClock {
        VirtualClock { now_ns: AtomicU64::new(0), wall_base_ms, offset_minutes: local_offset_minutes }
    }
}

impl fmt::Debug for VirtualClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualClock")
            .field("now_ns", &self.monotonic_ns())
            .field("wall_base_ms", &self.wall_base_ms)
            .field("offset_minutes", &self.offset_minutes)
            .finish()
    }
}

impl Clock for VirtualClock {
    fn monotonic_ns(&self) -> u64 {
        self.now_ns.load(Ordering::SeqCst)
    }

    fn wall_ms(&self) -> i64 {
        // u64::MAX / 1e6 fits an i64
        self.wall_base_ms.saturating_add((self.monotonic_ns() / 1_000_000) as i64)
    }

    fn local_offset_minutes(&self, epoch_ms: i64) -> i32 {
        let _ = epoch_ms;
        self.offset_minutes
    }

    fn advance_idle(&self, deadline_ns: u64) -> bool {
        self.now_ns.fetch_max(deadline_ns, Ordering::SeqCst);
        true
    }
}

/// Have a helper thread for blocking work up before a run needs it (natively; a no-op when one is
/// idle or starting already, and on wasm32). Every run does this when it is created; an entry
/// point calls it before parsing, so the thread is up by the run's first blocking call.
pub(crate) fn prewarm_helpers() {
    #[cfg(not(target_arch = "wasm32"))]
    pool::prewarm();
}

/// The default clock for this target: [`SystemClock`] natively, a [`VirtualClock`] on wasm32
/// (wasm embedders install a host clock).
///
// wasm32 has no `SystemClock`: there the link goes to the trait.
#[cfg_attr(target_arch = "wasm32", doc = "[`SystemClock`]: Clock")]
pub fn default_clock() -> Arc<dyn Clock> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(SystemClock)
    }
    #[cfg(target_arch = "wasm32")]
    {
        Arc::new(VirtualClock::new(0, 0))
    }
}

/// Cooperative cancellation (Java `Coop.abort()` / `Scheduler.abort()`), callable from any
/// thread. A handle may be *latched* into later runs ([`Run::with_abort`]): a session whose latch
/// was triggered aborts every later run at its first checkpoint.
#[derive(Clone)]
pub struct AbortHandle {
    inner: Arc<AbortInner>,
}

struct AbortInner {
    flag: AtomicBool,
    /// Drivers to wake when triggered (the runs this handle aborts).
    targets: Mutex<Vec<Weak<RunSignal>>>,
    /// Callbacks to run once when triggered ([`AbortHandle::on_abort`]).
    hooks: Mutex<AbortHooks>,
}

type AbortCallback = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct AbortHooks {
    next_id: u64,
    pending: Vec<(u64, AbortCallback)>,
}

impl AbortHandle {
    /// A fresh, untriggered handle.
    pub fn new() -> AbortHandle {
        AbortHandle {
            inner: Arc::new(AbortInner {
                flag: AtomicBool::new(false),
                targets: Mutex::new(Vec::new()),
                hooks: Mutex::new(AbortHooks::default()),
            }),
        }
    }

    /// Trigger: attached runs see `Err(Signal::Abort)` at their next checkpoint; sleepers are
    /// force-woken and a waiting driver is notified; registered [`on_abort`](Self::on_abort)
    /// callbacks run (once, on the calling thread).
    pub fn abort(&self) {
        self.inner.flag.store(true, Ordering::SeqCst);
        let targets: Vec<Arc<RunSignal>> = lock(&self.inner.targets).iter().filter_map(Weak::upgrade).collect();
        for t in targets {
            t.set_dirty();
            t.notify();
        }
        let hooks = std::mem::take(&mut lock(&self.inner.hooks).pending);
        for (_, hook) in hooks {
            hook();
        }
    }

    /// Run `f` once when this handle is triggered — at once (on this thread) if it already was.
    /// Dropping the returned guard first unregisters it. Blocked host work keeps running on its
    /// helper thread after an abort, so work that should stop registers its own cancellation
    /// here (`SHELL` kills its task — a deliberate deviation: Java never interrupts blocked
    /// work on abort and lets the process complete). `f` must not abort this handle again or
    /// take locks the aborting thread may hold.
    pub fn on_abort(&self, f: impl FnOnce() + Send + 'static) -> AbortHook {
        let mut hooks = lock(&self.inner.hooks);
        // `abort` sets the flag before it drains the hooks, so a hook added after the drain sees it
        if self.is_aborted() {
            drop(hooks);
            f();
            return AbortHook { registration: None };
        }
        let id = hooks.next_id;
        hooks.next_id += 1;
        hooks.pending.push((id, Box::new(f)));
        AbortHook { registration: Some((Arc::clone(&self.inner), id)) }
    }

    /// Whether the handle has been triggered.
    pub fn is_aborted(&self) -> bool {
        self.inner.flag.load(Ordering::SeqCst)
    }

    /// Attach a run's driver signal. The run reads the flag at every checkpoint, so an abort
    /// that lands before the attach is never lost (Java's publish + re-check).
    fn attach(&self, signal: &Arc<RunSignal>) {
        let mut targets = lock(&self.inner.targets);
        targets.retain(|w| w.strong_count() > 0);
        targets.push(Arc::downgrade(signal));
    }
}

impl Default for AbortHandle {
    fn default() -> Self {
        AbortHandle::new()
    }
}

/// A registered [`AbortHandle::on_abort`] callback; dropping it unregisters the callback if it
/// has not run yet.
#[must_use = "dropping the guard unregisters the callback"]
pub struct AbortHook {
    registration: Option<(Arc<AbortInner>, u64)>,
}

impl Drop for AbortHook {
    fn drop(&mut self) {
        if let Some((inner, id)) = self.registration.take() {
            lock(&inner.hooks).pending.retain(|(h, _)| *h != id);
        }
    }
}

impl fmt::Debug for AbortHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AbortHook").field("registered", &self.registration.is_some()).finish()
    }
}

impl fmt::Debug for AbortHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AbortHandle").field("aborted", &self.is_aborted()).finish()
    }
}

/// Why [`Run::poll`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Every fiber has finished (also after an abort has fully unwound).
    Done,
    /// Nothing is READY; the earliest sleeper is due in this many milliseconds (>= 0, rounded up).
    Sleep(u64),
    /// Nothing is READY and no sleeper is pending: waiting for blocking work / host futures to
    /// complete (or for a fiber holding the baton through [`CoopHandle::hold`]).
    WaitHost,
}

/// One execution: owns every fiber of one root program run (Java: one `Scheduler`). Dropping a run
/// before every fiber finished aborts it first (its own handle, never a latch), so its
/// [`AbortHandle::on_abort`] callbacks run as for any abort: `SHELL` kills its running tasks.
pub struct Run {
    shared: Arc<Shared>,
}

impl Run {
    /// An empty run on `clock`; [`Run::spawn_root`] gives it its program.
    pub fn new(clock: Arc<dyn Clock>) -> Run {
        Run::build(clock, None)
    }

    /// A run that is also aborted when `latch` is triggered (before or during the run).
    pub fn with_abort(clock: Arc<dyn Clock>, latch: AbortHandle) -> Run {
        Run::build(clock, Some(latch))
    }

    fn build(clock: Arc<dyn Clock>, latch: Option<AbortHandle>) -> Run {
        prewarm_helpers();
        let signal = Arc::new(RunSignal::new());
        let own_abort = AbortHandle::new();
        own_abort.attach(&signal);
        // A triggered latch also triggers the run's own handle, so `abort_handle()` callbacks
        // (e.g. SHELL's kill) fire for every abort source.
        let latch_chain = latch.as_ref().map(|latch| {
            latch.attach(&signal);
            let own = own_abort.clone();
            latch.on_abort(move || own.abort())
        });
        Run {
            shared: Arc::new(Shared {
                sched: Mutex::new(Sched::new()),
                signal,
                own_abort,
                latch,
                _latch_chain: latch_chain,
                clock,
                budget: sched::PollBudget::default(),
                stops_requested: std::sync::atomic::AtomicBool::new(false),
            }),
        }
    }

    /// Spawn the root fiber (id 0). `body` receives the fiber's own handle.
    pub fn spawn_root<F>(&mut self, name: &str, body: F) -> FiberId
    where
        F: FnOnce(CoopHandle) -> BoxFuture<()>,
    {
        sched::spawn_fiber(&self.shared, name, body)
    }

    /// Advance the run: wake due sleepers, admit completed host work, and pass the baton
    /// round-robin until no fiber is READY. Never blocks (natively a blocking call may wait up to
    /// its 200 µs head start for its helper, see the module docs).
    pub fn poll(&mut self) -> Step {
        match self.shared.drive() {
            Idle::Done => Step::Done,
            Idle::Sleep(deadline) => {
                let ns = deadline.saturating_sub(self.shared.clock.monotonic_ns());
                Step::Sleep(ns / 1_000_000 + u64::from(ns % 1_000_000 != 0))
            }
            Idle::WaitHost => Step::WaitHost,
            Idle::Slice => Step::Sleep(0),
        }
    }

    /// Let one [`poll`](Self::poll) run at most about `steps` statement and loop-iteration steps
    /// before it returns `Step::Sleep(0)` ("poll again at once"), so a host event loop (the wasm
    /// playground) stays responsive and can deliver an abort during a long computation. The
    /// order of execution is unchanged: the run resumes exactly where it paused. An abort that
    /// arrives between the two polls ends the fiber that paused for the budget right there (no
    /// further statement or loop iteration of it starts); a fiber parked in a hand-off may still
    /// run one more statement when it next gets the baton, as in Java, whose `yield_` re-acquires
    /// the baton without an abort check (a fiber not started yet runs what comes before its first
    /// checkpoint: the interpreter's `multi` workers check first, as Java's do since 0.46.1).
    /// `0` (the default) means no limit.
    pub fn set_poll_budget(&mut self, steps: u32) {
        self.shared.set_poll_budget(steps);
    }

    /// Drive the run to completion on this thread, waiting (condvar) between steps; with a
    /// virtual clock, idle sleeps are skipped via [`Clock::advance_idle`]. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn block_on(&mut self) {
        loop {
            let seen = self.shared.signal.epoch();
            match self.shared.drive() {
                Idle::Done => return,
                Idle::Sleep(deadline) => {
                    let now = self.shared.clock.monotonic_ns();
                    if deadline > now {
                        self.shared.signal.wait(seen, Some(std::time::Duration::from_nanos(deadline - now)));
                    }
                }
                Idle::WaitHost => self.shared.signal.wait(seen, None),
                Idle::Slice => {}
            }
        }
    }

    /// A handle that aborts this run only (triggering it never touches a latch). It also reports,
    /// and runs its `on_abort` callbacks for, an abort that arrives through the latch.
    pub fn abort_handle(&self) -> AbortHandle {
        self.shared.own_abort.clone()
    }

    /// A handle that runs work on this run's baton from any thread ([`BatonHandle::run_on_baton`]).
    pub fn baton_handle(&self) -> BatonHandle {
        BatonHandle { shared: Arc::downgrade(&self.shared) }
    }

    /// Whether the run was aborted (its own handle or its latch).
    pub fn is_aborted(&self) -> bool {
        self.shared.is_aborted()
    }

    /// The run's clock.
    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.shared.clock)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // A run dropped before every fiber finished ended as aborted (`Execution::finish` before
        // `Done`, a dropped execution or snippet): fire its own abort so the `on_abort` callbacks
        // run as for every other abort — `SHELL` kills its task instead of leaving it running.
        // The session latch is not touched: the session stays usable.
        let unfinished = lock(&self.shared.sched).has_fibers();
        if unfinished {
            self.shared.own_abort.abort();
        }
        // Fiber futures hold handles to this run: drop them (outside the lock — a future's drop
        // may call back into the run) to break the cycle; a drop that spawns is drained too.
        for _ in 0..8 {
            let tasks = lock(&self.shared.sched).drain();
            if tasks.is_empty() {
                break;
            }
            drop(tasks);
        }
    }
}

impl fmt::Debug for Run {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Run").field("aborted", &self.is_aborted()).finish_non_exhaustive()
    }
}

/// Error text of [`CoopHandle::await_children`] in inline mode (the interpreter rejects a `multi`
/// with threads or a monitor there before it spawns anything; one with neither never waits).
const INLINE_AWAIT: &str = "Cannot wait for threads while the program is paused";

/// Error text of [`CoopHandle::host`] in inline mode on wasm32, where a pending host request can
/// never complete while the paused fiber keeps the only thread.
#[cfg(target_arch = "wasm32")]
const INLINE_HOST: &str = "Cannot wait for the host while the program is paused";

/// Runs work on a run's baton from outside it (Java `Scheduler.runOnBaton`, spec v0.39.0: a host
/// stops one thread this way): the work becomes a short-lived fiber of the run, picked like any
/// other, with the next id. Cheap to clone, callable from any thread; it does not keep the run
/// alive. A driver waiting in [`Run::block_on`] wakes up for the new fiber; one that polls
/// ([`Run::poll`]) runs it at its next poll.
#[derive(Clone)]
pub struct BatonHandle {
    shared: std::sync::Weak<Shared>,
}

impl BatonHandle {
    /// Spawn `body` as a new fiber of the run; `body` gets the fiber's own handle. False when the
    /// run is over — no fiber is left, or the run was dropped — and the work is then not done (a
    /// run that ends while the fiber is being built drops its future unpolled).
    pub fn run_on_baton<F>(&self, name: &str, body: F) -> bool
    where
        F: FnOnce(CoopHandle) -> BoxFuture<()>,
    {
        match self.shared.upgrade() {
            Some(shared) => sched::spawn_fiber_if_running(&shared, name, body).is_some(),
            None => false,
        }
    }
}

impl fmt::Debug for BatonHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BatonHandle").finish_non_exhaustive()
    }
}

/// A fiber's view of its run — the Java `Coop` primitive surface. Cheap to clone; every
/// suspension point of the interpreter goes through one of these methods.
#[derive(Clone)]
pub struct CoopHandle {
    shared: Arc<Shared>,
    id: FiberId,
    inline: bool,
    /// This fiber's stop state (spec v0.39.0), shared with its scheduler entry.
    stop: Arc<StopCell>,
}

impl fmt::Debug for CoopHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoopHandle").field("id", &self.id).field("inline", &self.inline).finish_non_exhaustive()
    }
}

impl CoopHandle {
    /// This fiber's id.
    pub fn id(&self) -> FiberId {
        self.id
    }

    /// The on-baton abort check (loop iterations; Java `checkpoint()` minus the JVM carrier
    /// yield), which also raises a stop another fiber asked for (spec v0.39.0,
    /// [`Signal::ThreadStop`]). Never hands off the baton.
    pub fn checkpoint(&self) -> Result<(), Signal> {
        if self.shared.is_aborted() {
            return Err(Signal::Abort);
        }
        self.poll_stop()
    }

    /// Java `Scheduler.stopPoint()` (spec v0.40.0, stated after Release 0.52.0): a stop point the
    /// interpreter places itself — the end of a worker's thread function and of its `onstop`
    /// block. A stop asked for before it — the thread's own `STOP_THREAD` in its last statement or
    /// in a `return` — is raised here instead of being lost when the function returns. No abort
    /// check, unlike [`CoopHandle::checkpoint`].
    pub fn stop_point(&self) -> Result<(), Signal> {
        self.poll_stop()
    }

    /// Java `pollStop`: raise a stop asked for this fiber and not raised yet (once a run has
    /// stopped any fiber; until then there is nothing to look at).
    fn poll_stop(&self) -> Result<(), Signal> {
        if self.shared.stops_requested() {
            self.stop.poll()
        } else {
            Ok(())
        }
    }

    /// Java `requestStop` (spec v0.39.0, `STOP_THREAD`/`KILL_THREAD`), on the baton: ask fiber
    /// `target` of this run to stop. It raises [`Signal::ThreadStop`] at its next stop point —
    /// the points where an abort is raised, and on getting the baton back after a yield. A
    /// sleeping fiber is woken at once; a fiber waiting off the baton (`blocking`, `host`) is not
    /// interrupted, except through what its call armed ([`CoopHandle::stop_arm`]), and raises the
    /// stop when the wait is over, its result dropped. A `Kill` asked for after a `Stop` is raised
    /// again. False when the fiber has ended or a stop as strong was asked for already.
    pub fn request_stop(&self, target: FiberId, kind: StopKind) -> bool {
        self.shared.request_stop(target, kind)
    }

    /// What a call about to wait off the baton arms to be ended when this fiber is stopped
    /// (spec v0.39.0): `SHELL` arms the kill of its command.
    pub fn stop_arm(&self) -> StopArm {
        StopArm::new(&self.stop)
    }

    /// Statement-boundary fairness point (Java `yield_()`): checkpoint, then hand off only if
    /// another fiber is READY. Counts one step of the poll budget ([`Run::set_poll_budget`]).
    pub async fn yield_now(&self) -> Result<(), Signal> {
        self.checkpoint()?;
        if self.inline {
            return Ok(());
        }
        let spent = self.shared.slice_tick();
        if !self.shared.another_ready(self.id) {
            if spent {
                // Keeps the baton across the pause. The host may abort between the two polls:
                // that abort is seen here, as Java's checkpoint above would have seen it, so no
                // further statement starts (`pause_for_budget` does the same for loop ticks).
                SuspendOnce::new(self, Req::Slice).await;
                return self.checkpoint();
            }
            return Ok(()); // alone: keep the baton
        }
        SuspendOnce::new(self, Req::Yield).await;
        // Java `yield_` does not poll abort after re-acquiring, but a stop asked for while the
        // fiber waited for the baton is raised before its next statement (spec v0.39.0)
        self.poll_stop()
    }

    /// A loop-iteration checkpoint that also counts one step of the poll budget
    /// ([`Run::set_poll_budget`]): when the budget is used up the fiber pauses — keeping the
    /// baton, so no other fiber runs in between — until the host polls again, then checks abort.
    /// Without a budget this is exactly [`checkpoint`](Self::checkpoint).
    pub async fn tick(&self) -> Result<(), Signal> {
        if self.tick_sync()? {
            self.pause_for_budget().await?;
        }
        Ok(())
    }

    /// The synchronous half of [`tick`](Self::tick), for hot paths that avoid an await: checks
    /// abort and counts one budget step. `Ok(true)` = the budget is used up and the caller must
    /// `pause_for_budget().await` before going on.
    pub fn tick_sync(&self) -> Result<bool, Signal> {
        self.checkpoint()?;
        Ok(!self.inline && self.shared.slice_tick())
    }

    /// The pause of [`tick`](Self::tick) after [`tick_sync`](Self::tick_sync) returned `Ok(true)`:
    /// keeps the baton until the host polls again, then checks abort.
    pub async fn pause_for_budget(&self) -> Result<(), Signal> {
        SuspendOnce::new(self, Req::Slice).await;
        self.checkpoint()
    }

    /// `SLEEP(ms)`: SLEEPING until `now + ms`, baton released; abort checks on entry and on
    /// wake. An abort that landed after this fiber's last checkpoint ends the sleep before it
    /// starts (Java `Scheduler.sleep` re-checks the flag before it registers the sleeper, so no
    /// fiber goes to sleep behind the abort's wake-up). The wake time saturates (Java `wakeAt`):
    /// since spec v0.33.0 a literal reaches 9e15 ms, whose nanoseconds would wrap around to a
    /// time already past.
    pub async fn sleep(&self, ms: i64) -> Result<(), Signal> {
        self.checkpoint()?;
        let delta_ns = ms.saturating_mul(1_000_000);
        if self.inline {
            self.sleep_inline(delta_ns);
        } else {
            SuspendOnce::new(self, Req::Sleep(delta_ns)).await;
        }
        self.checkpoint()
    }

    /// Java `Coop.blocking(work)`: check abort (an aborted run starts no new host call) and the
    /// fiber's stop (nor does a stopped thread), release the baton, run `work` (helper thread
    /// natively, inline on wasm), re-acquire through the normal pick, then check both again.
    pub async fn blocking<T, F>(&self, work: F) -> Result<T, Signal>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        self.checkpoint()?;
        if self.inline {
            #[cfg(not(target_arch = "wasm32"))]
            let value = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
                Ok(value) => value,
                Err(panic) => return Err(self.failed_work(panic)),
            };
            #[cfg(target_arch = "wasm32")]
            let value = work();
            self.checkpoint()?;
            return Ok(value);
        }
        self.blocking_released(work).await
    }

    /// The work of `blocking` panicked. Java runs `reacquire` (and its abort check) in a
    /// `finally`, so on an aborted run the abort replaces the failure; otherwise the panic is
    /// re-raised on the fiber, which holds the baton again.
    #[cfg(not(target_arch = "wasm32"))]
    fn failed_work(&self, panic: Box<dyn std::any::Any + Send>) -> Signal {
        if self.shared.is_aborted() {
            drop(panic);
            return Signal::Abort;
        }
        // Java's `reacquire` polls the fiber's stop too (spec v0.39.0)
        if let Err(stop) = self.poll_stop() {
            drop(panic);
            return stop;
        }
        std::panic::resume_unwind(panic)
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn blocking_released<T, F>(&self, work: F) -> Result<T, Signal>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let slot = Arc::new(Mutex::new(Completion { value: None, waker: None }));
        match (OffBaton { handle: self, work: Some(work), slot }).await {
            Some(Ok(value)) => {
                self.checkpoint()?;
                Ok(value)
            }
            Some(Err(panic)) => Err(self.failed_work(panic)),
            None => Err(Signal::Abort),
        }
    }

    #[cfg(target_arch = "wasm32")]
    async fn blocking_released<T, F>(&self, work: F) -> Result<T, Signal>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let value = work();
        SuspendOnce::new(self, Req::Yield).await; // pass the baton once
        self.checkpoint()?;
        Ok(value)
    }

    /// Await host-completed work with the baton released (BLOCKED until the future's waker
    /// fires); re-acquire, then check abort. A future that is ready at the first poll still
    /// passes the baton once (like `blocking` with instantaneous work). On an aborted run the
    /// future is dropped unpolled, as [`blocking`](Self::blocking) starts no new work (the
    /// caller checks before it creates the future, where the host's work may already begin).
    pub async fn host<T: Send + 'static>(&self, fut: HostFuture<T>) -> Result<T, Signal> {
        self.checkpoint()?;
        if self.inline {
            return self.host_inline(fut);
        }
        match (HostWait { handle: self, fut, first: true, early: None }).await {
            Some(value) => {
                self.checkpoint()?;
                Ok(value)
            }
            None => Err(Signal::Abort),
        }
    }

    /// Await host-completed work while KEEPING the baton: no other fiber runs until it completes
    /// (an async debugger pause — the all-stop freeze). No abort check.
    pub async fn hold<T: Send + 'static>(&self, fut: HostFuture<T>) -> T {
        if self.inline {
            return self.hold_inline(fut);
        }
        HoldWait { handle: self, fut }.await
    }

    /// Spawn a READY fiber with the next id (Java `Scheduler.spawn`). `body` receives the new
    /// fiber's own handle. Callable only from a fiber of this run.
    pub fn spawn<F>(&self, name: &str, body: F) -> FiberId
    where
        F: FnOnce(CoopHandle) -> BoxFuture<()>,
    {
        sched::spawn_fiber(&self.shared, name, body)
    }

    /// Parent wait for `multi` children (Java `awaitChildren`): returns at once if `all_done()`,
    /// else WAITING until [`CoopHandle::wake`]; then checks abort.
    pub async fn await_children<F>(&self, all_done: F) -> Result<(), Signal>
    where
        F: Fn() -> bool + Send,
    {
        if all_done() {
            return Ok(());
        }
        if self.inline {
            return Err(Signal::Error(TeeError::new(INLINE_AWAIT)));
        }
        SuspendOnce::new(self, Req::Wait).await;
        self.checkpoint() // children died of the abort — the parent must not resume normally
    }

    /// Wake a WAITING fiber (no-op in any other state) — called by the last finishing child.
    pub fn wake(&self, id: FiberId) {
        self.shared.wake(id);
    }

    /// Abort this run only — not a session latch (Java `Scheduler.abort()`; a worker's debugger
    /// quit uses it so the whole run unwinds while the session stays usable).
    pub fn abort_run(&self) {
        self.shared.own_abort.abort();
    }

    /// Whether the run was aborted (its own handle or its latch).
    pub fn is_aborted(&self) -> bool {
        self.shared.is_aborted()
    }

    /// The run's clock.
    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.shared.clock)
    }

    /// A handle for code that must run to completion inside a synchronous callback without
    /// suspending (expressions evaluated from a debugger break, the world frozen): `yield_now`
    /// and `checkpoint` never hand off, `sleep` sleeps the thread (native) or returns at once
    /// (wasm), `blocking` runs inline, `host` is polled to completion (parking the thread natively).
    /// `spawn`/`await_children` are not supported in inline mode (the interpreter rejects a
    /// `multi` that would spawn).
    ///
    /// Abort checks stay in force. `sleep` lets a virtual clock jump instead of sleeping and wakes
    /// early on an abort; `spawn` still creates a READY fiber (it runs once the world resumes);
    /// `await_children` fails unless its condition already holds; on wasm a `host` future still
    /// pending after polling fails with a runtime error and `hold` re-polls until ready.
    pub fn inline(&self) -> CoopHandle {
        CoopHandle { shared: Arc::clone(&self.shared), id: self.id, inline: true, stop: Arc::clone(&self.stop) }
    }

    /// Whether this is an [`inline`](Self::inline) handle.
    pub fn is_inline(&self) -> bool {
        self.inline
    }

    /// Record a suspension for the baton loop (the op returns `Pending` right after).
    fn register(&self, req: Req) {
        let kind = match req {
            Req::Yield => SuspendKind::Yield,
            Req::Wait => SuspendKind::Wait,
            Req::Slice => SuspendKind::Slice,
            Req::Sleep(delta_ns) => SuspendKind::Sleep(add_delta(self.shared.clock.monotonic_ns(), delta_ns)),
        };
        self.shared.set_suspend(self.id, kind);
    }

    /// Inline `sleep` (native): wait on the run's signal until the deadline or an abort.
    #[cfg(not(target_arch = "wasm32"))]
    fn sleep_inline(&self, delta_ns: i64) {
        let clock = &self.shared.clock;
        let deadline = add_delta(clock.monotonic_ns(), delta_ns);
        loop {
            let seen = self.shared.signal.epoch();
            if self.shared.is_aborted() {
                return;
            }
            let now = clock.monotonic_ns();
            if now >= deadline {
                return;
            }
            // a clock claiming a jump without reaching the deadline must not spin this loop
            if clock.advance_idle(deadline) && clock.monotonic_ns() >= deadline {
                continue;
            }
            self.shared.signal.wait(seen, Some(std::time::Duration::from_nanos(deadline - now)));
        }
    }

    /// Inline `sleep` (wasm): returns at once (a virtual clock still advances).
    #[cfg(target_arch = "wasm32")]
    fn sleep_inline(&self, delta_ns: i64) {
        let clock = &self.shared.clock;
        let deadline = add_delta(clock.monotonic_ns(), delta_ns);
        if clock.monotonic_ns() < deadline {
            let _ = clock.advance_idle(deadline);
        }
    }

    /// Inline `host` (native): poll to completion, parked on the run's signal between polls.
    #[cfg(not(target_arch = "wasm32"))]
    fn host_inline<T>(&self, mut fut: HostFuture<T>) -> Result<T, Signal> {
        let waker = Waker::from(OpSignal::new(Arc::clone(&self.shared.signal)));
        let mut cx = Context::from_waker(&waker);
        loop {
            let seen = self.shared.signal.epoch();
            if let Poll::Ready(value) = fut.as_mut().poll(&mut cx) {
                self.checkpoint()?;
                return Ok(value);
            }
            if self.shared.is_aborted() {
                return Err(Signal::Abort);
            }
            self.shared.signal.wait(seen, None);
        }
    }

    /// Inline `host` (wasm): only a future that completes while being polled can succeed.
    #[cfg(target_arch = "wasm32")]
    fn host_inline<T>(&self, mut fut: HostFuture<T>) -> Result<T, Signal> {
        match poll_now(&self.shared, &mut fut) {
            Some(value) => {
                self.checkpoint()?;
                Ok(value)
            }
            None => Err(Signal::Error(TeeError::new(INLINE_HOST))),
        }
    }

    /// Inline `hold` (native): like inline `host`, without abort checks.
    #[cfg(not(target_arch = "wasm32"))]
    fn hold_inline<T>(&self, mut fut: HostFuture<T>) -> T {
        let waker = Waker::from(OpSignal::new(Arc::clone(&self.shared.signal)));
        let mut cx = Context::from_waker(&waker);
        loop {
            let seen = self.shared.signal.epoch();
            if let Poll::Ready(value) = fut.as_mut().poll(&mut cx) {
                return value;
            }
            self.shared.signal.wait(seen, None);
        }
    }

    /// Inline `hold` (wasm): re-poll until ready (a host future cannot complete meanwhile, so a
    /// pending one is a bug — the interpreter never pauses inside an inline evaluation).
    #[cfg(target_arch = "wasm32")]
    fn hold_inline<T>(&self, mut fut: HostFuture<T>) -> T {
        loop {
            if let Some(value) = poll_now(&self.shared, &mut fut) {
                return value;
            }
        }
    }
}

/// Poll `fut` until it is ready or pending without having woken itself (wasm inline mode).
#[cfg(target_arch = "wasm32")]
fn poll_now<T>(shared: &Shared, fut: &mut HostFuture<T>) -> Option<T> {
    loop {
        let op = OpSignal::new(Arc::clone(&shared.signal));
        let waker = Waker::from(Arc::clone(&op));
        let mut cx = Context::from_waker(&waker);
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return Some(value),
            Poll::Pending if op.fired() => continue,
            Poll::Pending => return None,
        }
    }
}

/// `now + delta`, saturated at Java's `Long.MAX_VALUE` (`Scheduler.wakeAt`); a negative delay
/// wakes at once.
fn add_delta(now: u64, delta_ns: i64) -> u64 {
    let v = i128::from(now) + i128::from(delta_ns);
    u64::try_from(v.clamp(0, i128::from(i64::MAX))).unwrap_or(u64::MAX)
}

/// A suspension that needs no completion: yield, sleep, children wait.
enum Req {
    Yield,
    Sleep(i64),
    Wait,
    Slice,
}

/// Returns `Pending` once after recording `req`, then `Ready` when the fiber is polled again
/// (i.e. it holds the baton once more).
struct SuspendOnce<'a> {
    handle: &'a CoopHandle,
    req: Option<Req>,
}

impl<'a> SuspendOnce<'a> {
    fn new(handle: &'a CoopHandle, req: Req) -> SuspendOnce<'a> {
        SuspendOnce { handle, req: Some(req) }
    }
}

impl Future for SuspendOnce<'_> {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        match self.req.take() {
            Some(req) => {
                self.handle.register(req);
                Poll::Pending
            }
            None => Poll::Ready(()),
        }
    }
}

/// The hand-over cell between a blocking op and its helper thread.
#[cfg(not(target_arch = "wasm32"))]
struct Completion<T> {
    value: Option<std::thread::Result<T>>,
    waker: Option<Waker>,
}

/// `blocking` natively: submit the work to the helper pool, give it the head start, suspend
/// (READY if it finished meanwhile, else BLOCKED), resume with its result (`None` = the run was
/// aborted first; the work is detached).
#[cfg(not(target_arch = "wasm32"))]
struct OffBaton<'a, T, F> {
    handle: &'a CoopHandle,
    work: Option<F>,
    slot: Arc<Mutex<Completion<T>>>,
}

// Never pin-projected: `work` is moved out on the first poll.
#[cfg(not(target_arch = "wasm32"))]
impl<T, F> Unpin for OffBaton<'_, T, F> {}

#[cfg(not(target_arch = "wasm32"))]
impl<T, F> Future for OffBaton<'_, T, F>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    type Output = Option<std::thread::Result<T>>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = &mut *self;
        if let Some(work) = this.work.take() {
            lock(&this.slot).waker = Some(cx.waker().clone());
            let slot = Arc::clone(&this.slot);
            pool::submit(Box::new(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
                let waker = {
                    let mut c = lock(&slot);
                    c.value = Some(result);
                    c.waker.take()
                };
                if let Some(w) = waker {
                    w.wake();
                }
            }));
            let shared = &this.handle.shared;
            // Java runs the work at once on the releasing fiber's own thread, while the next
            // holder still has to be scheduled, so fast work (ENV, FILE_EXISTS, ...) is done
            // before that fiber's first statement boundary. Give the helper the same head start;
            // work done within it passes the baton once, exactly like wasm32's inline work.
            // Without another READY fiber the order cannot depend on it: no wait.
            let kind = if shared.another_ready(this.handle.id) && finished_within(&this.slot, shared, HEAD_START) {
                SuspendKind::Yield
            } else {
                SuspendKind::Blocked
            };
            shared.set_suspend(this.handle.id, kind);
            return Poll::Pending;
        }
        let mut c = lock(&this.slot);
        if let Some(value) = c.value.take() {
            return Poll::Ready(Some(value));
        }
        if this.handle.shared.is_aborted() {
            return Poll::Ready(None);
        }
        c.waker = Some(cx.waker().clone());
        drop(c);
        this.handle.shared.set_suspend(this.handle.id, SuspendKind::Blocked);
        Poll::Pending
    }
}

/// How long [`OffBaton`] waits for just-submitted work, while another fiber is READY, before it
/// releases the baton BLOCKED. The jar's order is the order of work that is done before the next
/// holder's first statement boundary: stable for work up to about 20 µs, a race from about 50 µs
/// on. A warm helper starts a job within 30 µs (99th percentile, also at a load average of 15 on
/// 8 cores), and ENV or FILE_EXISTS take 1–40 µs, so 200 µs reproduces the jar's order of the
/// W4a race scripts in 98.6–98.9% of runs in release builds and 96.9–98.3% in debug builds
/// (`tests/coop_head_start.rs`, 2026-10-20, 8 cores, load averages 7–37 including up to 24
/// CPU-bound processes beside the runs). It needs the helper thread on a CPU within the head
/// start, which CPU oversubscription can deny for a while: then a batch of 20 runs falls to
/// 0–10 of 20 (3 of 240 loaded release test runs in the final validation, 3 of 640 debug
/// batches in the fix round). Work that outlasts the head start (SHELL takes milliseconds) only
/// starts its siblings this much later.
#[cfg(not(target_arch = "wasm32"))]
const HEAD_START: std::time::Duration = std::time::Duration::from_micros(200);

/// Wait up to `limit` for the helper to fill `slot` (true when it did); an abort ends the wait.
#[cfg(not(target_arch = "wasm32"))]
fn finished_within<T>(slot: &Mutex<Completion<T>>, shared: &Shared, limit: std::time::Duration) -> bool {
    let t0 = std::time::Instant::now();
    loop {
        if lock(slot).value.is_some() {
            return true;
        }
        if shared.is_aborted() || t0.elapsed() >= limit {
            return false;
        }
        std::thread::yield_now();
    }
}

/// `host`: BLOCKED until the future completes; an immediate completion still passes the baton.
struct HostWait<'a, T> {
    handle: &'a CoopHandle,
    fut: HostFuture<T>,
    first: bool,
    early: Option<T>,
}

// Never pin-projected: `fut` is already pinned in its box, `early` is moved out by value.
impl<T> Unpin for HostWait<'_, T> {}

impl<T> Future for HostWait<'_, T> {
    type Output = Option<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let this = &mut *self;
        if let Some(value) = this.early.take() {
            return Poll::Ready(Some(value));
        }
        let first = std::mem::replace(&mut this.first, false);
        if !first && this.handle.shared.is_aborted() {
            return Poll::Ready(None); // resumed by the abort: drop the host future
        }
        match this.fut.as_mut().poll(cx) {
            Poll::Ready(value) if first => {
                this.early = Some(value);
                this.handle.shared.set_suspend(this.handle.id, SuspendKind::Yield);
                Poll::Pending
            }
            Poll::Ready(value) => Poll::Ready(Some(value)),
            Poll::Pending => {
                this.handle.shared.set_suspend(this.handle.id, SuspendKind::Blocked);
                Poll::Pending
            }
        }
    }
}

/// `hold`: HELD (baton kept) until the future completes.
struct HoldWait<'a, T> {
    handle: &'a CoopHandle,
    fut: HostFuture<T>,
}

impl<T> Future for HoldWait<'_, T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let this = &mut *self;
        match this.fut.as_mut().poll(cx) {
            Poll::Ready(value) => Poll::Ready(value),
            Poll::Pending => {
                this.handle.shared.set_suspend(this.handle.id, SuspendKind::Hold);
                Poll::Pending
            }
        }
    }
}

/// Drive `fut` to completion on the current thread, for futures that only use
/// [`CoopHandle::inline`] operations (debugger `eval`). Natively a pending poll parks the thread
/// until the waker fires; on wasm a pending poll is a bug and returns after re-polling.
pub fn run_inline<F: Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    run_inline_pinned(fut.as_mut())
}

#[cfg(not(target_arch = "wasm32"))]
fn run_inline_pinned<F: Future>(mut fut: Pin<&mut F>) -> F::Output {
    struct ThreadWaker(std::thread::Thread);
    impl std::task::Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        if let Poll::Ready(value) = fut.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::park(); // spurious unparks just re-poll
    }
}

#[cfg(target_arch = "wasm32")]
fn run_inline_pinned<F: Future>(mut fut: Pin<&mut F>) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = fut.as_mut().poll(&mut cx) {
            return value;
        }
    }
}
