# propertee-rust

[한국어](README.ko.md)

`propertee-rust` is a Rust runtime for the [ProperTee](https://github.com/flatide/ProperTee)
scripting language: a port of [`propertee2-java`](https://github.com/flatide/propertee2-java)
Release 0.63.0 (HEAD `348f7c7`), implementing the language specification **v0.48.0** (the
specification is [`LANGUAGE.md`](https://github.com/flatide/ProperTee/blob/main/LANGUAGE.md) in the ProperTee repository; this repository keeps no
copy of it). Values (including which
containers are shared and where they are copied), error messages, error positions and output
formatting are byte-for-byte those of the Java runtime; the few deliberate differences are listed
in [`docs/conformance-tests.md`](docs/conformance-tests.md#rust-차이).

It ships three things built from one core crate:

- **`propertee2`** — a single native binary (no JDK) with the Java CLI's options, exit codes,
  REPL, debugger console and DAP server, so the VS Code extension can use it in place of the jar.
- **`propertee-core`** — the runtime as a library, embedded by path dependency (`floe/rust`;
  [`docs/embedding.md`](docs/embedding.md)).
- **`propertee.wasm`** + **`propertee.js`** — the same core for `wasm32-unknown-unknown` with a
  dependency-free JavaScript glue (browsers and Node), and the playground page that uses them
  (online at https://flatide.github.io/propertee2-rust/).

The execution model is the Java runtime's single baton with deterministic round-robin, but the
logical threads are compiler-generated async state machines driven by a single-threaded executor
instead of virtual threads, so native and wasm builds run the same code. The parser is
hand-written and replays the ANTLR parser's decisions from the grammar's ATN. The original porting
plan is kept as a historical document: [`docs/PORTING_PLAN.ko.md`](docs/PORTING_PLAN.ko.md)
(Korean; the code and [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md) supersede it).

## Status

**Since 0.13.0 (unreleased, on `main`):** this tree follows propertee2-java Release 0.63.0 and
specification v0.48.0. **Behavior change:** a loop goes over a copy of its collection, taken when it
starts, so nothing its body does to the collection — not even inside an element still to come —
shows in the loop variable; the variable itself is changed at once and keeps the change. A thread's
value in the result of a `multi` block is a copy of its own as well ([`CHANGELOG.md`](CHANGELOG.md)).
The loop's copy is made element by element, as the loop gets there, wherever a script cannot tell:
a loop over 2,000 objects that ends at the third costs three copies, not 2,000.
Checked on 2026-12-27 against the 0.63.0 jar: 198/198 fixtures natively and on wasm32, all 204
scripts through the CLI, the 313 CLI, REPL, debugger, `--check`, `--show-result` and DAP scenarios,
the 131 recorded corpora, the parser references, 1,748 tests, and 11,400 random programs whose
loops change what they go over, about 207,000 snippets in sessions: the same output and errors but
for five programs, four where the jar dies of a stack overflow and one whose two threads print while
they read files. The list below is 0.13.0's.

Version **0.13.0** (2026-12-24) follows propertee2-java Release 0.62.0 (specification v0.46.0 to
v0.47.0), in which a module can import other modules, to any depth. Each source has its own
aliases; a run has one instance of each module and version, whoever imports it, so what the script
sets with `config::init(…)` is seen by every module that imports `config`; a circular import is
refused before the first statement (`Circular import: report -> util.config -> report`). Every
script that ran before runs the same ([`CHANGELOG.md`](CHANGELOG.md)). A host's module resolver is
now asked for the imports of the modules too, once for each module and version requested. The
debugger server and the language server follow imports through modules as well. Measured on macOS
arm64 against the 0.62.0 jar on OpenJDK 25.0.4.1 (Homebrew), on 2026-12-24:

- **Conformance:** 194/194 fixtures byte-exact natively (the 198 tests of `tests/conformance.rs`,
  5 repetitions, on one thread) and on wasm32 (388/388 checks in 1,940 runs, real and virtual
  clock); through the CLI the release binary prints what the jar prints for all 200 scripts
  (`tools/diff-run.sh`), and so does the macOS binary in `dist/`.
- **Imports:** 12,291 snippets over 4,100 random module graphs — shared modules, versions, circles,
  broken and missing modules, sources edited between the snippets of a session — checked, run, and
  evaluated in a session give the jar's output and errors, and ask the resolver what the jar asks.
- **Parser and load-time checks:** the grammar is the one of 0.5.0, in Java as here; the parser
  references (the dumps of the 200 fixture scripts and the adversarial set) are the 0.62.0 jar's
  ([`tools/ast/`](tools/ast/README.md)).
- **Tests:** 1,733 tests pass in the workspace, 25 of them doctests (4 more are ignored): the
  language server's among them, run over the built binary, and one that runs each built-in example
  of the form `CALL → VALUE` (57) through the engine; the CLI, REPL, debugger-console, `--check`,
  `--show-result` and DAP scenarios (313) also pass against the jar, whose usage text is given the
  `--lsp` lines first.
- **The language server:** over the 892 `.tee` files of the neighboring repositories, cut at
  random points as typing leaves them, the macOS binary in `dist/` answers 408,320 requests on
  12,326 document versions, and its errors are `--check`'s on every file but four, the copies of
  `shop/invoice.tee`: it is a module, whose imports the server looks up from the directory above,
  as `--check --module-root` does.
- **Footprint** (release build, compared with `java -jar propertee2.jar` on JDK 25):
  `PRINT("hello")` through the CLI takes 3.4–3.7 ms against 83–114 ms (medians of 40 and 20 runs,
  five sets on 2026-11-17 and 18 at a load average of about 5, measured on 0.2.0) with a peak RSS
  of 3.9 MB against 66 MB; the macOS binary is about 4.5 MB (3.8 MB stripped), the static musl
  builds about 5.5 MB (x86_64) and 5.1 MB (aarch64), as `build-linux.sh` builds them — the
  language server and the built-ins' references take about 0.4–0.5 MB of each; `propertee.wasm`
  is about 2.00 MB, 696 KB with `gzip -9` (the encoding tables take about 48 KB, 30 KB with gzip).

Release 0.12.0 (2026-12-22) followed propertee2-java Release 0.61.0 (specification v0.45.0 to
v0.46.0), in which `LIST_DIR` and `LIST_DIR_NAMES` take options —
`LIST_DIR(".", "*.png", {"type": "file", "hidden": true})` — for the types to list and for hidden
entries, and leave out an entry whose name starts with a dot unless `{"hidden": true}` asks for it.
It was checked against the 0.61.0 jar: 193/193 fixtures natively and on wasm32, all 195 scripts
through the CLI and the `dist/` macOS binary, 312 CLI, REPL, debugger, `--check`, `--show-result`
and DAP scenarios, 1,709 tests, 36,000 random calls of the two functions, and 400,040 requests to
the language server on 871 `.tee` files.

Release 0.11.1 (2026-12-19) added hover, go to definition and formatting to `propertee2 --lsp`
([Editors](#editors---lsp)), and the core's `builtin::docs::Brief`, the short references hover
shows. It was checked against the 0.60.0 jar: 192/192 fixtures natively and on wasm32, all 194
scripts through the CLI and the `dist/` macOS binary, 312 CLI, REPL, debugger, `--check`,
`--show-result` and DAP scenarios, 1,704 tests, and over 797,000 requests to the server on the 871
`.tee` files; its formatting gives the text of flatcode's own Format on those files and 26,130
variants of them, and of 29,785 identifiers its definitions are flatcode's own but for 72, where
the server knows more (an imported module's file, a binding flatcode does not find).

Release 0.11.0 (2026-12-18) added `propertee2 --lsp`, a Language Server Protocol server for
editors with diagnostics, semantic tokens, completion and signature help (R-CLI-11), and the
core's `parser::pieces`, `builtin::docs` and `parser::lint`. It was checked against the 0.60.0
jar: 192/192 fixtures natively and on wasm32, all 194 scripts through the CLI and the `dist/`
macOS binary, 312 CLI, REPL, debugger, `--check`, `--show-result` and DAP scenarios, 1,687 tests,
and the server's answers over 871 `.tee` files.

Release 0.10.1 (2026-12-18) was 0.10.0 with two changes for hosts: `propertee2 --dap` sends each
thread's `PROGRESS` as DAP progress events to a client that reports progress (R-DAP-6), and a
thread observer gets values of its own. It was checked against the 0.60.0 jar: 192/192 fixtures
natively and on wasm32, all 194 scripts through the CLI and the `dist/` macOS binary, 312 CLI,
REPL, debugger, `--check`, `--show-result` and DAP scenarios, and 1,653 tests.

Release 0.10.0 (2026-12-18) followed propertee2-java Release 0.60.0 (specification v0.44.0 to
v0.45.0): `PROGRESS(value)` keeps any value as the progress of the thread that calls it, a `multi`
block's monitor reads a worker's as `progress` in its thread information, and a host observes a
run's threads and their progress through `Engine::set_thread_observer`. It was checked against the
0.60.0 jar: 192/192 fixtures natively and on wasm32, all 194 scripts through the CLI and the
`dist/` macOS binary, 311 CLI, REPL, debugger, `--check`, `--show-result` and DAP scenarios, 1,651
tests, and 22 scripts written for `PROGRESS` through both command lines and, with fixture 198,
three ways through the REPL (69 cases).

Release 0.9.0 (2026-12-18) followed propertee2-java Release 0.59.0 (specification v0.43.0 to
v0.44.0): the file encodings are a closed list — the six encodings of 0.8.0, under the eleven names
of the spec's table only, in any ASCII letter case — so the JDK's other aliases 0.8.0 took (`l1`,
`euckr`, …) became `unsupported encoding`, and the difference R-HOST-14 recorded went away. It was
checked against the 0.59.0 jar: 191/191 fixtures natively and on wasm32, all 193 scripts through
the CLI and the `dist/` macOS binary, 311 CLI, REPL, debugger, `--check`, `--show-result` and DAP
scenarios, 1,641 tests, and 124,624 random decodings, encodings and names against the jar's
`TextEncoding`.

Release 0.8.0 (2026-12-17) followed propertee2-java from Release 0.56.0 to 0.58.0 (specification
v0.42.0 to v0.43.0): `READ_FILE`, `READ_LINES`, `FILE_LINES`, `WRITE_FILE`, `WRITE_LINES` and
`APPEND_FILE` take a file's encoding as their last argument — `READ_FILE(path, "EUC-KR")` — and
replace nothing on the way, and with 0.58.0 `--show-shell` works under `--dap`, `--show-result`
under `-i`, in the REPL and under `--dap`, and the REPL, its debugger and the DAP server show
values as JSON. It was checked against the 0.58.0 jar: 191/191 fixtures natively and on wasm32,
all 193 scripts through the CLI and the `dist/` macOS binary, 311 CLI, REPL, debugger, `--check`,
`--show-result` and DAP scenarios, 1,641 tests, every one- and two-byte input and every BMP
character of the five encoding tables against the JDK, 83,904 random decodings, encodings and
names against the 0.57.0 jar, 447 random scripts reading and writing files through both command
lines, and every fixture through the REPL three ways (573 cases).

Release 0.7.0 (2026-12-17) followed propertee2-java from Release 0.55.0 to 0.56.0 (specification
v0.41.0 to v0.42.0): `LIST_DIR` and `LIST_DIR_NAMES` take several name patterns in one, separated
by `,` or `;` — `LIST_DIR("/some", "*.txt, *.png")` — read by `host::NamePattern`, and on macOS
`LIST_DIR(d, "*")` leaves out names whose clusters have no one-character composed form, as the
0.56.0 jar does. It was the first release with a static binary for aarch64 Linux. It was checked
against the 0.56.0 jar: 190/190 fixtures natively and on wasm32, all 192 scripts through the CLI
and the `dist/` macOS binary, 258 CLI, REPL, `--check` and `--show-result` scenarios, 1,599 tests,
`NamePattern::split` on 200,003 random patterns and `LIST_DIR` on 6,015.

Release 0.6.1 (2026-12-12) followed propertee2-java from Release 0.53.0 to 0.55.0, with no
language change: Java 0.54.0 took `propertee2 --check` over from 0.6.0, and 0.55.0 added
`propertee2 --show-result`, which runs the script as usual and then prints its result as
`--result-only` would. It was checked against the 0.55.0 jar: 189/189 fixtures natively and on
wasm32, all 191 scripts through the CLI, 258 CLI, REPL, `--check` and `--show-result` scenarios,
1,588 tests, `--check` against the 0.54.0 jar on 2,653 scripts and `--show-result` in 32 command
lines (no difference but `-v` and R-CLI-9).

Release 0.6.0 (2026-12-05) followed propertee2-java from `634443f` (released since as 0.52.1) to
Release 0.53.0 (specification v0.40.0 to v0.41.0): `null` is the empty object `{}`, written the
way JSON writes it, so `null == {}`, `TYPE_OF(null)` is `"object"`, whatever works on `{}` works on
`null`, and `Value::Null`'s type name is `"object"` for a host. It also added `propertee2 --check`,
which Java took over in 0.54.0. It was checked against the 0.53.0 jar: 189/189 fixtures natively
and on wasm32, all 191 scripts through the CLI, 246 CLI and REPL scenarios, 1,579 tests, 700
generated programs about `null` and the 902 of the 0.5.0 check (no difference but a monitor-timing
race the jar shows too), an independent review, and `--check` against the run on 2,653 scripts.

Release 0.5.1 (2026-12-01) was 0.5.0 with a change propertee2-java made after Release 0.52.0
(`634443f`, released since as 0.52.1), a rule spec v0.40.0 states: the end of a thread's
function, and of its `onstop` block, is a stop point, so a thread that stops itself in its
`return` ends stopped, with its reason and its `onstop` block. It was checked against a jar built
from that commit: 185/185 fixtures natively and on wasm32, all 187 scripts through the CLI, 246
CLI and REPL scenarios, 1,556 tests and the 902 generated programs of the 0.5.0 check.

Release 0.5.0 (2026-12-01) followed propertee2-java from 0.51.0 to 0.52.0 (specification v0.39.0
to v0.40.0): `onerror` and `onstop` are one word each, with an optional name that receives the
error or the stop, and `STOP_THREAD` and `KILL_THREAD` take one key or an array of keys and a
reason. It was checked against the 0.52.0 jar: 184/184 fixtures natively and on wasm32, the trees
and load-time verdicts of 160,639 parser inputs, 902 generated programs (no difference), and an
independent review.

Release 0.4.0 followed propertee2-java from 0.50.0 to 0.51.0 (specification v0.38.0 to v0.39.0):
`STOP_THREAD`, `KILL_THREAD` and the `on stop` block end threads of a `multi` block, and a host
can stop one worker from outside the run. It was checked against the 0.51.0 jar: 183/183 fixtures
natively and on wasm32, 245 generated programs, ten edge-case scripts, real `SHELL` processes,
six REPL and debugger transcripts, and an independent review that found four things outside the
fixtures (three fixed, one documented).

Release 0.3.0 followed propertee2-java from 0.47.0 to 0.50.0 (specification v0.37.0 to v0.38.0):
`HAS_KEY(obj, key, ...)` follows several keys into nested data and `GET(obj, key, ...)` reads what
may not be there as a Result, the debugger console lists the source around the paused line with
`:list` (Java 0.49.0), and `--show-shell` shows what `SHELL` commands print while they run (Java
0.48.0). It was checked against the 0.50.0 jar: 175/175 fixtures natively and on wasm32, 8,000
generated programs making 177,106 `HAS_KEY` and `GET` calls, 710 REPL sessions with `:list` at
7,540 stops and `--show-shell` in 245 runs, and an independent review.

Release 0.2.0 followed propertee2-java from 0.35.0 to 0.47.0 (specification v0.26.0 to v0.37.0:
`on error` and `otherwise`, positions on every runtime error, integers up to
±9,007,199,254,740,991, finite decimals, rounding to digits, `FORMAT`/`PRINTF`/`TEXT`/`ALIGN_*`,
regular-expression match objects, `LIST_DIR` patterns, strict JSON, strings in UTF-16 code units,
call depth 64). It was validated against the 0.47.0 jar with 779,550 JSON texts through
`JSON_PARSE` and 2,118,565 through the JSON parser, 2,911,971 number cases, 381,869
regular-expression cases, 139,792 parser inputs, 19,997 `LIST_DIR` patterns through the listings
(about 27.8 million name decisions) and 410,168 against the JDK's matcher (45.5 million), 32,800
string cases, 1,566 CLI scripts and 766 REPL and
debugger-console sessions, and an independent review round of 5,261 cases; release 0.1.0 had been
validated the same way against the 0.35.0 jar ([`CHANGELOG.md`](CHANGELOG.md)).

Not yet checked by a person: the playground in Safari and Firefox, a real VS Code session against
the binary, the Linux binaries on a Linux host (the x86_64 and aarch64 musl builds are cross-built
on macOS; the gnu build needs a Linux build machine), and `--show-shell` and `:list` at `debug>` on
a real terminal (both were compared with the jar through pipes and a pseudo-terminal). The 0.2.0 playground was checked in Chrome 154 on macOS, but
by Claude, the agent that led that update, through browser automation — not by a person: every
sample, an `on error` handler and Stop inside it, columns counted from 1, the debugger, the help
in English and Korean, wide characters lining up, and the stack budgets on the main thread and in
a dedicated worker. The 0.3.0 playground changes only in its function reference and the
highlighter's list of built-ins (`HAS_KEY`, `GET`), and the 0.4.0 one in the same places
(`STOP_THREAD`, `KILL_THREAD`) and its keyword bar (`on stop`), checked by the Node page harness,
not in a browser. The 0.5.0 one changes its layout (the output under the editor, the function
panel down the right side), its keyword bar and colors (`onerror`, `onstop`), samples 24 and 26
and the `STOP_THREAD`/`KILL_THREAD` reference; Claude checked those in Chrome 154 on macOS through
browser automation (both samples run, the keywords colored, the reference in English and Korean,
no failed request), again not a person; the 0.5.1 one changes only in that reference's text, and
the 0.6.0 one only in the `TYPE_OF` and `JSON_PARSE` reference, both checked by the Node page
harness; the 0.6.1 page is the 0.6.0 one with the new engine, the 0.7.0 one changes only in the
`LIST_DIR` reference and its new sample, the 0.8.0 one keeps its files as bytes and gains the
encoding argument in its File I/O reference (English and Korean) and EUC-KR lines in sample 17,
the 0.9.0 one changes only in the `READ_FILE` reference (the eleven names), and the 0.10.0 one
gains the `PROGRESS` reference (English and Korean) and its highlighting, all checked by the Node
page harness too; the 0.10.1 and 0.11.0 pages are the 0.10.0 one with their engines, and the
0.11.1 one corrects the `FILE_EXISTS` reference and the Korean `LEN` one and carries the
built-ins' short references (`FN_BRIEF`, `FN_BRIEF_KO`, which `tools/builtin-docs.mjs` reads for
the core; the page does not show them), the 0.12.0 one changes in the `LIST_DIR` and
`LIST_DIR_NAMES` reference, in what the reference says of eleven functions' failures, and in
sample 17, and the 0.13.0 one in what it says of the failures of `READ_JSON_FILE`, `WRITE_FILE`,
`WRITE_LINES` and `APPEND_FILE` — with its engine a module of the virtual repository can import
another — all checked by the Node page harness. See
[`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md).

## Repository layout

| Path | Contents |
|---|---|
| `crates/propertee-core/` | the runtime library: `parser/`, `value/`, `builtin/`, `coop/` (executor), `interp/` (interpreter, `Engine`, sessions, debugger), `host/`, `module/`, `task/`; `tests/` with `conformance.rs` and the 198 fixtures in `tests/fixtures/` |
| `crates/propertee-cli/` | `propertee2`: script mode, REPL, debugger console, DAP server, language server (`lsp/`), file module resolver |
| `crates/propertee-wasm/` | the wasm engine (C ABI, no wasm-bindgen); [`ABI.md`](crates/propertee-wasm/ABI.md) is the contract with the glue |
| `web/` | `propertee.js` (the glue), `playground/index.html`, `test/*.mjs` (Node harnesses) |
| `dist/` | build outputs: `wasm/` (`propertee.wasm`, `propertee.js`, `.sha256`) from `build-wasm.sh`; `propertee2-*` binaries from `build-linux.sh` |
| `docs/` | `conformance-tests.md`, `embedding.md`, `m9-decisions.ko.md`, `PORTING_PLAN.ko.md` (historical) |
| `tools/` | `ast/` (parser diff against ANTLR), `diff-run.sh` (jar against binary), `third-party-notices.py` (writes `THIRD-PARTY-NOTICES`), `builtin-docs.mjs` (writes the core's built-in reference from the playground's panel) |
| `build-linux.sh`, `build-wasm.sh`, [`BUILD.md`](BUILD.md) | release builds: the binaries to carry into a closed network, the wasm engine (Korean) |

## Quick start

### Build

Rust 1.97 or newer (edition 2021). The only external crates are five pure-Rust ones (`regex`,
`regex-automata`, `regex-syntax`, `aho-corasick`, `memchr`) from crates.io, pinned in
`Cargo.lock`: the first build downloads them, and later builds work offline from cargo's cache.

```sh
cargo build --release --locked -p propertee-cli   # -> target/release/propertee2
```

That binary embeds local paths (the checkout's and cargo's registry cache's, in panic locations).
Build a binary to hand out with `sh build-linux.sh` instead: it remaps both, so its outputs in
`dist/` (`propertee2-macos-<arch>` on macOS, the Linux binaries) contain no local path.

A closed network gets the built binary, not the source: the Linux deployables (a glibc build made
on Linux, and fully static musl builds for x86_64 and aarch64 that cross-build on any build
machine, macOS included) and the wasm build are described in [`BUILD.md`](BUILD.md).

### Run a script

```sh
$ cat hello.tee
PRINT("hello", 1 + 2)
PRINT("args:", _ARGS)
$ propertee2 hello.tee a b
hello 3
args: [ 'a', 'b' ]
$ echo 'PRINT(::width * 2)' > props.tee
$ propertee2 -p '{"width": 50}' props.tee
100
```

`propertee2 [-p <json-object>] [--module-root <dir>] [--show-shell] [--show-result] [-i | --result-only | --check] [script.tee] [args...]`

| Option | Effect |
|---|---|
| `-p`, `--props <json>` | host-injected properties, a JSON object: `::name` and `_PROPS` in the script |
| `--result-only` | print only the script's result as one line of JSON (the top-level `return` value, else the final `result` global, else `{}`); `PRINT` output is discarded, stderr is kept; a runtime error goes to stderr with exit code 1, and after it the result printed is what the script's `onerror` handler returned |
| `--show-result` | run the script as usual — its output, the `Runtime error:` line and the exit code as without the option — then print the result `--result-only` prints as the last line of stdout (Java 0.55.0). A run a runtime error ends adds nothing, unless an `onerror` handler ran: then what it returned is added. A result JSON cannot hold is refused on stderr with exit code 1. Since Java 0.58.0 also under `-i`, in the REPL and under `--dap`: each script the session runs (the `-i` one, `:run`, `:debug`, the one a DAP client launches) is followed by that line — in the REPL in place of the script's echo; typed input is echoed as ever. Not with `--result-only` or `--check` |
| `--show-shell` | also write what `SHELL` commands print — their stdout and stderr, as the commands' bytes — to stderr while they run, in whole lines (the lines of commands running together in a `multi` block follow one another; a last line without a line break gets one). What `SHELL` returns and stdout are the same as without it, so `> out.txt` and `--result-only` keep working; a script that prints the value shows it twice on a terminal. Script mode, the REPL, and since Java 0.58.0 `--dap`, where it goes out as `output` events of category `stderr` |
| `--check` | check the script without running it (Java 0.54.0 has the same option, ported from here): parse it, apply the load-time rules, and resolve and check its imports — what a run does before its first statement — then stop. Nothing is printed and the exit code is 0 when the script would run; otherwise the error the run would stop with goes to stderr, in the run's words, with exit code 1, and stdout stays empty. Errors only running finds (an unknown function, a type error) are not reported. Not with `-i` or `--result-only` |
| `-i`, `--interactive` | run the script in a REPL session (its `debug` statements break), then stay in the REPL with its state |
| `--module-root <dir>` | root for `import` (default: the script's directory; the current directory in the REPL), for the script's imports and for those of the modules it imports (spec v0.47.0). `import util.file` loads the highest `<root>/util/file.<N>.tee`, else `file.tee`. A script that is a module itself, such as `util/report.tee`, needs the directory that holds `util` here to be run directly |
| `--dap` | Debug Adapter Protocol server on stdin/stdout; the script, its props and its arguments arrive in the `launch` request. `--show-shell` and `--show-result` on the same command line apply to that script (Java 0.58.0); the other options are not used. A client that reports progress (`supportsProgressReporting` in `initialize`) also gets each thread's `PROGRESS` as progress events (`progressStart`, `progressUpdate`, `progressEnd`; Rust only, R-DAP-6) |
| `--lsp` | Language Server Protocol server on stdin/stdout, for editors: diagnostics as a document changes, semantic tokens, completion, signature help, hover, go to definition and formatting (see [Editors](#editors---lsp)). This build's own: the jar has no such option (R-CLI-11). Takes `--module-root` (where the documents' imports resolve) and no other option or script |
| `-v`, `--version` | print `propertee2 0.13.0 (<build kind>)` (`macos`, `gnu` or `musl-static`) and exit |
| `-h`, `--help` | print the usage and exit |

Options must come before the script path; everything after it becomes `_ARGS`. Without a script,
`propertee2` starts the REPL. `SHELL` works out of the box (an in-process `/bin/sh -c` runner).

Exit codes, as in the Java CLI (since its 0.46.0, spec v0.37.0):

| Code | Meaning |
|---|---|
| 0 | the run completed (under `--check`: the script would run) |
| 1 | the run failed or was refused (under `--check`: it would be refused): a runtime error (also one the script's `onerror` handler followed), a load-time refusal, a syntax error, a file that cannot be read, a bad module root, a DAP or LSP stream failure, `--lsp` ended without `shutdown` |
| 2 | bad usage (the message and the usage text go to stderr), also a `-p` value that is not a JSON object or holds a number too large to represent |

A runtime error is reported as `Runtime error: Runtime Error at line L:C: <message>` on stdout (on
stderr under `--result-only`), the line and the column counted from 1; a built-in's error carries
the position of its call. When the script has an `onerror name do … end` handler, that line comes
first and the handler runs after it, the name (if given) holding the failure; the run still fails
(exit code 1). A script that breaks a load-time rule (an `onerror` that is not right after the
imports, an `onstop` that does not end a function, a
`break` or `continue` outside a loop of its function, a `return` whose value starts on the next
line) is refused before its first statement runs, with the same kind of line.

### REPL and debugger console

```sh
$ echo 'FIND("abcd", "c")' | propertee2
[3]
```

Globals and functions persist between inputs; an unclosed block continues on the next line
(`...>`), a blank line abandons it, and the value of a trailing bare expression is echoed as JSON
— `{"test":"hello"}`, `"hello"`, as a script writes it (Java 0.58.0; until then in `PRINT`'s
form, `{ "test": 'hello' }`); `{}` is not echoed. Commands: `:help`, `:load <file>` (load without running), `:run [file]`,
`:debug [file]` (pause at the first statement), `:list [file]`, `:b [line]` / `:bd [line]`
(breakpoints), `:exit` / `:quit` (or Ctrl-D). Prompts and the banner appear only when stdin and
stdout are terminals.

A `debug` statement or a breakpoint opens the `debug>` console in the paused scope. Bare input
is evaluated there (locals and globals can be read and assigned); `:c` continue, `:n` step over,
`:s` step into, `:r` step out, `:w` call stack and position, `:l` / `:list` the paused line with
the five lines before and after it (`>` marks it, `*` a breakpoint; `:list all` the whole source),
`:vars`, `:globals`, `:b`/`:bd`, `:q` abort the run (the REPL session keeps its state); values
are shown as JSON there too, and in the DAP server's variables and `evaluate` results. The source
`:list` shows is the one the paused statement is in — the script, an imported module, or the input
a function was typed in — as it was when it was read. `propertee2 -i script.tee` runs a script
with the debugger live, then stays in the REPL.

### VS Code

The ProperTee extension (`ProperTee/editors/vscode`, 0.6.1) starts `<command> <args…> <file>` for
Run and `<command> <args…> --dap` for Debug. Point it at the binary in the user or workspace
`settings.json`:

```jsonc
"propertee.runtime.command": "/absolute/path/to/propertee2",
"propertee.runtime.args": []
```

With `propertee2` on `PATH` the defaults (`"propertee2"`, `[]`) already select it. If the
settings point at the jar (`"java"` with `["-jar", "…/propertee2.jar"]`), replace the command and
reset the arguments to `[]`. A `launch.json` configuration can override both with `command` and
`commandArgs`; `program`, `props` (the `-p` properties) and `args` (`_ARGS`) work as with the jar.
`--show-shell` and `--show-result` go into `propertee.runtime.args` and then apply to Run and to
Debug alike (`["--show-shell", "--show-result"]`): the DAP server reads them from its command
line, as the jar does since 0.58.0. VS Code reports progress, so while it debugs a script it shows
the `PROGRESS` of each thread that gives one, titled with the thread's key (`main` for the main
thread), until the thread ends; the jar sends no such events.

### Editors (`--lsp`)

`propertee2 --lsp` is a Language Server Protocol server on stdin/stdout, this build's own (the jar
has none). An editor starts it once and keeps it for every open `.tee` document. It offers:

- **Diagnostics** (`textDocument/publishDiagnostics`, after each `didOpen`, `didChange` and
  `didSave`, with the document's `version`). Severity 1 (Error): what a run would be refused for,
  found as `--check` finds it — the first syntax error (its message without the
  `syntax error at L:C - ` prefix), else the first load-time violation or import failure; a
  module's own error goes on the `import` that leads to that module, its position in the message.
  Severity 2
  (Warning): every call of an ALL-CAPS function the runtime does not have, with the nearest known
  name — `unknown function 'PRNT' (did you mean 'PRINT'?)`, the playground's check. `source` is
  `propertee2`.
- **Semantic tokens** (`textDocument/semanticTokens/full`). Types: `keyword`, `string`, `number`,
  `comment`, `operator`, `function`, `parameter`, `variable`, `property`, `namespace`; modifiers:
  `declaration`, `defaultLibrary` (built-in functions, `_PROPS`, `_ARGS`), `readonly` (`_PROPS`,
  `_ARGS`), `static` (globals: top-level variables and `::name`). They are read from the
  document's tokens rather than its parse, so they stay the same while an edit leaves the
  document unparsable; a string or comment over several lines is one token per line.
- **Completion** (`textDocument/completion`, trigger character `:`): the keywords, the built-in
  functions (`detail` the signature, `documentation` what the playground's panel says — in Korean
  when the client's `locale`, or `initializationOptions.locale`, starts with `ko`, or when the
  client gives none and the environment's does: `LC_ALL`, else `LC_MESSAGES`, else `LANG`), the
  document's functions, its import aliases, and the variables in scope (in a function its
  parameters and locals; in top-level code the globals, `_PROPS` and `_ARGS`). After `::` the
  globals; after `alias::` the functions of the imported module; nothing in a comment or a
  string, after `.`, or where a name is being defined. The list is complete and unfiltered
  (`isIncomplete: false`): the client filters it by what is typed.
- **Signature help** (`textDocument/signatureHelp`, trigger characters `(` and `,`): the innermost
  call open at the cursor — a built-in (each form of one called in several ways: `RANDOM()`,
  `RANDOM(min, max)`), a function of the document, or `alias::name` of an imported module — and
  the argument the cursor is in. Parameters are offsets into the label when the client takes them
  (`labelOffsetSupport`), else strings.
- **Hover** (`textDocument/hover`) on a name: for a built-in function its short reference, written
  for a reader who knows what the function is for — its signature, each parameter, what it
  returns, when it fails (a runtime error; `.ok=false` where it returns a Result) and an example
  (`SUBSTRING("ProperTee", 1, 6) → "Proper"`); for a function of the document, or `alias::name` of an
  imported module, its parameters and the comment right above its definition (`//` lines or a
  `/* */` block, with no blank line between); for an import or its alias, the import and the
  module's file; for a variable or a parameter, whether it is a global, a local or a parameter
  and the line of its first binding (`Global variable total · line 2`); for `_PROPS` and `_ARGS`,
  what they hold. Plain text, one line after another, or Markdown (the signature in a `propertee`
  code block) for a client that lists `markdown` first in `hover.contentFormat`; in Korean as the
  reference is.
- **Go to definition** (`textDocument/definition`): a function's definitions (an imported
  module's function in the module's file), an alias's name in its `import`, the module's file from
  the names of an `import`, and a variable's or parameter's first binding in the scope it is read
  from, as the runtime reads it — the globals in top-level code and with `::`; a function's own
  parameters and locals; a `multi` setup's own locals, then those of the function it is in; a
  monitor body's own and the block's result variable. A function does not see the globals by a
  plain name, and a name it does not bind is read, when it runs, from the locals of the code that
  called it: such a name has no definition, nor have built-ins, `_PROPS` and `_ARGS`.
  `Location`s, or `LocationLink`s (the whole definition, and the name under the cursor) for a
  client with `definition.linkSupport`.
- **Formatting** (`textDocument/formatting`): the layout of flatcode's Format, as edits of the
  whitespace between tokens only — no token, comment or `;` changes, and no line is joined or
  split (a `return`'s value starts on its line). A line is indented one step (`tabSize` columns,
  or a tab when `insertSpaces` is false) for each block and bracket open around it, and one more
  after a line that ends with an operator or a word it goes on from; `end`, `else`, `elseif`,
  `monitor` and a closing bracket go back to their opening line's indentation. Tokens are one
  space apart, with none inside brackets, around `.` and `..`, after `$` and `::`, before `,` and
  `:`, between a name and its `(` or `::`, or after a unary `-`; a comment after code keeps its
  column when it can; at most one blank line in a row and none at the start; the document ends
  with one line break if it ended with any (always, with `insertFinalNewline`). A document the
  lexer stops in — a string or a block comment left open, a character no token starts with — gets
  `null`.

Documents are synchronized whole (`textDocumentSync.change` 1; incremental changes a client sends
anyway are applied too), and positions count UTF-16 code units, LSP's default. Imports resolve as
a run resolves them: from `--module-root <dir>`, else `initializationOptions.moduleRoot`, else the
document's directory — or, when the document's name and directories are ones an `import` can write,
the nearest directory above it that finds more of its imports: `util/report.tee` is a module that
imports `util.config` from the directory that holds `util` (spec v0.47.0), and running it directly
takes `--module-root`. Completion, signature help, hover and go to definition read a module open
in the editor as it is there, saved or not (diagnostics read files, as a run does). `shutdown`
then `exit` ends the server with exit code 0; `exit` without `shutdown`, or the end of its input,
with 1.

An editor's client starts `propertee2 --lsp` for ProperTee documents, sends
`didOpen`/`didChange` and reads the diagnostics, as for any language server; for highlighting it
also asks for `textDocument/semanticTokens/full` after each change (mapping the legend's types to
its colors), and for parameter hints `textDocument/signatureHelp` after `(` and `,`. flatcode (1.19
and later) does so for `.tee` documents when its runtime offers `--lsp`, and takes hover, go to
definition and Format from the server when the server offers them.

### Environment variables

| Variable | Read by | Meaning |
|---|---|---|
| `PROPERTEE_STACK_MB` | `propertee2` | stack of every interpreter thread, in MiB (default 64, minimum 4: a smaller value is raised to 4 with a warning; an invalid one is ignored with a warning). Function calls nest at most 64 deep whatever the stack; a smaller stack only makes a recursion whose every level sits in many nested blocks stop earlier, with the same `Function calls exceeded maximum depth (N). …` error naming the depth it reached |
| `TZ` | `propertee2`, `SystemClock` | the zone of `DATE`/`TIME` (else `/etc/localtime`, else UTC) |
| `CARGO_TARGET_DIR` | `build-linux.sh`, `build-wasm.sh`, `tools/diff-run.sh` | cargo's target directory (the build scripts also follow `CARGO_BUILD_TARGET_DIR` and `build.target-dir`) |
| `PROPERTEE_WASM_KEEP_NAMES=1` | `build-wasm.sh` | keep the wasm function-name section (readable trap stacks) |
| `PROPERTEE_CONFORMANCE_REPEAT` | `tests/conformance.rs` | run every fixture N times |
| `PROPERTEE_WASM`, `NODE` | `cargo test -p propertee-wasm` | the wasm file (default `dist/wasm/propertee.wasm`) and the Node binary for the Node harness |
| `PROPERTEE_WASM_HEAVY=1` | `web/test/engine-checks.mjs` | also run the 4 GiB out-of-memory check |
| `PROPERTEE_JAR_CMD`, `PROPERTEE2_BIN` | `tools/diff-run.sh` | the reference command and the binary |

Scripts read the process environment with `ENV(name)`.

## Values: shared containers, copies where Java copies

The specification describes pure value semantics ("All assignments produce a deep copy of the
right-hand side. Modifying a variable never affects any other variable"). The Java runtime is more
precise than that sentence (propertee-js and the first Java implementation share containers too):
an object or an array is a container with identity, a read (a variable, `::x`, a member or element,
a function's return value, a builtin that hands its argument back, such as `OK` or `UNWRAP`)
yields that live container, and a deep copy is made only at the copy points:

- every store: an assignment to a variable, a member or an element, parameters, the promotion of a
  property;
- the collection a loop goes over, when the loop starts (spec v0.48.0; where no one can tell, each
  element is copied when its turn comes instead);
- thread arguments (each copied as it is evaluated), the `multi` snapshot of the globals, a
  monitor's captured collection, a thread's value in the result;
- returns across a module boundary and from external functions, a debugger step's returns, and
  the builtins that copy (`PUSH`, `CONCAT`, `SLICE`, `VALUES`, `ENTRIES`, …);
- at a host boundary the value is materialized (a `FILE_LINES` array is read in full).

Between the copy points a change made to a container shows through everything that holds it:

```
a = [1, 2]
function m() do
    ::a.1 = 99
    return 0
end
PRINT(a, m())           // [ 99, 2 ] 0: the argument a is the live container
```

This runtime does exactly what the jar does (the aliasing scripts of `tests/alias/` are recorded
from it): where the specification's sentence and the jar disagree, it follows the jar. The
proposed wording for the specification is in [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md) (f). An assignment
still copies, as the specification says: after `b = a`, `b.1 = 5` leaves `a` unchanged. An
embedder sees the same rules ([`docs/embedding.md`](docs/embedding.md)): cloning a `Value` aliases
its containers, and `Value::deep_copy()` makes an independent copy.

## Embedding

```rust
use propertee_core::value::format;
use propertee_core::{Engine, EngineError, Obj, Value};

fn main() -> Result<(), EngineError> {
    let mut engine = Engine::new();
    engine
        .register_external("GET_BALANCE", |args| match args.first().and_then(Value::as_str) {
            Some("alice") => Ok(Value::Int(3000)),
            _ => Err("account not found".to_string()),
        })
        .expect("not an interpreter-dispatched name");
    engine.set_ignored_functions(["SHELL"]);

    let mut props = Obj::new();
    props.insert("width", Value::Int(100));
    let script = r#"
r = GET_BALANCE("alice")
PRINT("balance", r.value, "width", ::width)
return {"ok": r.ok}
"#;
    let outcome = engine.execute(
        script,
        &props,
        Box::new(|line| println!("{line}")),
        Box::new(|line| eprintln!("{line}")),
    )?;
    println!("result: {}", format::json(&outcome.result()?)?);
    Ok(())
}
```

It prints `balance 3000 width 100` and `result: {"ok":true}`. An external's value becomes
`Result.ok(value)` and its `Err(message)` becomes `Result.error(message)`. The core never writes
to stdout or stderr itself; output goes to the two sinks.

[`docs/embedding.md`](docs/embedding.md) covers the path dependency for `floe/rust` (also in a
workspace that vendors its crates), the features (`regex`, `shell`), the blocking and poll-driven
entry points, values and aliasing (container handles, `deep_copy`), host traits (platform, clock,
module resolver, task runner), the three kinds of external functions, aborting, sessions, the
debugger API and thread safety.

## WebAssembly and the playground

```sh
sh build-wasm.sh                       # -> dist/wasm/propertee.wasm, dist/wasm/propertee.js (+ .sha256)
python3 -m http.server 8000            # from the repository root
# open http://localhost:8000/web/playground/
```

The playground needs no build step of its own, only an HTTP server (`fetch` cannot read
`file://`). It finds the engine either next to `index.html` (deployed layout: copy
`dist/wasm/propertee.js` and `propertee.wasm` beside it) or in the repository layout above.
The online playground, https://flatide.github.io/propertee2-rust/, is the deployed layout:
`.github/workflows/pages.yml` publishes it from `main` whenever the page or `dist/wasm/` changes.
It checks the `.sha256` files and builds nothing, so a new engine is a new `dist/wasm/` committed.

The glue is one ES module for browsers and Node:

```js
import { load } from './propertee.js';
const pt = await load();            // ./propertee.wasm next to the glue; or a URL, path, bytes or Response
const run = pt.createRun('PRINT("hi", 1 + 2)', {}, { out: line => console.log(line) });
const outcome = await run.done;     // { ok: true, result, returnValue, hasExplicitReturn } or { ok: false, error, handler? }
```

A failed run whose script has an `onerror` handler carries `handler` beside `error`:
`{ kind: 'returned' | 'failed' | 'stopped', value, error? }` — what the handler returned (`{}`
unless it returned), and its own error when it failed. The engine wrote the original error to
`err` as `Runtime error: …` before the handler ran, so a host that shows a run's error itself
skips an outcome that has `handler`. Lines and columns in errors, validation findings and debugger
pauses count from 1 (ABI revision 2).

The engine has no file system, environment, network or processes of its own: every file, `ENV`,
HTTP, external-function and debugger operation is a request to the host object passed to
`createRun` (HTTP defaults to `fetch`, so `https` works in the browser subject to CORS). Each run
gets a fresh instance, so a trap ends only that run. Function calls nest at most 64 deep there too
(`cfg.maxCallDepth`). The interpreter recurses on the JavaScript engine's stack, so a stack budget
per poll (`cfg.stackBudget`, 256 KiB; in a browser worker, whose stack is smaller, the glue gives
runs 160 KiB by default — its `stackBudget: 'auto'` load option) ends a recursion whose levels are
nested too deeply with the same positioned depth error before that stack overflows (`x = f(n - 1)`
inside 10 nested `if` blocks still reaches 64, inside 64 it stops at 21; loops cost more per level:
`return 1 + f(n - 1)` inside 10 nested loops stops at 53). Objects inside
values reach the host
as plain JS objects by default, which list integer-like keys first; `load(source, { ordered: true })`
(the playground's mode) decodes them as Maps in the script's order, and the PT-JSON texts
(`outcome.resultJson`, an external's `argsJson`, a pause's `snapshotJson`) keep the order in both
modes. The ABI, the configuration keys and the host contract are specified in
[`crates/propertee-wasm/ABI.md`](crates/propertee-wasm/ABI.md); sizes and measurements are in
[`BUILD.md`](BUILD.md).

## Testing

```sh
cargo test --workspace                                                # every crate (1,748 tests, 4 ignored)
cargo test -p propertee-core --test conformance                       # the 198 fixtures: real and virtual clock, poll budgets 1-16
PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance
cargo test -p propertee-core --test conformance f066_sort             # one fixture
sh build-wasm.sh
node web/test/wasm-conformance.mjs --repeat 5 --clock both            # the fixtures through the glue in Node
node web/test/wasm-conformance.mjs --smoke                            # ABI, glue, playground and engine checks
node web/test/playground-samples.mjs                                  # the 26 playground samples against jar output
tools/diff-run.sh crates/propertee-core/tests/fixtures                # the jar against the binary
```

`cargo test -p propertee-wasm` runs the Node harness against `dist/wasm/propertee.wasm` when
`node` is available (it builds nothing itself). The other Node harnesses are listed in
[`BUILD.md`](BUILD.md).

`tools/diff-run.sh [-j "JAR_CMD"] [-b BIN] [-n JAR_RUNS] [-t TIMEOUT] [-o RESULTS_DIR] PATH...`
runs each `.tee` file (directories are searched recursively) in its own directory with stdin
from `/dev/null`: through the jar `JAR_RUNS` times (default 3) and through the binary once, then
compares stdout, stderr and the exit code. Each script is `SAME`, `DIFF`,
`JAVA-NONDETERMINISTIC` (the jar runs disagree with each other) or `TIMEOUT` (default 60 s per
run); the outputs of every case that is not `SAME` are kept under `.scratch/diff-run/`, and the
exit status is 1 when anything is `DIFF`. The default jar command is
`/opt/homebrew/opt/openjdk@25/bin/java -jar ../propertee2-java/dist/propertee2.jar` (relative to
this repository); set `PROPERTEE_JAR_CMD` or `-j` elsewhere. Every script runs several times, so
do not point it at scripts with side effects.

## Differences from propertee2-java

All 198 fixtures pass unchanged; the differences show outside them. The full list, with stable
ids, is in [`docs/conformance-tests.md`](docs/conformance-tests.md#rust-차이) (Korean). In brief:

- **Deep nesting where Java's stack runs out.** Function calls nest at most 64 deep in both
  runtimes, and the 65th call is the same positioned runtime error. Where every call level sits
  inside many nested blocks (from about 64, depending on the JIT and the load), the jar's stack
  overflows before 64 levels and the run dies with a `StackOverflowError`; natively this runtime
  still reaches 64. With a smaller stack (`PROPERTEE_STACK_MB`) or a limit a host raised, it ends
  the recursion with the same depth error, naming the depth reached, instead of overflowing
  (R-VAL-2).
- **Syntax nesting is limited** to 400 rule levels (at statement level 198 nested parentheses,
  132 nested blocks, a 398-term `+` chain): deeper input is a syntax error that Java still parses
  (R-VAL-3).
- **Regular expressions** use Java syntax on the `regex` crate: linear time, but lookaround,
  backreferences, atomic groups and possessive quantifiers are refused with
  `<FN>() unsupported regex pattern: …`, and a few rare constructs match differently (a `$` before
  more pattern, a repeated group that can match nothing, `\b` after combining marks, a match
  between the two halves of a surrogate pair; R-BI-1).
- **The default platform has no HTTPS**: `https://` gives
  `HTTP request failed: https is not supported by the default platform`; an embedder supplies its
  own `PlatformProvider`, and the wasm engine uses `fetch` (R-HOST-1).
- **The wasm engine reaches the outside only through host requests** (files, `ENV`, HTTP,
  externals, debugger), with `fetch`'s own limits on HTTP (R-WASM-1, R-WASM-2).
- **Where the jar crashes** with an uncaught JVM exception (a stack overflow, an invalid path, out
  of memory, a string longer than Java's longest of 2,147,483,647 UTF-16 code units (R-VAL-12), a
  sort comparator that breaks its contract, an infinite decimal literal rounded to digits or used
  as a range bound, …), this runtime reports an ordinary error or succeeds. In a
  `multi` worker the jar does not crash: since 0.47.0 it reports the failure as that worker's
  error, with other text than this runtime's, so such scripts differ there too (R-GEN-1).
- **A language server.** `propertee2 --lsp` (diagnostics, semantic tokens, completion, signature
  help, hover, go to definition and formatting for editors) is this build's own; the jar refuses
  it as `unknown option: --lsp`. Run
  against the jar, the CLI tests give its usage text the `--lsp` lines before comparing (R-CLI-11).
- **Performance, not output:** copying deep, narrow structures over and over costs a constant
  factor more than the jar (3.4–4.1 times on chains of tiny containers, measured on 0.1.0;
  R-VAL-11), and `multi` workers that interleave deep recursion pay for every hand-over in
  proportion to the call depth, which the limit of 64 keeps small (R-CONC-5).
- Smaller ones: an abort releases logical threads blocked in host work at once and kills running
  `SHELL` processes, the debugger's frozen world while evaluating, a value that contains itself
  (only reachable through a `FILE_LINES` array) is an error instead of a stack overflow, half of
  a surrogate pair as an object key or in an error message (it becomes `?` there; string values
  keep it as Java does — R-VAL-5), a few absurd `LIST_DIR` patterns, time zones, HTTP headers,
  `--version`, output that does not depend on the locale (UTF-8, case mapping, `:list` line
  numbers).

## Documents

- [`BUILD.md`](BUILD.md) — release builds for Linux servers (what to carry into a closed network) and wasm (Korean)
- [`docs/embedding.md`](docs/embedding.md) — embedding `propertee-core`
- [`docs/conformance-tests.md`](docs/conformance-tests.md) — the conformance suite and the Rust differences (Korean)
- [`crates/propertee-wasm/ABI.md`](crates/propertee-wasm/ABI.md) — the wasm ABI and the glue
- [ProperTee `LANGUAGE.md`](https://github.com/flatide/ProperTee/blob/main/LANGUAGE.md) — the language specification (this runtime implements v0.40.0)
- [`docs/PORTING_PLAN.ko.md`](docs/PORTING_PLAN.ko.md) — the original porting plan, historical (Korean)
- [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md) — release decisions and open manual checks (Korean)
- [`CHANGELOG.md`](CHANGELOG.md)

## License

BSD 3-Clause License. See [`LICENSE`](LICENSE).

The build outputs also contain third-party code: the five crates from crates.io and the Rust
standard library, and in the static Linux binaries (x86_64, aarch64) LLVM's libunwind and musl
libc. Their license notices are in [`THIRD-PARTY-NOTICES`](THIRD-PARTY-NOTICES), which `build-linux.sh` and
`build-wasm.sh` copy next to their outputs (`dist/`, `dist/wasm/`); distribute it with them.
`tools/third-party-notices.py` writes `THIRD-PARTY-NOTICES` from the license files of the crates
`Cargo.lock` pins and the Rust toolchain's notices. The Rust toolchain does not ship musl's own
`COPYRIGHT` file, so before the static binaries are handed out, add it with `python3
tools/third-party-notices.py --musl-copyright <musl 1.2.5's COPYRIGHT>` before `sh build-linux.sh`,
or run `sh build-linux.sh` again afterwards: the tool rewrites only the root file, and the script
copies it into `dist/`.
