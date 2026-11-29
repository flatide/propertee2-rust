//! The native-stack safety net behind the call-depth count (Java has none and dies with a
//! `StackOverflowError`). The tree walk polls nested async state machines, so the stack a run
//! uses grows with the script's call depth and with the nesting around each call.
//!
//! Every user-function call compares the address of a local with a limit kept per thread (safe
//! Rust: addresses are only compared, never dereferenced) and fails with the positioned depth
//! error once the stack has grown past it, so even a script that nests hundreds of blocks per call
//! level stops with that error instead of overflowing. The limit comes from one of two places:
//!
//! - **the dedicated thread** of the blocking entry points (`Engine::run`, `Engine::execute`,
//!   `Execution::block_on`, `Session::eval`): its stack size is the engine's, and the limit is
//!   recorded when the thread starts, keeping [`reserve`] bytes free below it;
//! - **a poll's stack budget** (`Execution::set_stack_budget`): recorded at every
//!   `Execution::poll` / `SessionEval::poll` (and where `Execution::block_on` drives the run) as
//!   "this many bytes below the poll's entry" and restored when the poll returns. On wasm32 this
//!   is the only guard, on by default ([`DEFAULT_POLL_STACK_BUDGET`](super::DEFAULT_POLL_STACK_BUDGET)):
//!   the address of a local is then a linear-memory shadow-stack address, which also grows down,
//!   and the JS engine's own call stack — the one that overflows — grows in step with it (measured
//!   in V8: about 1.2–2.5 times the shadow stack per call level, by shape and tier,
//!   `web/test/depth-probe.mjs`). Natively it is off by default, and an embedder polling from its
//!   own thread must opt in: the depth count alone does not keep a thread's stack from
//!   overflowing, which aborts the process.
//!
//! When both apply, the stricter (higher) limit wins.
//!
// wasm32 has no `reserve` (no dedicated thread): there the link goes to `on_big_stack`.
#![cfg_attr(target_arch = "wasm32", doc = "[`reserve`]: on_big_stack")]

use std::cell::Cell;

thread_local! {
    /// The lowest stack address this thread's interpreter may reach (0 = no guard).
    static LIMIT: Cell<usize> = const { Cell::new(0) };
}

/// The stack kept free below the guard of the dedicated thread: room for one call level's own
/// nesting (statements and expressions up to the parser's depth limit: about 1 MB in a debug
/// build), builtins and a debugger handler evaluating code on top of the paused fiber. At least
/// 2 MiB ([`Engine::set_stack_size`](super::Engine::set_stack_size) accepts 4 MiB or more, so the
/// usable part is never smaller than the reserve).
#[cfg(not(target_arch = "wasm32"))]
fn reserve(stack_size: usize) -> usize {
    (stack_size / 16).max(2 * 1024 * 1024).min(stack_size / 2)
}

/// The current stack position (an address inside the caller's frame; on wasm32 a shadow-stack
/// address in linear memory).
#[inline(never)]
fn here() -> usize {
    let marker = 0u8;
    std::hint::black_box(std::ptr::addr_of!(marker)) as usize
}

/// True when this thread's interpreter is about to run out of stack: past the dedicated
/// thread's guard or the budget of the poll being run.
pub(crate) fn near_limit() -> bool {
    let limit = LIMIT.with(Cell::get);
    limit != 0 && here() < limit
}

/// The stack budget of one poll (see `Execution::set_stack_budget`): while it lives, the
/// interpreter may use at most `bytes` of stack below the point where it was entered (combined
/// with any limit already in force: the stricter wins). Dropping it — also when the poll
/// unwinds — restores the previous limit.
pub(crate) struct Budget {
    /// The limit before this budget (`None`: no budget, nothing to restore).
    prev: Option<usize>,
}

