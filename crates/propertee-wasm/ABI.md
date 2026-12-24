# propertee.wasm ABI (revision 2)

`crates/propertee-wasm` builds `propertee-core` for `wasm32-unknown-unknown` behind a small C ABI —
no wasm-bindgen, no WASI ([`docs/PORTING_PLAN.ko.md`](../../docs/PORTING_PLAN.ko.md) D6, §3.8).
`web/propertee.js` is the reference driver (browsers and Node, zero dependencies). This document is
the contract between the two; `pt_version` reports its revision as `abi` (bumped on any incompatible
change; an added export or config key is compatible, so a driver that uses one checks that the build
has it).

Revision 2 (Java 0.47.0, spec v0.37.0; 2026-11-17): every `column` the engine hands the host counts
from 1, as `line` does and as the messages and the error an `onerror` block names do — a run's error, a syntax error,
a validation finding, a paused frame and its call sites (revision 1 counted from 0) — and a file
operation's error reply names the path that failed, from which the engine words the error as Java
does (`No such file or directory: <path>`, spec v0.27.0; §Calls), where revision 1 showed the
message as it was. With it came compatible changes: an error reply may carry a `reason` (§Calls),
a failed run whose `onerror` handler ran has `handler` beside `error` (§Outcome), and the default
call depth is 64, Java's (§Config).

Spec v0.43.0 (Java 0.57.0; 2026-12-17) added, compatibly within revision 2, the call
`file.writeBytes` — a file written in an encoding other than UTF-8, as bytes — and moved the
engine's text reads to `file.readAt`: it decodes a file's bytes itself, strictly, so that a file
that is not valid UTF-8 is an error naming its line on every host, and it no longer sends
`file.read` (§Calls). A host whose files are text keeps working for UTF-8 (the glue reads such a
file's UTF-8 through `readFile`); only writing another encoding needs `fs.writeBytes`.

Changes against the plan (§3.8), forced by the synchronous host traits (`PlatformProvider`,
`ModuleResolver` and `TaskRunner` are synchronous in the core): file/ENV/module operations are a
synchronous `call` import (+ `reply` to copy the answer) instead of async requests; only HTTP,
host externals and debugger pauses are asynchronous `request`s, whose ids Rust allocates; a `-3`
poll code separates "poll again now" from "done"; `pt_run_breakpoints` edits a debug run's
breakpoints; `pt_host.panic` carries a panic's message out before the trap.

## Conventions

- Pointers and lengths are `i32` on the wire (`usize` in Rust); JS reads pointers with `>>> 0`.
- Text is UTF-8 in linear memory, passed as `(ptr, len)`; never NUL-terminated.
- Values cross as **PT-JSON** (§Values); requests, replies and configuration are JSON objects.
- After any export call, JS must re-create its `Uint8Array` views: the call may have grown memory.
- Exports never panic on bad input: malformed text is reported (`-8` / handle `0` + message).

## Instances, traps, handles

The wasm profile builds with `panic = "abort"`: a panic — or the JS engine's call-stack limit
("Maximum call stack size exceeded") — traps, and the instance's memory is then unusable (locks may
be held, the shadow-stack pointer is wherever it was). The interpreter's recursion runs on that JS
call stack (about 1–3 KB of it per user-function call level in V8, up to about 100 KB when the call
sits in the deepest statement or expression nesting the parser accepts), so two guards stop a deep
recursion first, with the positioned runtime error `Function calls exceeded maximum depth (N). Check
for a function that calls itself without end.` at the call site: the call depth (`cfg.maxCallDepth`,
default 64, Java 0.47.0's limit — ordinary recursion stops here, N = 64, as in the jar) and the
stack budget of every poll (`cfg.stackBudget`, default 256 KiB of linear-memory shadow stack, which
V8's own stack follows at about 1.2–2.5 times). Within the budget every recursion shape of the
core's `interp_stack.rs` reaches 149 levels or more and `x = f(n - 1)` inside 10 nested `if` blocks
79, so they meet the count; a recursion nested so deeply per level that 64 levels do not fit stops
at the budget, at a smaller N — the depth it reached — where the jar goes on to 64. A `loop` costs
more per level than an `if`: `return 1 + f(n - 1)` inside 10 nested `loop` blocks stops at 53 (46 in
a debug run), `x = f(n - 1)` inside 64 nested `if` blocks at 21 (16). The defaults are measured for
V8's default stack (Node, Chrome's main thread): every recursion shape of
`web/test/depth-probe.mjs`, up to a call inside the deepest nesting the parser accepts, ends with
the error instead of a trap, with 1.42x to spare for the worst shape in the lowest of 24 processes
per V8 tier (the largest trap-free budget varies by a few percent between processes; BUILD.md;
2026-11-17); on Chrome's main thread with 1.90x (Chrome 154, 2026-11-17). A browser worker may have
less stack: in Chrome's dedicated workers (about half the main thread's) the default budget does not
hold — the heaviest shapes trap below it (247 KiB) — so the glue gives runs 160 KiB there by default
(its `stackBudget` load option, `'auto'`; §The glue). The budget assumes `pt_run_poll` is called
from a shallow JS stack (an event-loop task, as the glue does). Hence:

- **One instance per run.** The glue compiles the module once and instantiates it for every run,
  dropping the instance when the run ends; a trap ends only that run (outcome kind `trap`).
- A separate long-lived instance answers `pt_version`/`pt_validate`; it is re-created after a trap.
- A panic hook calls `pt_host.panic(ptr, len)` with the message (e.g. `panicked at …: not yet
  implemented: …`) right before the trap, so the trap can be explained.
