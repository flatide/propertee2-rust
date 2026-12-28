# Changelog

All notable changes to this project are documented in this file. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.14.0] - 2026-12-28

Follows propertee2-java Release 0.63.1 (`79d4ff3`) and specification v0.48.0 (ProperTee `aa68980`):
a loop goes over a copy of its collection. `SPEC_VERSION` is 0.48.0 and `JAVA_BASELINE` 0.63.1. No
grammar change; the conformance suite has 198 fixtures (was 194: `201_thread_values`,
`202_thread_turns`, `203_loop_over_changed_collection` and `204_loop_goes_over_a_copy` are new,
`66_sort` has the order of strings, and `138_file_lines` what is put into such an array). `dist/` is
rebuilt: the two static Linux binaries, the macOS binary and the wasm engine are 0.14.0, and the
playground on GitHub Pages runs that engine.

A minor version: a script whose loop changes what it goes over can print something else than before.
A project that depends on the crates by path with a version requirement (`version = "0.13.0"`) has to
raise it.

### Changed

- **Behavior change: a loop goes over a deep copy of its collection, taken when it starts (spec
  v0.48.0).** The copy was of the outer array or object only, so a change the body made inside an
  element still to come (`a.2.x = 9`) showed in the loop variable, while an element assigned
  (`a.3 = 9`) did not. Neither does now, nor what a function that the body calls, or a builtin of the
  host, does to the collection. The variable is changed at once and keeps the change after the loop.
  A script that read such a change through the loop variable reads the element with its key instead:

  ```
  nodes = [{"seen": false}, {"seen": false}]
  loop i, node in nodes do
      nodes.2.seen = true
      PRINT(node.seen, nodes.$i.seen)   // false false, false true (node.seen of the second was true)
  end
  ```

  The copy takes the time and memory of an assignment, and a loop that ends early with `break` has
  copied the rest too. An element goes with its iteration, and what the body put into the loop
  variable with it. A `FILE_LINES` array that nothing has read yet is still streamed.
- **A thread's value in the result of its `multi` block is its own.** Threads that returned the same
  global (`return ::list`) shared one value: after `r.a.value.1 = 99`, `r.b.value` had changed too,
  and a property that a thread returned could be changed through its entry. The value is now copied
  into the result, as an assignment copies it, and so is what an `onstop` block returns.
- **A copy of a `FILE_LINES` array copies what the script put into it.** Once such an array is read
  it is an ordinary array, but its copy was of the array only, as in Java until 0.63.1: after
  `lines.1 = {"n": 1}`, the object in it was shared by every copy, so `other = lines` and then
  `other.1.n = 2` changed `lines.1.n` too, and so did a function that changed its argument, or a
  loop its variable. A host function got the script's own object as well, and so did the host with a
  run's result. All of them are deep copies now, as the specification says and as every other array
  was. The lines themselves, which are texts, were never affected, and neither is an array that
  nothing has read yet. So a script can no longer make a value that contains itself (`y.1.all = x`),
  which ended in `The value contains itself`; a host still can.
- **The references of `SORT`, `SORT_DESC`, `SORT_BY` and `SORT_BY_DESC` say how strings are ordered**,
  which the specification now states: by character code — digits, capital letters, small letters,
  then accented letters and other scripts. The runtime had that order; nothing in it changed. English
  and Korean, in the playground's panel and in what `--lsp` shows.

## [0.13.0] - 2026-12-24

Follows propertee2-java Release 0.62.0 (`aa74fe7`) and specification v0.47.0 (ProperTee
`23b9f40`): a module can import other modules. `SPEC_VERSION` is 0.47.0 and `JAVA_BASELINE` 0.62.0.
No grammar change; the conformance suite has 194 fixtures (was 193: `200_nested_imports` is new,
with its modules in `tests/fixtures/shop/`). `dist/` is rebuilt: the two static Linux binaries, the
macOS binary and the wasm engine are 0.13.0, and the playground on GitHub Pages runs that engine.

Every script that ran before runs the same. What was refused with `Imported module '…' cannot
contain import statements` now runs. A minor version: a host's module resolver gets requests it did
not get before. A project that depends on the crates by path with a version requirement
(`version = "0.12.0"`) has to raise it.

### Added

- **A module can import other modules (spec v0.47.0)**, to any depth, at the start of its own
  source, under aliases only that source sees. All of them are resolved, parsed and checked before
  the first statement, by `--check` too, and an error in a module's import is reported in that
  module: `Runtime Error at <source id> line 1:1: Module 'util.file' was not found`.
- **A run has one instance of each module and version**, whoever imports it: `config::init(…)` in
  the script is seen by every module that imports `config`. Another version is another module, with
  globals of its own. A thread sees the globals of every module of the run as they were when its
  block started, those only another module imports included.
- **A circular import is refused before the first statement**, and the error shows the way round:
  `Circular import: report -> util.config -> report`.
- **In a session** (the REPL, `Engine::session`), a module imported later joins the ones already
  loaded and shares the instance of a module they use. Importing under a bound alias still loads the
  current source with empty globals, and with it the modules only that one used. The other modules
  of the session that use a module loaded again call the new instance from then on; one that asked
  for an older version stays on it.
- **`--dap`**: breakpoints may be set, and changed while the script runs, in a module that only
  another module imports.
- **`--lsp`**: an error in a module that another module imports is shown on the `import` of the
  document that leads to it. The imports of a document that is a module itself are looked up from
  the directory they are written for: `util/report.tee`, opened alone, finds the `util.config` it
  imports in the directory that holds `util`.
- **For hosts:** `ModuleRequest::of(&import)` makes the request of an `ast::Import`; `ModuleRequest`
  is `Hash` and `ast::Import` `Clone`.
- `tests/multi_thread_call.rs`: the call of a `thread` statement — an unknown function, `FAIL`, too
  many arguments and a built-in's error are that thread's error, placed where the statement stands,
  its arguments are copied at the statement, and a host function can be the thread's own. The
  runtime did all of it already; the expected texts are the 0.61.0 jar's.

### Changed

- **A host's module resolver is asked for the modules' imports too**, once for each `ModuleRequest`
  in a run or a snippet, where it was asked once for each import of the script. A request without a
  version and one that names the version it resolved to are two requests. The same holds for
  `module.resolve` in the wasm engine's ABI.
- A module that calls an alias it does not import gets `Unknown module alias '…'`, as the script
  does; it was `Imported modules cannot call entry import aliases`.

### Fixed

- **Fixture `199_list_dir_options` no longer varies** (propertee2-java `399210f`). Its last `multi`
  block starts three threads whose `LIST_DIR` call is refused. File functions run beside the other
  threads, the check of their arguments included, so the order of the three error lines varied, here
  as in Java, and the test could fail with nothing wrong: 3 of 36 batches of 25 runs did. The block
  has `limit 1` now, one thread at a time, and none of 36 does; the expected text is the same.
- **The reference of `READ_JSON_FILE` says that a path which is not a string is a runtime error**,
  where it said only that the function does not stop the script; that of `WRITE_FILE`, `WRITE_LINES`
  and `APPEND_FILE` says the same of the encoding. English and Korean, in the playground's panel and
  in what `--lsp` shows.

## [0.12.0] - 2026-12-22

Follows propertee2-java Release 0.61.0 (`740ae18`) and specification v0.46.0 (ProperTee
`106b3ee`): `LIST_DIR` and `LIST_DIR_NAMES` take options for the types to list and for hidden
entries, which are left out from now on. `SPEC_VERSION` is 0.46.0 and `JAVA_BASELINE` 0.61.0. No
grammar change; the conformance suite has 193 fixtures (was 192: `199_list_dir_options` is new, and
`140_list_dir_pattern` asks for hidden entries where it lists them), all passing byte for byte
natively and on wasm32. `dist/` is rebuilt: the two static Linux binaries, the macOS binary and
the wasm engine are 0.12.0, and the playground on GitHub Pages runs that engine. A minor version:
the listings of existing scripts change. A project that depends on the crates by path with a
version requirement (`version = "0.11.1"`) has to raise it.

### Changed

- **Behavior change (spec v0.46.0): `LIST_DIR` and `LIST_DIR_NAMES` leave out hidden entries.** An
  entry whose name starts with a dot — a file, a directory or a link, on every file system — is
  listed only with `{"hidden": true}`, whatever the pattern: `LIST_DIR(path, ".env*")` gives an
  empty array. A script that has to see such names, as a plain listing gave them until now, asks
  for them; without the option it does not fail, the entries are just not there.
- **A third argument means something now.** It used to be ignored; it is the options, and one that
  is not an object is a runtime error (`LIST_DIR() options must be an object`). Further arguments
  are ignored as before.

### Added

- **Listing options (spec v0.46.0):** `LIST_DIR(path, [pattern], [options])` and
  `LIST_DIR_NAMES(path, [pattern], [options])`, as in
  `LIST_DIR(".", "*.png", {"type": "file", "hidden": true})`. `type` is `"file"`, `"dir"` or
  `"link"`, or several separated by commas (`"dir, file"`), and is compared with the `type` the
  listing gives: `LIST_DIR` follows links, so `"file"` keeps a link to a file, while to
  `LIST_DIR_NAMES` every link is a `"link"`. The options are always the last argument and need no
  pattern before them: `LIST_DIR(path, {"type": "dir"})`. A type or an option there is none of is
  an error Result (`LIST_DIR() unsupported type 'folder' (use file, dir or link)`,
  `LIST_DIR() unsupported option 'hiden' (use type or hidden)`); a `type` that is not a string and
  a `hidden` that is not a boolean are runtime errors.
- For hosts nothing changes: a `PlatformProvider` still lists every entry, hidden ones included,
  and the built-ins apply the options to what it lists, so every provider — one that implements
  only `list_dir` too — follows them. A provider that already left hidden entries out keeps them
  from a script that asks for them.
- The playground's reference of the two functions, their short references (the hover and signature
  help of `--lsp`, `builtin::docs`) and sample 17 (File I/O) show the options.
- Tests: fixture `199_list_dir_options`, the new cases of Java's `ListDirTest`, and the values the
  options refuse with the order they are looked at (`tests/builtins_listdir.rs`).

### Fixed

- **The built-ins' reference no longer says that a path which is not a string gives an error
  Result** — for `FILE_INFO`, `WRITE_FILE`, `WRITE_JSON_FILE`, `WRITE_LINES`, `APPEND_FILE`,
  `MKDIR`, `LIST_DIR`, `LIST_DIR_NAMES`, `DELETE_FILE` and `SHELL_CTX`, in English and Korean. It
  is a runtime error, as it is in Java; so is `JSON_PARSE` of something other than a string, and
  `WRITE_LINES` with something other than an array. The text is what `--lsp` shows in completion,
  signature help and hover, and the playground's panel; the runtime did not change.

## [0.11.1] - 2026-12-19

`propertee2 --lsp` answers hover, go to definition and formatting, and the core gives each
built-in's short reference to hosts and tools; no language change. `SPEC_VERSION` stays 0.45.0 and
`JAVA_BASELINE` 0.60.0; the conformance suite is the same 192 fixtures, all passing byte for byte
natively and on wasm32. `dist/` is rebuilt: the two static Linux binaries, the macOS binary and
the wasm engine are 0.11.1, and the playground on GitHub Pages runs that engine. A patch version:
scripts run as they did, the core's public API only grows (`Brief`, and `BuiltinDoc`'s two new
fields; both structs are `#[non_exhaustive]`), and a client gets the new answers when it asks for
them.

### Added

- **`propertee2 --lsp` answers hover, go to definition and formatting**, so an editor can show
  what a name is, jump to where it is defined and lay a script out — flatcode takes all three from
  the server when it offers them.
  - **Hover** (`textDocument/hover`): for a built-in function a short reference written for a
    reader who knows what it is for — each parameter, what it returns, when it fails, and an
    example (`SUBSTRING("ProperTee", 1, 6) → "Proper"`), fitting a small popup (eight lines of 68
    columns); a function's parameters and the comment right above its
    definition, for the document's functions and an imported module's (`alias::name`); an
    import's module file; whether a variable is a global, a local or a parameter, and the line of
    its first binding; what `_PROPS` and `_ARGS` hold. Plain text, or Markdown for a client that
    prefers it (`hover.contentFormat`).
  - **Go to definition** (`textDocument/definition`): a function's definitions, an imported
    module's function in the module's file, an alias's `import`, the module's file from the names
    of an `import`, and a variable's first binding in the scope the runtime reads it from — the
    globals at the top level and with `::`, a function's own parameters and locals, a `multi`
    setup's own then the function's around it, a monitor body's own and the block's result
    variable. A name a function does not bind has none: the runtime reads it from the caller's
    locals. `Location`s, or `LocationLink`s for a client with `definition.linkSupport`.
  - **Formatting** (`textDocument/formatting`): flatcode's layout (its Format, ported, and
    checked to give the same text on every `.tee` file of the workspace and 26,000 variants of
    them), as edits of the whitespace between tokens only — no token, comment or `;` changes and
    no line is joined or split. `tabSize`, `insertSpaces` and `insertFinalNewline` are honored; a
    document the lexer stops in (a string or a block comment left open) gets `null`.