impl Budget {
    /// Enter a budget of `bytes` below the current position (`0` = no budget).
    pub(crate) fn enter(bytes: usize) -> Budget {
        if bytes == 0 {
            return Budget { prev: None };
        }
        // a budget deeper than the address space left keeps the lowest possible limit (1), so
        // the guard stays armed (0 would mean "none")
        let limit = here().saturating_sub(bytes).max(1);
        let prev = LIMIT.with(|l| l.replace(l.get().max(limit)));
        Budget { prev: Some(prev) }
    }
}

impl Drop for Budget {
    fn drop(&mut self) {
        if let Some(prev) = self.prev {
            LIMIT.with(|l| l.set(prev));
        }
    }
}

/// Run `f` on a scoped thread with a `stack_size`-byte stack (it may borrow from the caller);
/// if the thread cannot be spawned, run it on the calling thread. A panic in `f` resumes on
/// the caller. On wasm32 (no threads) `f` simply runs here.
pub(crate) fn on_big_stack<T, F>(stack_size: usize, f: F) -> T
where
    T: Send,
    F: FnOnce() -> T + Send,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::Mutex;
        let slot = Mutex::new(Some(f));
        let take = || slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let spawned = std::thread::scope(|scope| {
            let handle = std::thread::Builder::new()
                .name("propertee".to_string())
                .stack_size(stack_size)
                .spawn_scoped(scope, || {
                    // the stack grows down from about here
                    let top = here();
                    LIMIT.with(|l| l.set(top.saturating_sub(stack_size - reserve(stack_size))));
                    take().map(|f| f())
                });
            match handle {
                Ok(h) => Some(match h.join() {
                    Ok(r) => r,
                    Err(panic) => std::panic::resume_unwind(panic),
                }),
                Err(_) => None,
            }
        });
        match spawned.flatten() {
            Some(r) => r,
            // the thread could not be spawned (resource limits): run here
            None => match take() {
                Some(f) => f(),
                None => unreachable_after_run(),
            },
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = stack_size;
        f()
    }
}

/// The closure ran on the spawned thread but produced nothing — impossible (`take` yields the
/// closure exactly once and the thread either returns its value or panics).
#[cfg(not(target_arch = "wasm32"))]
fn unreachable_after_run<T>() -> T {
    panic!("propertee: the dedicated thread finished without a result")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_is_scoped_and_the_stricter_limit_wins() {
        let outer = LIMIT.with(Cell::get);
        assert_eq!(outer, 0, "a test thread has no guard");
        assert!(!near_limit());
        {
            let _none = Budget::enter(0);
            assert_eq!(LIMIT.with(Cell::get), outer, "no budget, no change");
        }
        {
            let _big = Budget::enter(usize::MAX);
            assert_eq!(LIMIT.with(Cell::get), outer.max(1), "a budget beyond the address space stays armed");
            assert!(!near_limit());
            {
                let _small = Budget::enter(64);
                let limit = LIMIT.with(Cell::get);
                assert!(limit > 1, "the nested, smaller budget is stricter");
                {
                    let _wider = Budget::enter(1 << 20);
                    assert_eq!(LIMIT.with(Cell::get), limit, "a wider nested budget does not loosen the limit");
                }
                assert_eq!(LIMIT.with(Cell::get), limit);
            }
            assert_eq!(LIMIT.with(Cell::get), outer.max(1), "restored when the inner budget ends");
        }
        assert_eq!(LIMIT.with(Cell::get), outer, "restored when the outer budget ends");
    }

    #[test]
    fn deep_recursion_reaches_a_small_budget() {
        fn depth(n: u32) -> u32 {
            let pad = std::hint::black_box([n as u8; 256]);
            if near_limit() {
                return n;
            }
            let r = depth(n + 1);
            std::hint::black_box(&pad);
            r
        }
        let _budget = Budget::enter(64 * 1024);
        let reached = depth(0);
        // 256-byte frames and more: well under 64 KiB / 256 levels, and the guard did fire
        assert!(reached > 10 && reached <= 256, "{reached}");
    }
}