- Handles are `u32 > 0`, counted up and never reused while live: a stale handle is `-4`. One
  instance can host several runs (the handle table keeps them apart) for an embedder that accepts
  the shared fate of a trap.
- **Re-entrancy.** `pt_run_poll` checks the run out of the table for the duration of the poll, so
  host callbacks made during a poll (imports) may call `pt_run_abort`, `pt_host_complete`,
  `pt_run_free` (deferred until the poll returns) re-entrantly; for that run `pt_run_poll` and
  `pt_run_breakpoints` answer `-5` (busy) and `pt_run_outcome` `-6`. Every other export may be
  called too, including `pt_run_new` and `pt_run_poll` of other runs of the instance (such a poll
  runs on top of the outer one on the same JS stack, and the outer poll's stack budget still
  applies — the stricter limit wins — so a recursion that the budget ends stops there a level or
  more earlier than when it is polled from the event loop). The same
  holds for the imports `pt_run_new` makes (module resolution): the run being created is busy.
  The glue re-enters only to abort (and answer pending debugger pauses); it completes requests
  asynchronously. `web/test/abi-fuzz.mjs` checks this with random call sequences, re-entering
  `pt_run_abort`, `pt_run_free`, `pt_run_poll` (of the run itself and of others),
  `pt_run_outcome`, `pt_host_complete`, `pt_run_breakpoints`, `pt_version`, `pt_validate` and
  `pt_alloc`/`pt_free`; `web/test/engine-checks.mjs` checks a re-entrant `pt_run_new` (a run
  created, run to its end and freed from an import of another run's poll, and from the
  `module.resolve` call of a `pt_run_new`, the creating run busy meanwhile).
- **Misuse.** `pt_free` of a pointer that is not a live `pt_alloc` buffer of that length is
  undefined behavior: the allocator usually notices (a double free or a foreign pointer traps the
  instance) but cannot notice a stale pointer whose memory was handed out again.

## Exports

| export | signature | result |
|---|---|---|
| `pt_alloc` | `(len) → ptr` | `len` zeroed bytes for JS to fill (`len` may be 0); `0` when they cannot be had (over 2 GiB, or memory cannot grow that far) — the instance stays usable |
| `pt_free` | `(ptr, len)` | frees a `pt_alloc` buffer (exactly its `len`); `0` is ignored |
| `pt_result_ptr` / `pt_result_len` | `() → ptr` / `() → len` | the last text result (valid until the next export that produces one) |
| `pt_version` | `() → len` | `{"version","specVersion","javaBaseline","abi"}` → result buffer (`abi`: 2) |
| `pt_validate` | `(src, src_len, cfg, cfg_len) → len \| -8` | the validation report (§Validate) → result buffer; `-8`: message there |
| `pt_run_new` | `(src, src_len, cfg, cfg_len) → handle` | `> 0`; `0` = malformed source/cfg (message in the result buffer) |
| `pt_run_poll` | `(handle) → code` | §Poll |
| `pt_run_outcome` | `(handle) → len \| -4 \| -6` | the outcome JSON (§Outcome) → result buffer; `-6` = not finished |
| `pt_host_complete` | `(handle, req, ok, ptr, len) → 1 \| 0 \| -4` | completes request `req` (§Requests): `ok != 0` with its payload, else with an error message; `0` = no such pending request (finished, cancelled by an abort, or never issued) |
| `pt_run_abort` | `(handle) → 1 \| -4` | aborts the run; its next polls unwind it (code `-2`) |
| `pt_run_free` | `(handle) → 1 \| -4` | forgets the run (finished or not) |
| `pt_run_breakpoints` | `(handle, ptr, len) → 1 \| -4 \| -5 \| -7 \| -8` | replaces a debug run's live breakpoints with `{"breakpoints":[…],"sourceBreakpoints":{"<sourceId>":[…]}}`; `-7` = not a live debug run |
| `pt_heap_live` | `() → bytes` | diagnostic, not needed to drive runs: the bytes the module's allocator has handed out and not taken back — the sizes of the live allocations, `pt_alloc` buffers included; free blocks and the allocator's own bookkeeping are not counted (unsigned: read it with `>>> 0`). An instance that repeats the same work ends it with the same count however its free blocks lie, which the size of linear memory cannot promise: leak checks compare it (`web/test/abi-fuzz.mjs`). Added in revision 1 on 2026-10-20: an older build lacks it |

A syntax error, a load-time rejection (hidden keyword / ignored function, spec v0.14.0; a broken
load-time rule of spec v0.37.0, such as a misplaced `onerror`), props the language cannot hold
(§Values) or an import failure is not a `pt_run_new` failure: the run finishes at its first poll
with that outcome.

## Poll

`pt_run_poll(handle)` advances the run (never blocks) and says what to do next:

| code | meaning | driver |
|---|---|---|
| `0` | done | read `pt_run_outcome`, then `pt_run_free` |
| `n > 0` | every fiber waits; the earliest SLEEP is due in `n` ms | `setTimeout(n)` — but poll earlier when a request completes or on abort |
| `-1` | waiting for the host: a request is pending (HTTP, an external, a debugger pause) | poll after the next `pt_host_complete` (or an abort) |
| `-2` | done, aborted | as `0` (the outcome is `{"ok":false,"error":{"kind":"aborted",…}}`) |
| `-3` | the poll budget is used up (or a sleeper is due right now): nothing is waiting | yield to the event loop (`setImmediate` / `MessageChannel`), then poll again |
| `-4` | unknown handle | — |
| `-5` | busy (re-entrant poll) | — |

