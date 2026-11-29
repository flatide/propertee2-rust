//! The random source behind `RANDOM` (Java `Math.random()` and `ThreadLocalRandom`): a splitmix64
//! generator — tiny, std-only, lock-free (one atomic add per draw) — seeded once per
//! [`super::Builtins`], on its first draw (building a registry touches neither the OS nor the
//! clock) — and the two draws `RANDOM` makes from a source of uniform 64-bit words ([`unit()`],
//! [`between()`]).
//!
//! Natively the seed comes from `std::collections::hash_map::RandomState` (the process's
//! per-thread random hashing keys, advanced for every new state); on wasm32 there is no OS
//! randomness in std, so it comes from the run's clock (wall time and monotonic time). Either way
//! it is mixed with a process-wide counter, so registries seeded at the same instant still differ.

use crate::coop::Clock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// The splitmix64 increment (the golden ratio).
const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// How many generators this process has seeded (seed diversification).
static SEEDED: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Rng {
    clock: Arc<dyn Clock>,
    state: OnceLock<AtomicU64>,
}

impl Rng {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Rng {
        Rng { clock, state: OnceLock::new() }
    }

    /// The next 64 uniformly random bits.
    pub(crate) fn next_u64(&self) -> u64 {
        let state = self.state.get_or_init(|| {
            let n = SEEDED.fetch_add(1, Ordering::Relaxed);
            AtomicU64::new(mix(seed(self.clock.as_ref()) ^ n.wrapping_mul(GAMMA)))
        });
        mix(state.fetch_add(GAMMA, Ordering::Relaxed).wrapping_add(GAMMA))
    }
}

/// Java `Math.random()`: uniform in [0, 1), from the top 53 bits of a random word.
pub(crate) fn unit(word: u64) -> f64 {
    (word >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
}

/// A uniform integer from `lo` to `hi` inclusive, `lo <= hi` (Java
/// `ThreadLocalRandom.nextLong(lo, hi + 1)`): every integer of the span is equally likely,
/// whatever its size — a random decimal scaled to the span skips integers once the span passes
/// 2^53. `next` gives uniform 64-bit words; a word past the last whole multiple of the span is
/// drawn again, so no integer is favoured (no modulo bias).
pub(crate) fn between(mut next: impl FnMut() -> u64, lo: i64, hi: i64) -> i64 {
    let Some(n) = (hi.wrapping_sub(lo) as u64).checked_add(1) else {
        return next() as i64; // every 64-bit integer
    };
    let excess = (u64::MAX % n + 1) % n; // 2^64 mod n: the words that would favour the low integers
    loop {
        let word = next();
        if word <= u64::MAX - excess {
            return lo.wrapping_add((word % n) as i64);
        }
    }
}

/// The splitmix64 output function.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(not(target_arch = "wasm32"))]
fn seed(_clock: &dyn Clock) -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(GAMMA);
    h.finish()
}

#[cfg(target_arch = "wasm32")]
fn seed(clock: &dyn Clock) -> u64 {
    (clock.wall_ms() as u64).rotate_left(32) ^ clock.monotonic_ns()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoClock;
    impl Clock for NoClock {
        fn monotonic_ns(&self) -> u64 {
            0
        }
        fn wall_ms(&self) -> i64 {
            0
        }
        fn local_offset_minutes(&self, _: i64) -> i32 {
            0
        }
    }

    #[test]
    fn unit_interval() {
        let r = Rng::new(Arc::new(NoClock));
        let mut lo = 1.0f64;
        let mut hi = 0.0f64;
        for _ in 0..100_000 {
            let x = unit(r.next_u64());
            assert!((0.0..1.0).contains(&x));
            lo = lo.min(x);
            hi = hi.max(x);
        }
        assert!(lo < 0.001 && hi > 0.999);
        assert_eq!(unit(0), 0.0);
        assert_eq!(unit(u64::MAX), 1.0 - f64::EPSILON / 2.0); // the largest double below 1
    }

    #[test]
    fn between_maps_the_words_evenly() {
        // a span of 3 over a counting source: 2^64 mod 3 is 1, so only the last word is drawn again
        let mut word = 0u64;
        let mut counting = || {
            word += 1;
            word - 1
        };
        let drawn: Vec<i64> = (0..7).map(|_| between(&mut counting, 10, 12)).collect();
        assert_eq!(drawn, [10, 11, 12, 10, 11, 12, 10]);
        let mut words = [u64::MAX, u64::MAX - 1, 5].into_iter();
        assert_eq!(between(|| words.next().unwrap(), -1, 1), 1); // MAX is refused; MAX - 1 = 2^64 - 2 ≡ 2 (mod 3)
        assert_eq!(words.next(), Some(5));
        // one integer, a power of two (no word refused), and spans that need all 64 bits
        assert_eq!(between(|| u64::MAX, 7, 7), 7);
        assert_eq!(between(|| u64::MAX, 0, 255), 255);
        assert_eq!(between(|| u64::MAX, i64::MIN, i64::MAX), -1);
        assert_eq!(between(|| 1 << 63, i64::MIN, i64::MAX), i64::MIN);
        let max = crate::value::MAX_INTEGER;
        let r = Rng::new(Arc::new(NoClock));
        let (mut even, mut odd, mut low, mut high) = (0, 0, 0, 0);
        for _ in 0..4000 {
            let x = between(|| r.next_u64(), -max, max);
            assert!((-max..=max).contains(&x));
            if x % 2 == 0 {
                even += 1;
            } else {
                odd += 1;
            }
            if x < 0 {
                low += 1;
            } else {
                high += 1;
            }
        }
        // each about half of 4,000 (a fair coin lands outside 1,700..2,300 once in 10^20 times)
        for n in [even, odd, low, high] {
            assert!((1700..=2300).contains(&n), "{even} {odd} {low} {high}");
        }
    }

    #[test]
    fn generators_differ() {
        let (a, b) = (Rng::new(Arc::new(NoClock)), Rng::new(Arc::new(NoClock)));
        assert_ne!(a.next_u64(), b.next_u64());
    }
}
