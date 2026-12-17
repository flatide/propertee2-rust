#!/bin/sh
# Build the propertee2 CLI for Linux hosts (a closed network gets the binary, not the source).
#
# Two variants (same scheme as floe/rust/build-linux.sh):
#   dist/propertee2-linux-gnu     - glibc DYNAMIC build (Linux build machines only) for the
#       build machine's architecture. Needs a system `cc` to link. Use it when the target host's
#       glibc is same-or-newer than the build machine's.
#   dist/propertee2-linux-x86_64, dist/propertee2-linux-aarch64 - fully static musl ELFs linked
#       by rustc's bundled rust-lld: no glibc coupling, no C toolchain needed, run on ANY x86_64
#       (aarch64) Linux. Both are cross-built on every build machine (macOS or Linux, x86_64 or
#       aarch64).
# On macOS the native development build is also copied (dist/propertee2-macos-<arch>), and the
# gnu variant is not built (it needs a Linux machine). Each binary gets a .sha256 (`sha256sum -c`
# inside dist/), and dist/THIRD-PARTY-NOTICES holds the license notices of the code in them.
#
#   sh build-linux.sh               # every variant this machine builds
#   sh build-linux.sh --musl-only   # only the static musl binaries (no C compiler needed)
#
# The five dependencies (pure Rust, pinned in Cargo.lock) come from crates.io: the first build
# downloads them into cargo's registry cache, later builds use the cache.
# Cargo's target directory is honored wherever it is set (CARGO_TARGET_DIR, CARGO_BUILD_TARGET_DIR,
# build.target-dir). The binaries do not depend on where the checkout lives.
set -e
cd "$(dirname "$0")"
# the cargo and rustc first on PATH build (a toolchain installed outside rustup comes first); rustup's
# ~/.cargo/bin is only the fallback when PATH has none
command -v cargo >/dev/null 2>&1 || PATH="$HOME/.cargo/bin:$PATH"
fail() {
    echo "build-linux.sh: $*" >&2
    exit 1
}
MUSL_ONLY=
case "$#:${1:-}" in
    0:) ;;
    1:--musl-only) MUSL_ONLY=1 ;;
    *) fail "usage: sh build-linux.sh [--musl-only]" ;;
esac
# Cargo takes RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS, when set (even empty), instead of every
# target's rustflags: .cargo/config.toml's +crt-static and the path remap and -Wl,-S below would
# be dropped without a word.
for v in ${RUSTFLAGS+RUSTFLAGS} ${CARGO_ENCODED_RUSTFLAGS+CARGO_ENCODED_RUSTFLAGS}; do
    fail "$v is set: cargo would take it instead of the target flags (.cargo/config.toml's +crt-static, the path remap, -Wl,-S on macOS); unset it, and put extra flags in CARGO_TARGET_<TRIPLE>_RUSTFLAGS"
done
# Where cargo puts the binaries, so the copies below take what this build made: CARGO_TARGET_DIR
# (cargo's first choice), else what cargo resolves from CARGO_BUILD_TARGET_DIR or build.target-dir
# in any cargo config (default target/). Such a path that JSON has to escape (a backslash, a quote
# or a control character) stops the build.
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    TARGET_DIR=$CARGO_TARGET_DIR
else
    TARGET_DIR=$(cargo metadata --format-version 1 --no-deps --offline \
        | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
    case "$TARGET_DIR" in
        "" | *\\*) fail "cannot read cargo's target directory (cargo metadata)" ;;
    esac
fi
HOST=$(rustc -vV | sed -n 's/^host: //p')
[ -n "$HOST" ] || fail "cannot read the host target (rustc -vV)"
# The static binaries, dist/propertee2-linux-<arch> each (.cargo/config.toml links them)
MUSL_TARGETS="x86_64-unknown-linux-musl aarch64-unknown-linux-musl"
# rustup adds the musl std; a toolchain installed without rustup must have it already
if command -v rustup >/dev/null 2>&1; then
    for target in $MUSL_TARGETS; do
        rustup target add "$target" >/dev/null 2>&1 || true
    done
