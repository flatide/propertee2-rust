#!/bin/sh
# Build the ProperTee playground engine for browsers / Node:
#   dist/wasm/propertee.wasm  - crates/propertee-wasm for wasm32-unknown-unknown (no wasm-bindgen,
#                               linked by rust-lld; profile "wasm": opt-level s, fat LTO,
#                               panic=abort; the name section is stripped)
#   dist/wasm/propertee.js    - the dependency-free ES module glue (web/propertee.js)
# plus .sha256 files (floe style) and THIRD-PARTY-NOTICES (the license notices of the code in the
# module). binaryen's wasm-opt is used when present (optional — it is a C++ tool and not part of
# the Rust toolchain). The ABI is crates/propertee-wasm/ABI.md.
#
#   sh build-wasm.sh            # release artifacts
#   sh build-wasm.sh --probe    # also the V8 stack-depth probe (web/test/depth-probe.mjs)
#
# PROPERTEE_WASM_KEEP_NAMES=1 keeps the function-name section (readable wasm stack traces; raw
# about 28% larger, gzip -9 about 12%). Cargo's target directory is honored wherever it is set
# (CARGO_TARGET_DIR, CARGO_BUILD_TARGET_DIR, build.target-dir). The artifacts do not depend on
# where the checkout lives: the same sources give the same bytes and .sha256 anywhere.
set -e
cd "$(dirname "$0")"
# the cargo first on PATH builds (a toolchain installed outside rustup comes first); rustup's
# ~/.cargo/bin is only the fallback when PATH has none
command -v cargo >/dev/null 2>&1 || PATH="$HOME/.cargo/bin:$PATH"
PROBE=
case "$#:${1:-}" in
    0:) ;;
    1:--probe) PROBE=1 ;;
    *)
        echo "build-wasm.sh: usage: sh build-wasm.sh [--probe]" >&2
        exit 1 ;;
esac
# Cargo takes RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS, when set (even empty), instead of every
# target's rustflags: .cargo/config.toml's -zstack-size (the 16 MiB shadow stack) and the path
# remap below would be dropped without a word.
for v in ${RUSTFLAGS+RUSTFLAGS} ${CARGO_ENCODED_RUSTFLAGS+CARGO_ENCODED_RUSTFLAGS}; do
    echo "build-wasm.sh: $v is set: cargo would take it instead of the target flags (.cargo/config.toml's -zstack-size, the path remap); unset it, and put extra flags in CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS" >&2
    exit 1
done
# Where cargo puts the module, so the copy below takes what this build made: CARGO_TARGET_DIR
# (cargo's first choice), else what cargo resolves from CARGO_BUILD_TARGET_DIR or build.target-dir
# in any cargo config (default target/). Such a path that JSON has to escape (a backslash, a quote
# or a control character) stops the build.
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    TARGET_DIR=$CARGO_TARGET_DIR
else
    TARGET_DIR=$(cargo metadata --format-version 1 --no-deps --offline \
        | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
    case "$TARGET_DIR" in
        "" | *\\*)
            echo "build-wasm.sh: cannot read cargo's target directory (cargo metadata)" >&2
            exit 1 ;;
    esac
fi
OUT="$TARGET_DIR/wasm32-unknown-unknown/wasm"
# Cargo compiles this checkout's crates, and the dependencies from cargo's registry cache
# ($CARGO_HOME/registry/src), by absolute path, so their panic locations would embed both
# directories (the size and hash would differ from machine to machine, and the builder's home path
# would ship). They are remapped to the fixed names `propertee-rust` and `cargo-home` (CARGO_HOME
# both as given, which is the path cargo compiles from, and resolved). Cargo appends this variable
# to .cargo/config.toml's target.wasm32-unknown-unknown.rustflags (an environment value joins a
# config array; `cargo build -v` shows -zstack-size kept), and splits it on whitespace: a path
# with whitespace cannot be remapped and builds unmapped.
REMAP=
remap() { # remap DIR NAME: add DIR=NAME to REMAP (once; a path with whitespace is warned about)
    case "$1" in
        "") ;;
        *[[:space:]]*) echo "build-wasm.sh: warning: '$1' contains whitespace: the artifacts embed it (not reproducible)" >&2 ;;
        *) case " $REMAP " in *" --remap-path-prefix=$1=$2 "*) ;; *) REMAP="${REMAP:+$REMAP }--remap-path-prefix=$1=$2" ;; esac ;;
    esac
}
remap "$(pwd -P)" propertee-rust
CARGO_HOME_DIR=${CARGO_HOME:-$HOME/.cargo}
remap "$CARGO_HOME_DIR" cargo-home
remap "$(cd "$CARGO_HOME_DIR" 2>/dev/null && pwd -P)" cargo-home
[ -z "$REMAP" ] || export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="$REMAP${CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS:+ $CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS}"
if command -v rustup >/dev/null 2>&1; then
    rustup target add wasm32-unknown-unknown >/dev/null 2>&1 || true
fi
if [ "${PROPERTEE_WASM_KEEP_NAMES:-0}" = "1" ]; then
    STRIP=debuginfo   # keeps the name section, drops the DWARF sections
else
    STRIP=symbols
fi
CARGO_PROFILE_WASM_STRIP="$STRIP" \
    cargo build --locked -p propertee-wasm --target wasm32-unknown-unknown --profile wasm
MODULE="$OUT/propertee_wasm.wasm"
if command -v wasm-opt >/dev/null 2>&1; then
    # strip = "symbols" also drops the module's target_features section, so wasm-opt is told the
    # features rustc enables for wasm32-unknown-unknown (the section of a KEEP_NAMES build lists
    # them). It writes a file of its own: dist/wasm changes only when it succeeds.
    if [ "$STRIP" = "symbols" ]; then KEEP="--strip-debug"; else KEEP="--debuginfo"; fi
    rm -f "$OUT/propertee_wasm.opt.wasm"
    wasm-opt -Os $KEEP --enable-bulk-memory --enable-bulk-memory-opt --enable-call-indirect-overlong \
        --enable-multivalue --enable-mutable-globals --enable-nontrapping-float-to-int \
        --enable-reference-types --enable-sign-ext \
        "$OUT/propertee_wasm.wasm" -o "$OUT/propertee_wasm.opt.wasm" || {
        echo "build-wasm.sh: wasm-opt failed, dist/wasm is unchanged (a wasm-opt that does not know one of these features cannot take the module: update binaryen, or build without wasm-opt on PATH)" >&2
        exit 1
    }
    MODULE="$OUT/propertee_wasm.opt.wasm"
fi
mkdir -p dist/wasm
cp "$MODULE" dist/wasm/propertee.wasm
cp web/propertee.js dist/wasm/propertee.js
cp THIRD-PARTY-NOTICES dist/wasm/THIRD-PARTY-NOTICES
for f in propertee.wasm propertee.js; do
    (cd dist/wasm && { sha256sum "$f" > "$f.sha256" 2>/dev/null || shasum -a 256 "$f" > "$f.sha256"; })
done
ls -l dist/wasm/
echo "propertee.wasm: $(wc -c < dist/wasm/propertee.wasm | tr -d ' ') bytes, gzip -9: $(gzip -9 -c dist/wasm/propertee.wasm | wc -c | tr -d ' ') bytes"
cat dist/wasm/*.sha256
if [ -n "$PROBE" ]; then
    CARGO_PROFILE_WASM_STRIP="$STRIP" \
        cargo build --locked -p propertee-wasm --example depth_probe --target wasm32-unknown-unknown --profile wasm
    echo "depth probe: $OUT/examples/depth_probe.wasm"
fi
