#!/bin/sh
# Differential runner: the reference jar (propertee2-java) against the Rust propertee2 binary.
#
#   tools/diff-run.sh [-j "JAR_CMD"] [-b BIN] [-n JAR_RUNS] [-t TIMEOUT] [-o RESULTS_DIR] PATH...
#
# Each PATH is a .tee file or a directory, searched recursively for *.tee. Every script runs with
# its own directory as the working directory and stdin from /dev/null, JAR_RUNS times (default 3)
# through the jar and once through the binary; stdout, stderr and the exit code are compared byte
# for byte. Each script gets one class:
#
#   SAME                   the jar runs and the binary agree
#   DIFF                   the jar runs agree with each other and the binary differs
#   JAVA-NONDETERMINISTIC  the jar runs disagree with each other (timing, RANDOM, the clock, ...),
#                          so the binary is not judged; the line says which jar run it matched
#   TIMEOUT                a run took longer than TIMEOUT seconds (default 60); a timed-out jar
#                          run ends that script's jar runs (the binary still runs once)
#
# The outputs of every case that is not SAME are kept under RESULTS_DIR (default
# <repo>/.scratch/diff-run), in a new run-<timestamp>-<pid> directory per invocation: one
# directory per case with jar<k>.{out,err,code}, bin.{out,err,code}, stdout.diff and stderr.diff
# (jar run 1 against the binary) and the script's path. Nothing is ever deleted there.
#
# Defaults (environment overrides in brackets):
#   JAR_CMD  /opt/homebrew/opt/openjdk@25/bin/java -jar <repo>/../propertee2-java/dist/propertee2.jar
#            [PROPERTEE_JAR_CMD]. The text is evaluated by the shell: quote paths that contain
#            spaces, and use absolute paths (the command runs in each script's directory).
#   BIN      <repo>/target/release/propertee2, or $CARGO_TARGET_DIR/release/propertee2 when that
#            is set [PROPERTEE2_BIN]
#
# Runs are time-limited with timeout(1) (GNU coreutils; gtimeout on macOS with Homebrew
# coreutils), else with a perl fallback, else not at all (with a warning).
#
# Exit status: 0 no DIFF, 1 at least one DIFF, 2 usage or setup error.
#
# Every script runs JAR_RUNS + 1 times: do not point the tool at scripts with side effects
# (writing files, SHELL commands, HTTP requests) unless that is intended.

usage() {
    cat >&2 <<'EOF'
usage: tools/diff-run.sh [-j "JAR_CMD"] [-b BIN] [-n JAR_RUNS] [-t TIMEOUT] [-o RESULTS_DIR] PATH...

  PATH            a .tee file, or a directory searched recursively for *.tee
  -j JAR_CMD      the reference command, evaluated by the shell (default: the JDK 25 java
                  -jar ../propertee2-java/dist/propertee2.jar; env PROPERTEE_JAR_CMD)
  -b BIN          the Rust binary (default: target/release/propertee2; env PROPERTEE2_BIN)
  -n JAR_RUNS     jar runs per script, to detect nondeterministic scripts (default 3)
  -t TIMEOUT      seconds per run (default 60)
  -o RESULTS_DIR  where the outputs of the cases that are not SAME are kept
                  (default .scratch/diff-run in the repository)
EOF
    exit 2
}

die() {
    printf 'diff-run: %s\n' "$1" >&2
    exit 2
}

# Single-quote a string for `eval`.
quote() {
    printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

# An absolute path for a path given relative to the starting directory (a bare command name,
# looked up in PATH, stays as it is).
absolute() {
    case $1 in
        /*) printf '%s' "$1" ;;
        */*) printf '%s/%s' "$start_dir" "$1" ;;
        *) printf '%s' "$1" ;;
    esac
}

start_dir=$(pwd)
repo=$(cd "$(dirname "$0")/.." && pwd) || die "cannot find the repository"
parent=$(cd "$repo/.." && pwd)

jar_cmd=${PROPERTEE_JAR_CMD:-"$(quote /opt/homebrew/opt/openjdk@25/bin/java) -jar $(quote "$parent/propertee2-java/dist/propertee2.jar")"}
if [ -n "${PROPERTEE2_BIN:-}" ]; then
    bin=$PROPERTEE2_BIN
elif [ -n "${CARGO_TARGET_DIR:-}" ]; then
    bin=$CARGO_TARGET_DIR/release/propertee2
else
    bin=$repo/target/release/propertee2
fi
jar_runs=3
limit=60
results_base=$repo/.scratch/diff-run