fi
# Cargo compiles this checkout's crates, and the dependencies from cargo's registry cache
# ($CARGO_HOME/registry/src), by absolute path, so their panic locations would embed both
# directories (the builder's home path would ship, and the bytes would differ from machine to
# machine). They are remapped to the fixed names `propertee-rust` and `cargo-home` through the
# per-target RUSTFLAGS variables of the host and the musl targets (CARGO_HOME both as given, which
# is the path cargo compiles from, and resolved). Cargo appends such a variable to the target's
# rustflags in .cargo/config.toml (an environment value joins a config array; `cargo build -v`
# shows +crt-static kept for musl; the host has none there) and splits it on whitespace: a path
# with whitespace cannot be remapped and builds unmapped.
REMAP=
remap() { # remap DIR NAME: add DIR=NAME to REMAP (once; a path with whitespace is warned about)
    case "$1" in
        "") ;;
        *[[:space:]]*) echo "build-linux.sh: warning: '$1' contains whitespace: the binaries embed it (not reproducible)" >&2 ;;
        *) case " $REMAP " in *" --remap-path-prefix=$1=$2 "*) ;; *) REMAP="${REMAP:+$REMAP }--remap-path-prefix=$1=$2" ;; esac ;;
    esac
}
remap "$(pwd -P)" propertee-rust
CARGO_HOME_DIR=${CARGO_HOME:-$HOME/.cargo}
remap "$CARGO_HOME_DIR" cargo-home
remap "$(cd "$CARGO_HOME_DIR" 2>/dev/null && pwd -P)" cargo-home
# prepend VAR FLAGS: put FLAGS in front of the flags variable VAR (a value already set is kept)
prepend() {
    [ -n "$2" ] || return 0
    eval "old=\${$1:-}"
    case " $old " in *" $2 "*) return 0 ;; esac # already there: the host is a musl target
    eval "export $1=\"\$2\${old:+ \$old}\""
}
flags_var() { # flags_var TRIPLE: cargo's per-target RUSTFLAGS variable of TRIPLE
    echo "CARGO_TARGET_$(echo "$1" | tr 'a-z-' 'A-Z_')_RUSTFLAGS"
}
HOST_FLAGS=$(flags_var "$HOST")
prepend "$HOST_FLAGS" "$REMAP"
for target in $MUSL_TARGETS; do
    prepend "$(flags_var "$target")" "$REMAP"
done
mkdir -p dist
cp THIRD-PARTY-NOTICES dist/THIRD-PARTY-NOTICES
BINS="propertee2"
copy_binaries() {
    suffix=$1
    source_dir=$2
    for binary in $BINS; do
        output="dist/$binary-$suffix"
        # a new file, not the old one written over: macOS keeps what it checked of a signed
        # binary's code signature with the file, and a process started from one whose bytes
        # changed in place is killed at once (SIGKILL, exit 137)
        rm -f "$output"
        cp "$source_dir/$binary" "$output"
        (cd dist && sha256sum "$binary-$suffix" \
            > "$binary-$suffix.sha256" 2>/dev/null \
            || shasum -a 256 "$binary-$suffix" \
            > "$binary-$suffix.sha256")
    done
}
# The host binary is built with an explicit --target too, so a build.target in a cargo config
# cannot redirect it: it lands in $TARGET_DIR/$HOST/release. --musl-only skips it.
if [ -z "$MUSL_ONLY" ]; then
    case "$(uname -s)" in
        Linux)
            cargo build --release --locked -p propertee-cli --target "$HOST"
            copy_binaries linux-gnu "$TARGET_DIR/$HOST/release"
            ;;
        Darwin)
            # ld64 computes LC_UUID over the debug map too (the object files' absolute paths, which
            # `strip = "debuginfo"` removes only after the link): -S leaves it out, so the UUID and
            # the binary are the same from every checkout
            prepend "$HOST_FLAGS" "-C link-arg=-Wl,-S"
            cargo build --release --locked -p propertee-cli --target "$HOST"
            copy_binaries "macos-$(uname -m)" "$TARGET_DIR/$HOST/release"
            ;;
    esac
fi
for target in $MUSL_TARGETS; do
    cargo build --release --locked -p propertee-cli --target "$target"
    copy_binaries "linux-${target%%-*}" "$TARGET_DIR/$target/release"
done
ls -lh dist/propertee2-* | grep -v sha256
cat dist/propertee2-*.sha256
