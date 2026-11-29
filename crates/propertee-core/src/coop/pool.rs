//! Helper threads for `CoopHandle::blocking` (native only) — the Java fiber's own vthread
//! doing `work.get()` off the baton. One process-wide pool, kept warm so a run's first blocking
//! call does not pay for a thread spawn (tens of µs for a 16 MiB stack, much more under load): a
//! job goes to an idle worker, else to the prewarmed worker that is still starting, else to a
//! fresh thread — blocking work may block indefinitely, so a job never waits behind another job.
//! A finished worker stays idle for `IDLE_TIMEOUT` (at most `MAX_IDLE` of them), then retires.
//! Every new run starts one worker ahead if none is idle or starting ([`prewarm`]); a job is
//! handed to that worker only once its thread exists, so a spawn that fails strands no job. If no
//! thread can be spawned the job runs inline on the submitting thread (degraded, correct).

use super::sched::lock;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub(super) type Job = Box<dyn FnOnce() + Send + 'static>;

const IDLE_TIMEOUT: Duration = Duration::from_secs(5);

/// The most idle workers kept: a burst of concurrent blocking calls (many `SHELL` workers) does
/// not leave all of its threads waiting.
const MAX_IDLE: usize = 16;

/// Helper-thread stack (a virtual reservation; pages are committed as used). Blocking work
/// parses and builds script values (READ_JSON_FILE, FILE_LINES) and compiles regexes; the
/// default 2 MiB is tight for deep inputs in debug builds.
const HELPER_STACK_BYTES: usize = 16 * 1024 * 1024;

static POOL: Pool = Pool::new();

/// Run `job` on a helper thread.
pub(super) fn submit(job: Job) {
    POOL.submit(job);
}

/// Start one worker ahead of the first blocking call of a run, unless one is idle or starting.
pub(super) fn prewarm() {
    POOL.prewarm();
}

/// What a test plans for one spawn: it runs first, and the spawn fails if it returns false.
#[cfg(test)]
type SpawnStep = Box<dyn FnOnce() -> bool + Send>;

struct Pool {
    state: Mutex<PoolState>,
    /// The tests' plan for the next spawns (empty: they go ahead).
    #[cfg(test)]
    plan: Mutex<std::collections::VecDeque<SpawnStep>>,
}

struct PoolState {
    idle: Vec<Arc<Worker>>,
    /// The worker [`Pool::prewarm`] started (one at a time).
    warming: Warming,
    /// A job handed to the `Starting` worker: taken by the first worker that comes up or
    /// finishes a job.
    queued: Option<Job>,
}

/// Where the prewarmed worker is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Warming {
    /// None is on its way up.
    No,
    /// `prewarm` is in its spawn call, which may fail, so no job is handed to the worker yet;
    /// `up`: its thread came up meanwhile. Only that `prewarm` call leaves this state.
    Spawning { up: bool },
    /// Its thread exists and has not come up yet.
    Starting,
}

/// One helper thread's hand-over slot. Lock order: `Pool::state` before `Worker::job`.
struct Worker {
    job: Mutex<Option<Job>>,
    cond: Condvar,
}

impl Pool {
    const fn new() -> Pool {
        Pool {
            state: Mutex::new(PoolState { idle: Vec::new(), warming: Warming::No, queued: None }),
            #[cfg(test)]
            plan: Mutex::new(std::collections::VecDeque::new()),
        }
    }

    fn submit(&'static self, job: Job) {
        let mut st = lock(&self.state);
        if let Some(worker) = st.idle.pop() {
            // delivered while the pool lock is held: a claimed worker always finds its job
            *lock(&worker.job) = Some(job);
            worker.cond.notify_one();
            return;
        }
        if st.warming == Warming::Starting && st.queued.is_none() {
            st.queued = Some(job); // the worker on its way up takes it
            return;
        }
        drop(st);
        if let Err(Some(job)) = self.spawn(Some(job)) {
            job(); // no thread: run it here
        }
    }

    fn prewarm(&'static self) {
        {
            let mut st = lock(&self.state);
            if !st.idle.is_empty() || st.warming != Warming::No {
                return;
            }
            st.warming = Warming::Spawning { up: false };
        }
        let spawned = self.spawn(None).is_ok();
        let mut st = lock(&self.state);
        st.warming = match st.warming {
            Warming::Spawning { up: false } if spawned => Warming::Starting,
            _ => Warming::No, // up already, or there is no thread
        };
    }

