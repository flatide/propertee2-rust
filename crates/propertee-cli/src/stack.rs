//! The interpreter's thread stack. The tree-walk interpreter recurses on the native stack (Java
//! runs it on virtual threads whose stacks grow on the heap), so the whole command — script
//! mode, REPL, debugger console, DAP server and its script thread — and the engine's own
//! dedicated eval thread ([`crate::wiring`]) run on threads with a big stack: 64 MiB, or
//! `PROPERTEE_STACK_MB` MiB (at least [`MIN_STACK_MB`]).
//!
//! The stack size does not change the call-depth limit (64 nested function calls, Java 0.47.0);
//! it bounds how much nesting those calls can carry before the engine's stack guard reports the
//! same positioned error (`Function calls exceeded maximum depth (N). …`) at a lower N — where
//! Java's stack overflows (from about 70 nested blocks per call level on).

/// The default stack, in MiB.
pub const DEFAULT_STACK_MB: usize = 64;

/// The smallest accepted stack, in MiB: the engine's own minimum
/// ([`propertee_core::interp::MIN_STACK_SIZE`]). On its dedicated thread the engine keeps a
/// reserve below its stack guard (a sixteenth of the stack, at least 2 MiB) for the deepest call
/// level's own nesting plus a debugger evaluating code on top of it; with a smaller stack a debug
/// build could overflow it (measured with 2 MiB: a maximally nested snippet evaluated at a
/// `debug>` prompt paused at the deepest reachable call). The CLI says so instead of letting
/// the engine raise a smaller value silently.
pub const MIN_STACK_MB: usize = propertee_core::interp::MIN_STACK_SIZE / (1024 * 1024);

/// The environment variable that overrides the stack size (whole MiB, at least [`MIN_STACK_MB`]).
pub const STACK_ENV: &str = "PROPERTEE_STACK_MB";

/// Interpret a `PROPERTEE_STACK_MB` value: `Ok(bytes)`, or `Err` with the warning to print.
pub fn parse_stack_mb(value: &str) -> Result<usize, String> {
    let bytes = value
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&mb| mb >= 1)
        .and_then(|mb| mb.checked_mul(1024 * 1024));
    bytes.ok_or_else(|| {
        format!("propertee2: ignoring {STACK_ENV}={value} (not a positive number of MiB); using {DEFAULT_STACK_MB}")
    })
}

/// The stack size in bytes from the environment, read once per process (a value not used as
/// given is warned about once on stderr).
pub fn stack_size() -> usize {
    static SIZE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| {
        let warn = crate::console::Output::stderr();
        stack_size_from(std::env::var(STACK_ENV).ok().as_deref(), &mut |w| warn.println(w))
    })
}

/// [`stack_size`] for a given variable value: a value that is not a positive number of MiB is
/// warned about and the default is used; one below [`MIN_STACK_MB`] is warned about and raised
/// to it.
pub fn stack_size_from(value: Option<&str>, warn: &mut dyn FnMut(&str)) -> usize {
    let default = DEFAULT_STACK_MB * 1024 * 1024;
    let min = MIN_STACK_MB * 1024 * 1024;
    match value {
        None => default,
        Some(v) => match parse_stack_mb(v) {
            Ok(bytes) if bytes < min => {
                warn(&format!(
                    "propertee2: {STACK_ENV}={v} is below the minimum of {MIN_STACK_MB} MiB; using {MIN_STACK_MB}"
                ));
                min
            }
            Ok(bytes) => bytes,
            Err(w) => {
                warn(&w);
                default
            }
        },
    }
}

/// Run `body` on a new thread with `stack_bytes` of stack and return its result. `Err` when the
/// thread cannot be created or `body` panicked (the panic message is already on stderr).
pub fn run_on_big_stack<T: Send + 'static>(
    name: &str,
    stack_bytes: usize,
    body: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let handle = std::thread::Builder::new()
        .name(name.to_string())
        .stack_size(stack_bytes)
        .spawn(body)
        .map_err(|e| format!("cannot start a thread with a {} MiB stack ({STACK_ENV}): {e}", stack_bytes / (1024 * 1024)))?;
    handle.join().map_err(|_| "the interpreter thread panicked".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_sizes() {
        let mut warnings: Vec<String> = Vec::new();
        let mut warn = |w: &str| warnings.push(w.to_string());
        assert_eq!(stack_size_from(None, &mut warn), 64 << 20);
        assert_eq!(stack_size_from(Some("128"), &mut warn), 128 << 20);
        assert_eq!(stack_size_from(Some(" 8 "), &mut warn), 8 << 20);
        assert_eq!(stack_size_from(Some("4"), &mut warn), 4 << 20);
        for bad in ["0", "-1", "x", "", "1.5", "99999999999999999999"] {
            assert_eq!(stack_size_from(Some(bad), &mut warn), 64 << 20, "{bad}");
        }
        for small in ["1", "3"] {
            assert_eq!(stack_size_from(Some(small), &mut warn), 4 << 20, "{small}");
        }
        assert_eq!(warnings.len(), 8);
        assert_eq!(warnings[2], "propertee2: ignoring PROPERTEE_STACK_MB=x (not a positive number of MiB); using 64");
        assert_eq!(warnings[6], "propertee2: PROPERTEE_STACK_MB=1 is below the minimum of 4 MiB; using 4");
    }

    #[test]
    fn big_stack_runs_deep_recursion() {
        fn depth(n: u32) -> u32 {
            let pad = std::hint::black_box([n as u8; 512]);
            if n == 0 {
                return 0;
            }
            let below = depth(n - 1);
            std::hint::black_box(&pad); // keep the frame's 512 bytes live across the call
            below + 1
        }
        // ~20,000 frames of > 512 bytes: more than a default 2 MiB thread stack holds
        assert_eq!(run_on_big_stack("t", 64 << 20, || depth(20_000)), Ok(20_000));
    }
}