- **For hosts and tools, in `propertee-core`:** `builtin::docs::Brief`, each built-in's short
  reference in English and Korean (`BuiltinDoc::brief`, `brief_ko`): its parameters with what to
  give, what it returns, when it fails, and an example. It is written in the playground page
  (`FN_BRIEF`, `FN_BRIEF_KO`, beside the panel's reference) and generated with it by
  `tools/builtin-docs.mjs`, which checks that each brief names its signature's parameters; a core
  test runs every example that says what a call gives (`CALL → VALUE`).

### Changed

- **`propertee2 --lsp` answers in Korean when the client gives no locale and the environment's
  is Korean** (`LC_ALL`, else `LC_MESSAGES`, else `LANG`): the built-ins' reference in
  completion and signature help, and the hovers. A client's own locale still decides first.
- **Completion and signature help read a module open in the editor as it is there**, saved or not,
  as hover and go to definition do; diagnostics still read the module's file, as a run does.

### Fixed

- **The built-in reference of `FILE_EXISTS` and of `LEN` (in Korean)** said what the runtime does
  not do: `FILE_EXISTS` with a path that is not a string is a runtime error (in the jar too), not
  a Result with `.ok=false`, and `LEN` of anything but a string, an array or an object is a
  runtime error (spec v0.7.0), not 0. The playground's panel, completion and signature help say so
  now.

## [0.11.0] - 2026-12-18

`propertee2 --lsp`, a language server for editors, and three pieces of the core for tools that
read scripts without running them; no language change. `SPEC_VERSION` stays 0.45.0 and
`JAVA_BASELINE` 0.60.0; the conformance suite is the same 192 fixtures, all passing byte for byte
natively and on wasm32. `dist/` is rebuilt: the two static Linux binaries, the macOS binary and
the wasm engine are 0.11.0, and the playground on GitHub Pages runs that engine. A minor version:
the CLI gains an option and the core public APIs, and scripts run as they did.

### Added

- **`propertee2 --lsp`: a Language Server Protocol server for editors** (this build's own; the
  jar has none), on stdin/stdout, so an editor such as flatcode can check, color and complete
  ProperTee as it is typed. It publishes **diagnostics** as a document changes — what a run
  would be refused for, found as `--check` finds it (the first syntax error, else the first
  load-time violation or import failure; a module's own error goes on its `import`), and as
  warnings the calls of ALL-CAPS functions the runtime does not have, with the nearest known
  name; answers **semantic tokens** (`full`; types `keyword`, `string`, `number`, `comment`,
  `operator`, `function`, `parameter`, `variable`, `property`, `namespace`, modifiers
  `declaration`, `defaultLibrary`, `readonly`, `static`), read from the tokens so they hold
  while the document does not parse; **completion** — keywords, the built-in functions with their
  signature and reference (Korean for a `ko` locale), the document's functions, imports and the
  variables in scope, after `alias::` the imported module's functions; and **signature help** for
  the innermost open call (built-ins with each of their forms, the document's functions, a
  module's). Documents sync whole, positions are UTF-16; imports resolve from `--module-root`,
  `initializationOptions.moduleRoot` or the document's directory. `--lsp` takes `--module-root`
  and nothing else (bad usage otherwise). The usage text gains its lines; run against the jar,
  the CLI tests give the jar's usage those lines before comparing (R-CLI-11).
- **For hosts and tools, in `propertee-core`:** `parser::pieces(source)` cuts a source into the
  pieces the lexer reads — tokens, and the whitespace and comments it skips — and never fails
  (text it cannot read is an `Invalid` piece, and the pieces go on after it); `builtin::docs` is
  the reference of every built-in function (signature, description, what it returns, when it
  fails, in English and Korean), generated from the playground's function panel by
  `tools/builtin-docs.mjs` (`web/test/playground-page.mjs` checks it is current); and
  `parser::lint` is the unknown-function check (`unknown_functions`, `known_names`,
  `nearest_name`), moved from the wasm engine, whose `pt_validate` reports what it did.

## [0.10.1] - 2026-12-18

0.10.0 with two changes for hosts and no language change: `propertee2 --dap` sends each thread's
`PROGRESS` as DAP progress events to a client that reports progress, and a thread observer gets
values of its own. `SPEC_VERSION` stays 0.45.0 and `JAVA_BASELINE` 0.60.0; the conformance suite
is the same 192 fixtures, all passing byte for byte natively and on wasm32. `dist/` is rebuilt:
the two static Linux binaries, the macOS binary and the wasm engine are 0.10.1, and the
playground on GitHub Pages runs that engine. A patch version: a DAP client gets the new events
only when it asks for progress, and a script runs as it did.

### Added

- **`propertee2 --dap` sends each thread's `PROGRESS` as DAP progress events** to a client that
  reports progress (`supportsProgressReporting: true` in `initialize`, as VS Code does), so an
  editor that runs scripts through the DAP server — flatcode, VS Code — can show how far a run
  has come. Each thread that gives progress has one, `thread-<DAP thread id>` (`thread-1` for the
  main thread): its first `PROGRESS` starts it (`progressStart`, titled with the thread's key,
  `main` for the main thread), a call that changes the message updates it (`progressUpdate`), and
  it ends with the thread (`progressEnd`; the main thread's, and any still open, when the script
  ends). The message is the value as `PRINT` writes it. A client that does not report progress
  gets the messages it got before, which are the jar's; the jar sends no progress events
  (R-DAP-6). Built on the core's `ThreadObserver`; `dap::SessionConfig` has a `thread_observer`.

### Fixed

- **A thread observer gets values of its own.** In 0.10.0 `ThreadObserver::progress` got the copy
  of the value the runtime keeps, which a monitor's thread information is copied from, and
  `ended` got the entry's value the script reads after the block. An observer that read a
  `FILE_LINES` array in one of them — to show it — loaded it there too, so the monitor or the
  script then saw the lines as they were when the observer read them, where the jar reads the
  file again (and fails if it was rewritten since). Both now get a copy of their own;
  `tests/interp_thread_observer.rs` checks the two cases against the jar's output.

## [0.10.0] - 2026-12-18

Follows `propertee2-java` Release 0.60.0 (`4b424af`), which implements the language
specification v0.45.0 (was v0.44.0; ProperTee `8eae220`): a thread's progress, `PROGRESS`. No
grammar change; the conformance suite has 192 fixtures (was 191, `198_progress` new from Java),
all passing byte for byte natively and on wasm32. `dist/` is rebuilt: the two static Linux
binaries, the macOS binary and the wasm engine are 0.10.0, and the playground on GitHub Pages runs
that engine. The minor version goes up because scripts and hosts can see the change: the
monitor's thread information has a new field, and `INTERPRETER_DISPATCHED_NAMES` is a longer
array. A host can now observe a run's threads and their progress (`Engine::set_thread_observer`).

### Added

- **`PROGRESS(value)`** (spec v0.45.0) keeps `value`, any value, as the progress of the thread
  that calls it, in place of the one before, and returns `{}`. It takes exactly one argument
  (`PROGRESS() requires a value argument` otherwise). It keeps a copy, so a variable changed
  afterwards is not progress until `PROGRESS` is called again.
- **The monitor's thread information has a `progress` field** after `state`: the value the worker
  gave last, `{}` until it has given one, still there once the worker has ended. The object is now
  `{id, key, functionName, state, progress, returnValue, shell}`, so a monitor that prints,
  compares or loops over a whole thread-information object meets the new field. Nothing else in a
  script reads a worker's progress; after `multi ... end` an entry holds the worker's return value
  as before.
- In a monitor body `PROGRESS` is the progress of the thread that runs the block — a worker of an
  outer block, whose monitor then reads it, or the main thread. Outside a `multi` block it is the
  main thread's, which no monitor reads.
- **A host observes the threads of a run**: `Engine::set_thread_observer` takes an
  `interp::ThreadObserver` (Java `Interpreter.ThreadObserver`, which there serves the v1 façade),
  told of every `multi` worker as its block announces it (`created(&ThreadInfo)`: id, parent,
  function, key — a block announces all its workers before any runs), as it ends (`ended(id,
  &ThreadEnd)`: `Done`, `Error`, `Stopped` or `Aborted`, once), and of every `PROGRESS`
  (`progress(id, &value)`, 0 for the main thread). So an editor or any other host can list a run's
  threads with how far each has come, the main thread's progress included. Unlike Java's, which is
  always given 0, the parent is the thread that runs the block.

### Changed

- `PROGRESS` is an interpreter-dispatched name: `INTERPRETER_DISPATCHED_NAMES` has eight names
  (`[&str; 8]`), and `Engine::register_*` refuse it as they refuse the other seven.
- The crates are 0.10.0, `SPEC_VERSION` is 0.45.0 and `JAVA_BASELINE` 0.60.0. The playground's
  function reference has `PROGRESS` (English from propertee-js `0f5649b`, and Korean) and
  highlights it.
- Tests: fixture 198 from Java; Java's `ProgressTest` (`tests/interp_progress.rs`: an imported
  function, a monitor inside a monitor, a block without a result variable); the observer's
  `tests/interp_thread_observer.rs` (the scenario of Java's
  `FacadeTest.progressReachesTheHostListener`, every way a worker ends, the parents of nested
  blocks, an aborted run, a session's numbering); the registration tests know the eighth name,
  and `tests/multi_shell.rs`, which prints a whole thread-information object, expects its
  `"progress": {}`. The parser reference of 198 was made, and the stored bundles regenerated,
  with a jar built from Java's tree before its release, whose classes the 0.60.0 jar has (the
  `adversarial` sample changed with the fixtures it samples).

## [0.9.0] - 2026-12-18

Follows `propertee2-java` Release 0.59.0 (`9067cf2`), which implements the language
specification v0.44.0 (was v0.43.0; ProperTee `fe4d11b`): the file encodings are a closed list.
No grammar change; the conformance suite has the same 191 fixtures, `197_file_encodings` five
lines longer from Java, all passing byte for byte natively and on wasm32. `dist/` is rebuilt: the
two static Linux binaries, the macOS binary and the wasm engine are 0.9.0, and the playground on
GitHub Pages runs that engine. The minor version goes up because scripts can see the change: an
encoding name 0.8.0 took from the JDK's aliases (`l1`, `euckr`, …) is now an error.

### Changed

- **The encodings take only the spec's eleven names** (spec v0.44.0): `UTF-8`/`UTF8`,
  `US-ASCII`/`ASCII`, `ISO-8859-1`/`LATIN1`, `windows-1252`/`CP1252`, `EUC-KR`, `CP949`/`MS949`,
  in any ASCII letter case. 0.8.0 also took the JDK's other aliases of the six (`l1`,
  `ISO8859-1`, `euckr`, `ksc5601`, `ks_c_5601-1987`, `x-windows-949`, `us`, `646`, …, 42 more);
  they are now `READ_FILE() unsupported encoding 'euckr'`, as any unknown name is. No other
  encoding is taken in any runtime now, so the difference R-HOST-14 recorded (the jar took about a
  hundred more charsets) is gone. A file in another encoding is still read and written back byte
  for byte as `ISO-8859-1`.
- The crates are 0.9.0, `SPEC_VERSION` is 0.44.0 and `JAVA_BASELINE` 0.59.0. The playground's
  `READ_FILE` reference (English and Korean) lists the eleven names, from propertee-js
  `51597e2`.
- Tests: fixture 197 from Java, Java's new `TextEncodingTest.noOtherEncodingAndNoOtherNameIsTaken`
  (`tests/value_encoding.rs`); the parser reference of 197 regenerated with the 0.59.0 jar.

### Fixed

- `build-linux.sh` puts each binary in a new file instead of writing over the one already in
  `dist/`. On macOS a binary rebuilt in place over one that had already run could be killed as
  soon as it ran (SIGKILL, exit code 137): the system keeps what it checked of a signed binary's
  code signature with the file. Only a rebuild in the same checkout was affected; the binaries in
  the repository are new files in every clone. `web/test/build-scripts.mjs` checks it.

## [0.8.0] - 2026-12-17

Follows `propertee2-java` Release 0.58.0 (`8c31a6f`). Its 0.57.0 (`00b2dfb`) implements the
language specification v0.43.0 (was v0.42.0; ProperTee `99b48c5`): text files in an encoding
other than UTF-8. No grammar change; the conformance suite has the 191 fixtures of 0.57.0 (was
190, `197_file_encodings` new), all passing byte for byte natively and on wasm32. 0.58.0 changes
no language: the debugger front ends catch up with script mode — `--show-shell` under `--dap`,
`--show-result` under `-i`, in the REPL and under `--dap`, and values shown as JSON. `dist/` is
rebuilt: the two static Linux binaries, the macOS binary and the wasm engine are 0.8.0, and the
playground on GitHub Pages runs that engine. The minor version goes up because scripts and tools
can see the change: the last argument of the six text-file built-ins is now read (it was
ignored), a file that is not valid UTF-8 fails with a new message, the REPL and the DAP server
show values as JSON, and `--dap` no longer ignores what follows it.

### Added

- **`propertee2 --show-shell --dap`** (Java 0.58.0). What `SHELL` commands print goes out while
  they run, as `output` events of category `stderr` — the place script mode's stderr has in a DAP
  client. Until now the server ignored the option. A long line is sent in pieces, and a character
  a piece was cut inside waits for its other bytes. What `SHELL` returns and the script's own
  output are the same either way.
- **`--show-result` under `-i`, in the REPL and under `--dap`** (Java 0.58.0). A script the
  session runs — the `-i` one, `:run`, `:debug`, or the one a DAP client launches — is followed
  by its result as one line of JSON, the line script mode prints: the top-level `return` value,
  else the `result` global, else `{}`; after a failure, the value an `onerror` handler returned,
  when one ran. In the REPL the line takes the place of the script's echo; typed input is echoed
  as before. Until now the option was refused with `-i` and ignored under `--dap`. It still does
  not go with `--result-only` or `--check`:
  `propertee2: --show-result cannot be combined with --result-only or --check`. A handler's
  value JSON cannot hold is refused on stderr, as in script mode (R-CLI-9; the 0.58.0 jar dies of
  the uncaught exception there too).
- **`Session::result`** (Java `Engine.Session.result()`): what the last snippet left for its host,
  as `Outcome::result` gives it for a whole run. A top-level `return` is now each snippet's own: one
  an earlier snippet hit no longer counts for a later one. `dap::DapOptions` and
  `Dap::with_options` start a server with the two options; `repl::show` is Java's `Main.show`.

- **File encodings (spec v0.43.0).** `READ_FILE`, `READ_LINES`, `FILE_LINES`, `WRITE_FILE`,
  `WRITE_LINES` and `APPEND_FILE` take the file's encoding as their last argument —
  `READ_FILE(path, "EUC-KR")`, `WRITE_FILE(path, text, "CP949")`, `READ_LINES(path, 2, 10,
  "EUC-KR")`; in `READ_LINES` a string in the last place is the encoding, so
  `READ_LINES(path, "EUC-KR")` reads every line. This runtime knows the six encodings every runtime
  knows — UTF-8, US-ASCII, ISO-8859-1, windows-1252, EUC-KR and CP949 — by every name and alias
  the JDK gives them, in any letter case (`CP949` is Windows' code page, as in Java). Each reads
  and writes the JDK's bytes: the tables come from the JDK (`tools/encodings/GenTables.java`), and
  every one- and two-byte input and every character of the BMP is checked against it. Nothing is
  replaced: a file that is not valid in its encoding is an error Result naming the first line that
  is not (`READ_FILE() cannot read '/data/old.txt': line 3 is not valid EUC-KR`), from
  `FILE_LINES` a runtime error when the line is reached, and text with a character the encoding
  has no bytes for is not written at all (`WRITE_FILE() cannot write '/data/out.txt': '한'
  (U+D55C) is not in ISO-8859-1`). A name this runtime cannot use is
  `READ_FILE() unsupported encoding 'UTF-16'` (from `FILE_LINES`, a runtime error at the call); one
  that is not a string is a runtime error.
- **`value::encoding`**: `TextEncoding` (Java `TextEncoding`: `of`, `decode`, `encode`, the
  label) and `Mismatch`, the error a provider's `read_file` or `read_lines` carries for a file that
  is not valid UTF-8 so that the built-ins word it as the spec does; **`value::lines::window`**
  (Java `LineReader.window`), a `READ_LINES` window over any source of bytes;
  **`PlatformProvider::write_bytes`** (Java `writeBytes`), a default method that writes the file
  directly — a provider that keeps files elsewhere overrides it, as it does `read_at`, through which
  files in another encoding are read; **`host::default::read_string`** (Java `Files.readString`).
- The wasm engine writes a file in another encoding with the new host operation `file.writeBytes`
  (the glue calls `fs.writeBytes(path, bytes, append)`, and says so when a host has none); the
  playground's files are bytes, its function reference describes the argument (English and Korean,
  from propertee-js `e32d3c8`) and the File I/O sample writes and reads a file in EUC-KR.
- Tests: fixture `197_file_encodings`, Java's `TextEncodingTest` (`tests/value_encoding.rs`) and
  `FileEncodingTest` (`tests/builtins_encoding.rs`, without its halves for the v1 façade, which is
  not ported), `FileIoErrorTest`'s new case; the parser references regenerated with the 0.57.0 jar.

### Changed

- **A value a person asks for is shown as JSON** (Java 0.58.0). The REPL's echo, the `debug>`
  prompt's, `:vars`, `:globals`, `f returned ...`, and the DAP server's `evaluate` results and
  variable values were in the form `PRINT` gives a value — a string bare, single quotes around one
  inside an array or an object, so `a = {"test": "hello"}` came back as `{ "test": 'hello' }`.
  They are now what a script writes and `JSON_FORMAT` gives: `{"test":"hello"}`, `"hello"`,
  `[1,"two"]`. A value JSON has no form for (Infinity, from a decimal literal past the double
  range) is still in the display form. `PRINT` and `TO_STRING` are unchanged, and `{}` is still
  not echoed.
- **`--dap` is parsed like the other options** (Java 0.58.0) instead of ending the parse: an
  unknown option after it is a usage error, and `--show-shell` and `--show-result` are read from
  the command line `--dap` is on, not from the launch request — an IDE keeps them among the
  runtime's arguments (`propertee.runtime.args` in the VS Code extension), where its plain run
  finds them too. The usage line reads
  `[--show-shell] [--show-result] [-i | --result-only | --check]`.
- **UTF-8 is read strictly, the line named** (spec v0.43.0, Java 0.57.0): `READ_FILE`,
  `READ_LINES` and `READ_JSON_FILE` of a file that is not valid UTF-8 are
  `READ_FILE() cannot read '<path>': line 2 is not valid UTF-8` where they gave Java's
  `Input length = 1`. `READ_LINES` reads its window the way Java 0.57.0 does: as a stream, to the
  end, passing over the lines before `start` without decoding them and stopping once it has its
  lines — so a line outside the window no longer fails it, and a FIFO is opened once, as by the
  jar now. The command line still reads scripts and modules as Java's `Files.readString` does
  (`propertee2: cannot read bad.tee: Input length = 1`).
- On wasm the engine reads text files as bytes with `file.readAt` and decodes them itself (it no
  longer sends `file.read`), so a host's file that is not valid UTF-8 is reported as natively.
- `SPEC_VERSION` is 0.43.0 and `JAVA_BASELINE` 0.58.0; the crates are 0.8.0. The encoding tables
  make the wasm engine about 48 KB larger (30 KB with gzip) and the native binaries about 75 KB.
- Tests: Java 0.58.0's new `ReplTest`, `DapTest`, `CliTest` and `EngineSessionTest` cases, and
  the REPL, debugger and DAP expectations that showed values in the display form, re-recorded with
  the 0.58.0 jar; the DAP tests run against the jar too.

## [0.7.0] - 2026-12-17

Follows `propertee2-java` Release 0.56.0 (`fb7d54a`), implementing the language specification
v0.42.0 (was v0.41.0; ProperTee `52c0c20`): `LIST_DIR` and `LIST_DIR_NAMES` take several name
patterns in one. No grammar change; the conformance suite has the 190 fixtures of 0.56.0 (was
189, `196_list_dir_patterns` new), all passing byte for byte natively and on wasm32. `dist/` is
rebuilt: the two static Linux binaries (x86_64, and aarch64 for the first time), the macOS
binary and the wasm engine are 0.7.0, and the playground on GitHub Pages runs that engine. The
minor version goes up because the change can break scripts: a pattern whose `,` or `;` matched
that character in a name now separates two patterns, and on macOS `"*"` no longer lists every
name (below).

### Added

- **Several name patterns in one (spec v0.42.0).** The `pattern` of `LIST_DIR` and
  `LIST_DIR_NAMES` can hold several globs separated by `,` or `;` —
  `LIST_DIR("/some", "*.txt, *.png")` — and an entry is kept when its name matches any one of
  them, listed once and sorted by name. Spaces next to a separator belong to neither pattern;
  inside `{...}` a comma still separates alternatives and `;` is a character, inside `[...]` both
  are characters; `\,` and `\;` match the characters themselves. One of them left empty is an error
  Result (`LIST_DIR() pattern holds an empty pattern: *.txt,`), and one that is not well formed is
  named alone (`LIST_DIR() invalid pattern [a-: Missing ']`). This changes an existing script only
  if its pattern used `,` or `;` outside braces and sets to match that character in a name.
- **`host::NamePattern`** (Java `host/NamePattern`): `split`, `new` and `matches`. The builtins'
  check, the default `PlatformProvider::list_dir_matching` and `DefaultPlatform`'s listing use it.
  A provider that overrides `list_dir_matching` receives the script's string as it is; one that
  matches names itself reads it with `NamePattern::new`.
- The playground's function reference describes the new form (English and Korean, from
  propertee-js `7204768`).
