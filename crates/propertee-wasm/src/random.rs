//! `RANDOM` seeded by the host (`pt_host.random`, i.e. `crypto.getRandomValues`): wasm32 has no
//! OS entropy in std, so the core seeds its generator from the clock there; the playground
//! replaces the builtin with this one — the core's own body ([`propertee_core::builtin::random`]:
//! Java `Builtins.registerTiming`'s checks, messages and draws — `RANDOM()` in [0, 1),
//! `RANDOM(min, max)` every integer of the span equally likely) over the same splitmix64
//! generator with a host seed (two 32-bit draws, mixed once, lazily at the first draw).

use crate::abi;
use propertee_core::builtin::BuiltinFn;
use propertee_core::value::Value;
use propertee_core::TeeError;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// The splitmix64 increment (the golden ratio).
const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// A splitmix64 generator seeded from a closure at its first draw.
pub struct HostRng {
    seed: Box<dyn Fn() -> u64 + Send + Sync>,
    state: OnceLock<AtomicU64>,
}

impl HostRng {
    /// Seeded from the host's `random` import.
    pub fn from_host() -> HostRng {
        HostRng::with_seed(host_seed)
    }

    pub fn with_seed(seed: impl Fn() -> u64 + Send + Sync + 'static) -> HostRng {
        HostRng { seed: Box::new(seed), state: OnceLock::new() }
    }

    /// The next 64 uniformly random bits.
    pub fn next_u64(&self) -> u64 {
        let state = self.state.get_or_init(|| AtomicU64::new(mix((self.seed)())));
        mix(state.fetch_add(GAMMA, Ordering::Relaxed).wrapping_add(GAMMA))
    }
}

/// Two host draws of 32 bits each.
fn host_seed() -> u64 {
    let draw = || {
        let r = abi::host_random();
        let r = if r.is_finite() { r.clamp(0.0, 1.0) } else { 0.0 };
        (r * 4_294_967_296.0) as u64 & 0xFFFF_FFFF
    };
    (draw() << 32) | draw()
}

/// The splitmix64 output function.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// `RANDOM(…)` over `rng`: the catalog's body.
pub fn random(rng: &HostRng, args: &[Value]) -> Result<Value, TeeError> {
    propertee_core::builtin::random(&|| rng.next_u64(), args)
}

/// The builtin body (kind `Pure`, like the catalog's).
pub fn builtin(rng: HostRng) -> BuiltinFn {
    let rng = Arc::new(rng);
    Arc::new(move |args: Vec<Value>| random(&rng, &args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use propertee_core::builtin::{Builtins, BuiltinsConfig};

    #[test]
    fn unit_interval_and_bounds() {
        let rng = HostRng::from_host();
        let mut seen = [false; 3];
        for _ in 0..10_000 {
            match random(&rng, &[]).unwrap() {
                Value::Dec(x) => assert!((0.0..1.0).contains(&x)),
                other => panic!("{other:?}"),
            }
            match random(&rng, &[Value::Int(5), Value::Int(7)]).unwrap() {
                Value::Int(n) if (5..=7).contains(&n) => seen[(n - 5) as usize] = true,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(seen, [true; 3]);
        // spec v0.33.0, v0.34.0: bounds anywhere in the integer range, every integer of the span
        // (a random decimal scaled to the whole range gave only odd numbers)
        let max = propertee_core::value::MAX_INTEGER;
        let (mut even, mut odd) = (false, false);
        for _ in 0..200 {
            match random(&rng, &[Value::Int(-max), Value::Int(max)]).unwrap() {
                Value::Int(n) if (-max..=max).contains(&n) => {
                    even |= n % 2 == 0;
                    odd |= n % 2 != 0;
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(even && odd);
        assert!(matches!(random(&rng, &[Value::Int(max), Value::Int(max)]).unwrap(), Value::Int(n) if n == max));
        assert!(matches!(random(&rng, &[Value::Dec(3.0), Value::Int(3)]).unwrap(), Value::Int(3)));
    }

    #[test]
    fn seeded_sequences_repeat() {
        let a = HostRng::with_seed(|| 42);
        let b = HostRng::with_seed(|| 42);
        let c = HostRng::with_seed(|| 43);
        let xa: Vec<u64> = (0..5).map(|_| a.next_u64()).collect();
        let xb: Vec<u64> = (0..5).map(|_| b.next_u64()).collect();
        let xc: Vec<u64> = (0..5).map(|_| c.next_u64()).collect();
        assert_eq!(xa, xb);
        assert_ne!(xa, xc);
    }

    /// Same errors as the core catalog's RANDOM, argument for argument.
    #[test]
    fn errors_match_the_catalog() {
        let catalog = Builtins::standard(BuiltinsConfig::default());
        let rng = HostRng::with_seed(|| 1);
        let cases: Vec<Vec<Value>> = vec![
            vec![Value::Int(1)],
            vec![Value::from("x"), Value::Int(2)],
            vec![Value::Int(1), Value::Bool(true)],
            vec![Value::Null, Value::Null, Value::Null],
            vec![Value::empty_object()],
            vec![Value::Int(5), Value::Int(1)],
            vec![Value::Dec(1.2), Value::Dec(1.5)],
            vec![Value::Int(0), Value::Dec(1e16)],
            vec![Value::Dec(f64::NAN), Value::Int(1)],
            vec![Value::Dec(2.5), Value::from("x")],
        ];
        for args in cases {
            let want = catalog.invoke("RANDOM", args.clone()).unwrap_err();
            let got = random(&rng, &args).unwrap_err();
            assert_eq!(got, want, "{args:?}");
        }
        assert!(matches!(catalog.invoke("RANDOM", vec![]).unwrap(), Value::Dec(_)));
        assert!(matches!(builtin(HostRng::with_seed(|| 7))(vec![]).unwrap(), Value::Dec(_)));
    }
}