while getopts j:b:n:t:o:h opt; do
    case $opt in
        j) jar_cmd=$OPTARG ;;
        b) bin=$OPTARG ;;
        n) jar_runs=$OPTARG ;;
        t) limit=$OPTARG ;;
        o) results_base=$OPTARG ;;
        *) usage ;;
    esac
done
shift $((OPTIND - 1))
[ $# -gt 0 ] || usage

case $jar_runs in '' | *[!0-9]*) die "-n needs a positive whole number, got '$jar_runs'" ;; esac
case $limit in '' | *[!0-9]*) die "-t needs a positive whole number of seconds, got '$limit'" ;; esac
[ "$jar_runs" -ge 1 ] || die "-n needs at least 1"
[ "$limit" -ge 1 ] || die "-t needs at least 1 second"
bin=$(absolute "$bin")
results_base=$(absolute "$results_base")

# ---- time limit ------------------------------------------------------------------------------

if command -v timeout >/dev/null 2>&1; then
    limiter=timeout
elif command -v gtimeout >/dev/null 2>&1; then
    limiter=gtimeout
elif command -v perl >/dev/null 2>&1; then
    limiter=perl
else
    limiter=none
    printf 'diff-run: neither timeout(1) nor perl was found: runs are not time-limited\n' >&2
fi

# Run "$@" for at most $limit seconds; exit status 124 when the limit was hit (as timeout(1)).
limited() {
    case $limiter in
        timeout | gtimeout)
            "$limiter" -k 5 "$limit" "$@"
            ;;
        perl)
            perl -MPOSIX=:sys_wait_h -e '
                my $limit = shift @ARGV;
                my $pid = fork;
                defined $pid or die "diff-run: fork: $!\n";
                if ($pid == 0) { exec { $ARGV[0] } @ARGV; print STDERR "diff-run: cannot run $ARGV[0]: $!\n"; exit 127 }
                my $timed_out = 0;
                local $SIG{ALRM} = sub {
                    $timed_out = 1;
                    kill "TERM", $pid;
                    for (1 .. 50) { exit 124 if waitpid($pid, WNOHANG) > 0; select undef, undef, undef, 0.1 }
                    kill "KILL", $pid;
                    waitpid $pid, 0;
                    exit 124;
                };
                alarm $limit;
                waitpid $pid, 0;
                alarm 0;
                exit($? & 127 ? 128 + ($? & 127) : $? >> 8);
            ' "$limit" "$@"
            ;;
        *)
            "$@"
            ;;
    esac
}

timed_out() {
    case $1 in
        124) return 0 ;;
        137) [ "$limiter" = timeout ] || [ "$limiter" = gtimeout ] ;;
        *) return 1 ;;
    esac
}

# ---- runs ------------------------------------------------------------------------------------

# run_jar PREFIX DIR NAME / run_bin PREFIX DIR NAME: PREFIX.out, PREFIX.err, PREFIX.code
run_jar() {
    (
        cd "$2" || exit 125
        eval "set -- $jar_cmd \"\$3\""
        limited "$@"
    ) </dev/null >"$1.out" 2>"$1.err"
    echo $? >"$1.code"
}

run_bin() {
    (
        cd "$2" || exit 125
        limited "$bin" "$3"
    ) </dev/null >"$1.out" 2>"$1.err"
    echo $? >"$1.code"
}

same_run() {
    cmp -s "$1.out" "$2.out" && cmp -s "$1.err" "$2.err" && cmp -s "$1.code" "$2.code"
}

# ---- setup -----------------------------------------------------------------------------------

work=$(mktemp -d "${TMPDIR:-/tmp}/diff-run.XXXXXX") || die "cannot create a temporary directory"
trap 'rm -rf "$work"' EXIT
trap 'rm -rf "$work"; exit 130' INT
trap 'rm -rf "$work"; exit 143' TERM

list=$work/scripts
: >"$list"
for p in "$@"; do
    if [ -d "$p" ]; then
        find "$p" -type f -name '*.tee' | LC_ALL=C sort >>"$list"
    elif [ -f "$p" ]; then
        printf '%s\n' "$p" >>"$list"
    else
        die "no such file or directory: $p"
    fi
done
total=$(wc -l <"$list" | tr -d ' ')
[ "$total" -gt 0 ] || die "no .tee scripts found"

jar_version=$( (eval "set -- $jar_cmd"; "$@" -v) 2>&1 </dev/null) ||
    die "the jar command does not run ($jar_cmd -v): $jar_version"