    /// Spawn a worker that runs `first` (`None`: the prewarmed worker). `Err` when no thread
    /// could be spawned, with `first` given back.
    fn spawn(&'static self, first: Option<Job>) -> Result<(), Option<Job>> {
        #[cfg(test)]
        if !self.planned_spawn() {
            return Err(first);
        }
        let cell = Arc::new(Mutex::new(first));
        let thread_cell = Arc::clone(&cell);
        let spawned = std::thread::Builder::new()
            .name(crate::value::HELPER_THREAD.to_string())
            .stack_size(HELPER_STACK_BYTES)
            .spawn(move || {
                let first = lock(&thread_cell).take();
                self.worker_main(first);
            });
        match spawned {
            Ok(_) => Ok(()),
            Err(_) => Err(lock(&cell).take()), // the thread never ran
        }
    }

    /// Run the tests' next planned step for a spawn: false = fail it.
    #[cfg(test)]
    fn planned_spawn(&self) -> bool {
        let step = lock(&self.plan).pop_front(); // released first: a step may submit
        step.is_none_or(|step| step())
    }

    fn worker_main(&'static self, first: Option<Job>) {
        let me = Arc::new(Worker { job: Mutex::new(None), cond: Condvar::new() });
        let mut prewarmed = first.is_none();
        let mut job = first;
        loop {
            if let Some(j) = job.take() {
                j(); // jobs catch their own panics
            }
            {
                let mut st = lock(&self.state);
                if std::mem::take(&mut prewarmed) {
                    // up now
                    st.warming = match st.warming {
                        Warming::Spawning { .. } => Warming::Spawning { up: true },
                        _ => Warming::No,
                    };
                }
                if let Some(j) = st.queued.take() {
                    job = Some(j); // meant for the worker still starting: run it now
                    continue;
                }
                if st.idle.len() >= MAX_IDLE {
                    return;
                }
                st.idle.push(Arc::clone(&me));
            }
            job = self.wait_for_job(&me);
            if job.is_none() {
                return;
            }
        }
    }

