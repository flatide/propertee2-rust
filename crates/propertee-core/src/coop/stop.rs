//! Stopping one fiber (spec v0.39.0, `STOP_THREAD` / `KILL_THREAD`): Java `Fiber.stopRequest`,
//! `stopHandled` and `interrupter`, `Scheduler.requestStop` / `onStop` / `pollStop`.
//!
//! A stop is asked for on the baton (by the fiber that calls `STOP_THREAD`) and raised on the
//! stopped fiber as [`Signal::ThreadStop`] at its next stop point — the points where an abort is
//! raised (see the module docs of [`super`]), plus the moment a fiber that yielded gets the baton
//! back, before its next statement. A sleeping fiber is woken at once ([`super::sched`]). A fiber
//! waiting off the baton is not interrupted, except through what its call armed with
//! [`StopArm::arm`]: a `SHELL` call arms the kill of its command.

use super::sched::lock;
use crate::error::{Signal, StopKind};
use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// What ends a fiber's wait off the baton when the fiber is stopped (a `SHELL` command's kill).
pub(super) type Interrupter = Arc<dyn Fn() + Send + Sync>;

/// No stop asked for (Java `0`); [`StopKind`]s are `1` and `2`.
const NONE: u8 = 0;

fn code(kind: StopKind) -> u8 {
    match kind {
        StopKind::Stop => 1,
        StopKind::Kill => 2,
    }
}

fn kind_of(code: u8) -> StopKind {
    if code >= 2 {
        StopKind::Kill
    } else {
        StopKind::Stop
    }
}

/// One fiber's stop state. `request` is the strongest stop asked for and `handled` the one
/// already raised, so a `Stop` is raised once — the thread's `on stop` block runs — and a `Kill`
/// asked for after it is raised again, which ends the block. The interrupter is armed while the
/// fiber waits off the baton. Only the fiber itself raises its stop (and writes `handled`), on the
/// baton; the interrupter's lock orders a request against an arming made off the baton.
pub(super) struct StopCell {
    request: AtomicU8,
    handled: AtomicU8,
    interrupter: Mutex<Option<Interrupter>>,
}

/// What [`StopCell::request`] did.
pub(super) enum Requested {
    /// A stop as strong was asked for already: nothing changes.
    Already,
    /// The stop is asked for; the interrupter armed for the fiber's wait, if any, must run.
    Asked(Option<Interrupter>),
}

impl StopCell {
    pub(super) fn new() -> Arc<StopCell> {
        Arc::new(StopCell { request: AtomicU8::new(NONE), handled: AtomicU8::new(NONE), interrupter: Mutex::new(None) })
    }

    /// Java `pollStop`: raise a stop asked for and not raised yet.
    pub(super) fn poll(&self) -> Result<(), Signal> {
        let request = self.request.load(Ordering::SeqCst);
        if request > self.handled.load(Ordering::SeqCst) {
            self.handled.store(request, Ordering::SeqCst);
            return Err(Signal::ThreadStop(kind_of(request)));
        }
        Ok(())
    }

    /// Java `Fiber.pendingStop() != 0`.
    fn pending(&self) -> bool {
        self.request.load(Ordering::SeqCst) > self.handled.load(Ordering::SeqCst)
    }

    /// The fiber's part of Java `requestStop`: ask for `kind` unless a stop as strong was asked
    /// for already.
    pub(super) fn request(&self, kind: StopKind) -> Requested {
        let armed = lock(&self.interrupter);
        if code(kind) <= self.request.load(Ordering::SeqCst) {
            return Requested::Already;
        }
        self.request.store(code(kind), Ordering::SeqCst);
        Requested::Asked(armed.clone())
    }
}

/// Run a stopped fiber's interrupter on a thread of its own (Java: a new virtual thread), since
/// ending a command can take a while; in place where there are no threads (wasm32, where blocking
/// work runs inline on the baton, so no stop can arrive while it waits) or none can be started.
pub(super) fn interrupt(interrupter: Interrupter) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let run = Arc::clone(&interrupter);
        if std::thread::Builder::new().name("coop-stop".to_string()).spawn(move || run()).is_ok() {
            return;
        }
    }
    interrupter();
}

/// Arms what ends a fiber's wait off the baton when another thread stops it (spec v0.39.0, Java
/// `Builtins.Interrupts` over `Scheduler.onStop`): a `SHELL` call arms the kill of its command, so
/// a thread stopped while the command runs gets on to its `on stop` block at once. Taken on the
/// baton ([`super::CoopHandle::stop_arm`]); armed from the blocking work.
#[derive(Clone)]
pub struct StopArm {
    cell: Arc<StopCell>,
}

impl StopArm {
    pub(super) fn new(cell: &Arc<StopCell>) -> StopArm {
        StopArm { cell: Arc::clone(cell) }
    }

    /// Arm `interrupt` until the returned guard is dropped: a stop asked for meanwhile runs it, on
    /// a thread of its own; a stop asked for before the arming runs it now, here.
    pub fn arm(&self, interrupt: impl Fn() + Send + Sync + 'static) -> StopDisarm {
        let interrupt: Interrupter = Arc::new(interrupt);
        let pending = {
            let mut armed = lock(&self.cell.interrupter);
            *armed = Some(Arc::clone(&interrupt));
            self.cell.pending()
        };
        if pending {
            interrupt();
        }
        StopDisarm { cell: Arc::clone(&self.cell) }
    }
}

impl fmt::Debug for StopArm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StopArm").finish_non_exhaustive()
    }
}

/// Disarms what [`StopArm::arm`] armed when dropped (the wait is over).
pub struct StopDisarm {
    cell: Arc<StopCell>,
}

impl Drop for StopDisarm {
    fn drop(&mut self) {
        *lock(&self.cell.interrupter) = None;
    }
}

impl fmt::Debug for StopDisarm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StopDisarm").finish_non_exhaustive()
    }
}
