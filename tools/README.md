# tools

Development tools that compare this runtime with the reference Java runtime
(`propertee2-java` 0.50.0, `../propertee2-java/dist/propertee2.jar`). Neither is needed to build
or use `propertee2`.

| Tool | What it compares |
|---|---|
| [`ast/`](ast/README.md) | the parser: trees, positions and first syntax errors against the jar's ANTLR parser, over the fixtures, every `.tee` file found and generated corpora |
| `diff-run.sh` | whole runs: stdout, stderr and exit code of the jar and of the `propertee2` binary for any set of `.tee` scripts |

[`third-party-notices.py`](#third-party-noticespy) is the one release tool here: it writes the license
notices that the build scripts ship. [`encodings/GenTables.java`](#encodingsgentablesjava) writes the
file-encoding tables of the core from the JDK.

## diff-run.sh

```sh
cargo build --release -p propertee-cli
tools/diff-run.sh crates/propertee-core/tests/fixtures
tools/diff-run.sh -n 5 -t 120 path/to/scripts one-more.tee
PROPERTEE_JAR_CMD='java -jar "/opt/pt/propertee2.jar"' tools/diff-run.sh -b dist/propertee2-linux-x86_64 scripts/
```

```
tools/diff-run.sh [-j "JAR_CMD"] [-b BIN] [-n JAR_RUNS] [-t TIMEOUT] [-o RESULTS_DIR] PATH...
```

- Each `PATH` is a `.tee` file or a directory searched recursively for `*.tee`. Every script runs
  with its own directory as the working directory and stdin from `/dev/null`: `JAR_RUNS` times
  (default 3) through the jar, then once through the binary.
- Classes: `SAME`; `DIFF` (the jar runs agree with each other, the binary differs — the line says
  which of stdout, stderr and the exit code); `JAVA-NONDETERMINISTIC` (the jar runs disagree, so
  the binary is not judged — the line says which jar run it matched, if any); `TIMEOUT` (a run took
  longer than `TIMEOUT` seconds, default 60). A summary line follows.
- The outputs of every case that is not `SAME` are kept in a new
  `RESULTS_DIR/run-<timestamp>-<pid>/` directory (default `RESULTS_DIR` is `.scratch/diff-run` in
  the repository), one subdirectory per case: `jar<k>.out`, `jar<k>.err`, `jar<k>.code`,
  `bin.out`, `bin.err`, `bin.code`, `stdout.diff` and `stderr.diff` (jar run 1 against the
  binary) and `script.path`. Nothing is ever deleted there.
- Exit status: 0 when nothing is `DIFF`, 1 otherwise, 2 for a usage or setup error (a missing
  binary or a jar command that does not run is reported before anything runs).
- `JAR_CMD` (`-j` or `PROPERTEE_JAR_CMD`) is evaluated by the shell, so quote paths that contain
  spaces; use absolute paths, since commands run in each script's directory. The default is
  `/opt/homebrew/opt/openjdk@25/bin/java -jar <repo>/../propertee2-java/dist/propertee2.jar`.
- `BIN` (`-b` or `PROPERTEE2_BIN`) defaults to `target/release/propertee2`, or
  `$CARGO_TARGET_DIR/release/propertee2` when `CARGO_TARGET_DIR` is set.
- Runs are limited with `timeout(1)` (GNU coreutils), `gtimeout` (Homebrew coreutils on macOS) or,
  when neither exists, a perl fallback; without perl the runs are not limited (with a warning).
- POSIX `sh`: runs under macOS `/bin/sh` and Debian's `dash`.

Every script runs several times, so do not point the tool at scripts with side effects (writing
files, `SHELL` commands, HTTP requests to real services) unless that is intended. The conformance
fixtures are safe: run through the CLI, without the harness's injected `testDir`, the file fixtures
stop at their first file access.

Known reasons for `DIFF` are the differences listed in
[`docs/conformance-tests.md`](../docs/conformance-tests.md#rust-차이) — for example half of an
emoji used as an object key (R-VAL-5), lookahead in `MATCHES` (R-BI-1), or a 450-term `+` chain
(R-VAL-3). The 177 `.tee` files
under `crates/propertee-core/tests/fixtures` (the 175 fixtures and the two modules) hold none of
them: every one is expected to be `SAME`.

The exit code is part of the comparison, and since the reference's 0.46.0 (spec v0.37.0) it tells
a run that completed (0) from one that failed or was refused (1): a script that ends in a runtime
error is `SAME` only when both runtimes print the same report and both exit 1.

## encodings/GenTables.java

```sh
java tools/encodings/GenTables.java > crates/propertee-core/src/value/encoding/tables.rs
```

Writes the tables of the file encodings that the core does not compute (spec v0.43.0,
`value::encoding`): KS X 1001 as EUC-KR reads it, and windows-1252's characters for 0x80–0x9F. Run
it with the JDK `propertee2-java` runs on (25): the tables are that JDK's. Before writing it checks,
against the JDK, everything the Rust code computes instead — US-ASCII and ISO-8859-1, CP949 (the JDK's
`x-windows-949`, which Java takes for `CP949`) as EUC-KR without 0xA2E8 plus the 8,822 Hangul syllables
EUC-KR lacks on the lead bytes 0x81–0xC6 and the user-defined rows 0xC9 and 0xFE, every encoder the
inverse of its decoder — and stops on any difference. It also writes a checksum per encoding of every
one- and two-byte input decoded and every BMP character encoded by the JDK, which a unit test of
`value::encoding` computes again from the Rust code. Generated on 2026-12-17 with OpenJDK 25.0.4.1.

## third-party-notices.py

```sh
python3 tools/third-party-notices.py            # rewrites THIRD-PARTY-NOTICES
python3 tools/third-party-notices.py --check    # exit 1 when THIRD-PARTY-NOTICES is out of date
```

`THIRD-PARTY-NOTICES` holds the license notices of the third-party code in the build outputs;
`build-linux.sh` and `build-wasm.sh` copy it into `dist/` and `dist/wasm/`. The tool assembles it
from local files only: `LICENSE`, every license file of the crates `Cargo.lock` pins (where cargo
keeps them; `cargo fetch` first on a machine that has not built yet), and the Rust toolchain's
`share/doc/rust/` (`rustc --print sysroot`, or `--sysroot`): the standard library's notice
`COPYRIGHT-library.html` with the license texts it names, the notices of the crates whose rlibs
the standard library has for the outputs' targets (from `COPYRIGHT-library.html`, else
`COPYRIGHT.html`), libm's notice for the math routines of `compiler_builtins`, and the LLVM entry
for the static musl binaries' libunwind. The standard libraries of both musl targets
(`x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`) and of `wasm32-unknown-unknown` must be
installed (`rustup target add`). The toolchain does not ship musl's `COPYRIGHT`:
`--musl-copyright FILE` adds it (the musl release is the one the toolchain's `libc.a` reports);
without it the musl section says that the file is missing. The tool writes only the root file, so
run it before `build-linux.sh`, or run the script again afterwards (it copies the file into
`dist/`). Run the tool again when `Cargo.lock`, the version or the toolchain changes; the result names the
toolchain release and the targets it read.