    /// Wait for a hand-over; `None` = retire (timed out).
    fn wait_for_job(&self, me: &Arc<Worker>) -> Option<Job> {
        let deadline = Instant::now() + IDLE_TIMEOUT;
        loop {
            {
                let mut slot = lock(&me.job);
                if let Some(j) = slot.take() {
                    return Some(j);
                }
                let now = Instant::now();
                if now < deadline {
                    slot = match me.cond.wait_timeout(slot, deadline - now) {
                        Ok((g, _)) => g,
                        Err(e) => e.into_inner().0,
                    };
                    if let Some(j) = slot.take() {
                        return Some(j);
                    }
                }
            }
            let mut st = lock(&self.state);
            if let Some(j) = me.job.lock().unwrap_or_else(PoisonError::into_inner).take() {
                return Some(j);
            }
            let pos = st.idle.iter().position(|w| Arc::ptr_eq(w, me));
            if pos.is_none() || Instant::now() >= deadline {
                if let Some(i) = pos {
                    st.idle.swap_remove(i);
                }
                return None;
            }
            // spurious wake-up while still idle: keep waiting
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// A pool of the test's own (its workers need it `'static`), so its spawns can be planned.
    fn own_pool() -> &'static Pool {
        Box::leak(Box::new(Pool::new()))
    }

    impl Pool {
        /// The next unplanned spawn runs `step` first and fails if it returns false.
        fn plan(&self, step: impl FnOnce() -> bool + Send + 'static) {
            lock(&self.plan).push_back(Box::new(step));
        }

        fn warming(&self) -> Warming {
            lock(&self.state).warming
        }
    }

    /// A job that reports the name of the thread it ran on.
    fn report(tx: mpsc::Sender<Option<String>>) -> Job {
        Box::new(move || {
            let _ = tx.send(std::thread::current().name().map(str::to_string));
        })
    }

    fn ran_on_a_helper(rx: &mpsc::Receiver<Option<String>>) {
        let name = rx.recv_timeout(Duration::from_secs(10)).expect("the job ran");
        assert_eq!(name.as_deref(), Some("propertee-blocking"));
    }

    /// Blocking work may block indefinitely: jobs submitted while others block all run at once
    /// (the pool is shared with the rest of the process, so this holds whatever else uses it).
    #[test]
    fn a_job_never_waits_behind_a_busy_one() {
        prewarm();
        let (started_tx, started_rx) = mpsc::channel::<usize>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        for i in 0..4 {
            let (started, release) = (started_tx.clone(), Arc::clone(&release_rx));
            submit(Box::new(move || {
                let _ = started.send(i);
                // blocks until the test lets every job go
                let _ = lock(&release).recv_timeout(Duration::from_secs(10));
            }));
        }
        let mut started: Vec<usize> =
            (0..4).map(|_| started_rx.recv_timeout(Duration::from_secs(10)).expect("a job waited behind another")).collect();
        started.sort_unstable();
        assert_eq!(started, [0, 1, 2, 3]);
        for _ in 0..4 {
            let _ = release_tx.send(());
        }
    }

    /// A job runs on a helper thread, never on the submitting one (while threads can be spawned).
    #[test]
    fn jobs_run_on_helper_threads() {
        prewarm();
        for _ in 0..3 {
            let (tx, rx) = mpsc::channel();
            submit(report(tx));
            ran_on_a_helper(&rx);
        }
    }

    /// A prewarm whose spawn fails leaves no worker counted as starting, so the next job is not
    /// queued for a thread that never comes up (where a lone job waits for good): it gets a
    /// thread of its own.
    #[test]
    fn a_failed_prewarm_spawn_strands_no_job() {
        let pool = own_pool();
        pool.plan(|| false);
        pool.prewarm();
        assert_eq!(pool.warming(), Warming::No);
        let (tx, rx) = mpsc::channel();
        pool.submit(report(tx));
        ran_on_a_helper(&rx);
    }

    /// A job submitted while the prewarm's spawn call runs, and then fails, is not handed to
    /// that worker either.
    #[test]
    fn a_job_submitted_during_a_failing_prewarm_spawn_runs() {
        let pool = own_pool();
        let (tx, rx) = mpsc::channel();
        pool.plan(move || {
            pool.submit(report(tx)); // its own spawn is not planned: it goes ahead
            false
        });
        pool.prewarm();
        assert_eq!(pool.warming(), Warming::No);
        ran_on_a_helper(&rx);
        assert!(lock(&pool.state).queued.is_none());
    }

    /// With no thread to be had a job runs inline, on the submitting thread; once threads can be
    /// spawned again the pool warms up and jobs go to helpers.
    #[test]
    fn without_threads_jobs_run_inline_and_the_pool_recovers() {
        let pool = own_pool();
        pool.plan(|| false); // the prewarm
        pool.plan(|| false); // the job's own thread
        pool.prewarm();
        let (tx, rx) = mpsc::channel();
        pool.submit(report(tx.clone()));
        let here = std::thread::current().name().map(str::to_string);
        assert_eq!(rx.try_recv().expect("the job ran inline"), here);
        assert_eq!(pool.warming(), Warming::No);
        pool.prewarm();
        {
            let st = lock(&pool.state);
            assert!(st.warming == Warming::Starting || st.idle.len() == 1, "a worker is on its way up");
        }
        pool.submit(report(tx));
        ran_on_a_helper(&rx);
    }

    /// A prewarmed worker ends idle whether it comes up during the spawn call or after it, and
    /// while it is idle no second one is started.
    #[test]
    fn a_prewarmed_worker_comes_up_idle() {
        let pool = own_pool();
        pool.prewarm();
        let t0 = Instant::now();
        while lock(&pool.state).idle.len() != 1 {
            assert!(t0.elapsed() < Duration::from_secs(10), "the worker never came up");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(pool.warming(), Warming::No);
        pool.prewarm();
        assert_eq!(pool.warming(), Warming::No);
        assert_eq!(lock(&pool.state).idle.len(), 1);
    }

    /// Runs starting and submitting at once while every third spawn fails: every job runs.
    #[test]
    fn no_job_is_stranded_while_spawns_fail_now_and_then() {
        let pool = own_pool();
        for i in 0..600 {
            pool.plan(move || i % 3 != 0);
        }
        let (tx, rx) = mpsc::channel();
        let runs: Vec<_> = (0..4u64)
            .map(|t| {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    for i in 0..50u64 {
                        pool.prewarm();
                        let tx = tx.clone();
                        pool.submit(Box::new(move || {
                            // busy for 0-300 µs, so workers are not always idle
                            std::thread::sleep(Duration::from_micros((t * 50 + i) * 37 % 300));
                            let _ = tx.send(());
                        }));
                    }
                })
            })
            .collect();
        for run in runs {
            run.join().expect("a submitting thread");
        }
        for _ in 0..200 {
            rx.recv_timeout(Duration::from_secs(10)).expect("every job ran");
        }
    }

    /// One job at a time waits for the starting worker; the next one gets a thread of its own,
    /// and the waiting job goes to whichever worker is free first.
    #[test]
    fn one_job_waits_for_the_starting_worker() {
        let pool = own_pool();
        lock(&pool.state).warming = Warming::Starting; // a thread that has not come up yet
        let (tx, rx) = mpsc::channel();
        pool.submit(report(tx.clone()));
        assert!(lock(&pool.state).queued.is_some(), "handed to the starting worker");
        pool.submit(report(tx));
        ran_on_a_helper(&rx);
        ran_on_a_helper(&rx);
        assert!(lock(&pool.state).queued.is_none());
    }
}