Every run has a **poll budget** (`cfg.pollBudget`, default 5 000 interpreter steps — statements
and loop iterations; about 7–10 ms of fixture-like code in Node 25, see BUILD.md): a long computation
returns `-3` regularly, so the page stays responsive and `pt_run_abort` lands mid-computation.
Slicing never changes execution order. The budget counts steps, not time: one expensive step (a
SORT of a huge array) still runs to its end. Polling a finished run returns its final code again.

## Imports (module `pt_host`)

| import | signature | glue |
|---|---|---|
| `now_ms` | `() → f64` | `performance.now()` — monotonic (SLEEP deadlines) |
| `wall_ms` | `() → f64` | `Date.now()` (MILTIME) |
| `tz_offset_min` | `(epoch_ms: f64) → i32` | `-new Date(ms).getTimezoneOffset()` (DATE/TIME, DST-correct at that instant) |
| `random` | `() → f64` | a double in [0, 1) from `crypto.getRandomValues` (53 bits), else `Math.random()`; seeds RANDOM |
| `out` | `(handle, ptr, len)` | one PRINT line (no newline) |
| `err` | `(handle, ptr, len)` | one diagnostic line (`[THREAD ERROR] …`, `[MONITOR ERROR] …`, `[HANDLER ERROR] …`, loop-limit warnings), and the report `Runtime error: <positioned>` of a failure the `onerror` handler follows, before the handler runs (§Outcome) |
| `call` | `(handle, ptr, len) → i32` | a synchronous host operation (§Calls): returns the reply's length and keeps the reply pending; `< 0` = no reply |
| `reply` | `(dst)` | copies the pending reply (exactly the length `call` returned) to `dst` |
| `request` | `(handle, req, ptr, len) → i32` | an asynchronous request (§Requests) with Rust-allocated id `req`; `1` accepted, `0` refused (the run sees an error at once) |
| `panic` | `(ptr, len)` | the panic message, right before the trap; also `memory allocation of N bytes failed` when an allocation fails (std's out-of-memory abort runs no panic hook) — a trap follows unless the engine could do without the memory, so a report only explains a trap of the same export call |

Imports must not throw (an exception unwinds wasm frames without running Rust code — a trap in
effect); the glue catches host-callback errors.

## Config (`pt_run_new`)

A JSON object (empty text = all defaults); unknown keys are ignored, a key of the wrong type is
an error naming it (`cfg.args must be an array of strings, …`).

| key | default | meaning |
|---|---|---|
| `sourceId` | `<memory>` | entry source id (error positions, debug snapshots) |
| `props` | `{}` | host-injected properties (`-p`; `_PROPS`) — PT-JSON; one holding a number the language cannot hold fails the run (§Values) |
| `args` | `[]` | `_ARGS` strings |
| `hidden` / `ignored` | `[]` | hidden keywords / ignored functions (load-time rejection) |
| `externals` | `[]` | host functions served by `external` requests (the glue defaults it to `Object.keys(host.external)`) |
| `modules` | `false` | install the host module resolver (`module.resolve` calls; the glue defaults it to `!!host.resolveModule`); without one `import` fails with the core's error |
| `http` | `true` | HTTP builtins over `http` requests; `false` leaves the platform's (none: transport failure) |
| `loopLimit`, `loopLimitWarns` | 1000, `false` | `Engine::set_loop_limit(_warns)` |
| `fileLinesLoadLimit`, `fileLinesMaxLine` | 64 MiB, 16 MiB | `Engine::set_file_lines_limits` |
| `clock` | host | `"host"`, or `{"type":"virtual","wallBaseMs","offsetMinutes"}` — the core's `VirtualClock` (SLEEP is instant and deterministic; tests) |
| `pollBudget` | 5 000 | steps per poll (`0` = unlimited) |
| `maxCallDepth` | 64 | user-function call depth limit (`Engine::set_max_call_depth`, at least 1): Java 0.47.0's fixed 64 (revision 1: 128) — the call that would be the 65th fails at its call site with `Function calls exceeded maximum depth (64). Check for a function that calls itself without end.`, as in the jar; another value leaves the jar's behaviour (the error names it). The JS engine's stack, not linear memory, bounds recursion on wasm — raise it only together with `stackBudget`, for a host known to have a bigger stack (BUILD.md) |
| `stackBudget` | 262 144 | bytes of linear-memory shadow stack one poll may use (`Execution::set_stack_budget`; the core's `DEFAULT_POLL_STACK_BUDGET`): a user-function call made beyond it fails with the positioned depth error, naming the depth reached; `0` = no stack guard (only `maxCallDepth`). Sized for V8's default stack (about 984 KB); a host with a smaller JS stack lowers it (163 840 holds every measured shape on a 500 KB V8 stack and in Chrome's dedicated workers, where 262 144 does not; the glue's `SMALL_STACK_BUDGET`, which its `stackBudget` load option, `'auto'` by default, picks in browser workers — then `x = f(n - 1)` inside 10 nested `if` blocks stops at 62 levels (49 in a debug run), `return 1 + f(n - 1)` there at 59 (47), and inside 10 nested `loop` blocks, which cost more per level, at 33 (29), below the count), one with a bigger stack may raise it. A revision-1 build from before the key ignores it (unknown keys are ignored) |
| `debug` | absent | a debug run (Java `Session.eval` with a debugger): `true` or `{"pauseAtEntry","breakpoints":[lines],"sourceBreakpoints":{"<sourceId>":[lines]}}` |

The engine for a run: the web platform (§Calls), the host clock (or a virtual one), RANDOM
re-registered over a host-seeded splitmix64 generator (same semantics and errors as the catalog's),
`HTTP`/`HTTP_GET`/`HTTP_POST` re-registered as async builtins (`builtin::http::try_build_request` +
`response_value` — the native builtins' values exactly), each external as
`register_external_future`, SHELL left to the default `UnsupportedTaskRunner` (`SHELL() requires a
host-provided TaskRunner in this environment`; a host may serve its own SHELL as an external, as the
playground's mock does).

## Outcome (`pt_run_outcome`)

```
{"ok":true,"result":<PT-JSON>,"returnValue":<PT-JSON>,"hasExplicitReturn":bool}      run
{"ok":true,"result":<PT-JSON>,"echo":<PT-JSON>|null}                                 debug run
{"ok":false,"error":{"kind":"syntax","message":"syntax error at L:C - …","line","column","sourceId","atEof"}}
{"ok":false,"error":{"kind":"runtime","message":"…","positioned":"Runtime Error at line L:C: …","line"|null,"column"|null,"sourceId"|null}}
{"ok":false,"error":{"kind":"runtime",…},"handler":{"kind":"returned"|"failed"|"stopped","value":<PT-JSON>,"error":{"kind":"runtime",…}}}
{"ok":false,"error":{"kind":"aborted","message":"Run aborted"}}
{"ok":false,"error":{"kind":"debugQuit","message":"Run aborted from the debugger"}}
```

- `result` is `Outcome::result()` — the top-level `return` value, else the final `result`
  global, else `{}` (value-model §8; what `propertee2 --result-only` prints).
- `line` and `column` count from 1, as the message and `positioned` give them (`L:C`) and as
  the `line` / `column` of the error an `onerror` block names do (spec v0.37.0); a runtime error has both `null` when it has no
  position (one raised outside a script: props the language cannot hold, §Values).
- `positioned` is exactly what the CLI prints after `Runtime error: ` (the conformance harness
  appends `Runtime error: <positioned>\n` to the merged output, like Java `Engine.run`).
- **`handler`** (spec v0.37.0; Java `TeeError.handler()`, `HandlerOutcome`): present only when
  the script's `onerror` handler ran after the run's runtime error — in a run and a debug run
  alike; no key when no handler ran. `error` is the original error, unchanged in shape; `kind` says
  how the handler ended: `returned` (it reached its end or a `return`; `value` is what it returned,
  `{}` without a `return`), `failed` (an error ended it, reported as `[HANDLER ERROR] …` on `err`;
  `error` is that error, in the shape above, and `value` `{}`) or `stopped` (the host aborted the
  run while the handler ran; `value` `{}`). The run fails in every case, and its poll code is `0`,
  not `-2`, even when stopped: failed or stopped is settled when the error happens (an abort before
  the error ends the run as `aborted`, and the handler does not run). The engine reported the error
  before the handler started, as the line `Runtime error: <positioned>` on the run's `err` import
  (it sets no failure reporter), so the handler's output follows it: **a host that shows a run's
  error itself skips an outcome with `handler`** — the conformance harness then appends nothing,
  like Java `Engine.run`. A returned value is materialized; one that still cannot be written (it
  contains itself) is reported as a `failed` handler whose error says so, so the outcome stays
  JSON.
- A debug run is a session snippet, which has no `Outcome`: `echo` is the session's echo (a
  top-level `return`'s or a trailing bare expression's value — a final `PRINT(…)` statement echoes
  `{}`); `result` is the echo unless it is the plain `{}` "nothing", else the `result` global,
  else `{}`.
- The glue adds two kinds of its own: `trap` (`message` = the panic message, the failed
  allocation's `memory allocation of N bytes failed`, or the JS error, e.g. `engine trap: Maximum
  call stack size exceeded`) and `config` (`pt_run_new` returned 0, or the cfg cannot be JSON).

## Validate (`pt_validate`)

cfg: `{"sourceId","hidden","ignored","externals","lint"}` (`sourceId` as for runs: absent or blank is
`<memory>`, Java `Engine.validate`). Report:
`{"ok", "problems":[…], "violations":[…]}` — `violations` are Java `Engine.validate`'s strings
(`line L:C: 'X' is not available in this environment`, dead branches included); `problems`
(propertee-js `checkScript` shape) hold `{"kind":"syntax","line","column","message"(detail),
"fullMessage","atEof","sourceId"}` (the first syntax error; the other passes then do not run),
`{"kind":"load","line","column","message"}` for the first violation of the load-time checks of
spec v0.37.0 (Java `LoadChecks`: `'onerror' must come right after the imports`, a `return` value
on a later line, a `break` or `continue` outside a loop — the error a run is refused with;
`checkScript` lists every one, the core's walk gives the first; revision 2),
`{"kind":"restricted","line","column","message","name"}`, and
`{"kind":"unknown-function","line","column","message","name","suggestion"|null}` for each call
of an ALL-CAPS name that is neither a builtin, an interpreter-dispatched name nor in `externals`
(spec v0.12.0: such a call can only fail), with the nearest known name within edit distance 2.
Lines and columns count from 1, as in the messages. No code runs; the interpreter is not
involved.

## Calls (synchronous host operations)

The core's `PlatformProvider` and `ModuleResolver` are synchronous traits (the interpreter runs
host-gated builtins through `CoopHandle::blocking`, inline on wasm), so each operation is one `call`:

| op | request | success payload |
|---|---|---|
| `env` | `{"op":"env","name"}` | a JSON string, or `null` when unset |
| `file.exists` | `{"op":"file.exists","path"}` | `true` / `false` (an error counts as `false`) |
| `file.mkdir` | `{"op":"file.mkdir","path"}` | anything (create with parents; no error if present) |
| `file.write` / `file.append` | `{"op":…,"path","content"}` | anything (the text, to be stored as UTF-8) |
| `file.writeBytes` | `{"op":"file.writeBytes","path","append","bytes":[…]}` | anything — the bytes as they are (each a number 0–255), replacing the file or, with `"append":true`, added to it: `WRITE_FILE`, `WRITE_LINES` and `APPEND_FILE` in an encoding other than UTF-8 (spec v0.43.0; the engine has encoded the text, so nothing is written when a character has no bytes) |
| `file.readAt` | `{"op":"file.readAt","path","offset","length"}` | **raw bytes** of the file at `offset` (fewer only at the end, none at or past it) — every text read: `FILE_LINES` streams files this way, and `READ_FILE`, `READ_LINES` and `READ_JSON_FILE` read a file's bytes to the end (1 MiB a call; a window of `READ_LINES` stops once it has its lines) and decode them in the engine, strictly |
| `file.read` | `{"op":"file.read","path"}` | the content as a JSON string — no longer sent since spec v0.43.0 (2026-12-17); the glue still answers it |
| `file.info` | `{"op":"file.info","path"}` | `{"type":"file"\|"dir","size"(bytes),"modified"(epoch ms)}` |
| `file.list` | `{"op":"file.list","path"}` | `[{"name","type","size"}]`: every entry, hidden ones too — `LIST_DIR`'s options are applied to the answer (Rust sorts them in Java `String.compareTo` order) |
| `file.delete` | `{"op":"file.delete","path"}` | anything (fails for a directory or a missing file) |
| `module.resolve` | `{"op":"module.resolve","moduleId","version"\|null}` | `null` (not found → `Module '<request>' was not found`) or `{"moduleId","version","sourceId","source"}` |

`module.resolve` calls come from `pt_run_new`, for the script's imports and for those of the
modules it imports (spec v0.47.0), one for each id and version asked for however many sources
import it; `"version":null` and the version it resolves to are two requests. `sourceId` names the
module in errors, breakpoints and snapshots, so each module and version needs its own.

Reply framing: one status byte, then the payload — `0` success (JSON, or raw bytes for
`file.readAt`); `1` error with `{"kind","message"[,"reason"]}`. **Errors** carry an `io::ErrorKind`
name — `NotFound`, `PermissionDenied`, `AlreadyExists`, `IsADirectory`, `NotADirectory`,
`DirectoryNotEmpty`, `InvalidInput`, `InvalidData`, `Unsupported`, `UnexpectedEof`, anything else
`Other`.

A **file operation**'s (`file.*`) `message` is the path that failed: the request's `path` as it
came (an empty message stands for it), or the one Java names instead — `Files.createDirectories`
names the absolute path of the directory it could not make. The engine words the error as the
default platform does, after Java's file API (spec v0.27.0, `host::FileError`): a builtin's error
Result is `<reason>: <path>`, the path as Java's `Path` prints it (repeated and trailing `/`
dropped; FILE_INFO names a missing path as it was given). The reason is the reply's `reason` — a
text of the host's own, the C library's `strerror`, e.g. `Operation not permitted` for EPERM,
which Java does not count as `PermissionDenied` — or else the kind's:

| kind | the script sees |
|---|---|
| `NotFound` | `No such file or directory: <path>` |
| `PermissionDenied` | `Permission denied: <path>` |
| `AlreadyExists` | `File exists: <path>` |
| `NotADirectory` | `Not a directory: <path>` |
| `DirectoryNotEmpty` | `Directory not empty: <path>` |
| `IsADirectory` | `Is a directory: <path>`; but reading a directory (`file.readAt`, `file.read`) is `Is a directory` alone and deleting one `is a directory: <path>` (the path as given), as in Java |
| any other | the `message` as it is (as in revision 1), or `<reason>: <path>` with a `reason` |

FILE_LINES words its own (`no such file`, `permission denied`, `it is a directory`). No operation
works on two files, so a reply names one path. Revision 1 showed the message verbatim: a host that
sent the path for the five kinds of the table gets Java's text now, one that sent Java's whole text
for `IsADirectory` must send the path instead. `env` and `module.resolve` errors keep their
message: for `module.resolve` an error of kind `Resolution` is the resolver's own message (Java
`ModuleResolutionException`), any other becomes `Cannot resolve module '<request>': <message>`.
Without a file system the glue answers `Unsupported: file I/O is not available in this
environment`.

## Requests (asynchronous)

`request(handle, req, json)`; the fiber is BLOCKED (other fibers keep running) until JS calls
`pt_host_complete(handle, req, ok, payload)` — then `pt_run_poll` again.

| kind | request | completion |
|---|---|---|
| `http` | `{"kind":"http","method","url","headers":[[name,value],…],"body":null\|"…","timeoutMs"}` (`timeoutMs` already defaulted to 30 000) | ok: `{"status","body","headers"}` (`headers` an object or `[name, value]` pairs, order kept); error: the transport failure detail (the script sees `status 0`, body `HTTP request failed: <detail>`) |
| `external` | `{"kind":"external","name","args":[…]}` (PT-JSON, materialized; objects in the script's key order) | ok: the return value as JSON (→ `Result.ok`; its objects' key order is the order the script then sees); error: the message (→ `Result.error`) |
| `debug` | `{"kind":"debug","snapshot":{…}}` | `continue`, `step_into`, `step_over`, `step_out` or `quit` (anything else, or an error, continues) |

An abort resumes fibers blocked in `http`/`external` requests at once (their completions become
unknown); a debugger pause is NOT released by an abort (the paused fiber holds the baton): the glue
answers pending `debug` requests with `quit` when it aborts. The run then ends as `debugQuit`,
whichever of the answer and `pt_run_abort` comes first; a pause answered `continue` after an abort
ends as `aborted`. A fiber can still make a request after the abort (it may reach one more
statement — a debugger stop, an external or HTTP call — before its next abort check): the glue
answers such a request itself (`quit`, or an error) without calling the host, so no pause is shown
and no host work starts after Stop.

**Debug snapshot**: `{"reason":"debug"|"step"|"breakpoint","threadId"(0 = main),"threadName",
"sourceId","line","column","statement"(first line, ` …` when longer),"callStack":[{"function",
"sourceId","line","column"}],"returns":[{"function","value"}],"vars"(the innermost local frame;
`{}` at top level),"globals"}`. Lines and columns count from 1, as the jar's debugger shows them
(`at line 5:1: a = f(1)`; revision 2). A pause in the `onerror` handler shows the name it gives the error among the
globals. Values are PT-JSON, but a pause reads no file: a `FILE_LINES` array not read yet, at any
depth, shows as the string `"<lines of 'PATH', not read yet>"` and stays unread, so the run goes
on exactly as it would without the pause (the jar's REPL debugger
reads nothing at a pause either; its DAP reads such an array in place when the client asks for
the variables, and the run then sees it loaded). An array already read shows its lines; a value
that cannot be written (one that contains itself) shows as `"<unreadable: …>"`. The markers are
plain JSON strings, so a string value whose text is exactly a marker's reads the same: a host
cannot tell them apart (the playground's variables panel shows both as markers). The keys of
`vars` and `globals` are variable names (identifiers, never integer-like), so `JSON.parse` keeps
their order; the values' own objects need the glue's ordered decoding (§Values). Evaluating
expressions in the paused frame is not offered on wasm (plan §8.2-5).

## Values (PT-JSON)

Rust → JS: `TeeFormat.json` (`JSON_FORMAT`) byte for byte for every value JSON_FORMAT writes —
compact, objects in the script's key order (insertion order, Java's `LinkedHashMap`), escapes
`\" \\ \n \r \t \b \f`, other control characters `\u00xx`; ProperTee numbers display as ECMA-262
`Number::toString`, which is JavaScript's own, and an integer (at most ±9,007,199,254,740,991,
2^53 − 1: spec v0.33.0) is written in full, so `JSON.parse` reads it exactly. Arithmetic never
makes a number JSON lacks (spec v0.36.0: a result that would be ±Infinity or NaN is the error
`Number overflow: …`, also `x + 1` or `x - x` for an infinite `x`), but a decimal literal past the
double range reads as ±Infinity, as in Java (`DecimalAtom`: `1`, 400 zeros, `.0`), and such a
value — negated, stored, put in a container — can reach an outcome, an external's arguments or a
snapshot. It is written `1e999`/`-1e999`, which `JSON.parse` and the glue's `parsePtJson` read
back as ±Infinity (JSON_FORMAT refuses it: `JSON_FORMAT() value is Infinity, which JSON cannot
represent`; so does the jar's `--result-only` for a result). No script value is NaN; a value a
Rust host builds itself writes NaN as `null`. FILE_LINES arrays are read on the way (Java
`Values.materialize`), except in a debug snapshot (§Requests). The genuine-Result brand is
invisible, as in JSON_FORMAT.

`JSON.parse` does not keep that key order: a JS object lists integer-like keys (array indices
`"0"` … `"4294967294"`) first, in ascending order, then the others in insertion order. So
`JSON.stringify(JSON.parse(x))` is not the reference output once an object has such keys out of
ascending order: `{"b":1,"10":2,"2":3}` comes back as `{"2":3,"10":2,"b":1}`. The glue keeps plain
objects by default (as before) and offers both order-preserving forms: the PT-JSON text of every
value (`outcome.resultJson`, a handler's `valueJson`, an external's `argsJson`, a pause's
`snapshotJson`), and with `load(…, { ordered: true })` objects decoded as Maps in the text's order
(`parsePtJson` decodes any such text the same way). The playground uses the Maps: its result,
variables panel and SHELL mocks keep the script's order.

JS → Rust: parsed by the core's `JsonParser` port (RFC 8259 strictly, spec v0.35.0) — a number
without `.`/`e`/`E` within ±9,007,199,254,740,991 is an integer, anything else a decimal (so a JS
`2.0` arrives as the integer `2`, and a JS integer past 2^53 − 1 as the decimal it is, as the core
adopts a Java host's `Long` past the range); `null` is ProperTee `null`; `undefined` results are
sent as `{}`. A number the language cannot hold is refused where a host value enters (spec
v0.36.0, Java `Values.hostNonFinite`), the first one in the order JSON writes the value deciding:
props make the run fail before its first statement with the positionless runtime error
`p is Infinity, which ProperTee numbers cannot represent` (`q.list.2 is …` inside a value, the
property's name first), an external's result is `Result.error("F() result.2 is NaN, …")`. The
glue writes JS ±Infinity as ±1e999 (`hostJson`: cfg, host-function results, call replies), which
the parser reads as ±Infinity and the engine refuses so; JSON has no NaN (`hostJson` writes `null`,
as JSON.stringify does), so the glue refuses a NaN itself, in props and an external's result, with
the same words (`nanRefusal`). Call replies (ENV, files, modules) carry no script values. It writes
a JS `Map` (of any realm, told by Map's brand check — a Proxy of a Map or an object tagged `Map` is
an object to it, as to JSON.stringify) as an object with the Map's keys (`String(key)`) in the
Map's order, in either decoding mode, so a host can answer with an order a plain object cannot hold
(an identity external of the ordered mode hands the script's own order back, as Java's
`callExternal` does). Containers may nest up to `json::MAX_DEPTH` (1,000) levels (spec v0.35.0;
10,000 before) — the cfg text counts too, so `props` values get two levels less; a deeper text is
the parser's `Invalid JSON: nested more than 1000 levels deep at position N` (a cfg: `pt_run_new`
returns 0; an external's answer: `Result.error("invalid result from the host: …")`).

## The glue (`web/propertee.js`)

```js
import { load, hostError, parsePtJson, hostJson, SMALL_STACK_BUDGET, inWorker } from './propertee.js';
const pt = await load(source, {          // ./propertee.wasm next to the glue; or a URL/path/bytes/Response/Module
  ordered: false,                        // true: objects of values as Maps in the script's key order
  stackBudget: 'auto',                   // cfg.stackBudget of runs that set none: 'auto' (default), bytes, or undefined
  instantiate: undefined,                // replaces WebAssembly.instantiate
});
pt.version();                            // { version, specVersion, javaBaseline, abi }
await pt.validate(source, cfg);          // § Validate
const run = pt.createRun(source, cfg, {
  out(line), err(line),                  // default console.log / console.error
  env: { NAME: value } | (name) => value,
  fs: { exists, mkdir, writeFile, appendFile, writeBytes?, readFile, readAt?, info, list, delete },   // synchronous
  resolveModule({ moduleId, version }),  // synchronous: null or { moduleId, version, sourceId, source }
  http(request, { signal }),             // default: fetch (https works; CORS applies in browsers)
  external: { NAME(args, { signal, argsJson }) },   // a value (Maps allowed) or a Promise; throw → Result.error
  debugBreak(snapshot, { signal, snapshotJson }),   // Promise<'continue' | 'step_into' | 'step_over' | 'step_out' | 'quit'>
});
run.done;                                // Promise<outcome> (§Outcome); never rejects for run failures
run.abort();                             // also mid-computation and during SLEEP
run.setBreakpoints(lines, sourceBreakpoints);
```

- **Values and key order** (§Values): `outcome.result` / `returnValue` / `echo` /
  `handler.value`, external `args` and the snapshot's values are `JSON.parse`'s plain objects by
  default — integer-like keys first — and Maps in the script's order with `ordered: true` (the
  envelope objects — the outcome, its `error` and `handler` with the handler's `error`, a snapshot
  with its call stack and its `vars` / `globals` scopes — stay plain). In both modes the PT-JSON
  text of the values is at hand: the outcome's `resultJson`, `returnValueJson` and `echoJson`
  and the handler's `handler.valueJson` (non-enumerable: `JSON.stringify(outcome)`, spreads and
  structured clones leave them out), and `argsJson` / `snapshotJson` in the second argument of an
  external / `debugBreak`. `parsePtJson(text)` decodes such text like `JSON.parse`, objects as
  Maps (exactly JSON's grammar, ±1e999 as ±Infinity, iterative). `hostJson(value)` is the glue's
  writer for what goes to the engine (Maps in their order, ±Infinity as ±1e999, NaN as `null`);
  the engine reads a host's Maps in either mode.
- **A host's number the language cannot hold** (§Values): the engine refuses ±Infinity, which the
  glue sends as ±1e999; a NaN, which JSON cannot carry, the glue refuses itself with the engine's
  words where the engine would — props holding one make `done` the run's positionless runtime
  error (`pt_run_new` is not called), an external that returns one gets `Result.error(…)`.
- **A failure the `onerror` handler followed** (§Outcome): its report reached `err` before the
  handler's output; the glue does not show outcomes, but a host that prints a failed outcome's
  error skips one with `handler`.
- **Stack budget**: the `stackBudget` load option fills `cfg.stackBudget` of every run whose cfg
  sets none (a run's own value wins). It defaults to `'auto'`: `SMALL_STACK_BUDGET` (160 KiB) in a
  browser worker (`inWorker()`: a `WorkerGlobalScope`; Node's `worker_threads` are not) and the
  engine's default elsewhere, so a main thread keeps the default. A whole number of bytes from 0 to
  4 294 967 295 (what the engine takes) is used as given; an explicit `stackBudget: undefined` (or
  `null`) is the engine's default in a worker too; anything else (a negative, fractional or larger
  number, another string) is a `TypeError` from `load` before anything is compiled.
  `Engine.create(module, instantiate, options)` and `new Engine(…)` take the same option. Workers
  get the smaller budget because an earlier depth error beats a trap. Measured with
  `web/test/depth-probe.mjs` part D (the largest budget whose runaway recursion still ends with the
  depth error) in Chrome 154 on macOS (2026-11-17, this engine): main thread 487 KiB (worst shape:
  97 nested objects), so the default has 1.90x there; dedicated worker 247 KiB (129 nested blocks
  or 97 nested objects, a Run; the same in 2 runs), below the default for four shapes, so a worker
  needs the smaller budget, which holds with 1.54x; 0 traps at the defaults in both. On a 500 KB V8
  stack (`node --stack-size=500`;
  2026-11-17, 24 processes per tier) the default traps for some shapes and 160 KiB in none, in each
  V8 tier (`engine-checks.mjs` checks it every time), with 1.09x to spare against the lowest
  process seen (175 KiB: 129 nested blocks, the optimizing tier). With the count at 64 a worker's
  smaller budget stops recursion inside 10 nested blocks below the count too: `x = f(n - 1)` inside
  10 nested `if` blocks at 62 levels (49 in a debug run), `return 1 + f(n - 1)` at 59 (47), and
  inside 10 nested `loop` blocks — a loop costs more per level — at 33 (29).

- `abort()` before the first poll runs nothing: the outcome is `aborted` (the engine would run the
  first statement, or pause at entry, before its first abort check).
- `setBreakpoints(lines, sourceBreakpoints)` replaces a debug run's breakpoints: `lines` of the
  entry source, `sourceBreakpoints` `{ "<sourceId>": [lines] }` (an object or a Map). A line is a
  whole number from 1 to 4 294 967 295; a set with anything else (`0`, `1.5`, the string `'3'`)
  is a `TypeError` at the call and the old breakpoints stay, as the engine would refuse it (`-8`;
  in `cfg.debug` it is a `config` outcome). From a host callback made during a poll (the run is
  busy) it takes effect when the poll returns.
- A `cfg` that JSON cannot carry (a BigInt, a cycle) is a `config` outcome
  (`cfg cannot be sent: …`).
- `fs.readAt` may answer a Uint8Array/Buffer, an ArrayBuffer or other typed array/DataView, an
  array of bytes or a string (its UTF-8); `null` is the end of the file. Without `fs.readAt` the
  glue reads the UTF-8 of `fs.readFile(path)`: a host whose files are text serves every UTF-8 read.
- `fs.writeBytes(path, bytes, append)` receives a `Uint8Array` (spec v0.43.0: a file in an
  encoding other than UTF-8). A host without it answers such a write with
  `Unsupported: files in an encoding other than UTF-8 are not available in this environment`,
  which the script sees as the write's error Result.
- The default `http` (`fetchHttp`) shapes the request like Java's `HttpURLConnection` (the native
  platform's rules, exported as `javaHttpRequest`): the seven methods (`PATCH` →
  `Invalid HTTP method: PATCH`), header name/value checks with Java's messages, restricted headers
  (`Host`, `Content-Length`, `Connection` unless `close`, `Sec-*`, …) dropped, a repeated name
  replaced ignoring case, a body turning `GET` into `POST` (`TRACE` refuses one over `http`, as
  Java's `getOutputStream0` does; over `https` Java connects) and getting
  `Content-type: application/x-www-form-urlencoded` unless set (not for `PUT`), the body sent as
  UTF-8 bytes. To that it adds `Accept-Encoding: identity` unless the request names an
  `Accept-Encoding` (Java sends none and hands a compressed body over as its bytes, which fetch
  would decode). Its timeout (`timeoutMs`) starts again when the response head arrives and at
  every body chunk, so after the head each chunk gets a wait of its own, as Java times each read.
  The first wait, though, covers the connection, the upload, every redirect hop and the whole
  response head, which fetch does in one call: Java times the connect on its own, does not time
  the upload, and times each read of the head and each redirect hop afresh, so a slowly sent head,
  a redirect chain or an upload that together take longer than the timeout fail with
  `Read timed out` under the glue where the jar and the native platform finish (under a 1,000 ms
  timeout: a head sent a header line every 300 ms for 1.5 s, 3 responses that take 600 ms each, an
  8 MiB upload that the server reads in about 7 s). The glue keeps `redirect: 'follow'`, since
  browsers answer `redirect: 'manual'` with an opaque response and a Node-only path would make
  Node and browsers differ. The response body is decoded as the jar decodes it, Java's
  `new String(bytes, UTF_8)`: a leading U+FEFF kept, each malformed sequence one U+FFFD by the
  JDK's sequence lengths (`Response.text()` would drop the U+FEFF and replace by the WHATWG rules:
  `ED A0 80`, one U+FFFD in Java, is three there). Failures say `Connection refused` (OpenJDK
  25.0.3's text; 25.0.4.1 appends ` (connect failed)`), the unknown host's name, or
  `Read timed out` where fetch tells the cause; other failures carry fetch's own text (undici's in
  Node: `other side closed`, `Response does not match the HTTP/1.1 protocol (…)`,
  `redirect count exceeded`, …). fetch itself cannot send `TRACE`
  (`'TRACE' HTTP method is unsupported.`, with or without a body), and it decides the rest on its
  own: it adds request headers (`accept-language`, `sec-fetch-mode`, its `user-agent`;
  `content-length: 0` on a `PUT` or `POST` without a body) and puts its own first and last,
  refuses an `Expect` header and a name that is not an HTTP token, decodes a `Content-Encoding`,
  follows redirects by the Fetch standard (not a `300`, but a `308`; a `303` makes every method
  but `HEAD` a `GET`; 20 hops; WHATWG resolution of a relative `Location`; http(s) targets only),
  fails on a `407`, an interim `1xx` and framing Java reads, and cuts a body at its
  `Content-Length`. R-WASM-2 in `docs/conformance-tests.md` ("Rust 차이") lists each case with the
  jar's answer. A host that needs the jar's HTTP passes its own `host.http`.

Host functions choose what a failure reports with `hostError(kind, message, reason?)` — for a file
operation the path that failed, and optionally a reason of the host's own (§Calls); a Node `fs`
error maps by `code` (`ENOENT` → `NotFound`, `ENOTDIR` → `NotADirectory`, …; `EPERM` is `Other`
with the reason `Operation not permitted`, as Java has it), its `path` the message.
`load(source, { instantiate })` replaces `WebAssembly.instantiate` (a worker, a test double —
`web/test/mock-engine.mjs`).