[ -x "$bin" ] || command -v "$bin" >/dev/null 2>&1 || die "no binary at $bin (build it: cargo build --release -p propertee-cli, or pass -b)"
bin_version=$("$bin" -v 2>&1 </dev/null) || die "the binary does not run ($bin -v): $bin_version"

printf 'diff-run: jar %s  [%s]\n' "$jar_cmd" "$jar_version"
printf 'diff-run: bin %s  [%s]\n' "$bin" "$bin_version"
printf 'diff-run: %s script(s), %s jar run(s) + 1 binary run each, %ss limit (%s)\n' \
    "$total" "$jar_runs" "$limit" "$limiter"

results=
keep() {
    # keep CASE_DIR_NAME SCRIPT: copy the outputs of the current case
    if [ -z "$results" ]; then
        results=$results_base/run-$(date +%Y%m%d-%H%M%S)-$$
        mkdir -p "$results" || die "cannot create $results"
    fi
    dest=$results/$1
    mkdir -p "$dest" || die "cannot create $dest"
    cp "$work"/case/* "$dest"/
    printf '%s\n' "$2" >"$dest/script.path"
    (
        cd "$dest" || exit 1
        diff -u jar1.out bin.out >stdout.diff
        diff -u jar1.err bin.err >stderr.diff
    )
}

n_same=0
n_diff=0
n_nondet=0
n_timeout=0
index=0

while IFS= read -r script; do
    index=$((index + 1))
    dir=$(dirname "$script")
    name=./$(basename "$script")
    rm -rf "$work/case"
    mkdir "$work/case"
    c=$work/case

    # the jar runs (a timed-out run ends them: the next ones would time out too), then the binary
    timeouts=
    made=0
    while [ "$made" -lt "$jar_runs" ]; do
        made=$((made + 1))
        run_jar "$c/jar$made" "$dir" "$name"
        if timed_out "$(cat "$c/jar$made.code")"; then
            timeouts="jar run $made"
            break
        fi
    done
    run_bin "$c/bin" "$dir" "$name"
    if timed_out "$(cat "$c/bin.code")"; then
        timeouts="${timeouts:+$timeouts, }binary"
    fi

    class=SAME
    detail=
    if [ -n "$timeouts" ]; then
        class=TIMEOUT
        detail=" ($timeouts)"
    else
        k=2
        while [ "$k" -le "$made" ]; do
            same_run "$c/jar1" "$c/jar$k" || class=JAVA-NONDETERMINISTIC
            k=$((k + 1))
        done
        if [ "$class" = JAVA-NONDETERMINISTIC ]; then
            matched=
            k=1
            while [ "$k" -le "$made" ]; do
                if [ -z "$matched" ] && same_run "$c/jar$k" "$c/bin"; then matched=$k; fi
                k=$((k + 1))
            done
            if [ -n "$matched" ]; then detail=" (binary matches jar run $matched)"; else detail=" (binary matches no jar run)"; fi
        elif ! same_run "$c/jar1" "$c/bin"; then
            class=DIFF
            what=
            cmp -s "$c/jar1.out" "$c/bin.out" || what="$what stdout"
            cmp -s "$c/jar1.err" "$c/bin.err" || what="$what stderr"
            cmp -s "$c/jar1.code" "$c/bin.code" || what="$what exit($(cat "$c/jar1.code")->$(cat "$c/bin.code"))"
            detail=" ($(echo $what | sed 's/ /, /g'))"
        fi
    fi

    case $class in
        SAME) n_same=$((n_same + 1)) ;;
        DIFF) n_diff=$((n_diff + 1)) ;;
        JAVA-NONDETERMINISTIC) n_nondet=$((n_nondet + 1)) ;;
        TIMEOUT) n_timeout=$((n_timeout + 1)) ;;
    esac
    printf '%-21s %s%s\n' "$class" "$script" "$detail"
    if [ "$class" != SAME ]; then
        base=$(printf '%s' "$(basename "$script" .tee)" | tr -c 'A-Za-z0-9._-' '_')
        keep "$(printf '%04d' "$index")-$base" "$(cd "$dir" && pwd)/$(basename "$script")"
    fi
done <"$list"

printf 'diff-run: %s script(s): SAME %s, DIFF %s, JAVA-NONDETERMINISTIC %s, TIMEOUT %s\n' \
    "$total" "$n_same" "$n_diff" "$n_nondet" "$n_timeout"
if [ -n "$results" ]; then
    printf 'diff-run: outputs of the cases that are not SAME: %s\n' "$results"
fi
[ "$n_diff" -eq 0 ]
