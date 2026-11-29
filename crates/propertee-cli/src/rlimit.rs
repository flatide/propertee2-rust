//! The JVM's open-file limit (HotSpot `-XX:+MaxFDLimit`, on by default): at startup
//! (`os::init_2`) HotSpot raises the soft `RLIMIT_NOFILE`, so a script's concurrent SHELLs (two
//! pipes each) do not run out of descriptors under a low soft limit (macOS launchd's default is
//! 256), and SHELL children inherit the raised limit (`ulimit -n`). [`raise_nofile_limit`] does
//! the same before the command runs anything. HotSpot's rule (JDK 25):
//! - Linux (`os_linux.cpp`): soft = hard (`rlim_cur = rlim_max`).
//! - macOS (`os_bsd.cpp`): soft = min(hard, 0x100000), even when that lowers it; should
//!   `setrlimit` refuse that, soft = max(`OPEN_MAX` (10240), the original soft).
//!
//! Measured with the jar on macOS 26 (`kern.maxfilesperproc` 92160, which does not cap it): from
//! a soft limit of 256, a hard limit of 1000, 10240, 92160, 100000 or 1048576 becomes the soft
//! limit; 1048577, 2000000 or unlimited gives 1048576; a soft limit of 2000000 or 5000 under an
//! unlimited hard limit gives 1048576. The hard limit never changes. Failures are ignored
//! (HotSpot only logs them).
//!
//! std has no `getrlimit`/`setrlimit` and the workspace depends on no `libc`, so the two calls are
//! declared here: the crate's one `unsafe` exception. They are made only where `struct rlimit`
//! is two 64-bit fields and the resource number is known ([`RLIMIT_NOFILE`]).

use std::ffi::c_int;

/// `struct rlimit` (`<sys/resource.h>`) where `rlim_t` is a 64-bit unsigned integer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rlimit {
    rlim_cur: u64,
    rlim_max: u64,
}

/// `RLIMIT_NOFILE` where the limit is raised: 64-bit macOS (8) and 64-bit Linux with the generic
/// resource numbers (7; mips64 and sparc64 have their own). Elsewhere `None`: the limit stays.
const RLIMIT_NOFILE: Option<c_int> = if cfg!(all(target_os = "macos", target_pointer_width = "64")) {
    Some(8)
} else if cfg!(all(
    target_os = "linux",
    target_pointer_width = "64",
    not(any(target_arch = "mips64", target_arch = "mips64r6", target_arch = "sparc64"))
)) {
    Some(7)
} else {
    None
};

/// HotSpot's cap on macOS: "the max value allowed on Linux" (the default `fs.nr_open`).
const MACOS_CAP: u64 = 0x100000;

/// macOS `OPEN_MAX` (`<sys/syslimits.h>`): HotSpot's fallback when its first `setrlimit` fails.
const OPEN_MAX: u64 = 10240;

unsafe extern "C" {
    fn getrlimit(resource: c_int, rlim: *mut Rlimit) -> c_int;
    fn setrlimit(resource: c_int, rlim: *const Rlimit) -> c_int;
}

/// The soft limits HotSpot asks for, in order, given the `current` limits: the first and, on
/// macOS, the one it retries with when `setrlimit` refuses the first.
fn soft_limits(current: Rlimit, macos: bool) -> (u64, Option<u64>) {
    if macos {
        (current.rlim_max.min(MACOS_CAP), Some(current.rlim_cur.max(OPEN_MAX)))
    } else {
        (current.rlim_max, None)
    }
}

/// Raise the soft `RLIMIT_NOFILE` the way HotSpot does at JVM startup; the hard limit stays.
pub(crate) fn raise_nofile_limit() {
    let Some(resource) = RLIMIT_NOFILE else { return };
    let mut current = Rlimit::default();
    // SAFETY: `getrlimit` writes one `struct rlimit` through the pointer, which points to a live,
    // writable `Rlimit`: the C layout of `struct rlimit` (two 64-bit fields) on every target
    // where `RLIMIT_NOFILE` is `Some`.
    if unsafe { getrlimit(resource, &mut current) } != 0 {
        return;
    }
    let (first, retry) = soft_limits(current, cfg!(target_os = "macos"));
    for soft in std::iter::once(first).chain(retry) {
        let wanted = Rlimit { rlim_cur: soft, rlim_max: current.rlim_max };
        // SAFETY: `setrlimit` only reads one `struct rlimit` through the pointer, which points
        // to a live `Rlimit` of that layout (as for `getrlimit` above).
        if unsafe { setrlimit(resource, &wanted) } == 0 {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(soft: u64, hard: u64) -> Rlimit {
        Rlimit { rlim_cur: soft, rlim_max: hard }
    }

    /// The limits the jar's SHELL children report on macOS (see the module docs).
    #[test]
    fn macos_takes_the_hard_limit_up_to_0x100000() {
        const RLIM_INFINITY: u64 = i64::MAX as u64; // macOS
        assert_eq!(soft_limits(limits(256, RLIM_INFINITY), true), (1_048_576, Some(10240)));
        assert_eq!(soft_limits(limits(256, 1000), true), (1000, Some(10240)));
        assert_eq!(soft_limits(limits(256, 92_160), true), (92_160, Some(10240)));
        assert_eq!(soft_limits(limits(256, 1_048_577), true), (1_048_576, Some(10240)));
        assert_eq!(soft_limits(limits(300, 300), true), (300, Some(10240)));
        // a higher soft limit is lowered to the cap
        assert_eq!(soft_limits(limits(2_000_000, RLIM_INFINITY), true), (1_048_576, Some(2_000_000)));
        assert_eq!(soft_limits(limits(20_000, 30_000), true), (30_000, Some(20_000)));
    }

    #[test]
    fn linux_takes_the_hard_limit() {
        assert_eq!(soft_limits(limits(1024, 524_288), false), (524_288, None));
        assert_eq!(soft_limits(limits(256, 4096), false), (4096, None));
        assert_eq!(soft_limits(limits(4096, 4096), false), (4096, None));
    }

    /// The calls themselves, on this process: the soft limit becomes HotSpot's first choice and
    /// the hard limit stays.
    #[test]
    fn the_raise_sets_the_first_choice() {
        let Some(resource) = RLIMIT_NOFILE else { return };
        let mut before = Rlimit::default();
        // SAFETY: as in `raise_nofile_limit`.
        assert_eq!(unsafe { getrlimit(resource, &mut before) }, 0);
        raise_nofile_limit();
        let mut after = Rlimit::default();
        // SAFETY: as in `raise_nofile_limit`.
        assert_eq!(unsafe { getrlimit(resource, &mut after) }, 0);
        let (first, _) = soft_limits(before, cfg!(target_os = "macos"));
        assert_eq!(after, limits(first, before.rlim_max), "{before:?}");
    }
}
