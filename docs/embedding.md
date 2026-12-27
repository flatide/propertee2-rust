# Embedding propertee-core

`propertee-core` is the whole ProperTee runtime as a library: parser, interpreter, the
cooperative executor, builtins and the host seams. The `propertee2` CLI and the wasm engine are
thin hosts around it. This document is for Rust programs that embed it, with `floe/rust` (where
rust-floe now lives) as the worked example.

Facts that hold everywhere below:

- Rust 1.97 or newer, edition 2021 (`rust-version = "1.97"`). The crate has no `unsafe` code
  (`#![forbid(unsafe_code)]`) and needs no async runtime. Every run has its own interpreter and
  executor; nothing is shared between runs except process-wide caches and pools (resolved time
  zones, the parser's tables and its prediction memos, the warm helper threads for blocking work)
  — none of them changes a run's output. The regexes a run compiles are cached by its own
  builtins (one registry per run or session).
- The only external dependency is the `regex` crate family, behind the `regex` feature.
- The core never writes to stdout or stderr; output goes to the sinks you pass.
- `propertee_core::VERSION` is the crate version (`0.13.0`) and `propertee_core::SPEC_VERSION` the
  language specification it implements (`0.47.0`), for an About screen or `--version`;
  `JAVA_BASELINE` names the `propertee2-java` release it follows (`0.62.0`).

## Adding the dependency

### floe/rust (no `[workspace.dependencies]`)

`floe/rust/Cargo.toml` declares no `[workspace.dependencies]`; each member lists its own
dependencies with paths. Add the path dependency to the member crate that uses ProperTee. With
`propertee-rust` checked out next to `floe` (the paths are relative to the member's directory):

```toml
# floe/rust/<member>/Cargo.toml
[dependencies]
propertee-core = { path = "../../../propertee-rust/crates/propertee-core", default-features = false, features = ["regex"] }
```

### Workspaces with `[workspace.dependencies]`

A workspace that centralizes versions in `[workspace.dependencies]` declares it once, relative to
the workspace root, and inherits it in the member. (The standalone rust-floe checkout uses this
form, but it is a frozen snapshot since development moved into `floe/rust` on 2026-08-23; embed in
`floe/rust`.)

```toml
# <workspace>/Cargo.toml
[workspace.dependencies]
propertee-core = { path = "../propertee-rust/crates/propertee-core", default-features = false, features = ["regex"] }

# <workspace>/<member>/Cargo.toml
[dependencies]
propertee-core.workspace = true
```

### Features

| Feature | Default | What it adds | External crates |
|---|---|---|---|
| `regex` | on | `MATCHES` / `REGEX_FIND` / `REGEX_FIND_ALL` (Java `java.util.regex` syntax on the `regex` crate) | `regex`, `regex-automata`, `regex-syntax`, `aho-corasick`, `memchr` |
| `shell` | on | `propertee_core::task::SimpleTaskRunner`, a `/bin/sh -c` runner for `SHELL` (native only) | none |

- With `default-features = false` and no features, `propertee-core` pulls in **no** external crate,
  so a workspace that vendors its crates needs nothing more in its `vendor/`. `MATCHES`,
  `REGEX_FIND` and `REGEX_FIND_ALL` then fail with the runtime error `MATCHES() is not available in
  this environment` (likewise `REGEX_FIND()` and `REGEX_FIND_ALL()`).
- Without `shell`, `SimpleTaskRunner` does not exist. `SHELL` is unaffected by the feature
  itself: an `Engine` always starts with `UnsupportedTaskRunner` (`SHELL() requires a
  host-provided TaskRunner in this environment`) until the host installs a runner with
  `set_task_runner`.
- For floe, `default-features = false, features = ["regex"]` keeps `SHELL` closed and regular
  expressions available; add `"shell"` only to let scripts start processes.

## A workspace that vendors its crates (floe/rust)

`floe/rust/.cargo/config.toml` replaces crates.io with its `vendor/` directory, which does not
contain the regex family. After adding the dependency with the `regex` feature, a build fails:

```text
error: no matching package named `regex` found
location searched: directory source `…/floe/rust/vendor` (which is replacing registry `crates-io`)
```

This repository does not vendor its crates (since 0.3.0: a closed network gets the built
binaries, not the source). Have `cargo vendor` write the five crates of this repository's
`Cargo.lock` to a scratch directory — from cargo's cache, or from crates.io — copy them into
floe's `vendor/`, then let Cargo record them:

```sh
cd propertee-rust
cargo vendor --locked /tmp/pt-vendor   # the five crates of this repository's Cargo.lock
cd ../floe/rust
for c in aho-corasick memchr regex regex-automata regex-syntax; do
    cp -R /tmp/pt-vendor/$c vendor/
done
cargo build --offline            # resolves against vendor/ and adds the new packages to Cargo.lock
cargo build --offline --locked   # from now on Cargo.lock is complete
```

- Do not point `cargo vendor` at floe's `vendor/` itself: it rewrites a vendor directory for the
  one workspace it runs in, and `../floe/rust/vendor` is shared with the rust-floe snapshot, whose
  `--locked` build would lose crates it needs.
- Copy whole directories: each carries a `.cargo-checksum.json` (hidden), which Cargo checks the
  files against and from which it takes the checksum it writes into `Cargo.lock`. Do not edit the
  vendored files. The five directories `cargo vendor --locked` writes here are byte for byte the
  ones this repository shipped in `vendor/` until 0.3.0 (checked on 2026-11-29).
- The first offline build only adds to `Cargo.lock`: six `[[package]]` entries (`aho-corasick`,
  `memchr`, `regex`, `regex-automata`, `regex-syntax` and the path package `propertee-core`) and
  the new dependency of the member. The existing entries are unchanged, and the checksums are the
  ones in this repository's `Cargo.lock`.
- Commit the five `vendor/` directories together with `Cargo.lock`, and update the vendor
  description in floe's `BUILD.md` (12 crates become 17).
- Directory names inside `vendor/` do not matter to Cargo; it reads each crate's `Cargo.toml`. If
  floe ever vendors a *different* version of one of these crates, keep both and name the second
  directory `<name>-<version>` (for example `memchr-2.8.3`), as `cargo vendor` does.

**Verified** on 2026-10-19 on copies of `floe/rust`, `propertee-rust` and the rust-floe snapshot
laid out side by side, with an empty `CARGO_HOME` (`CARGO_HOME=$(mktemp -d)`) and `--offline`,
copying the same five directories from this repository's `vendor/` of then: the baseline
`floe/rust` build passed; adding the dependency to the `floe-index` member failed with the error
above; after the copy, `cargo build --offline` added exactly the six packages to `Cargo.lock`; a
ten-line example in that member (an external function, props and a `MATCHES` call) built and
printed the expected output; `cargo build --offline --locked --workspace` passed; the example also
cross-built for `x86_64-unknown-linux-musl` (a `static-pie` ELF linked by rust-lld, as floe's
`.cargo/config.toml` configures); renaming `vendor/memchr` to `vendor/memchr-2.8.3` still built
with `--locked`; with `default-features = false` and no features, `Cargo.lock` gained only
`propertee-core` and `vendor/` was untouched; and the `[workspace.dependencies]` form built in a
copy of the rust-floe snapshot (which takes its `vendor/` from `../floe/rust`) against the merged
`floe/rust/vendor`.

### Versions

Both workspaces must agree on these versions; they are pinned in this repository's `Cargo.lock`
(`regex = "1.12.3"` in `[workspace.dependencies]`):

| Crate | Version | Checksum (`Cargo.lock`) |
|---|---|---|
| `regex` | 1.12.3 | `e10754a14b9137dd7b1e3e5b0493cc9171fdd105e0ab477f51b72e7f3ac0e276` |
| `regex-automata` | 0.4.14 | `6e1dd4122fc1595e8162618945476892eefca7b88c52820e74af6262213cae8f` |
| `regex-syntax` | 0.8.10 | `dc897dd8d9e8bd1ed8cdad82b5966c3e0ecae09fb1907d58efaa013543185d0a` |
| `aho-corasick` | 1.1.4 | `ddd31a130427c27518df266943a5308ed92d4b226cc639f5a8f1002816174301` |
| `memchr` | 2.8.3 | `cf8baf1c55e62ffcace7a9f06f4bd9cd3f0c4beb022d3b367256b91b87513d98` |

To move to newer versions, update them here first (`cargo update -p regex`), run this repository's
tests, then repeat the vendor-and-copy above. Keep the toolchain in step too: this repository and
floe's `BUILD.md` both use Rust 1.97.1, and raising `rust-version` here means raising the
toolchain floe builds with.

## Running scripts

```rust
use propertee_core::{Engine, Obj};

let engine = Engine::new();
let merged = engine.run("PRINT(1 + 2)", &Obj::new())?;   // "3\n"
```

There are two kinds of entry points.

**Blocking** — `Engine::run`, `Engine::execute`, `Session::eval`, `Session::eval_with`,
`Session::eval_parsed` and `Execution::block_on` (native only, except `run`). Each call runs the
script to completion on a dedicated thread whose stack is `Engine::set_stack_size` (default
`DEFAULT_STACK_SIZE`, 64 MiB of virtual memory — pages are committed only as deep recursion
touches them; at least `MIN_STACK_SIZE`, 4 MiB), so the call-depth limit holds whatever thread you
call from, including a 2 MiB worker thread. On that thread a second guard watches the stack
actually left, so even a script that nests a hundred blocks around every call — or runs under a
call-depth limit you raised — ends with the same positioned runtime error instead of overflowing.
Prefer these entry points.

- `run(source, props) -> Result<String, EngineError>`: both sinks merged into one string in
  order; a runtime error is appended as `Runtime error: <positioned>\n` (the conformance mode,
  Java `Engine.run`) — one the script's `onerror` handler followed was written there before the
  handler's output. Syntax errors, aborts and debugger quits are `Err`.
- `execute(source, props, out, err) -> Result<Outcome, EngineError>`: live sinks (one call per
  line, no newline); a runtime error is `Err(EngineError::Runtime(e))`, or
  `Err(EngineError::Handled { .. })` when the script's handler ran (see "Failures and the `on
  error` handler").
- `set_max_call_depth(n)`: how many script function calls may nest (default
  `DEFAULT_MAX_CALL_DEPTH`: 64 on every target, `interp::MAX_CALL_DEPTH`, the limit Java 0.47.0
  fixes). The call that would go deeper is the runtime error
  `Function calls exceeded maximum depth (64). Check for a function that calls itself without end.`
  at the call site. A host that changes the limit leaves the reference's behaviour; the error then
  names the limit in effect.

**Poll-driven** — `Engine::start(source, props, out, err) -> Execution` and
`Session::start_eval(source, pause_at_entry) -> SessionEval`. Nothing runs until you poll, and
every poll runs on **your** thread:

```rust
use propertee_core::coop::Step;
use std::time::Duration;

let mut exec = engine.start(source, &props, out, err)?;   // parses, applies the load gate, resolves imports
exec.set_poll_budget(5_000);                             // return after about 5,000 statements / loop iterations
loop {
    match exec.poll() {
        Step::Done => break,
        Step::Sleep(ms) => std::thread::sleep(Duration::from_millis(ms)), // Sleep(0): budget used up, poll again
        Step::WaitHost => std::thread::sleep(Duration::from_millis(1)),   // see below
    }
}
let outcome = exec.finish()?;
```

- **Stack.** Natively, nothing but the depth count guards the polling thread's stack unless you
  set a stack budget: `exec.set_stack_budget(bytes)` (`SessionEval::set_stack_budget` likewise;
  `DEFAULT_POLL_STACK_BUDGET`, 0 natively) makes every user-function call compare the stack
  address with a limit taken where the poll starts, so a deep recursion ends with the same
  positioned depth error. Give it the stack the thread has left where it polls, minus a reserve:
  2 MiB covers the worst case in a debug build (a call nested as deeply as the parser allows, with
  a debugger evaluating equally nested code at a break), 512 KiB in a release build — for example
  6 MiB on an 8 MiB thread, or 1 MiB on a 2 MiB thread in a release build. Without a budget only
  the call depth bounds the stack, and the 64 levels need (aarch64 macOS, release / debug builds)
  135 / 269 KiB for a plain `return 1 + f(n - 1)`, 244 / 613 KiB for a call inside a loop, an `if`
  and an object literal, and up to 3.5 / 15.7 MiB for a call inside 125 nested `if` blocks (about
  as deep as the parser lets blocks nest). Ordinary recursion fits a 2 MiB thread; the heaviest
  shapes, or a limit you raised, do not, and a stack overflow aborts the whole process. A daemon
  should set a budget or use the blocking entry points.
- **`Step::WaitHost`** means every logical thread waits for host work. Work you complete
  yourself (a `register_external_future` future) can trigger the next poll. Work on the runtime's
  helper threads (blocking externals, the default platform's file and HTTP calls, `SHELL`) has no
  completion callback for a poll-driven host: poll again on a short timer, as above, or call
  `Execution::block_on()`, which finishes the run on the engine's dedicated thread (with its stack
  guard) and waits for host work on an internal condition variable.
- **Budget.** `set_poll_budget(steps)` (default 0, unlimited) bounds one poll; the pauses never
  change the order in which the program's threads run. A single expensive step (sorting a huge
  array) still runs to its end. An abort that arrives between two polls ends the thread that
  paused for the budget at once; a `multi` worker parked in a hand-off may still run one statement
  when it next gets the baton, as in Java, and one that has not started yet runs none (Java
  0.46.1).
- `finish()` before `Step::Done`, and dropping an unfinished `Execution` (or `SessionEval`),
  abort the run — its `on_abort` callbacks run and its running `SHELL` tasks are killed — and drop
  it; `finish` reports `EngineError::Aborted`. Java has no such call (`Coop.run` blocks until every
  logical thread ends).

### Results and errors

`Outcome { has_explicit_return, return_value, globals }` is what a completed run leaves;
`Outcome::result()` is the value hosts report (value-model §8): the top-level `return` value, else
the final `result` global (materialized), else `{}` — what `propertee2 --result-only` prints.
`return_value` is materialized; its containers are shared by the `Outcome`'s clones and by what
`result()` returns for it, and `globals` are the run's own containers, shared by the clones too
(deep-copy what you want to keep apart).

`EngineError` is `Syntax(SyntaxError)`, `Runtime(TeeError)` (also load-time rejections and import
failures), `Handled { error, handler }` (a runtime error after which the script's `onerror`
handler ran, below), `Aborted` or `DebugQuit`. `TeeError::positioned()` renders Java's text:
`Runtime Error at line L:C: msg`, or `Runtime Error at <sourceId> line L:C: msg` for an imported
source, with the line and the column counted from 1 (`TeeError::column()`; the `col` field keeps
the 0-based column ANTLR counts). Every runtime error of a script has a position — a built-in's
is its call's — so `Runtime Error: msg`, without one, is left for errors raised outside a script,
such as a refused property. `SyntaxError` counts its column from 1 in its message too (its `col`
field from 0); `SyntaxError::at_eof` tells an unfinished input (an unclosed block) from a wrong
one, which is how a REPL decides to keep reading.

`Engine::check(source)` (Java `Engine.check`, 0.54.0; what `propertee2 --check` calls) does what
`start` does before the first statement — parse, the load-time gate with the engine's hidden
keywords and ignored functions, the imports through its module resolver, those of the modules
included — and stops: `Ok(())` when a run would start, otherwise the same `Syntax` or `Runtime`
error that run would be refused with. Nothing runs, no host function is called, and no props are
involved; errors only running finds (an unknown function, a type error) are not looked for.

### Failures and the `onerror` handler

A script may have one `onerror name do … end` handler, right after its imports (spec v0.37.0; one
word, with the name, since v0.40.0). When the run stops on a runtime error, the error is reported
first — to the reporter set with `Engine::set_failure_reporter`, else as the line
`Runtime error: <report>` on the err sink — and then the handler runs as top-level code, the name
(if the script gives one) holding the failure as a global: its `message`, `line`, `column` and
`source`. The run fails
either way, with `EngineError::Handled { error, handler }`: `error` is the error that stopped it,
and `handler` tells how the handler ended — `HandlerOutcome::Returned(value)` (what its `return`
gave, `{}` without one), `Failed(e)` (an error stopped it, reported as `[HANDLER ERROR] …` on the
err sink) or `Stopped` (the run was aborted while it ran). `handler.value()` is that value, `{}`
for the other two. A host that prints a run's error itself skips `Handled`, whose error has been
reported already; `Engine::run` does not append it again. A failure that no handler follows is
reported nowhere but in the result (`EngineError::Runtime`), and an abort before the error is
`EngineError::Aborted`, with the handler not run. Each session snippet runs its own handler.

```rust
use propertee_core::{Engine, EngineError, HandlerOutcome, Obj};
use std::sync::Arc;

let mut engine = Engine::new();
engine.set_failure_reporter(Some(Arc::new(|e| eprintln!("failed: {}", e.positioned()))));
let src = "onerror failure do\n    return {\"reason\": failure.message}\nend\nx = 1 / 0\n";
match engine.execute(src, &Obj::new(), Box::new(|_| {}), Box::new(|_| {})) {
    Err(EngineError::Handled { error, handler: HandlerOutcome::Returned(value) }) => {
        assert_eq!(error.positioned(), "Runtime Error at line 4:5: Division by zero");
        let reason = value.as_object().and_then(|o| o.get("reason"));
        assert_eq!(reason.as_ref().and_then(|v| v.as_str()), Some("Division by zero"));
    }
    other => panic!("{other:?}"),
}
```

The failure reporter receives the error before the handler's output, so a host's log reads in
order (the CLI's script mode prints the line on stdout; under `--result-only` it prints it on
stderr and the handler's value as the result). Load-time refusals — an `onerror` that is not right
after the imports or appears twice, an `onstop` that does not end a function body or appears twice
in one, a `break` or `continue` with no loop in its function body, a
`return` whose value starts on the next line — and the host's restrictions are checked before the
first statement and fail `start`/`run`/`execute` with `EngineError::Runtime`; no handler runs.

### Values

`Value::{Int(i64), Dec(f64), Str(Text), Bool(bool), Null, Object(ObjRef), Array(ArrRef)}`
with `From<i32 | f64 | bool | &str | String | Text | Obj | Vec<Value>>`, `Value::empty_object()`
(`{}`, the language's "nothing") and accessors (`as_str`, `as_text`, `as_f64`, `as_bool`,
`as_object`, `array_ref`). `Value::Null` is `null`: the empty object, written the way JSON writes
it (spec v0.41.0; Java's `JsonNull.NULL`). It equals `{}` (`value::format::values_equal`), its
`type_name()` is `"object"` and `is_object()` is true, but it has no handle: `as_object()` is
`None`, and `object_view()` gives an object's handle or, for `null`, a new empty object to read.
Display and JSON write it `null` and a copy of it stays `null`, so a script's `return null` reaches
the host as `Value::Null`; a host that must tell the two apart — a serializer — matches
`Value::Null` before `Value::Object`, as Java's `TeeFormat` asks for `JsonNull` before `Map`. An integer stays within ±(2^53 − 1) (`value::MAX_INTEGER`,
`value::fits_integer`; spec v0.33.0) and a decimal is finite (spec v0.36.0): build host numbers with
`Value::from_long` (or `from_u64` for a size), which gives an integer inside the range and the
nearest decimal outside it, as Java's `Values.fromLong` does. `value::INTEGER_OVERFLOW` and
`value::NUMBER_OVERFLOW` are the two overflow messages, `value::decimal(d)` checks a decimal result.
A `Text` (`value::Text`) is a string's shared text. Its length and positions count UTF-16 code
units, as Java's `length()` and `charAt` do (spec v0.29.0), so an emoji counts two:
`len_utf16()` (O(1)), `unit_at(i)` and `substring(from, to)` (0-based, in units) and `utf16()`
(the units). A position may fall between the two halves of a pair, and like a Java string a
`Text` can then hold an unpaired surrogate (`has_unpaired_surrogate()`; `Text::from_utf16` builds
one from units; halves that meet again make ordinary text). `as_str()` and `Display` give the text
Java's UTF-8 encoder writes, each unpaired surrogate as `?`: that is what `Value::as_str`, `PRINT`
output and error messages give a host, while `as_text().utf16()` gives an external function the
exact units. Such a string equals only a string with the same units, never a `&str` (`Text` is
not `Borrow<str>`), and `Debug` shows a half as `\u{d83d}`. The file builtins refuse a path or
content holding a half before they call the `PlatformProvider`, so a provider never sees one
(content: the error Result `Input length = 1` in UTF-8, as in Java, and in another encoding
`'?' (U+D83D) is not in EUC-KR`, the message holding the half; a path: an error with the text of
Java's `InvalidPathException`, on which the jar crashes —
[`conformance-tests.md`](conformance-tests.md) R-HOST-4, R-API-5).

Containers follow Java's reference semantics: an object or an array is a shared, mutable handle,
and **cloning a `Value` aliases it**; `Value::deep_copy()` makes an
independent copy (Java's `Values.deepCopy`), and `Value::same()` tells whether two values are the
same container. `as_object()` returns the object's handle (`&ObjRef`): `get` returns an owned
alias, `insert` and `put` write in place, `entries`, `keys`, `values` and `snapshot` copy it
shallowly. An array goes through `array_ref()` (`len`, `get`, `set`, `push`, `to_vec`), and
`as_array()` returns a `Vec` of aliases (both return a `Result`: reading a `FILE_LINES` array can
fail). `Obj` is the insertion-ordered map an object holds
(`new`, `insert`, `get`, `iter`; `Value::from(obj)` makes a new object of it). A `FILE_LINES`
array is a `Value::Array` whose handle says `is_file_lines()` (and `is_loaded()`); it reads its
file when used: `Value::materialize()` turns it into a plain array (external functions already
receive materialized arguments, and `Outcome::return_value` and `Outcome::result()` are
materialized). `Value` implements `Drop` (deep values are taken apart iteratively), so match on a
reference: `if let Some(Value::Array(a)) = o.get("k").as_ref() { … }`.
`propertee_core::value::format::{display, json}` render values as `PRINT` and `JSON_FORMAT` do, and
`format::member` writes a key as a place names it (`b."unit price"`: a plain name as it is, any
other key as a JSON string — how `JSON_PARSE`, `-p` and `GET` name a place).
`json` fails on Infinity or NaN, which JSON cannot hold (a script makes Infinity only with a
decimal literal past the double range, as in Java; a host can build either); `try_json` keeps
that failure (`NotJson`) apart from a read error, and `first_non_finite`
says where the number is (`value.rows.2`). `value::json::parse` is the parser behind `JSON_PARSE`
(RFC 8259 text, at most `json::MAX_DEPTH` = 1000 levels): it reads a numeral too large for a
double as Infinity, which `JSON_PARSE` then refuses (`JSON_PARSE() value.x is a number too large
to represent`); use `first_non_finite` on its result to do the same.

**Host values.** What a host passes in is checked where it comes in, so no host value brings
Infinity or NaN into a script and every integer stays in range: a property holding Infinity or NaN
makes `start`, `run` and
`execute` fail with `<name>.<path> is Infinity, which ProperTee numbers cannot represent`
(`value::format::host_non_finite` builds that text), and a session made with such props fails
every evaluation with it (`Engine::session` cannot fail; Java's constructor throws instead,
documented difference R-API-6); an external function's result holding one is an error Result,
and a `register_builtin` builtin's a runtime error at its call. An integer outside the range — a
property, an external's result, a host builtin's value — arrives as the nearest decimal. What a
host writes straight into a run's live state (`Session::set_global`, a paused frame's `globals()`)
is not checked: keep Infinity and NaN out of it.

**Aliasing.** What the engine hands a host while the script can still use it is live, as in
Java: `Session::globals()` (a shallow copy of the map whose values are the session's own
containers: writing into one changes the session; adding a key to the map does not, `set_global`
does; it reflects the state between snippets — while a poll-driven snippet runs it is empty and a
`set_global` made meanwhile is lost), a session's echo of a trailing expression (a top-level
`return`'s is materialized), an `Outcome`'s `globals` and `return_value` (a clone of the `Outcome`
shares them), a paused `DebugFrame`'s `locals()` and `globals()`, and the arguments of a builtin
registered with `register_builtin` or `register_builtin_async`. A loop goes over a copy of its
collection (spec v0.48.0) and a thread's value is copied into the result of its block, so what a
builtin does to such an argument changes the script's variable, not a loop that is going over it.
The engine makes that copy element by element, as the loop gets there, unless a host may hold the
script's containers and could change them meanwhile: on an engine with `register_builtin` or
`register_builtin_async` builtins, and in a session from the time it has had a debugger, has given
out live containers (`globals()`, an echo) or was given one with `set_global`, every loop copies its
whole collection when it starts. Only the time and memory of large loops differ; a function that does
not need the live arguments is better registered with `register_external` or `register_pure`.
A value given to `set_global` is stored as it is: the host keeps an alias. To keep a value apart, `deep_copy()` it
(`Obj::deep_copy()` for a whole map such as `Session::globals()`). Lock a container (`ObjRef::lock()`,
`ArrRef::lock()`, a `HandleGuard`) only briefly: never across an engine call and never while
another container is locked (natively that deadlocks; on wasm32 the instance traps).

A value can contain itself only through Java's shallow copy of a loaded `FILE_LINES` array, or
when a host builds one. Display, JSON, `==` and copies of it fail with the runtime error
`value::CONTAINS_ITSELF` ("The value contains itself"), and so does a later `multi` whose
snapshot (a copy of every global) reaches it through plain containers: a host-built one set as a
global, or a script's `y = x` (`y` is a plain array with the elements of the `FILE_LINES` array
`x`). A global that holds it only through the loaded `FILE_LINES` array itself does not stop a
`multi`: that array's copy is shallow, as in Java. Such a value is never freed. `Debug` shows it
once, with a `{<cycle>}` / `[<cycle>]` marker.

## External functions

```rust
use propertee_core::coop::HostFuture;
use propertee_core::Value;
use std::sync::Arc;

// May block (I/O): runs on a helper thread natively, the baton is released meanwhile.
engine.register_external("LOOKUP", |args| Ok(Value::from(format!("{} args", args.len()))))?;
// Never blocks: runs in place, holding the baton (cheaper).
engine.register_pure("TWICE", |args| Ok(Value::Dec(args[0].as_f64().unwrap_or(0.0) * 2.0)))?;
// Completed by the host later: return a future that wakes its waker when it completes.
engine.register_external_future(
    "LATER",
    Arc::new(|args: Vec<Value>| -> HostFuture<Result<Value, String>> {
        Box::pin(async move { Ok(Value::Int(args.len() as i64)) })
    }),
)?;
```

- A return value `Ok(v)` reaches the script as `Result.ok(v)`, `Err(message)` as
  `Result.error(message)`. The arguments are materialized copies and the result is copied, so the
  host and the script share nothing — except, as in Java, below a loaded `FILE_LINES` array, whose
  copy is shallow: a container the script stored in one reaches the external as the script's own.
  A result holding Infinity or NaN becomes `Result.error("<NAME>() result is NaN, which ProperTee
  numbers cannot represent")`, and an integer outside the integer range the nearest decimal. A
  host function that panics (natively) gives `Result.error(<panic message>)`.
- `register_external_async` is an alias of `register_external` (Java's name).
- While a `register_external_future` future is pending, the calling logical thread is blocked and
  the others keep running. The future must be `Send` and must wake the waker it was polled with
  when it completes (a future completed from another thread: store the waker, set the result,
  call `wake()`).
- `register_builtin(name, Kind, f)` and `register_builtin_async(name, f)` add or replace a catalog
  builtin whose return value is used without a Result wrapper and whose errors are `TeeError`s —
  the wasm engine replaces `HTTP` this way. Its arguments are the script's live values, not
  copies: a write into one changes the script's container. Its value is copied like an
  external's (an integer outside the range becomes the nearest decimal; Infinity or NaN is a
  runtime error), and its error — or, natively, its panic — is a runtime error at the call, which
  the script's `onerror` handler sees (spec v0.37.0; Java `addRawBuiltin`).
- The interpreter-dispatched names `PRINT`, `PRINTF`, `SLEEP`, `FAIL`, `UNWRAP`, since spec
  v0.39.0 `STOP_THREAD` and `KILL_THREAD`, and since spec v0.45.0 `PROGRESS`
  (`interp::INTERPRETER_DISPATCHED_NAMES`) cannot be registered: every registration method
  returns `Err` for them.

## Host traits

All host traits are synchronous, `Send + Sync`, and installed with `Arc`. The interpreter calls
the potentially blocking ones through its blocking path (off the baton natively).

| Trait | Default | Install with | Covers |
|---|---|---|---|
| `host::PlatformProvider` | `DefaultPlatform` natively, `UnavailablePlatform` on wasm32 (`host::default_platform()`) | `set_platform` | `ENV`, file builtins (`FILE_LINES` and files in an encoding other than UTF-8 through `read_at`, writes in such an encoding through `write_bytes`, `LIST_DIR` patterns through `list_dir_matching`, `LIST_DIR_NAMES` through `list_dir_names`), HTTP |
| `coop::Clock` | `SystemClock` natively, `VirtualClock` on wasm32 (`coop::default_clock()`) | `set_clock` | `SLEEP`, `MILTIME`, `DATE`, `TIME` |
| `module::ModuleResolver` | none (`import` fails) | `set_module_resolver` | `import` |
| `task::TaskRunner` | `UnsupportedTaskRunner` | `set_task_runner` | `SHELL`, `SHELL_CTX` |

- **PlatformProvider.** `DefaultPlatform` reproduces Java's `DefaultPlatformProvider`. Its HTTP
  client is plain `http://` only: `https://` ends with
  `HTTP request failed: https is not supported by the default platform`. To serve HTTPS (or to
  sandbox files), implement the trait — typically by delegating everything to a `DefaultPlatform`
  and overriding `http_request` — and return `Err("HTTP request failed: …")` for transport
  failures; any HTTP status is a normal response. File methods fail with `io::Error`. What the
  Result-returning file builtins show a script is `host::file_error_message(&error)` (Java
  `FileErrors.message`, spec v0.27.0): the error's own text, or — when it carries a
  `host::FileError` naming the file, as every path error of `DefaultPlatform` does — the reason
  first, `No such file or directory: ./x` (from the error kind, or the `FileError`'s own reason);
  build errors the same way to read like the default platform (`FileError::new(file)`,
  `with_reason`, `with_other`; its `Display` is Java's `getMessage()`). `host::default::path_error`
  makes such an error from an OS error, as `DefaultPlatform` does: its `to_string()` stays
  `<path>` or `<path>: <strerror>`, and EPERM's kind is `Other`, not `PermissionDenied` (Java
  throws no `AccessDeniedException` for it).
- **Text and encodings** (spec v0.43.0; the list closed in v0.44.0). `READ_FILE`, `READ_LINES`, `FILE_LINES`, `WRITE_FILE`,
  `WRITE_LINES` and `APPEND_FILE` take a file's encoding as their last argument. In UTF-8 — named
  or not — they call the provider's text methods (`read_file`, `read_lines`, `write_file`,
  `append_file`); in another encoding the core decodes and encodes
  (`value::encoding::TextEncoding`: UTF-8, US-ASCII, ISO-8859-1, windows-1252, EUC-KR, CP949,
  under the spec's eleven names and no others) and the provider only moves bytes: reads go through `read_at`, writes through
  `write_bytes(path, bytes, append)`, whose default writes the file directly as Java's default
  `writeBytes` does. A provider that keeps files elsewhere or restricts paths overrides
  `write_bytes` as it does `read_at`. Text is encoded before `write_bytes` is called, so a
  character the encoding lacks never reaches it. Reading text is strict: a provider whose
  `read_file` or `read_lines` meets bytes that are not valid UTF-8 returns an error carrying a
  `value::encoding::Mismatch` (`Mismatch::new("line 3 is not valid UTF-8").into()`), which the
  builtins report as `READ_FILE() cannot read '<path>': line 3 is not valid UTF-8`; any other
  error reads as a failed file operation. `value::lines::window(read, encoding, start, count)` is
  Java's `LineReader.window`: a `READ_LINES` window over any source of bytes that names the line
  that is not valid and decodes only the lines it returns, which is how `DefaultPlatform` reads
  one. `host::default::read_string` is Java's `Files.readString` (the CLI reads scripts with it).
- **Listings.** `LIST_DIR(path)` calls `list_dir`; `LIST_DIR(path, pattern)` calls
  `list_dir_matching(path, Some(pattern))`; `LIST_DIR_NAMES(path[, pattern])` calls
  `list_dir_names(path, None | Some(pattern))`. A script's options — the types to list, and
  whether to list hidden entries, whose names start with a dot (spec v0.46.0) — are not passed
  on: the builtins apply them to the entries the provider returns, by `name` and `kind`, so a
  provider lists every entry, hidden ones included, and one written before the options follows
  them. (Options that cannot be used, as patterns that cannot, are errors before the provider is
  asked.) A pattern can hold several globs separated by `,`
  or `;` (spec v0.42.0), and the provider receives the script's string as it is. The builtins
  check the pattern first (an empty one, one with a `/`, one of several left empty, one that is
  not a glob are error Results before the provider is asked). The default `list_dir_matching`
  keeps, in the provider's order, the entries of `list_dir` whose name — normalized as Java's
  `Path.of` does, so `a//b` is `a/b` and a trailing `/` goes — matches
  `host::NamePattern::new(pattern)`: any one of the globs `NamePattern::split` finds in it, each a
  `host::Glob::new` (Java's glob syntax; `*` goes through the matcher like any pattern; a name
  containing NUL is an `InvalidInput` error), and the default `list_dir_names`
  returns those entries, links followed. So a provider written for 0.1.0, which implements only
  `list_dir`, keeps working; `DefaultPlatform` overrides both (one examination per entry, an
  `lstat` only for the names). A `DirEntry`'s `kind` is `"file"`, `"dir"` or `"link"`: a link
  `LIST_DIR` cannot follow, or any link in `LIST_DIR_NAMES` (`size` is not used there). A
  provider that restricts paths overrides the two as well, as it does `read_at`.
  `host::NamePattern` (`new`, `matches`, `split` — Java's `host/NamePattern`), `host::Glob`
  (`new`, `plain`, `matches`; `canonical`, not on wasm32) and `host::GlobError` (`description()`)
  are public for a provider that matches names itself: it reads the pattern with
  `NamePattern::new`, as `DefaultPlatform` does.
- **Clock.** `VirtualClock::new(wall_base_ms, offset_minutes)` makes `SLEEP` instant and
  deterministic (the executor jumps it forward whenever only sleepers can move the run): handy
  for tests. `SystemClock` resolves the zone from `TZ`, else `/etc/localtime`, else UTC.
- **ModuleResolver** is implemented for closures:

  ```rust
  use propertee_core::module::{ModuleRequest, ModuleSource, ResolveError};

  engine.set_module_resolver(Some(Arc::new(|req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
      Ok((req.module_id == "lib").then(|| ModuleSource {
          module_id: "lib".into(),
          version: Some(1),
          source_id: "lib.tee".into(),
          source: "function twice(x) do\n    return x * 2\nend\n".into(),
      }))
  })));
  ```

  `Ok(None)` is "not found"; `ResolveError::Resolution(msg)` is surfaced verbatim and
  `ResolveError::Other(detail)` as `Cannot resolve module '<request>': <detail>`.
  `ModuleRequest::version` is `None` for "the latest".

  A module can import other modules (spec v0.47.0), so the resolver is asked for their imports as
  well, all of them before the first statement. A run asks it once for each `ModuleRequest`,
  however many sources import the module, and has one instance of each module and version, which
  every importer shares; a request without a version and one that names the version it resolved to
  are two requests. `source_id` names the module in errors (`Runtime Error at <source_id> line …`),
  breakpoints and frames, so each module and version needs its own. A request does not say which
  source imports: a module id means the same module everywhere. `ModuleRequest::of(&import)` makes
  the request of an `ast::Import`, for a tool that follows the imports of a parsed script itself.
- **TaskRunner.** With the `shell` feature, `SimpleTaskRunner::new()` runs `/bin/sh -c` in process,
  keeping the last 1 MiB of each stream; call its `shutdown()` when the host is done with it.
  `SimpleTaskRunner::with_live(writer)` (Java 0.48.0, what `propertee2 --show-shell` uses) also
  writes every task's output — stdout and stderr, as the task's bytes — to `writer` while the task
  runs, in whole lines (the lines of tasks running at the same time follow one another; a last line
  without a line break gets one; a line longer than 64 KiB goes out in pieces); what a task returns
  is unchanged, and when a write to `writer` fails, that stream of the task (its stdout or its
  stderr; `SHELL` merges them into one) is no longer passed on. Every abort of a run
  kills the `SHELL` tasks it is still waiting for, and a `multi` worker that another thread stops
  with `STOP_THREAD` or `KILL_THREAD` kills its running `SHELL` task (spec v0.39.0): like the jar's
  `killTask` (`destroyTree`), a SIGKILL to the task's `/bin/sh` and to what that shell started (`a`
  of `a; b`, the commands of a pipeline). A runner of your own gets the same `kill_task` calls; one
  whose `kill_task` returns only when the command has ended keeps a stopped thread waiting that
  long.
- **Stopping a thread from the host (spec v0.39.0).** `Execution::thread_stop_handle()` (and
  `SessionEval::thread_stop_handle()`) gives a `ThreadStopHandle`: clone it, keep it on any thread,
  and `stop_thread(thread_id, StopKind::Stop)` (or `StopKind::Kill`) ends one `multi` worker as the
  script's `STOP_THREAD` (`KILL_THREAD`) would — a worker waiting for its turn never starts, a
  running one ends at its next stop point after its `onstop` block (none when killed), and its
  entry reads `"stopped"`, its value what the block returned or else the message
  `Stopped by the host` (spec v0.40.0), which is also what the block's name holds. The stop is carried out on the run's baton by a short-lived fiber, so a
  run driven by `poll` carries it out at its next poll. It answers false for an ended worker, the
  main thread (0), an unknown id or a run that is over. Workers are numbered 1, 2, … in a run (a
  session's numbers go on across its snippets) as their blocks announce them, in spawn order: the
  `thread_id` of a `DebugFrame` at a break in the worker, the `id` of the thread information a
  monitor sees, and the ids a thread observer is told (below).
- **Observing the threads.** `Engine::set_thread_observer(Some(observer))` (Java
  `Interpreter.setThreadObserver`) tells an `Arc<dyn interp::ThreadObserver>` of the threads of
  every run and session of that engine. `created(&ThreadInfo)`: a `multi` block announced a worker
  — its `id`, its `parent` (the thread that runs the block: 0 for the main thread, else the worker
  whose code, or whose block's monitor, runs it), the name of its `function` and its `key`; a block
  announces all its workers, in spawn order, before any of them runs, one that waits for its turn
  under `limit` too. `ended(id, &ThreadEnd)`: the worker ended, once — `Done(value)`,
  `Error(text)` (its entry's text, which `[THREAD ERROR]` reported), `Stopped(value)` (a worker
  stopped before its turn too) or `Aborted` (the run aborted or quit from the debugger first).
  `progress(id, &value)`: a `PROGRESS(value)` (spec v0.45.0), 0 for the main thread and, in a
  monitor body, the thread that runs the block. The values an observer gets — the progress, and
  `Done`'s and `Stopped`'s — are copies of its own: it may keep them or read them (reading a
  `FILE_LINES` array in one reads the file into that copy only). Each method does nothing by
  default. They are called on the run's baton between its steps, so they have to be quick and must
  not block; a host that does more passes the event to a thread of its own. With it a host lists a
  run's threads and shows how far each has come — the main thread's progress included, which no
  script reads. Java calls its observer only for its v1 façade, and always gives it the parent 0.
- **Stopping a thread (spec v0.39.0).** A host function a stopped worker is in is not interrupted:
  the worker ends when it returns, and what it returned is dropped. Code that awaits `CoopHandle`
  operations itself sees the stop as `Err(Signal::ThreadStop(StopKind))`, raised where an abort is
  raised (a `Signal` match that lists every variant needs the new one); a blocking operation that
  can be ended early arms that with `CoopHandle::stop_arm()` before it waits (`StopArm::arm`
  returns a guard that disarms on drop) — `SHELL` arms the kill of its command this way. A debug
  handler whose evaluated code runs into the paused thread's stop sees `DebugFrame::unwinding()`
  turn true: later evaluations fail, and the stop goes on when the handler returns (a quit it
  answers, or an abort of the run, wins over it).

### Sandboxing and limits

- `set_hidden_keywords(["multi", "debug"])` and `set_ignored_functions(["SHELL", "ENV"])` block
  constructs and functions: a script that names one anywhere — dead branches included — is
  rejected before it runs with `'X' is not available in this environment`, at the first violation
  in document order together with the load-time checks of spec v0.37.0.
  `validate(source)` lists every such violation without running anything, one
  `line L:C: 'X' is not available in this environment` each, the column counted from 1.
- `set_loop_limit(n)` (default 1000 iterations for a loop without `infinite`; the error suggests
  `Use 'loop ... infinite do'`) and `set_loop_limit_warns(true)` (warn on the err sink and stop the
  loop instead of failing).
- `set_file_lines_limits(load_limit_bytes, max_line_bytes)` (defaults 64 MiB and 16 MiB).
- `set_args(vec![...])` sets `_ARGS`; `set_source_id(id)` names the entry source in error
  messages and debugger frames.

## Aborting

`Execution::abort_handle()` and `SessionEval::abort_handle()` return an `AbortHandle` (`Clone`,
`Send + Sync`) that may be triggered from any thread:

```rust
let handle = exec.abort_handle();
std::thread::spawn(move || { std::thread::sleep(deadline); handle.abort(); });
// the run ends with Err(EngineError::Aborted)
```

The run stops at its next checkpoint — a statement boundary, a loop iteration, a `SLEEP` (woken
at once) or the return from host work — and starts no new work, as Java's does since 0.46.1: a
`SLEEP`, blocking work or a host call that starts after the abort ends at once, and a `multi`
worker that starts after it runs none of its statements. Logical threads blocked in host work are
released at once: the helper thread's work is detached and its result dropped, a host future is
dropped, and running `SHELL` tasks are killed (the Java runtime waits for the host call to return
and lets the processes finish; documented differences R-CONC-1 and R-CONC-2). An abort before a
runtime error ends the run as `EngineError::Aborted` without running the `onerror` handler; one
while the handler runs ends the handler, and the run fails with `HandlerOutcome::Stopped`. There
is no built-in timeout; a host implements one with a timer that calls `abort()`.
`AbortHandle::on_abort(f)` registers a callback (keep the returned `AbortHook`; dropping it
unregisters the callback). Finishing or dropping an unfinished run aborts it the same way.

## Sessions

```rust
let mut s = engine.session(&props, out, err);
s.eval("x = 1")?;                                  // Ok(None): nothing to echo
assert!(s.eval("x + 1")?.is_some());               // a trailing bare expression is echoed
s.set_global("limit", Value::Int(10));
let globals = s.globals();
let result = s.result()?;                          // the last snippet's result, as a run's
```

A session is one persistent interpreter (the REPL's): globals, functions and imports accumulate,
and each snippet runs as its own root thread. `eval` returns the echo value (a trailing bare
expression's or a top-level `return`'s). `result()` (Java `Engine.Session.result()`, 0.58.0) is
what the last snippet left for its host, as `Outcome::result` gives it for a whole run — its
top-level `return` value, else the session's `result` global, else `{}` — not the echo; a
`return` is the snippet's own, so a later snippet without one does not see it (the REPL's
`--show-result` prints it after each script). A runtime error leaves the session usable; a snippet with
an `onerror` handler runs it and fails with `EngineError::Handled`. Props holding Infinity or NaN
make every evaluation fail (see "Host values"). Only one snippet runs at a time. `Session::abort_handle()` is a latch: once triggered, it aborts the
running snippet and every later one; `SessionEval::abort_handle()` aborts one snippet only.

A snippet's imports join the session's: a module that a module of the session already uses is not
loaded again, and shares its globals. Importing a module again under the alias it is bound to loads
its current source, with empty module globals, and with it the modules only that one used; the
other modules of the session that import it call the new one from then on, except one that asked
for an older version, which stays on it (spec v0.47.0). A snippet whose imports fail leaves the
session as it was.

## Debugger

A session runs `debug` statements, breakpoints and stepping when a handler is attached:

```rust
use propertee_core::interp::{DebugCommand, DebugFrame};

s.set_debug_handler(Some(Box::new(|f: &mut dyn DebugFrame| {
    println!("{:?} at {}:{} [{}] in {}", f.reason(), f.source_id(), f.line(), f.statement_text(), f.thread_name());
    let _value = f.eval("x");                       // evaluate in the paused scope
    DebugCommand::StepOver                          // Continue, StepInto, StepOver, StepOut, Quit
})));
s.debug_breakpoints().lock().unwrap().insert(4);   // live 1-based lines of the entry source
s.eval_with(source, true)?;                        // true: pause before the first statement
```

- The handler runs on the paused logical thread, holding the baton: nothing else runs while it is
  inside `on_break` (the intended all-stop freeze). Code evaluated with `DebugFrame::eval` runs in
  that frozen world: `SLEEP` sleeps the thread, blocking builtins run in place, and a `multi` that
  would start a thread or a monitor is the runtime error `multi cannot run while the program is
  paused in the debugger` (after its `limit` and setup ran, as the jar reports those errors). Java
  lets the other logical threads run meanwhile.
- `DebugFrame` gives the reason (`DebugStatement`, `Step`, `Breakpoint`), the source id, the line
  (from 1) and column (from 0, as Java's `DebugFrame` counts it; the REPL's console shows it plus
  1), the statement text, the whole text of the source the paused statement is in
  (`source_text()`, Java 0.49.0: the entry script, an imported module or the snippet a function
  was defined in, as it was parsed — what the REPL's `:list` at `debug>` prints), the thread id
  and name (0 / `main`, or a `multi` worker), the call stack, the locals and globals (live: a
  write into one changes the paused script), and the returns crossed by the last step (copies
  made at each return). `source_text` is a required method since 0.3.0, as Java's interface
  method is: a host that implements `DebugFrame` itself (a test double, say) must add it.
- `DebugCommand::Quit` ends the run with `EngineError::DebugQuit`; the session stays usable.
- A closure handler answers synchronously. An asynchronous host implements `DebugHandler`
  directly and returns `BreakReply::Later(future)`; the thread keeps the baton until the future
  yields the command.
- `debug_breakpoints_for(source_id)` holds the breakpoints of an imported source. Both sets are
  live and may be edited while the run is paused.
- `set_debug_handler` may be called while a break is in progress — from inside the handler, or
  from another thread while a poll-driven snippet (`start_eval`, driven elsewhere) waits in a
  break: the break in progress finishes with the old handler and later breaks use the new one
  (Java's `setDebugHandler` just stores a field).

## Threads

`Engine`, `Execution`, `Session`, `SessionEval`, `AbortHandle`, `Value`, `Obj`, `Outcome` and
`EngineError` are all `Send + Sync`. An `Engine` holds configuration only (`Clone`); each run or
session gets a fresh interpreter and executor and shares nothing with the others, so runs may
execute concurrently on different threads. A host that injects one container into several
sessions (`set_global`) shares it: that is memory-safe (each access locks the container) but not
transactional — each run sees the others' writes as they happen. An `Execution` may be created on
one thread and polled on another. Within a run, logical threads take turns on one baton; host work
(blocking externals, platform calls, `SHELL`) overlaps on helper threads from a process-wide pool.
When another logical thread is ready, a blocking call first gives its helper up to 200 µs, so fast
work resumes in the order the Java runtime produces, as long as the helper thread gets a CPU within
that time (CPU oversubscription can delay it; documented difference R-CONC-7).

A thread keeps the cells of the containers it frees for the next ones it makes (a store frees the
value it replaces and copies the one it stores), but never more than it has made itself, and at
most about 9 MiB (about 4.5 MiB on wasm32); they are freed when the thread ends, and nothing bounds
them across threads. A run's own thread (the blocking entry points give each run one) frees them
when the run ends; a long-lived thread that runs scripts — a host's poll thread, a wasm instance —
can keep up to that much while it lives; a thread that only frees values made elsewhere (one that
drops an `Outcome`) keeps none, nor do the engine's helper threads of blocking work. A container
made from a recycled cell is a new container like any other.

## For editors and tools

Three pieces of the core serve tools that read scripts without running them (the CLI's language
server, `propertee2 --lsp`, is built on them):

```rust
use propertee_core::builtin::docs;
use propertee_core::parser::{self, lint, PieceKind};

let source = "x = SUBSTRNG(\"abc\", 2) // typo";
// every piece the lexer reads, whitespace and comments included; never fails
let comment = parser::pieces(source).into_iter().find(|p| p.kind == PieceKind::LineComment).unwrap();
assert_eq!(comment.text(source), "// typo");
// calls of ALL-CAPS functions the runtime does not have, with the nearest known name
let program = parser::parse(source, "x.tee").unwrap();
let unknown = lint::unknown_functions(&program, &lint::known_names(&[]));
assert_eq!(unknown[0].suggestion.as_deref(), Some("SUBSTRING"));
// the reference of a built-in, in English and Korean
let d = docs::doc("SUBSTRING").unwrap();
assert_eq!(d.signature, "SUBSTRING(s, start, [length])");
assert_eq!(docs::parameters(d.forms()[0]), ["s", "start", "[length]"]);
```

- `parser::pieces(source)` cuts the source into `Piece`s (`kind`, byte `start` and `end`)
  without gaps: keywords, identifiers, integers, strings, symbols, line and block comments,
  whitespace. Text the lexer cannot read is an `Invalid` piece — one character, or a string left
  open, to the end — and the pieces go on after it, where the runtime stops at the first. A
  decimal is two integers around a `.`, as the grammar reads it.
- `parser::lint::unknown_functions(program, known)` is the playground's check: since spec v0.12.0
  an ALL-CAPS name belongs to the runtime and its host, so a call of one the run does not know can
  only fail. `known_names(externals)` is the catalog, the interpreter-dispatched names and the
  host's ALL-CAPS externals; each finding has the call name's position (line and column from 1,
  byte range) and the nearest known name within edit distance 2.
- `builtin::docs::docs()` and `doc(name)` give each built-in's `BuiltinDoc`: `signature` (the
  forms of a function called in several ways joined by ` | ` or ` / ` — `forms()` splits them,
  `parameters(form)` lists a form's parameters, `[optional]` and `rest...` as written),
  `category`, `description`, `returns`, `failure`, and each of them in Korean (`*_ko`); and
  `brief` (`brief_ko` in Korean), the short reference an editor shows over a call — `params`
  (each parameter, with what to give there), `returns`, `fails` (a runtime error, unless it says
  `.ok=false`) and an `example` (`CALL → VALUE`, the value the call gives, or `CODE  // note`).
  The data is generated from the playground's function panel (`tools/builtin-docs.mjs`).

## On wasm32

The core builds for `wasm32-unknown-unknown` with the `regex` feature (`shell` is compiled out
there). It has no threads, file system, clock or entropy of its own: the default platform is
`UnavailablePlatform` and the default clock a `VirtualClock`, so a wasm host installs its own
(as `crates/propertee-wasm` does) and drives runs with `poll`. The call depth is 64 there too, and
the interpreter recurses on the JavaScript engine's stack, so a stack budget per poll is on by
default (`DEFAULT_POLL_STACK_BUDGET`, 256 KiB of linear-memory shadow stack, which V8's own stack
follows at about 1.2–2.5 times): a recursion nested too deeply per level ends with the same depth error
before V8's stack overflows. The budget holds on V8's default stack (Node, Chrome's main thread);
a host with a smaller stack lowers it with `set_stack_budget` — in Chrome 154's dedicated workers
the largest budget that still ends every measured recursion with the error was 247 KiB, so the
wasm engine's glue gives browser workers 160 KiB (see `BUILD.md`). Host work completes through
`register_external_future`-style futures. Measured on 2026-11-17 over 24 processes per V8 tier:
the default budget has a 1.42x margin for the worst shape and ends no run of 2,520 with a trap;
`x = f(n - 1)` nested in 10 `if` blocks still reaches 64 levels, in 64 blocks it stops at 16–21.
Loops cost more per level: `return 1 + f(n - 1)` nested in 10 loops stops at 53 in a run and 46 in
a debug run (2026-11-18; see `BUILD.md`).

## A complete example

This program, compiled and run against this repository's crate (2026-11-17), wires most of the above:

```rust
use propertee_core::coop::{HostFuture, VirtualClock};
use propertee_core::host::{DefaultPlatform, DirEntry, FileStat, HttpRequest, HttpResponse, PlatformProvider};
use propertee_core::module::{ModuleRequest, ModuleSource, ResolveError};
use propertee_core::{Engine, Obj, Value};
use std::io;
use std::sync::Arc;

/// The default platform with HTTP answered by the host (e.g. a TLS-capable client).
struct MyPlatform(DefaultPlatform);

impl PlatformProvider for MyPlatform {
    fn env(&self, name: &str) -> Option<String> { self.0.env(name) }
    fn file_exists(&self, p: &str) -> bool { self.0.file_exists(p) }
    fn mkdir(&self, p: &str) -> io::Result<()> { self.0.mkdir(p) }
    fn write_file(&self, p: &str, c: &str) -> io::Result<()> { self.0.write_file(p, c) }
    fn append_file(&self, p: &str, c: &str) -> io::Result<()> { self.0.append_file(p, c) }
    fn write_bytes(&self, p: &str, b: &[u8], append: bool) -> io::Result<()> { self.0.write_bytes(p, b, append) }
    fn read_lines(&self, p: &str, s: u64, n: u64) -> io::Result<Vec<String>> { self.0.read_lines(p, s, n) }
    fn read_file(&self, p: &str) -> io::Result<String> { self.0.read_file(p) }
    fn file_info(&self, p: &str) -> io::Result<FileStat> { self.0.file_info(p) }
    fn list_dir(&self, p: &str) -> io::Result<Vec<DirEntry>> { self.0.list_dir(p) }
    fn list_dir_matching(&self, p: &str, pat: Option<&str>) -> io::Result<Vec<DirEntry>> { self.0.list_dir_matching(p, pat) }
    fn list_dir_names(&self, p: &str, pat: Option<&str>) -> io::Result<Vec<DirEntry>> { self.0.list_dir_names(p, pat) }
    fn delete_file(&self, p: &str) -> io::Result<()> { self.0.delete_file(p) }
    fn read_at(&self, p: &str, o: u64, b: &mut [u8]) -> io::Result<Option<usize>> { self.0.read_at(p, o, b) }
    fn http_request(&self, r: &HttpRequest) -> Result<HttpResponse, String> {
        Ok(HttpResponse { status: 200, body: format!("{} {}", r.method, r.url), headers: vec![] })
    }
}

fn main() {
    let mut e = Engine::new();
    e.register_external("BLOCKING", |a| Ok(Value::from(format!("blocking {}", a.len())))).unwrap();
    e.register_external_future(
        "LATER",
        Arc::new(|a: Vec<Value>| -> HostFuture<Result<Value, String>> {
            let n = a.first().and_then(Value::as_f64).unwrap_or(0.0);
            Box::pin(async move { Ok(Value::Dec(n * 2.0)) })
        }),
    )
    .unwrap();
    e.set_module_resolver(Some(Arc::new(|req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Ok((req.module_id == "lib").then(|| ModuleSource {
            module_id: "lib".into(),
            version: Some(1),
            source_id: "lib.tee".into(),
            source: "function twice(x) do\n    return x * 2\nend\n".into(),
        }))
    })));
    e.set_platform(Arc::new(MyPlatform(DefaultPlatform::new())));
    e.set_clock(Arc::new(VirtualClock::new(1_760_000_000_000, 540)));
    e.set_hidden_keywords(["debug"]);

    let src = r#"import lib as lib
PRINT(BLOCKING(1, 2).value, LATER(21).value, lib::twice(4))
r = HTTP_GET("https://example.com/x")
PRINT(r.ok, r.value.body)
t = MILTIME()
SLEEP(60000)
PRINT(MILTIME() - t, DATE())"#;
    print!("{}", e.run(src, &Obj::new()).unwrap());
}
```

It prints:

```text
blocking 2 42 8
true GET https://example.com/x
60000 2025-10-09
```

(the virtual clock starts at 2025-10-09 in UTC+9 and `SLEEP(60000)` takes no wall time).
