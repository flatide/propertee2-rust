#!/bin/sh
# Diff the Rust parser against the reference ANTLR parser (propertee2.jar) over a corpus:
#   - every fixture (crates/propertee-core/tests/fixtures/*.tee and util/*.tee),
#   - every other .tee under $CORPUS_ROOT (default: the directory that holds this checkout;
#     node_modules, target, build and .git excluded),
#   - the generated bundles of tools/ast/gen_corpus.py (tricky/broken inputs, truncations,
#     token deletions/insertions/replacements of every fixture, CRLF variants, fuzz).
# Both sides print the same format (tree + positions, or error L:C/at_eof/source/message; with
# TRACE=1 also every adaptivePredict decision). With CHECKS=1 (the default) every input that
# parses also gets its load-time verdicts: the first violation of the spec v0.37.0 checks (Java
# LoadChecks), the first of those or of the host restrictions CHECKS_HIDDEN / CHECKS_IGNORED, and
# every restriction violation (Java Validator). Prints one line per corpus part; exit 1 on any
# difference (the .diff files under $OUT keep the details), 2 when the jar or the corpus directory
# is missing.
#
# EXTENDED=1 adds the extended corpus (gen_corpus.py --extended: token soup, multi-edit mutations,
# prefixes + soup, Unicode/control characters, exhaustive short token sequences, nesting at the
# depth limit; about 1.5 million more inputs).
#
# Usage: tools/ast/diff.sh [OUT_DIR]
#        (env: JAVA_HOME, PROPERTEE2_JAR, CORPUS_ROOT, TRACE, EXTENDED, CHECKS, CHECKS_HIDDEN, CHECKS_IGNORED)
# PROPERTEE2_JAR defaults to ../propertee2-java/dist/propertee2.jar next to this checkout.
set -eu

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT=${1:-$ROOT/.scratch/astdiff}
JAVA_HOME=${JAVA_HOME:-/opt/homebrew/opt/openjdk@25}
JAR=${PROPERTEE2_JAR:-$ROOT/../propertee2-java/dist/propertee2.jar}
CORPUS_ROOT=${CORPUS_ROOT:-$ROOT/..}
[ -f "$JAR" ] || { echo "diff.sh: no jar at $JAR (set PROPERTEE2_JAR)" >&2; exit 2; }
# find below would list nothing for a missing directory and the tree part would pass with 0 inputs
[ -d "$CORPUS_ROOT" ] || { echo "diff.sh: CORPUS_ROOT $CORPUS_ROOT is not a directory" >&2; exit 2; }
TRACE=${TRACE:-1}
EXTENDED=${EXTENDED:-0}
CHECKS=${CHECKS:-1}
CHECKS_HIDDEN=${CHECKS_HIDDEN:-loop,multi,debug}
CHECKS_IGNORED=${CHECKS_IGNORED:-g,h,LEN,SHELL}
mkdir -p "$OUT/classes"
OUT=$(cd "$OUT" && pwd) # the Rust side runs in the package directory: paths must be absolute

"$JAVA_HOME/bin/javac" -cp "$JAR" -d "$OUT/classes" "$ROOT/tools/ast/AstDump.java"
if [ "$EXTENDED" = 1 ]; then GEN_FLAGS=--extended; else GEN_FLAGS=; fi
python3 "$ROOT/tools/ast/gen_corpus.py" "$OUT" "$ROOT/crates/propertee-core/tests/fixtures" $GEN_FLAGS

find "$ROOT/crates/propertee-core/tests/fixtures" -name '*.tee' | sort > "$OUT/fixtures.list"
find "$CORPUS_ROOT" -name '*.tee' -not -path '*/node_modules/*' -not -path '*/target/*' \
    -not -path '*/build/*' -not -path '*/.git/*' 2>/dev/null | sort > "$OUT/tree.list"

export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target}
(cd "$ROOT" && cargo test --locked --release -q -p propertee-core --test parser_dump_tool --no-run >/dev/null 2>&1)

java_dump() { # part, args...
    part=$1; shift
    if [ "$CHECKS" = 1 ]; then set -- --checks "$CHECKS_HIDDEN" "$CHECKS_IGNORED" "$@"; fi
    if [ "$TRACE" = 1 ]; then set -- --trace "$@"; fi
    "$JAVA_HOME/bin/java" -Xss512m -cp "$JAR:$OUT/classes" AstDump "$@" > "$OUT/$part.java"
}

if [ "$CHECKS" = 1 ]; then RUST_CHECKS="PARSER_DUMP_CHECKS=$CHECKS_HIDDEN;$CHECKS_IGNORED"; else RUST_CHECKS=PARSER_DUMP_NO_CHECKS=1; fi
rust_dump() { # part, list-or-bundle var, path
    (cd "$ROOT" && env "$2=$3" "$RUST_CHECKS" PARSER_DUMP_OUT="$OUT/$1.rust" PARSER_DUMP_TRACE="$TRACE" \
        cargo test --locked --release -q -p propertee-core --test parser_dump_tool -- --ignored >/dev/null)
}

status=0
check() { # part
    n=$(grep -ac '^== ' "$OUT/$1.java" || true)
    if cmp -s "$OUT/$1.java" "$OUT/$1.rust"; then
        parsed=$(grep -ac '^tree ' "$OUT/$1.java" || true)
        if [ "$CHECKS" = 1 ]; then
            own=$(grep -ac '^load [0-9]' "$OUT/$1.java" || true)
            gated=$(grep -ac '^gate [0-9]' "$OUT/$1.java" || true)
            echo "$1: $n inputs identical ($parsed parse; refused at load: $own by the checks, $gated with the restrictions)"
        else
            echo "$1: $n inputs identical ($parsed parse)"
        fi
    else
        diff "$OUT/$1.java" "$OUT/$1.rust" > "$OUT/$1.diff" || true
        echo "$1: $n inputs, DIFFERENCES ($(grep -c '^<' "$OUT/$1.diff") lines) -> $OUT/$1.diff"
        status=1
    fi
}

for part in fixtures tree; do
    java_dump "$part" "@$OUT/$part.list"
    rust_dump "$part" PARSER_DUMP_LIST "$OUT/$part.list"
    check "$part"
done
PARTS="tricky truncate delete insert replace crlf fuzz charfuzz"
if [ "$EXTENDED" = 1 ]; then PARTS="$PARTS soup multiedit presoup unicode exh3 exh4 deep"; fi
for part in $PARTS; do
    java_dump "$part" --bundle "$OUT/$part.bundle"
    rust_dump "$part" PARSER_DUMP_BUNDLE "$OUT/$part.bundle"
    check "$part"
done
exit $status
