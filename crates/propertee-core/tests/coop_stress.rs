//! Stress: many runs on many threads, fibers mixing blocking work, host futures completed from
//! other threads, sleeps, yields and nested spawns; some runs aborted midway. Every run must
//! finish (no lost wake-up, no hang) with consistent bookkeeping.

#![cfg(not(target_arch = "wasm32"))]

use propertee_core::coop::{AbortHandle, BoxFuture, Clock, CoopHandle, HostFuture, Run, SystemClock, VirtualClock};
use propertee_core::Signal;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

struct Shot {
    value: Option<u64>,
    waker: Option<Waker>,
}

struct ShotFuture(Arc<Mutex<Shot>>);

impl Future for ShotFuture {
    type Output = u64;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u64> {
        let mut s = self.0.lock().unwrap();
        match s.value.take() {
            Some(v) => Poll::Ready(v),
            None => {
                s.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// A host future completed by a fresh thread after `delay_us`.
fn later(value: u64, delay_us: u64) -> HostFuture<u64> {
    let cell = Arc::new(Mutex::new(Shot { value: None, waker: None }));
    let c = Arc::clone(&cell);
    thread::spawn(move || {
        thread::sleep(Duration::from_micros(delay_us));
        let w = {
            let mut s = c.lock().unwrap();
            s.value = Some(value);
            s.waker.take()
        };
        if let Some(w) = w {
            w.wake();
        }
    });
    Box::pin(ShotFuture(cell))
}

/// A small deterministic PRNG (xorshift) so each fiber's op mix differs.
fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// Recursive through `spawn`, so it returns an explicitly boxed (and `Send`) future.
fn churn(h: CoopHandle, mut seed: u64, depth: u32, done: Arc<AtomicUsize>) -> BoxFuture<Result<(), Signal>> {
    Box::pin(async move {
        for _ in 0..12 {
            match next(&mut seed) % 6 {
                0 => {
                    let v = h.blocking(move || seed % 7).await?;
                    assert!(v < 7);
                }
                1 => {
                    let v = h.host(later(seed % 11, seed % 300)).await?;
                    assert!(v < 11);
                }
                2 => h.sleep((seed % 3) as i64).await?,
                3 => h.yield_now().await?,
                4 if depth < 2 => {
                    let parent = h.id();
                    let pending = Arc::new(AtomicUsize::new(2));
                    for k in 0..2u64 {
                        let (p, d) = (Arc::clone(&pending), Arc::clone(&done));
                        h.spawn("child", move |w| {
                            Box::pin(async move {
                                let _ = churn(w.clone(), seed.wrapping_add(k * 7919), depth + 1, d).await;
                                if p.fetch_sub(1, Ordering::SeqCst) == 1 {
                                    w.wake(parent);
                                }
                            })
                        });
                    }
                    let p = Arc::clone(&pending);
                    h.await_children(move || p.load(Ordering::SeqCst) == 0).await?;
                }
                _ => h.checkpoint()?,
            }
        }
        done.fetch_add(1, Ordering::SeqCst);
        Ok(())
    })
}

fn one_run(seed: u64, clock: Arc<dyn Clock>, abort_after_us: Option<u64>) -> (bool, usize) {
    let latch = AbortHandle::new();
    let mut run = Run::with_abort(clock, latch.clone());
    let done = Arc::new(AtomicUsize::new(0));
    let d = Arc::clone(&done);
    let outcome = Arc::new(Mutex::new(None));
    let o = Arc::clone(&outcome);
    run.spawn_root("root", move |h| {
        Box::pin(async move {
            let parent = h.id();
            let pending = Arc::new(AtomicUsize::new(8));
            for i in 0..8u64 {
                let (p, d) = (Arc::clone(&pending), Arc::clone(&d));
                h.spawn("w", move |w| {
                    Box::pin(async move {
                        let _ = churn(w.clone(), seed.wrapping_mul(31).wrapping_add(i * 104_729) | 1, 0, d).await;
                        if p.fetch_sub(1, Ordering::SeqCst) == 1 {
                            w.wake(parent);
                        }
                    })
                });
            }
            let p = Arc::clone(&pending);
            let r = h.await_children(move || p.load(Ordering::SeqCst) == 0).await;
            *o.lock().unwrap() = Some(r.is_ok());
        })
    });
    if let Some(us) = abort_after_us {
        let l = latch.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_micros(us));
            l.abort();
        });
    }
    run.block_on();
    let ok = outcome.lock().unwrap().take().expect("root finished");
    (ok, done.load(Ordering::SeqCst))
}

#[test]
fn concurrent_runs_with_mixed_ops_always_finish() {
    let (tx, rx) = mpsc::channel();
    let mut threads = Vec::new();
    for t in 0..6u64 {
        let tx = tx.clone();
        threads.push(thread::spawn(move || {
            for i in 0..12u64 {
                let seed = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(t * 100 + i + 1);
                let clock: Arc<dyn Clock> =
                    if i % 2 == 0 { Arc::new(SystemClock) } else { Arc::new(VirtualClock::new(0, 0)) };
                let abort = if i % 3 == 0 { Some(200 + (seed % 3000)) } else { None };
                let (ok, done) = one_run(seed, clock, abort);
                if abort.is_none() {
                    assert!(ok, "an un-aborted run completes normally");
                    assert!(done >= 8, "every top-level worker finished its churn ({done})");
                }
                let _ = tx.send(());
            }
        }));
    }
    drop(tx);
    let mut finished = 0;
    while finished < 72 {
        rx.recv_timeout(Duration::from_secs(60)).expect("a run hung");
        finished += 1;
    }
    for t in threads {
        t.join().expect("no panic");
    }
}