- Tests: fixture `196_list_dir_patterns`, Java's `NamePatternTest` (`tests/host_name_pattern.rs`)
  and its two new `ListDirTest` tests; the parser references regenerated with the 0.56.0 jar.
- **A static binary for aarch64 (arm64) Linux, `dist/propertee2-linux-aarch64`.** `build-linux.sh`
  (and `--musl-only`) now cross-builds `aarch64-unknown-linux-musl` next to
  `x86_64-unknown-linux-musl` on every build machine, linked by rust-lld as the x86_64 binary is
  (`.cargo/config.toml`), with the same path remaps, `.sha256` and notices; the script adds both
  musl standard libraries through rustup. Unlike the x86_64 binary it is not a static PIE: Rust's
  `aarch64-unknown-linux-musl` target does not build one. It rebuilds byte for byte from another
  checkout path and has no local path in it; like the x86_64 binary it has not been run on a Linux
  host yet. The glibc build, `dist/propertee2-linux-gnu`, is for the build machine's architecture,
  aarch64 on an aarch64 Linux machine.

### Changed

- **On macOS, `LIST_DIR(d, "*")` leaves out a name holding a cluster with no composed form of
  one character** (`x` + U+0301, an emoji with a skin tone), as `"*.txt"` always did: as in Java
  0.56.0, `*` now goes through the matcher like any pattern, where before Java's
  `Files.newDirectoryStream` (and this runtime with it) listed every entry for it.
  `LIST_DIR(d)` still lists every name, and nothing changes on Linux.
- `SPEC_VERSION` is 0.42.0 and `JAVA_BASELINE` 0.56.0; the crates are 0.7.0.
- `THIRD-PARTY-NOTICES` names both static binaries for LLVM libunwind and musl libc, and reads the
  standard library of `aarch64-unknown-linux-musl` (and of `aarch64-unknown-linux-gnu`, where it
  is installed) with the other targets; `tools/third-party-notices.py` needs both musl targets
  installed.

## [0.6.1] - 2026-12-12

Follows `propertee2-java` Release 0.54.0 (`622ce4b`), which took `propertee2 --check` and
`Engine.check` over from 0.6.0, and Release 0.55.0 (`85cf487`), which adds
`propertee2 --show-result`; neither changes the language, so the specification is still v0.41.0
and the 189 fixtures are those of 0.6.0. `dist/` is rebuilt: the static Linux binary, the macOS
binary and the wasm engine are 0.6.1 (the engine runs scripts as 0.6.0's does and reports the
new version and `JAVA_BASELINE`), and the playground on GitHub Pages runs that engine. A patch
version: nothing breaks, the CLI gains an option.

### Added

- **`propertee2 --show-result script.tee`** (Java 0.55.0): the run as usual, then its result. The
  script runs as it does without the option — its `PRINT` output, the `Runtime error:` line and
  the exit code are the same — and once it ends, the line `--result-only` would print becomes the
  last line of stdout: the result as one line of JSON (the top-level `return` value, else the
  final `result` global, else `{}`). A run that fails adds nothing, unless an `onerror` handler
  ran: then the value it returned is added. A result JSON cannot hold is refused on stderr with
  exit code 1, as under `--result-only`; a result that cannot be read (a `FILE_LINES` array whose
  file is gone) is the run's runtime error, on stdout where the run reports its errors, as the jar
  does. `--show-shell` goes with it; `-i`, `--result-only` and `--check` do not (bad usage, exit
  code 2, checked before `--check`'s rule). The usage text has its line, as Java's has. Tests:
  Java `CliTest`'s four `showResult…` tests and the usage and edge cases in `tests/cli.rs`, all
  run against the jar too; R-CLI-9 (an `onerror` handler's value JSON cannot hold) holds for it as
  for `--result-only` (`tests/rust_specific.rs`).

### Changed

- `JAVA_BASELINE` is `0.55.0`. The usage text is Java's again, `--check` lines and all, so the CLI
  tests compare the jar's usage as it is (they no longer add those lines to it), and the
  `--check` tests in `tests/check.rs` run against the jar too. `tests/conformance.rs` gains Java's
  `checkAgreesWithTheRunOnEveryFixture`: a fixture the check refuses is one whose run prints that
  same error and nothing else.

## [0.6.0] - 2026-12-05

Follows `propertee2-java` from `634443f` (released since as 0.52.1, with no other change to the
runtime) to Release 0.53.0 (`227e36d`), implementing the language specification v0.41.0 (was
v0.40.0; ProperTee `00c5f54`): `null` is the empty object. The conformance suite has the 189
fixtures of 0.53.0 (was 185), all passing byte for byte natively and on wasm32. `dist/` is
rebuilt: the static Linux binary, the macOS binary and the wasm engine are 0.6.0, and the
playground on GitHub Pages runs that engine. The minor version goes up because the change breaks
scripts and hosts alike (`Value::Null`'s type name is `"object"` now). Scripts are affected as the spec's
migration note says: `x == null` is now true for `{}` as well, `TYPE_OF(x) == "null"` is never
true, and a loop over `null` or `LEN` of it no longer stops the script with an error.

### Added

- **`propertee2 --check script.tee`** checks a script without running it, an option of this build
  alone (the Java CLI has none). It does what a run does before the script's first statement —
  parse, the load-time rules, the imports resolved, parsed and checked — and stops there: nothing
  is printed and the exit code is 0 when the script would run; otherwise the error the run would
  stop with goes to stderr, in the run's own words (`propertee2: <file>: syntax error at …`,
  `Runtime error: Runtime Error at line L:C: …`), with exit code 1, and stdout stays empty. Errors
  only running finds (an unknown function, a type error, an all-uppercase function name in the
  script itself) are not reported. `--module-root` resolves the imports as in a run, and `-p`
  is still refused when it is not a JSON object; `-i` and `--result-only` do not go with it (bad
  usage, exit code 2). The usage text gains its lines; that is the only difference from Java's.
- **`Engine::check(source)`**, the same check for a host: `Ok(())` when a run would start,
  otherwise the `EngineError` that run would be refused with. Nothing runs, no host function is
  called, and no props are involved.

### Changed

- **`null` is the empty object `{}`, written the way JSON writes it** (spec v0.41.0, breaking).
  It was a seventh type that equalled only itself and failed wherever it was used. Now whatever
  works on `{}` works on `null`, with the same answer: `null == {}` (inside arrays and objects
  too), `TYPE_OF(null)` is `"object"`, `LEN` is 0, `KEYS`, `VALUES` and `ENTRIES` give `[]`,
  `HAS_KEY` is false and `GET` finds nothing there, a loop runs zero times, `MERGE` and
  `REMOVE_KEY` take it (and make `{}`), `CONTAINS` finds `{}` for `null` and `null` for `{}`, and
  an `onstop` block that returns `null` leaves the stop's message, as one that returns `{}` does.
  Only how it is written out differs: display, string concatenation and JSON write `null`, and a
  copy of it stays `null` through assignment, arguments, return values and containers. What fails
  on `{}` fails on `null` with the same message, which names an object: `Got object` where it said
  `Got null`, `'otherwise' needs a Result, but x is an object`. Fixtures `192_null_empty_object`
  and `193_error_null_as_object` are new, and `93`–`96` and `180` follow the rule.
- **A member written into `null` makes an ordinary object in the place that held it** — a
  variable (in the frame dynamic scope finds it in, or the globals, a promoted property
  included), an object's member or an array's element: `a = null` then `a.name = "Alice"` gives
  `{ "name": 'Alice' }`. It was `Property 'name' does not exist`. As in Java (`Held`), the place is
  the one reached before the last key is evaluated, and the keys on the way are evaluated once.
- **SHELL and HTTP options take `null` as an empty object**, as Java 0.53.0 does:
  `SHELL("cmd", null)` and `SHELL(null, "cmd")` run the command with no options where they were
  errors, `SHELL_CTX(cwd, null)` is a context with `"env": null` (no variables), and an HTTP
  call's `{"headers": null}` sends no headers and no longer falls back to `header`.
- Two fixtures pin what this runtime already did and the JavaScript runtime did not:
  `194_value_text` (what `TO_STRING` gives is what `PRINT` writes, and a computed key is the key's
  display text) and `195_error_operand_types` (the type-error messages of the operators, of a
  loop and of the array functions). 189 fixtures in all.
- **Host API:** `Value::Null` stays, and is what a script's `null` reaches a host as (a
  `return null` too). `Value::type_name` gives `"object"` for it, `Value::is_object` is true for
  it, and the new `Value::object_view` gives an object's handle or, for `null`, a new empty object
  to read; `as_object` still gives a handle only for `Value::Object`. `value::format::values_equal`
  holds `null` equal to `{}`. A host that must tell the two apart (a serializer) matches
  `Value::Null`, as Java's `TeeFormat` asks for `JsonNull` before `Map`. The CLI is unchanged for
  `null`: the REPL echoes it (it does not echo `{}`), and `-p null` is refused.
- **The DAP server skips a message whose body is `null`**, as one without a `type`: Java 0.53.0
  casts it to a `Map` (0.52.0 died on it), where `propertee2 --dap` ended the session with
  `DAP message is not a JSON object`. The wasm engine's messages about the host's JSON still say
  `null` for a JSON `null` (`cfg must be a JSON object, got null`), not the type name `object`.
- The recorded outputs of five scripts in `tests/numbers/` (`align`, `format_strings`,
  `math_range`, `positions`, `text_invalid`) were taken again from the 0.53.0 jar: they print
  `TYPE_OF` of their arguments, and `null`'s is `"object"` now.
- The playground's reference says `TYPE_OF(null)` is `"object"`, and that `JSON_PARSE` keeps JSON
  `null` as the empty object written `null`, in English and in Korean.
- The crates are 0.6.0; `SPEC_VERSION` is `0.41.0` and `JAVA_BASELINE` `0.53.0`.
  `THIRD-PARTY-NOTICES` names 0.6.0.

## [0.5.1] - 2026-12-01

Follows `propertee2-java` after Release 0.52.0: `634443f` (not released yet) makes the end of a
thread's function, and of its `onstop` block, a stop point — a rule of spec v0.40.0 stated after
the release (ProperTee `284d0c7`). The conformance suite has its 185 fixtures (was 184), all
passing byte for byte natively and on wasm32. `dist/` is rebuilt: the static Linux binary, the
macOS binary and the wasm engine are 0.5.1, and the playground on GitHub Pages runs that engine.
Nothing in the public API breaks; `coop::CoopHandle::stop_point` is new.

### Changed

- **The end of a thread's function is a stop point** (Java `634443f`). A stop a thread asked for
  itself in its last statement or in its `return` was lost, because the function returned before
  the next stop point: `return STOP_THREAD("me", "giving up")`,
  `x = f() otherwise return STOP_THREAD("me", "no input")`, a `return` in a block after a condition
  that called it, or returning what a called function's `STOP_THREAD` returned ended `"done"`,
  `ok` true, with the reason lost and no `onstop` block, and `thread a: STOP_THREAD("a")` ended
  `"done"`. Now the thread ends stopped: what the function returned is dropped, and with
  `STOP_THREAD` its `onstop` block runs in the scope the `return` left. The end of the `onstop`
  block is a stop point too: a block that kills its own thread in its `return`
  (`return [KILL_THREAD("me"), 5]`) no longer leaves that value, and the entry holds the STOP's
  message. An error later in the statement that asked for the stop still ends the thread in that
  error, and stops from other threads, the monitor or the host were never lost. Fixture
  `191_stop_thread_at_return` (185 in all).
- The playground's reference says more about stopping threads, in English and in Korean: a thread
  already stopped keeps its first stop's message — `KILL_THREAD` on a thread whose `onstop` block
  runs ends the block, and the entry's value is the message of the `STOP_THREAD` the block ran
  for, not the kill's reason — and a thread that has ended is left as it is; `STOP_THREAD`'s
  failures now include a call without a key and are listed in the order they are checked, every
  key before any thread is stopped. The English text was the propertee-js playground's.
- The crates are 0.5.1; `SPEC_VERSION` stays `0.40.0` and `JAVA_BASELINE` `0.52.0`, the last
  Java release. `THIRD-PARTY-NOTICES` names 0.5.1.

### Fixed

- `docs/embedding.md` still named `SPEC_VERSION` 0.39.0 and `JAVA_BASELINE` 0.51.0, and the READMEs
  and `BUILD.md` counted 184 fixtures outside the dated measurements.

## [0.5.0] - 2026-12-01

Follows `propertee2-java` from Release 0.51.0 to Release 0.52.0 (`088ac7d`, with fixture 190 as
`a23a476` extends it, a change to the test only), implementing the language specification v0.40.0
(was v0.39.0; ProperTee `d15ce18`, and `e2eb419`, which corrects what its `onstop` section says a
stopped entry holds): `onerror` and `onstop` are one word each, with a name that receives what
happened, and `STOP_THREAD` and `KILL_THREAD` stop several threads in one call and take a reason.
The conformance suite has the 184 fixtures of 0.52.0 (was 183), all passing byte for byte natively
and on wasm32. The grammar changes, and the parser follows it. `dist/` is rebuilt: the static
Linux binary, the macOS binary and the wasm engine are 0.5.0, and the playground on GitHub Pages
runs that engine. Scripts that write `on error` or `on stop` are syntax errors now and must be
rewritten (`onerror`, `onstop`), and a `STOP_THREAD` or `KILL_THREAD` call that passes two keys as
separate arguments now takes the second for a reason, with no error (three or more are an error):
such keys go in an array.
In `propertee-core` the public API changes in a way that breaks
code outside this repository: `ast::ErrorHandler` is now `ast::Handler`, and `ast::StmtKind` has a
new variant (below).

### Added

- Playground sample 26, "Stopping a Thread: onstop" (spec v0.39.0, v0.40.0): a watcher thread ends
  the jobs that depend on it — `STOP_THREAD(["copy", "report"], "source gone")` lets one clean up
  in its function's `onstop how` block, which reads the reason as `how.message` and whose `return`
  gives the entry its value; `KILL_THREAD` ends another without the block, its value the message
  `Stopped by thread 'watch'`; a third, still waiting for a slot under `limit`, never starts and
  holds the reason. Its output and result are the 0.52.0 jar's and the native build's;
  `web/test/playground-samples.mjs` compares it with both clocks, as it does the other 25.

### Changed

- **Spec v0.40.0** (Java 0.52.0): `onerror` and `onstop` are one word each, reserved, with an
  optional name that receives what happened — `onerror failure do` binds the error (`message`,
  `line`, `column`, `source`) as a global just before the handler runs, `onstop how do` binds
  `{message}` as a local of the function as the block starts. `on`, `error` and `stop` are
  ordinary names, so `on error do`, `on stop do` — `on` and a word before `do` — are syntax errors
  now (`on` alone is a variable), and the runtime no longer sets `_ERROR`.
  `STOP_THREAD(keys, [reason])` and `KILL_THREAD(keys, [reason])` take one key or an array of keys,
  stopped in one call, and a reason, written as `PRINT` writes it. They took several keys as
  separate arguments before, so `STOP_THREAD("a", "b")` now stops `a` with the reason `"b"`, and a
  third argument is an error (`… takes at most 2 arguments`). A call without a key now reads
  `… requires a thread key or an array of keys`; `… requires at least one thread key`, which named
  that case, now names an empty array. Every stop has a message — the reason, else
  `Stopped by thread 'k'`, `Stopped by the monitor`, `Stopped by the host`, or
  `Stopped because thread 'k' was stopped` for the workers of a block a stopped thread waits at —
  and a stopped entry's value is what the `onstop` block returned or, when it returned nothing or
  `{}`, that message (it was `{}`). The load-time refusals read
  `'onerror' must come right after the imports`, `A script can have only one 'onerror'`,
  `'onstop' must come at the end of a function` and `A function can have only one 'onstop'`;
  `Expected 'error' or 'stop' after 'on'` is gone. Fixture 170 was removed and 189–190 added (184
  in all). Of the others, the handlers are written the new way, 181–183 and 186 pass several keys
  as an array, 186 gained an empty array, a bad key in an array and a third argument, and the
  expected stopped values, load-time messages and argument errors follow the new rules.
  Fixture 190 also pins that a `KILL_THREAD` ending a running `onstop` block, with a reason of its
  own, and an error in the block both leave the entry the message of the `STOP_THREAD` the block
  ran for (Java `a23a476`; the spec's `onstop` section, which had kept `{}` from v0.39.0, says so
  since ProperTee `e2eb419`).
- The parser follows the new grammar: the serialized ATN is regenerated, the token types after
  `K_AS` and the rule numbers after `errorHandler` move, and `parse.rs` takes the new state
  numbers of the generated parser (a map between the old and the new one, checked state by
  state), with the new `stopHandler` rule and the optional names written after it. The parser
  corpus (`tools/ast`) gained the v0.40.0 inputs, and its stored references come from the 0.52.0
  jar.
- **Breaking (`propertee-core`):** `ast::ErrorHandler` is now `ast::Handler`, whose `name` is an
  `Option<Ident>` (the name after the keyword, if one is written), and `ast::StmtKind::OnStop` is
  new: in 0.4.0 an `on stop` block was an `OnError` statement whose name was `stop`.
- The crates are 0.5.0; `SPEC_VERSION` is `0.40.0` and `JAVA_BASELINE` `0.52.0`; the CLI's
  `--help` speaks of an `onerror` handler. `THIRD-PARTY-NOTICES` names 0.5.0.
- The playground: its keyword bar offers `onerror` and `onstop` (inserting `onerror failure do` and
  `onstop how do`, as the propertee-js playground does), the editor colors both as keywords and
  `on` as a name, sample 24 writes its handler `onerror failure do`, and the function panel
  documents `STOP_THREAD(keys, [reason])` and `KILL_THREAD(keys, [reason])` (in English as the
  propertee-js playground does, and in Korean).
- The playground's layout: the output, and the variables while debugging, sit under the editor in
  the left column, and the built-in function panel runs on the right from the keyword bar to the
  bottom of the page. On a narrow screen the panel, opened on demand, now covers the editor and the
  output.

### Removed

- `docs/LANGUAGE.md`, the byte copy of the specification. Each implementation now points to the
  specification in the ProperTee repository instead of keeping a copy: the READMEs link to
  [`LANGUAGE.md`](https://github.com/flatide/ProperTee/blob/main/LANGUAGE.md), and `SPEC_VERSION` names the version this runtime implements.

## [0.4.0] - 2026-11-30

Follows `propertee2-java` from Release 0.50.0 to Release 0.51.0 (HEAD `085809a`), implementing the
language specification v0.39.0 (was v0.38.0; ProperTee `0334cf1`): stopping a thread. The
conformance suite has the 183 fixtures of 0.51.0 (was 175), all passing byte for byte natively and
on wasm32. There is no grammar change. `dist/` is rebuilt: the static Linux binary, the macOS
binary and the wasm engine are 0.4.0, and the playground on GitHub Pages runs that engine. In
`propertee-core` the public API changes in two places that break code outside this repository:
`Signal` has a new variant, and `INTERPRETER_DISPATCHED_NAMES` holds seven names (below).

### Added

- Stopping a thread (spec v0.39.0). `STOP_THREAD(key, ...)` and `KILL_THREAD(key, ...)`, in a
  `multi` worker or a monitor, end threads of the block, named by key: a string, or an integer for
  the thread whose key is its digits (`thread 42:`). A thread waiting for its turn under `limit`
  never starts and takes no slot; a running one ends at its next stop point — the end of a
  statement or of a loop iteration, a `SLEEP` at once, a `SHELL` command killed; a host function or
  HTTP call finishes first, and what it returned is dropped. `STOP_THREAD` runs the thread
  function's `on stop do ... end` block first — the last statement of a function body, run in the
  function's scope as the stop left it, whose `return value` is the entry's value; `KILL_THREAD`
  runs no block and ends one that runs. The entry reads `{status: "stopped", ok: false, value}`
  (`otherwise` takes it as a failure), nothing is reported, and the run goes on. A thread waiting
  at a `multi` block of its own passes the stop to that block's workers and ends once they have.
  Errors: `STOP_THREAD() can only be used in a multi worker or monitor`, `STOP_THREAD() no thread
  'x' in this multi block`, `STOP_THREAD() keys must be strings or integers`, `STOP_THREAD()
  requires at least one thread key` (`KILL_THREAD()` alike); at load, `'on stop' must come at the
  end of a function` and `A function can have only one 'on stop'`. A stop of the whole run (the
  host's abort, a debugger quit) runs no `on stop` block, as before.
- Fixtures `181_stop_thread` to `188_error_on_stop_twice`; `tests/interp_stop_thread.rs` (Java
  `StopThreadTest`, and `FacadeTest.aHostStopsOrKillsOneWorker` and
  `aStopOfTheRunRunsNoOnStopBlock`; an async external, and a stop the debugger holds),
  `tests/coop_stop.rs` (the scheduler's stops), `extra_on_stop_place` in
  `tests/parser_load_checks.rs`, a REPL test of a stop met at `debug>`; the parser corpus
  (`tools/ast/gen_corpus.py`) has `on stop` inputs, and the stored parser references are the jar's
  of spec v0.39.0.
- A host stops or kills one worker from outside the run (the spec's "From the host", Java
  `Interpreter.stopThread`): `Execution::thread_stop_handle()` and `SessionEval::thread_stop_handle()`
  give a `ThreadStopHandle`, callable from any thread, whose `stop_thread(thread_id, kind)` ends the
  worker as the script's `STOP_THREAD`/`KILL_THREAD` would; false for an ended worker, the main
  thread, an unknown id or a run that is over. The workers are numbered 1, 2, … in a run (in a
  session the numbers go on across its snippets), the ids the debugger's `thread_id` and the
  monitor's thread information show.
- `propertee_core::coop`: `CoopHandle::request_stop(fiber, kind)` asks a fiber of the run to stop;
  `CoopHandle::stop_arm()` gives a `StopArm`, whose `arm` sets what ends a wait off the baton when
  the fiber is stopped (until the `StopDisarm` it returns is dropped); `Run::baton_handle()` gives a
  `BatonHandle`, whose `run_on_baton` runs work as a short-lived fiber of a running run from any
  thread (Java `Scheduler.runOnBaton`). `propertee_core::StopKind`; `value::result::stopped`.
- `DebugFrame::unwinding()` (with a default, `false`): code evaluated from the break ran into a stop
  of the run or of the paused thread, which goes on when the handler returns (R-API-1). The CLI's
  `debug>` console then ends the break at once, as the jar's console is left by the stop.
- The playground's function panel documents `STOP_THREAD` and `KILL_THREAD` (in English as the
  propertee-js playground does, and in Korean), its keyword bar offers `on stop`, and the editor
  highlights both names.
- The playground is online at https://flatide.github.io/propertee2-rust/ (GitHub Pages).
  `.github/workflows/pages.yml` publishes the deployed layout — `web/playground/index.html` with
  `dist/wasm/propertee.js`, `propertee.wasm` and `THIRD-PARTY-NOTICES` — from `main` whenever the
  page, `dist/wasm/` or the workflow changes, after checking the `.sha256` files. It builds
  nothing: a new engine is a new `dist/wasm/` committed.

### Changed

- `on` followed by a word other than `error` or `stop` is refused with `Expected 'error' or 'stop'
  after 'on'` (was `Expected 'error' after 'on'`), at the word, wherever it stands (a misplaced
  `on foo` was reported as misplaced, at `on`; fixture `170_error_on_error_name`).
- `STOP_THREAD` and `KILL_THREAD` are interpreter-dispatched names: registering a host function
  under either is an error, and `interp::INTERPRETER_DISPATCHED_NAMES` is a `[&str; 7]`.
- `Signal` has a new variant, `ThreadStop(StopKind)`, which breaks code outside this repository
  that matches `Signal` listing every variant. A `CoopHandle` operation returns it on a fiber that
  another fiber stopped, where it would return an abort, and also when the fiber gets the baton
  back after a yield.
- `SimpleTaskRunner::kill_task` — every abort of a run, and now a stopped thread's `SHELL` — and
  `shutdown` kill the command's process tree, not only its `/bin/sh`, as the jar's `killTask`
  (`destroyTree`) now does: `sh -c "a; b"` runs `a` as the shell's child, which outlived the kill.
  The tree is read first (`/proc` on Linux, `ps` elsewhere), then one `kill` signals what the
  shell started and the shell, in Java's order, while the runner holds the shell unreaped
  (R-CONC-2).
- `docs/LANGUAGE.md` is the byte copy of spec v0.39.0 (ProperTee `0334cf1`).
- The crates are 0.4.0; `SPEC_VERSION` is `0.39.0` and `JAVA_BASELINE` `0.51.0`.

### Fixed

- The playground page no longer makes a request that fails when it loads. Since 0.1.0 it looked
  for the engine next to `index.html` first, so opened from the repository (`/web/playground/`)
  it asked for `web/playground/propertee.wasm`, which is not there, before it loaded the engine
  from `dist/wasm/`, and the browser logged that 404 in the console as an error. It now looks in
  the repository layout first when its address is in `/web/playground/`, in the deployed layout
  first anywhere else, and in the other layout only when the first has no engine.

## [0.3.0] - 2026-11-29

Follows `propertee2-java` from Release 0.47.0 to Release 0.50.0 (HEAD `d5ac487`), implementing the
language specification v0.38.0 (was v0.37.0). The conformance suite has the 175 fixtures of 0.50.0
(was 172), all passing byte for byte natively and on wasm32. There is no grammar change. In
`propertee-core` the public API changes in one place that breaks code outside this repository:
`DebugFrame` has a new required method, as Java's interface has; `propertee-cli`'s library
changes a few signatures and option structs (see "Changed"). The repository no longer vendors its
five dependencies: they come from crates.io, pinned by `Cargo.lock`, and a closed network gets the
built binaries, not the source (see "Removed").

### Added

- `GET(obj, key, ...)` (spec v0.38.0, Java 0.50.0) reads what may not be there: it follows the
  keys as `HAS_KEY` does and returns a genuine Result — `ok` with a copy of what is there, an
  object or an array included, or `error` naming the first step that is not there, written the
  way a `JSON_PARSE` place is written (`GET() b.c.d does not exist`,
  `GET() "unit price"."3" does not exist`). With `otherwise` it reads with a fallback:
  `timeout = GET(config, "http", "timeout") otherwise 30`. The catalog has 80 names; a host
  external named `GET` replaces the built-in, as with any catalog name.
- `:list` (or `:l`) at the REPL's `debug>` prompt (Java 0.49.0) shows the paused line with the
  five lines before and after it, `:list all` the whole source; `>` marks the paused line and `*`
  a breakpoint line. The source is the one the paused statement is in — the script, an imported
  module, or the input a function was typed in — as it was when it was read; in a module no
  breakpoints are marked, since `:b` sets lines of the session's own scripts and input. Any other
  argument is `propertee2: usage: :list [all]`. For hosts: `DebugFrame::source_text`.
- `propertee2 --show-shell` (Java 0.48.0; script mode and the REPL, not `--dap`) writes every
  `SHELL` command's output — stdout and stderr, as the command's bytes — to stderr while the
  command runs, in whole lines: the lines of commands running at the same time in a `multi` block
  follow one another instead of mixing, a last line without a line break gets one, and a line
  longer than 64 KiB goes out in pieces. What `SHELL` returns and what goes to stdout are the same
  with and without it. For hosts: `SimpleTaskRunner::with_live(writer)` (Java's
  `new SimpleTaskRunner(OutputStream live)`); when a write to it fails, that stream of the task (its
  stdout or its stderr — one stream for `SHELL`, which merges them) is no longer passed on, and the
  output is still captured.
- `value::format::member` is public (Java `TeeFormat.member`): how a key is written in a place.
- Tests: the 3 new fixtures (`178_has_key_path`, `179_get`, `180_error_get_arguments`) with their
  parser reference dumps from the 0.50.0 jar; ports of Java's new tests (`BuiltinsTest`'s
  `hasKeyAndGetFollowKeys`, `ShellTest`'s six live-output cases, `CliTest`'s four `--show-shell`
  cases, `ReplTest`'s five listing cases, the source-text cases of `DebugHandlerTest` and
  `ImportTest`) and more listing and `--show-shell` scenarios, every CLI one checked against the
  0.50.0 jar.

### Changed

- `HAS_KEY(obj, key, ...)` follows several keys into nested data and is `true` only when every
  step is there (spec v0.38.0). Arguments after the second were ignored (`HAS_KEY(a, "b", "c")`
  answered for `"b"` alone) and are now followed. `obj` may be an array, and a key an integer — a
  position in an array, counted from 1, or on an object the member of that number, as `obj.1` is;
  both were runtime errors. A step into a number, a string, a boolean or `null` gives `false`. The
  arguments are checked before the first step. `HAS_KEY() missing argument 2` is unchanged, and the
  two errors about the arguments' kinds read `HAS_KEY() argument must be an object or an array`
  (was `… must be an object`) and `HAS_KEY() keys must be strings or integers` (was
  `HAS_KEY() requires a string argument`).
- **Breaking for hosts:** `DebugFrame` has the required method `source_text(&self) -> String`
  (Java made `DebugFrame.sourceText()` abstract the same way); a host's own `DebugFrame` must add
  it. The interpreter's frame is the only one in this repository besides test doubles.
- The CLI usage text is that of 0.50.0 (`[--show-shell]`), and the `debug>` help lists `:l, :list`.
- `propertee-cli`'s library: `DebugConsole::new` and `debug_console::debug_session` take the source
  id of the session's own scripts and input (the lines `:b` sets are theirs), and `args::Options`,
  `script::ScriptRun` and `repl::ReplOptions` have a `show_shell` field.
- The crates are 0.3.0; `SPEC_VERSION` is `0.38.0` and `JAVA_BASELINE` `0.50.0`.
  [`docs/LANGUAGE.md`](docs/LANGUAGE.md) is the byte copy of spec v0.38.0.

- `build-linux.sh` and `build-wasm.sh` build with `--locked` (no longer `--offline`, so the first
  build downloads the five crates) and also remap cargo's home directory (`$CARGO_HOME`, whose
  registry cache holds the crates' sources) to `cargo-home`, so the outputs still carry no local
  path. `tools/third-party-notices.py` reads the crates' license files where cargo keeps them
  (`cargo metadata --offline`); `THIRD-PARTY-NOTICES` names them as `COPYING of aho-corasick
  1.1.4`, with the same texts. BUILD.md's section B is now what to carry into a closed network.
- The deviation list names two older differences the validation of this update found: a
  background child's output after its shell ends, which the jar loses on the first `SHELL` call of
  a JVM only (R-HOST-7), and a `debug` statement inside a block or a called function run at a
  worker's `debug>` prompt, during which the jar lets the other workers run (R-DBG-1).

### Removed

- `vendor/` (the five crates, 7.0 MB) and the crates.io source replacement in
  `.cargo/config.toml`: closed networks get the built binaries (`dist/`), not the source, as floe2
  does (BUILD.md, `docs/m9-decisions.ko.md` (h)6). A workspace that vendors its crates, such as
  `floe/rust`, gets the five from `cargo vendor` in this repository (`docs/embedding.md`).

### Fixed

- `THIRD-PARTY-NOTICES` still named propertee-rust 0.1.0: 0.2.0 never regenerated it. It names
  0.3.0 now, and `web/test/build-scripts.mjs` checks its first line against the version.

## [0.2.0] - 2026-11-18

Follows `propertee2-java` from Release 0.35.0 to Release 0.47.0 (HEAD `53b0c2c`), implementing the
language specification v0.37.0 (was v0.26.0). The conformance suite has the 172 fixtures of 0.47.0
(was 136; Java removed 155 and 156 in 0.45.0), all passing byte for byte natively and on wasm32.
The specification changes in between break some scripts written for 0.1.0 — see "Changed" and the
changelog at the end of [`docs/LANGUAGE.md`](docs/LANGUAGE.md). Values, error messages and
positions, output and scheduling remain those of the Java runtime byte for byte; the deliberate
differences are listed in [`docs/conformance-tests.md`](docs/conformance-tests.md#rust-차이).

### Added

- `on error do … end` and `otherwise` (spec v0.37.0, Java 0.46.0). A handler right after the
  imports runs when the run stops on a runtime error: the error is reported first (the line
  `Runtime error: <report>` on the error sink, or the host's failure reporter), then the handler
  runs as top-level code with `_ERROR` (`message`, `line`, `column` from 1, `source`); an error in it
  is `[HANDLER ERROR] …`, and the run fails either way. `otherwise` at the end of an assignment, a
  `return` or an expression statement says what to use or do when the Result on its left failed:
  a value, `continue`, `break`, `return`, or a block that may name the failure. `on` and
  `otherwise` are reserved words.
- Load-time checks (Java `LoadChecks`, `parser::load_checks`): an `on error` that is not right
  after the imports, a second one, or `on` without `error`; a `return` whose value starts on a
  later line; a `break` or `continue` without a loop in the same function body. A script that
  breaks one is refused before its first statement — in runs, sessions and modules, in document
  order together with the host's restrictions.
- Built-ins: `TRUNC` and `ROUND`/`FLOOR`/`CEIL`/`TRUNC(n, [digits])`, which round the digits
  `PRINT` shows (spec v0.30.0); `FORMAT` and `PRINTF` with spreadsheet-style number patterns
  (`{0.00}`, `{#,##0}`, `{0.0%}`) and `TEXT` (v0.31.0); `ALIGN_LEFT`, `ALIGN_RIGHT` and
  `ALIGN_CENTER`, padding to screen columns from Java's frozen Unicode 16.0 tables
  (`value::width`); `REGEX_FIND_ALL` (v0.29.0); `LIST_DIR_NAMES` (v0.27.0, `{name, type}` entries
  since v0.28.0). The catalog has 79 names; `PRINTF` is dispatched by the interpreter beside
  `PRINT`, `SLEEP`, `FAIL` and `UNWRAP`, so no external can take its name.
- `LIST_DIR(path, [pattern])`: the name pattern is Java's glob path matcher, ported as
  `host::Glob` with the JDK's syntax errors and their texts — with canonical equivalence on macOS,
  as the macOS JDK matches, and without it on Linux and wasm32.
- Host API: `EngineError::Handled { error, handler }` and `HandlerOutcome` (`Returned(value)`,
  `Failed(error)`, `Stopped`) for a failed run whose handler ran; `Engine::set_failure_reporter`
  (`FailureReporter`); `TeeError::column()`, the column counted from 1 (`col` keeps ANTLR's 0);
  `value::{MAX_INTEGER, fits_integer, INTEGER_OVERFLOW, NUMBER_OVERFLOW, decimal,
  literal_out_of_range}`, `Value::from_long` and `Value::from_u64`;
  `value::format::{try_json, NotJson, first_non_finite, NonFinite, host_non_finite}`;
  `value::digits` (Java `DecimalDigits`) and `value::width` (Java `DisplayWidth`);
  `interp::MAX_CALL_DEPTH`; `PlatformProvider::list_dir_matching` and `list_dir_names`, with
  Java's defaults, so an existing provider keeps compiling and working; `host::{FileError,
  file_error_message}` and `host::{Glob, GlobError}`; `builtin::random`, the catalog's `RANDOM` over
  a host's source of random words; `parser::load_checks`.
- Tests: the 36 new fixtures; ports of Java's new unit tests (`OnErrorTest`, `CallDepthTest`,
  `ListDirTest`, `DecimalDigitsTest`, `DisplayWidthTest`, `JsonParserTest`, and the new cases of
  `BuiltinsTest`, `InterpreterTest`, `CoopRuntimeTest` and `FileIoErrorTest`); jar-recorded corpora
  for numbers (`tests/numbers/`), strings holding halves of surrogate pairs
  (`tests/strings/str_pairs`), regular expressions, glob patterns (JDK answers) and the parser's
  load-time verdicts (`tests/parser_reference/`); the CLI, REPL, debugger-console and DAP sessions
  re-recorded from the 0.47.0 jar.

### Changed

- Integers are 64-bit within ±(2^53 − 1) (spec v0.33.0): `Value::Int` holds an `i64` (was `i32`),
  and the errors name the limit — `Integer overflow: the result is outside ±9,007,199,254,740,991`,
  `Integer literal out of range: 9007199254740992 is larger than 9,007,199,254,740,991`.
  `MILTIME()`, `FILE_INFO`'s `size` and `modified`, `LIST_DIR` sizes, HTTP statuses and the integer
  text of `JSON_PARSE` and `TO_NUMBER` are integers within the range. `RANDOM(min, max)` takes
  integer bounds anywhere in it, refuses `min` greater than `max`, and draws every integer of the
  span equally often (v0.34.0).
- Numbers are finite (spec v0.36.0): decimal arithmetic too large to represent — `+`, `-`, `*`,
  `/`, `SUM`, rounding with digits — is `Number overflow: the result is too large to represent`.
  A decimal literal past the double range still reads as Infinity, as in Java, which then crashes
  on a few uses of it where this runtime reports an error (R-VAL-7, R-BI-6, R-CLI-9).
  A host value holding Infinity or NaN is refused where it comes in: a property makes
  `Engine::start` fail (a session with one fails every evaluation), an external's result is an
  error Result, a host builtin's result a runtime error. A host integer beyond the range becomes
  the nearest decimal.
- `SUM`, `MAX` and `MIN` take arrays (`MAX() requires at least one number`); a negative `SLEEP`
  fails, and a `SLEEP` without a number says `SLEEP() requires a number argument` (v0.36.0).
- `ROUND` sends a tie away from zero (`ROUND(-2.5)` is `-3`; v0.30.0).
- Positions (v0.34.0): a `SUBSTRING`/`SLICE` start must be an integer of 1 or more and a length
  or count an integer of 0 or more; array and string indexes must be integers; a string index
  error says `String index …`.
- `REGEX_FIND` returns a match object `{match, position, groups, named}` instead of an array
  (v0.29.0).
- `LIST_DIR` lists a link that cannot be followed as `{type: "link", size: 0}` and leaves out an
  entry removed while it reads (v0.27.0); the Result-returning file builtins name the reason before
  the path (`No such file or directory: ./x`). For hosts: `host::default::path_error` returns an
  error that carries a `host::FileError` naming the file (its `to_string()` is unchanged, Java's
  `getMessage()`), and gives EPERM the kind `Other` instead of `PermissionDenied`, since Java throws
  no `AccessDeniedException` for it.
- JSON (v0.32.0, v0.35.0): `JSON_PARSE`, `READ_JSON_FILE` and `-p` read JSON as RFC 8259 writes
  it, nested at most 1000 levels (was 10,000), and refuse a numeral too large to represent
  (`JSON_PARSE() value.rows.2.size is a number too large to represent`); `JSON_FORMAT`,
  `WRITE_JSON_FILE` and a non-string HTTP body refuse Infinity and NaN, which a script now reaches
  only through a decimal literal past the double range (`value::format::json` fails on them).
- Errors (v0.37.0): every runtime error has a position — a built-in's carries its call's — and
  the column counts from 1 in every report, in syntax errors and `Engine::validate`'s lines too. A
  host builtin's error or panic is a runtime error at its call, which the script's handler sees.
- The loop-limit error suggests `Use 'loop ... infinite do'` for every loop (v0.35.0).
- Function calls nest at most 64 deep on every target (Java 0.47.0, `interp::MAX_CALL_DEPTH`; was
  5,000 natively and 128 on wasm32): the 65th call is
  `Function calls exceeded maximum depth (64). Check for a function that calls itself without end.`
  at that call. The count goes on into imported functions and into `multi` workers, which start at
  the depth of their block; the `on error` handler starts at 0. `Engine::set_max_call_depth`
  stays, and the stack guards name the depth they stopped at.
- An aborted run starts no new work (Java 0.46.1): a `multi` worker started after the abort runs
  none of its statements, and `SLEEP`, blocking work and host calls check the abort before they
  start. A `monitor` interval is checked when the `multi` starts, before its setup, and a `return`
  in a monitor body ends that iteration (v0.37.0).
- The CLI exits with code 1 after a runtime error, handled or not, and after a load-time refusal
  (was 0), prints the 0.47.0 usage text, and under `--result-only` prints the value the handler
  returned after a failure; `-p` refuses a numeral too large to represent (exit code 2); the REPL's
  debugger console counts columns from 1; the DAP server reports a failure before the handler runs,
  exits with code 1 after one, and fails a launch whose props hold a numeral too large to
  represent.
- Strings count UTF-16 code units, as Java's do (spec v0.29.0): `LEN("a😀b")` is 4, and `CHARS`,
  indexing, `SUBSTRING`, `FIND`, `FIND_FIRST`, `FIND_LAST` and `REGEX_FIND`'s `position` count
  units. A position may fall between the two halves of a surrogate pair, and a string then holds
  that half, as a Java string does: it prints as `?`, and halves that meet again make the
  character. For hosts (`value::Text`): `char_len` is now `len_utf16` and `char_at` `unit_at`;
  `from_utf16`, `has_unpaired_surrogate` and `utf16()` are new; `Text` is no longer `Borrow<str>`,
  and a `Text` holding a half equals no `&str`. What is left of the old difference: a half used as
  an object key or in an error message becomes `?` (R-VAL-5), a path holding one is an error where
  the jar crashes (R-HOST-4), and Java's regular expressions also search between the halves of a
  pair (R-BI-1).
- Strings longer than Java's longest (2,147,483,647 UTF-16 code units) are a positioned runtime
  error, `String is too long: more than 2147483647 UTF-16 code units`, where the jar dies of
  `OutOfMemoryError` (R-VAL-12); before, the native runtime went on building them until memory ran
  out.
- The wasm engine speaks ABI revision 2 (`pt_version().abi`; the glue refuses any other revision):
  every `column` it hands the host — runtime and syntax errors, `pt_validate` findings, a paused
  frame and its call sites — counts from 1. A failed run whose `on error` handler ran has
  `handler: { kind, value, error }` beside `error`; the engine reported the error on `err` before
  the handler ran, so a host that prints errors skips such an outcome (the glue decodes
  `handler.value` and keeps its text as a non-enumerable `valueJson`). `pt_validate` reports the
  first load-time violation as a `load` problem. `maxCallDepth` defaults to 64. Integers within
  ±(2^53 − 1) cross the ABI exactly and stay integers; a host's Infinity is refused by the engine
  and a NaN by the glue, in Java's words; host JSON nests at most 1,000 levels. The stack budgets
  (256 KiB, 160 KiB in browser workers) were measured again at the new depth. The playground
  highlights `on` and `otherwise`, knows `_ERROR` and the new built-ins (help in English and
  Korean), shows a handled failure once and positions from 1, and has two new samples — `on error`
  and `otherwise`, and rounding, number patterns, `TEXT` and `ALIGN_*` — 25 in all, each checked
  against the 0.47.0 jar; its output pane boxes runs of wide characters to the engine's columns,
  so tables padded with `ALIGN_*` line up as the jar prints them. A file operation's error reply
  names the path that failed (`{"kind","message":<path>[,"reason"]}`), and the engine words the
  error as the default platform does — `No such file or directory: <path>`, `Is a directory` for
  reading a directory, … (spec v0.27.0); before, file errors on wasm showed the bare path. The
  glue's `hostError(kind, path, reason?)` takes an optional reason, and a Node fs error gives its
  path (EPERM: `Other`, `Operation not permitted`). `propertee.wasm` is about 1.89 MB (645 KB with
  `gzip -9`).
- Documentation: `docs/LANGUAGE.md` is the specification v0.37.0; `docs/conformance-tests.md`
  describes the 172 fixtures, with a section for each specification version from v0.27.0, and its
  list of differences was checked entry by entry against the 0.47.0 jar; `docs/embedding.md`
  covers the new host API; `docs/m9-decisions.ko.md` (g) records the decisions of this release.
- The crates are version 0.2.0; `propertee_core::SPEC_VERSION` is `0.37.0` and `JAVA_BASELINE`
  `0.47.0`.

### Removed

- Documented differences the 0.47.0 jar no longer shows, kept in the list by their ids: malformed
  JSON numbers and very deep JSON (R-VAL-4) and a malformed `-p` (R-CLI-4), on which the jar died
  of a `NumberFormatException` or a stack overflow, and the `SLEEP` deadline that wrapped around in
  Java (R-CONC-6).
- The documented difference in string units (R-VAL-1), withdrawn and kept by its id: this runtime
  now counts UTF-16 code units as Java does (see "Changed").

### Fixed

- Regular expressions gave a match other than Java's in two cases the `regex` crate decides its
  own way, both found by differential runs against the jar: a match that was not the leftmost one
  when the pattern held a literal (`REGEX_FIND("yxaac11", "a|.aa")` gave `a` at 3 where Java gives
  `xaa` at 2) and alternatives whose shared prefix the crate factors out
  (`REGEX_FIND("aabab", "a+ab|a+bab")` gave `aabab` where Java gives `aab`). Every pattern and every
  alternation now gets an alternative that cannot match, which keeps the crate to Java's order; it
  also turns off the crate's reverse searches, so an end-anchored pattern without a match on 1.2 MB
  of input takes 250 µs instead of 0.3 µs, and other patterns up to 1.8 times as long.
- A multi-line `^` matched where a match starts at the end of the input (after a final line
  break, or in an empty input), which Java's never does: `MATCHES("", "(?m)^")` was true.
- `SLEEP` with a duration past about 9.2 × 10^12 ms returned at once (its nanoseconds wrapped
  around); the wake time now saturates, as Java's does since 0.42.0, so such a sleep does not end.

## [0.1.0] - 2026-10-20

Initial release: a Rust port of the ProperTee runtime `propertee2-java` Release 0.35.0 (HEAD
`e76ad86`), implementing the language specification v0.26.0. Values (including which containers
are shared and where they are copied), error messages and positions, output formatting and the
scheduling order of logical threads are those of the Java runtime byte for byte; the deliberate
differences are listed in [`docs/conformance-tests.md`](docs/conformance-tests.md#rust-차이).

### Added

- `propertee-core`, the runtime library:
  - a hand-written lexer and parser that reproduces the reference ANTLR 4.9.3 parser (same trees,
    same first syntax error with its position and message) by replaying the grammar's ATN, with a
    nesting limit of 400 rule levels;
  - the value model: 32-bit integers and doubles as nominal types, strings that know their length
    in characters, insertion-ordered objects, `FILE_LINES` arrays read as they are used, and Java's
    reference semantics — objects and arrays are shared, mutable containers, a read yields the
    live container and a deep copy is made exactly where the Java runtime makes one (every store,
    thread arguments, `multi` snapshots, returns across a module or host boundary, the copying
    builtins); Java-exact display, JSON and number formatting;
  - the builtin functions with Java's error strings (71 in the catalog, plus `PRINT`, `SLEEP`,
    `FAIL` and `UNWRAP`, which the interpreter dispatches itself), a port of `java.util.TimSort`,
    and `MATCHES`/`REGEX_FIND` that translate Java regular expressions to the `regex` crate;
  - the cooperative executor: one baton, deterministic round-robin, logical threads as async state
    machines on a single-threaded executor, blocking host work on a pool of helper threads,
    `SLEEP`, a real and a virtual clock, a poll budget, and cooperative abort;
  - the interpreter with `multi`/`thread`/`monitor`, `import` modules, sessions, the debugger hooks
    (`debug` statements, breakpoints, stepping, evaluation in the paused frame) and a
    user-function call-depth limit (5,000 natively, 128 on wasm32) with a stack guard;
  - the host API: `Engine` (blocking `run`/`execute` on a dedicated big-stack thread, poll-driven
    `start`), `Session`, external functions (blocking, pure, host-completed futures),
    `PlatformProvider` with the native `DefaultPlatform` (ENV, files, an HTTP/1.1 client for
    `http://`), `Clock`, `ModuleResolver`, `TaskRunner` with `SimpleTaskRunner` (`/bin/sh -c`),
    `AbortHandle`;
  - features `regex` and `shell` (both on by default); with neither, no external crate.
- `propertee2`, the command-line runtime: script mode with `-p`, `--result-only`, `--module-root`
  and `_ARGS`; the REPL (`:load`, `:run`, `:debug`, `:list`, breakpoints) and its `debug>` console;
  the DAP server (`--dap`) for the VS Code extension; Java's exit codes; `--version` with the build
  kind; `PROPERTEE_STACK_MB` for the interpreter threads' stack; the open-file limit raised at
  startup as the JVM does.
- `propertee-wasm`, the engine for `wasm32-unknown-unknown` behind a small C ABI (no wasm-bindgen;
  `crates/propertee-wasm/ABI.md`), `web/propertee.js`, a dependency-free glue for browsers and
  Node, and the playground page `web/playground/index.html` (the propertee-js playground with the
  wasm engine: samples, a virtual file system, mocked HTTP and SHELL, a snapshot debugger).
- Closed-network builds: the five dependencies vendored in `vendor/`, `build-linux.sh` (a glibc
  build on Linux and a fully static musl build, cross-built with rust-lld), `build-wasm.sh`, and
  `BUILD.md` for offline toolchain installation. The artifacts do not depend on the checkout path
  and rebuild byte for byte.
- Tests: the 136 conformance fixtures of propertee2-java with a native harness
  (`crates/propertee-core/tests/conformance.rs`) and a Node harness for the wasm build
  (`web/test/wasm-conformance.mjs`), both passing byte for byte, 5 times under a real and a virtual
  clock; ports of the Java unit tests; jar-checked aliasing and string corpora; 1,168 tests in the
  workspace (12 of them doctests).
- Tools: `tools/ast/` (parser diff against the jar's ANTLR parser) and `tools/diff-run.sh`
  (differential runs of the jar against the binary).
- Documentation: `README.md`, `README.ko.md`, `docs/embedding.md`, `docs/conformance-tests.md`
  (with the list of differences from the Java runtime), `docs/LANGUAGE.md` (the specification
  v0.26.0), `docs/m9-decisions.ko.md` and `docs/PORTING_PLAN.ko.md` (the original plan, kept as a
  historical document).
- `THIRD-PARTY-NOTICES`: the license notices of the third-party code in the build outputs (the
  vendored crates, the Rust standard library and its crates, and in the static Linux binary LLVM's
  libunwind and musl libc), written by `tools/third-party-notices.py` from local files only; the
  build scripts copy it next to their outputs.

### Changed

Against the release candidate of 2026-10-19, after the cross-validation rounds against the jar
(interpreter semantics, concurrency, a differential corpus with fuzzing, robustness, end to end)
and the final six-lens validation of the merged tree (semantics, CLI, robustness and limits, wasm
and glue, build, docs: 41 findings, 2 major, 28 minor, 11 trivial, none critical) with its fix
round, and the re-validation of the fixed tree (three rounds of two independent re-validators each,
each round's findings fixed before the next and the last round's in a fourth, which one more
re-validator checked: 14 distinct findings, 7 minor and 7 trivial, none critical or major, all fixed
or documented):

- Values follow Java's reference semantics instead of copy-on-write snapshots. Copy-on-write was
  observably different from the jar: a loop saw a copy of its collection instead of the elements
  the loop body changed in place, an operand evaluated before a call that changed its container
  printed the old value, and graph traversals that mark visited nodes ran differently. Containers
  now have identity (`Value::Object(ObjRef)`, `Value::Array(ArrRef)`; `Value::Lines` is gone), a
  read yields the live container, and copies happen exactly at Java's `Values.deepCopy` and
  `materialize` sites; a 242-script aliasing corpus is identical to the jar natively and on wasm.
  Member and element writes are in place, O(1) (they copied the whole container). Two documented
  differences are gone (copies of a `FILE_LINES` array sharing their lines; dynamic keys in an
  assignment chain) and two are new (a value that contains itself is a runtime error where Java
  overflows its stack, R-VAL-10; copying deep, narrow structures over and over costs a constant
  factor more than the jar, R-VAL-11). The specification's "Modifying a variable never affects any
  other variable" describes pure value semantics; where it disagrees with the jar this runtime
  follows the jar (`docs/m9-decisions.ko.md` (e)1 and the proposed wording, (f)).
- Embedding API for values: `Value::Str(Text)` (a string with its character count: `LEN` and
  positions in ASCII text are O(1)), `ObjRef`/`ArrRef` handles with `Handle`/`HandleGuard`,
  `Value::{deep_copy, same, into_copy, array_ref, file_lines}`, `Obj::deep_copy`; `as_object`
  returns the handle and `as_array` a `Vec` of aliases. `Session::globals`, an `Outcome`'s
  globals and debugger frames hand out the live containers, as Java's live maps do.
- Copying and freeing deep, narrow values is 1.7–2.1 times faster: each thread keeps the cells of
  the containers it frees for the next ones it makes (a bounded pool: at most about 9 MiB per
  thread, about half on wasm32, never more cells than the thread made itself, none on the engine's
  helper threads of blocking work; freed when the thread ends), and the copy walk and the teardown
  are leaner. Copying chains of tiny containers over and over still takes 3.4–4.1 times the jar's
  time (was 6.0–8.5 times; R-VAL-11).
- `CONTAINS(array, x)` and `JOIN` read the array in place instead of copying its elements on every
  call: `CONTAINS` of an integer over 10^6 integers takes 0.4 times the jar's time (was 8.6 times).
- The glue's `stackBudget` load option defaults to `'auto'`: runs in a browser worker, whose stack
  is about half the main thread's in Chrome, get 160 KiB (`SMALL_STACK_BUDGET`) instead of 256 KiB;
  everywhere else the engine default stays. A run's own `cfg.stackBudget`, an explicit number or
  `stackBudget: undefined` still win.
- The glue decodes values as Maps in the script's key order with `load(…, { ordered: true })` (the
  playground's mode), and hands out the PT-JSON text of every value (`outcome.resultJson`,
  `returnValueJson`, `echoJson`, an external's `argsJson`, a pause's `snapshotJson`) and
  `parsePtJson`; hosts may answer with Maps. The default decoding is unchanged.
- Natively a blocking call made while another logical thread is ready gives its helper thread up
  to 200 µs, so fast work (`ENV`, `FILE_EXISTS`) resumes in the jar's order; helper threads are a
  process-wide warm pool.
- The parser's prediction memo outlives a parse (a process-wide pool), and the REPL parses each
  input once (`Session::parse`, `Session::eval_parsed`): a 20,000-input REPL session took 4–11 s
  and now takes 0.4–1.2 s (the jar: 0.8–2.2 s).
- Finishing an `Execution` early or dropping an unfinished `Execution` or `SessionEval` aborts the
  run, so its running `SHELL` tasks are killed; `Execution::block_on` runs on the engine's
  dedicated stack like `Engine::execute`.
- The CLI raises the soft `RLIMIT_NOFILE` at startup like HotSpot's `MaxFDLimit`, so many
  concurrent `SHELL`s no longer fail with "Too many open files" under macOS's default limit of 256.
  `propertee-cli` is `#![deny(unsafe_code)]` with one audited module (`rlimit.rs`).
- The static musl build prints glibc's `strerror` texts, as the jar on a glibc JDK does.
- HTTP: `TRACE` with a body is refused only over `http` (over `https` Java connects), natively and in
  the glue.
- The playground's variables panel prints empty arrays and objects as `[]` / `{}` (the jar's
  debugger does); Stop while paused ends the whole debug session; results print ±Infinity as Java
  does and keep the script's key order.
- `build-linux.sh` and `build-wasm.sh` copy from the target directory cargo actually uses
  (`CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`, `build.target-dir`) and remap the checkout path
  (`--remap-path-prefix`), so the artifacts are reproducible.
- The build scripts build with the `cargo` first on `PATH` (`~/.cargo/bin` only when `PATH` has
  none), stop when `RUSTFLAGS` or `CARGO_ENCODED_RUSTFLAGS` is set (cargo would drop the config's
  target flags and the path remap without a word), and copy `THIRD-PARTY-NOTICES` next to their
  outputs. `build-linux.sh --musl-only` builds the static binary alone (no C compiler needed).
  `build-wasm.sh` gives wasm-opt the module's features and changes `dist/wasm` only when wasm-opt
  succeeds. The `propertee2` binary's root is `#![forbid(unsafe_code)]` too.
- wasm32: the core's default call depth is 128 (was 400), and every poll has a stack budget
  (256 KiB of shadow stack by default, `cfg.stackBudget`), so no recursion traps on V8's default
  stack; new `Execution::set_stack_budget` / `SessionEval::set_stack_budget` and
  `DEFAULT_POLL_STACK_BUDGET` (off natively).
- `Engine::set_stack_size` raises values below 4 MiB to `MIN_STACK_SIZE` (4 MiB).
- The wasm ABI has a diagnostic export, `pt_heap_live`: the bytes the module's allocator has
  handed out and not taken back (a compatible addition; the ABI revision stays 1).
- `host::default::jstring::{decode_lossy, decode_strict}` (the JDK's UTF-8 decoding),
  `host::default::{path_error, io_error}` (Java's NIO error texts) and
  `host::default::{MAX_ARRAY_SIZE, array_too_large, read_all_bytes}` (Java's array limit on
  reads) are public; the CLI uses them.

### Fixed

- K1: a debugger evaluation at the deepest call on a small engine stack (below 4 MiB) overflowed
  the thread in debug builds.
- K2: a debugger step did not record the return of an imported module function called from
  inside another function (`mf returned …`, DAP `(return) mf`).
- K3/K4: deep recursion on wasm32 could trap the instance instead of ending with the depth error:
  with the core's old default depth of 400 (embedders using the core directly), and in the wasm
  engine when the recursive call sat inside about 12 or more nested blocks per level.
- K5: an abort between two polls let the paused fiber run one more statement. (Other fibers parked
  in a hand-off may still run one statement, as in Java; the docs now say so and a test pins it.)
- K6, K7, K8: source comments that claimed Java's abort interrupts `SHELL`, a stale test comment,
  and rustdoc warnings (`cargo doc` is clean with `-D warnings`).
- K9: `multi` in code evaluated at a debugger break was rejected even when it starts no thread or
  monitor; it now fails only where it would have to wait, after its `limit` and setup ran (and,
  with only a monitor, after its interval literal is checked), as the jar reports those errors.
- K10: the CLI's own JDK UTF-8 decoder is replaced by the core's (equivalent on 27 million inputs).
- K11: the playground re-encoded a whole file for every 64 KiB chunk a `FILE_LINES` loop read.
- Setting or removing the debug handler from inside a break, or from another thread while a
  break waits, deadlocked.
- `Execution::block_on` called on a small thread could overflow that thread's stack.
- HTTP with a body to an out-of-range port gave the bodyless error text; the module root's ELOOP
  message lacked Java's suffix.
- `TZ=SystemV/EST5` and the JDK's 12 other `SystemV/*` zone ids gave UTC; they now follow the JDK's
  own offsets and daylight-saving rules, as the jar does on every OS.
- `SORT_BY`/`SORT_BY_DESC` made every key's text before sorting, so a key that contains itself
  failed the sort even when it was never compared, and hid a later missing-key error; a key's text
  is now made only inside a comparison of keys that are not both numbers, as in Java.
- Reading a source of unknown size had no limit and could take all of the machine's memory:
  `READ_FILE`, `READ_JSON_FILE` or `READ_LINES` of a FIFO, a pipe or `/dev/zero`, an HTTP body, and
  the CLI's script, module, console and DAP reads. They now stop at Java's array limit
  (2,147,483,639 bytes, or a line of that length) with `Required array size too large`, where the
  jar dies of `OutOfMemoryError`. `READ_LINES` of a FIFO, or of a pipe that is empty when it is
  opened, failed with `Illegal seek`; it now reads it (a pipe as the jar does; the jar opens a FIFO
  twice and waits for a second writer, R-HOST-4).
- The playground printed ±Infinity in results as `null` and listed integer-like object keys first
  (in results, the variables panel and the SHELL mocks); it now loads the engine in the glue's
  ordered mode.
- `build-linux.sh` ignored `CARGO_TARGET_DIR` and could copy a stale binary into `dist/`.
- `build-wasm.sh` ignored every argument but `--probe`, so a typo such as `--prob` built without
  the probe and an option meant for `build-linux.sh` went unnoticed; it now stops with
  `usage: sh build-wasm.sh [--probe]` (exit 1), as `build-linux.sh` does for its options.
- `BUILD.md` checked the checksums with `sha256sum -c dist/…` from the repository root, where the
  file names in the `.sha256` files are not found; it now runs the check inside `dist/`.
  `tools/ast/diff.sh` defaulted to one developer's paths and passed with an empty corpus when the
  directory was missing; it now looks next to the checkout and stops on a missing jar or corpus.
- The ABI fuzzer's memory check compared rounds that were not the same (runs freed in an earlier
  round entered the random picks), and a page count cannot tell allocator fragmentation from a
  leak, so it failed now and then without a leak. Every round now replays round 0 event by event
  (the fuzzer checks it), every round after round 1 must end with round 1's live heap bytes
  (`pt_heap_live`), so a leak of any size fails, and memory that grows after round 1 fails only if
  it grows again within 8 rounds.
- Without `pt_heap_live` (an older build) the fuzzer passed such a re-run as "allocator
  fragmentation", which it cannot tell from a slow leak there; it keeps the strict page check for
  those builds, and says when fewer than 3 rounds compare no memory.
- The glue dropped a leading U+FEFF from every output line (the WHATWG decoder's default); lines
  reach `out` and `err` with it, as the jar prints them.
- The glue's default `fetchHttp` read response bodies with `Response.text()`, which drops a
  leading U+FEFF and replaces malformed UTF-8 by the WHATWG rules (`ED A0 80` became three U+FFFD);
  it now decodes them as the jar does (Java's `new String(bytes, UTF_8)`), so the text of a body
  that reaches the glue as it reaches the jar is the jar's (fetch decodes a `Content-Encoding`,
  which Java leaves alone).
- The glue's default `fetchHttp` timed the whole exchange with one timer, so a body that kept
  arriving failed with `Read timed out` where the jar, which times each read, read it to its end;
  it now starts the timer again when the response head arrives and at every body chunk, so after
  the head each chunk gets a wait of its own. The first wait still covers the connection, the
  upload, every redirect hop and the whole response head, which fetch does in one call: Java times
  the connect on its own, does not time the upload, and times each read of the head and each
  redirect hop afresh, so a slowly sent head, a redirect chain or an upload that together take
  longer than the timeout fail with `Read timed out` under the glue where the jar and the native
  platform finish (under a 1,000 ms timeout: a head sent a header line every 300 ms for 1.5 s, 3
  responses that take 600 ms each, an 8 MiB upload that the server reads in about 7 s; R-WASM-2). A
  host that needs the jar's HTTP passes its own `host.http`. The glue also sends
  `Accept-Encoding: identity` unless the script names an `Accept-Encoding` (Node's fetch asked for
  `gzip, deflate`), so a server that compresses on request answers it as it answers the jar.
- The deviation list described the inputs on which the jar dies only at the top level: in a
  `multi` worker the jar fails the worker (or, after a stack overflow, leaves it `running`) and
  the run goes on, with outcomes that differ from Rust's (R-GEN-1). It also said that the glue's
  `fetchHttp` sends the request Java would; fetch adds and orders headers, decodes content codings,
  follows its own redirect rules and refuses framing Java reads, now each listed with the jar's
  answer (R-WASM-2).
- A debugger pause on wasm read every `FILE_LINES` array of the frame that was not read yet, which
  changed what the run did next (a file rewritten since no longer failed the loop over it); the
  snapshot now shows such an array as `<lines of 'PATH', not read yet>` and leaves it unread.
- The glue's `load(…, { stackBudget })` accepted numbers above 4294967295, after which every run
  was a `config` outcome, and `run.setBreakpoints` ignored a set holding a line that is not a whole
  number from 1 (the old breakpoints stayed live); both are now a `TypeError` at the call.
- The playground highlights `import` and `as`, and its keyword bar offers them and `limit`.
