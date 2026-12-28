# tools/ast — parser diff against the reference ANTLR parser

The Rust parser (`crates/propertee-core/src/parser/`) must parse exactly like the ANTLR 4.9.3
parser inside `propertee2.jar` (propertee2-java 0.52.0, spec v0.40.0, whose grammar makes `onerror` and `onstop` one word each — before that the grammar had not changed since 0.47.0, spec v0.37.0): the same tree for every
valid input and, for every invalid input, the same FIRST syntax error — position, EOF flag and
message. What happens to a parsed script at load rides along: the load-time checks of spec v0.37.0
(and v0.39.0's `on stop`, the word `onstop` since v0.40.0)
(Java `LoadChecks`) and the restriction scan (Java `Validator`) must give the jar's verdicts. These
tools compare the two over a large corpus.

| file | what |
|------|------|
| `AstDump.java` | reference side: parses each input with the jar's own `com.flatide.propertee2.Parsing.parse` — with `--trace`, with the jar's `ProperTeeLexer`/`ProperTeeParser` set up like `Parsing` (throwing listener on lexer and parser), so that the predictions can be recorded — and prints the result; with `--checks`, also what the jar's `LoadChecks` and `Validator` say |
| `../../crates/propertee-core/tests/parser_dump_tool.rs` | Rust side (an ignored test): the same output via `parser::dump::reference_format` |
| `gen_corpus.py` | writes the generated corpus as *bundles* (many inputs per file) |
| `diff.sh` | builds both sides, runs every corpus part, compares byte for byte |
| `gen_atn.py` | regenerates `parser/atn_data.rs` (the serialized ATN of the generated `ProperTeeParser.java`) |

## Output format (both sides)

```
== <input name>
tree <Trees.toStringTree(root, parser)>
pos <rule@L:C[s,e) …>          pre-order, every rule node: first-token line:col and code-point range ([] = no tokens)
```
or, for a syntax error,
```
error <L>:<C> eof=<at_eof> src=<source name>
message syntax error at L:C - <ANTLR detail>
```
and with `--trace` / `PARSER_DUMP_TRACE=1` a last line `trace dDECISION@TOKEN=ALT …` listing every
`adaptivePredict` result, so a divergence shows up at the first differing decision.

With `--checks HIDDEN IGNORED` / `PARSER_DUMP_CHECKS='HIDDEN;IGNORED'` (comma-separated hidden
keywords and ignored functions) an input that parses also gets, after `pos`,
```
load <L>:<C> <message>         LoadChecks.firstViolation(root): the first violation of the load-time checks ("-": none)
gate <L>:<C> <message>         … or of the host restrictions, whichever comes first in the script ("-": none)
scan <violation> | …           Validator.validate: every restriction violation, in document order
```

Columns: `error`, `load` and `gate` give the position as ANTLR counts it, the column from 0; the
`message` and the `scan` texts are what Java prints, the column from 1 (spec v0.37.0).

A bundle is `@@ <name> <byte length>\n<raw UTF-8 bytes>\n`, repeated.

## Running

```sh
tools/ast/diff.sh [OUT_DIR]        # default OUT_DIR = .scratch/astdiff
TRACE=0 tools/ast/diff.sh          # without traces: the jar's Parsing.parse; Java's static DFA cache is then shared by all inputs
EXTENDED=1 tools/ast/diff.sh       # plus the extended corpus (about 1.5 million more inputs)
CHECKS=0 tools/ast/diff.sh         # without the load-time verdicts
```

Needs `JAVA_HOME` (default `/opt/homebrew/opt/openjdk@25`), `PROPERTEE2_JAR` (default
`../propertee2-java/dist/propertee2.jar` next to this checkout), python3 and cargo.
A missing jar or `CORPUS_ROOT` directory stops the script with exit status 2. The load-time
verdicts are taken under `CHECKS_HIDDEN` (default `loop,multi,debug`) and `CHECKS_IGNORED`
(default `g,h,LEN,SHELL`).

Corpus parts: all fixtures (`fixtures`), every other `*.tee` under `CORPUS_ROOT` (`tree`, default
the directory that holds this checkout, excluding `node_modules`, `target`, `build`, `.git`), and
the generated bundles: `tricky` (hand-written tricky/broken inputs: precedence, the `not` footgun,
return-before-assignment, adjacent statements, comments/strings across lines, CRLF, tabs, every
keyword in odd places, unclosed blocks, stray characters, empty files, deep nesting; `otherwise`
in every position, chained, nested and with blocks, `on error`, `on` and `otherwise` where names
used to stand; and what the load-time checks decide on: `break`/`continue` against loops,
function and monitor bodies, the line a `return` value starts on, the handler's place and name,
restrictions against checks; `on stop` in and out of its place, spec v0.39.0; and spec v0.40.0's `onerror` and `onstop`,
with and without a name — every v37/v39 input that has a handler again in the new spelling, every keyword as a handler's
name, the words as names and members, `on` as a name and the two-word forms as syntax errors), `truncate` (every fixture cut after each token), `delete` /
`insert` / `replace` (single-token mutations of every fixture), `crlf`, `fuzz` (random programs
— with handlers and `otherwise` fallbacks of every kind, and functions with `onstop` blocks, with and
without a name — and
their mutations) and `charfuzz`
(character soup + Unicode/astral/CR-only position cases). `EXTENDED=1` adds `soup` (random token
sequences of 1–40 tokens), `multiedit` (random programs with 1–6 token edits, swaps included),
`presoup` (a fixture prefix or random program followed by token soup), `unicode` (control
characters, BOM, U+2028/U+2029, combining and astral characters, noncharacters, also inside
strings and comments before an error), `exh3` / `exh4` (every sequence of up to 3 tokens over 55
token kinds, and of exactly 4 tokens over 33) and `deep` (every nesting construct just within
`MAX_RULE_DEPTH`, parsing or failing at the deepest point).

With the Release 0.63.1 jar (2026-12-28; no grammar change; made with a jar of the working tree before it, whose
classes are the same) they were regenerated once more: only `138_file_lines` changed (its script is longer).

With the Release 0.63.0 jar (2026-12-26; spec v0.48.0, a loop goes over a copy of its collection, no grammar change)
all four stored bundles and every fixture reference were regenerated again: of the 200 scripts before it only `66_sort`
changed (its script is longer), `201_thread_values`, `202_thread_turns`, `203_loop_over_changed_collection` and
`204_loop_goes_over_a_copy` were added, the `tricky`, `charfuzz` and `programs` bundles came out byte for byte the same,
and the `adversarial` sample changed with the fixtures it samples.

With the Release 0.62.0 jar (2026-12-24; spec v0.47.0, a module can import other modules, no grammar change; first
made with a jar of the working tree before it, whose classes are the same) all four stored bundles and every fixture reference were regenerated
again: the references of the 195 scripts before it and the `tricky`, `charfuzz` and `programs` bundles came out byte
for byte the same, `200_nested_imports` and its four modules in `shop/` were added, and the `adversarial` sample
changed with the fixtures it samples.

With the Release 0.61.0 jar (2026-12-22; spec v0.46.0, `LIST_DIR` options, no grammar change) all four stored
bundles and every fixture reference were regenerated again: of the 192 fixtures before it only
`140_list_dir_pattern` changed (its script now asks for hidden entries), `199_list_dir_options` was added, the
`tricky`, `charfuzz` and `programs` bundles came out byte for byte the same, and the `adversarial` sample changed
with the fixtures it samples. On 2026-12-24 the reference of `199_list_dir_options` was made once more with that jar
(its last block has `limit 1` since propertee2-java `399210f`); the four bundles came out the same.

With a jar built from the propertee2-java working tree of 2026-12-18 (on `9067cf2`; its classes are those of
Release 0.60.0, `4b424af`; spec v0.45.0, `PROGRESS`, no grammar change) all four stored bundles and every fixture
reference were regenerated again: the
references of the 191 fixtures before it and the `tricky`, `charfuzz` and `programs` bundles came out byte for
byte the same, `198_progress` was added, and the `adversarial` sample changed with the fixtures it samples.

With the Release 0.57.0 jar (2026-12-17; spec v0.43.0, no grammar change) all four stored bundles and every
fixture reference were regenerated again: the references of the 190 fixtures and the `tricky`, `charfuzz` and
`programs` bundles came out byte for byte the same, `197_file_encodings` was added, and the `adversarial` sample
changed with the fixtures it samples.

With the Release 0.56.0 jar (2026-12-17; spec v0.42.0, no grammar change) all four stored bundles and every
fixture reference were regenerated: the references of the 189 fixtures and the `tricky`, `charfuzz` and `programs`
bundles came out byte for byte the same, `196_list_dir_patterns` was added, and the `adversarial` sample changed
with the fixtures it samples.

With the Release 0.52.0 jar (2026-12-01; spec v0.40.0, a grammar change) the parser tables followed the
generated parser: `atn_data.rs` regenerated with `gen_atn.py`, and `parse.rs` moved to the new state, decision and
rule numbers (a map between the old and the new generated `ProperTeeParser.java`, checked state by state), with the
new `stopHandler` rule and the optional names written after them. All four stored bundles and every fixture
reference were regenerated with that jar; `tricky` gained the v40 inputs and the random generators now write the
handlers the new way from the same random numbers. The corpus run with that jar: 160,639 inputs (with fixture 190 as
Java `a23a476` extended it; 159,853 before), all byte-identical (trees, positions, load-time verdicts, errors and
decision traces); the extended corpus was not run again.

With the Release 0.50.0 jar (2026-11-29) only the stored fixture references were regenerated: the
174 of 0.47.0 came out byte for byte the same, and the three new fixtures were added. With the jar
of spec v0.39.0 (built from the `propertee2-java` working tree of 2026-11-30, whose code Release
0.51.0 is; the Release 0.51.0 jar reproduces every stored fixture reference) all four stored
bundles and every fixture reference were regenerated: of the fixtures only `170_error_on_error_name`
changed (the new message), the eight new ones were added; `tricky` gained the `on stop` inputs, and
there and in `programs` the verdicts on `on <word>` changed (the new message, at the word); and the
`adversarial` sample changed with the fixtures it samples. The corpus run with that jar (`fuzz` now
also has 2,000 programs with `on stop` blocks, from a generator of their own): 156,597 inputs, all
byte-identical; the extended corpus was not run again. The run before, with the Release 0.47.0
jar: 139,792 inputs, all byte-identical (trees, positions, load-time
verdicts, errors and decision traces), with and without traces; with `EXTENDED=1`, 1,665,276
inputs, all identical. Of the 1,665,276, 46,035 parse (30,461 of the 139,792); the load-time
checks refuse 4,489 of them, the checks and the restrictions together 22,186.

## Stored references

`crates/propertee-core/tests/parser_reference/` holds jar output so the tests run without Java:
`fixtures/<name>.txt` (tree + pos + load-time verdicts + trace of each fixture, compared by
`tests/parser_fixtures.rs`) and `tricky.*`, `charfuzz.*`, `adversarial.*`, `programs.*` (bundle +
results without `pos` lines, compared by `tests/parser_errors.rs`). `gen_corpus.py --stored`
writes the four bundles: every tricky input, every tenth `charfuzz` input with every Unicode case,
a fixed sample of the extended corpus with the cheap `deep` cases (`adversarial`), and 300 random
programs that parse (`programs`). Regenerate after a deliberate change, from the repository root
(the restrictions are the ones the tests name):

```sh
R=crates/propertee-core/tests/parser_reference
python3 tools/ast/gen_corpus.py $R crates/propertee-core/tests/fixtures --stored
J="java -cp $JAR:.scratch/astdiff/classes AstDump --checks loop,multi,debug g,h,LEN,SHELL"
rm -f $R/fixtures/*.txt
for f in $(cd crates/propertee-core/tests/fixtures && ls *.tee util/*.tee); do
   $J --trace crates/propertee-core/tests/fixtures/$f | tail -n +2 > $R/fixtures/$(echo "$f" | sed 's|/|__|; s|\.tee$|.txt|'); done
for b in tricky charfuzz adversarial programs; do
   $J --bundle $R/$b.bundle | grep -av '^pos' > $R/$b.expected; done
```

## Known, intended differences

- Nesting deeper than `parser::MAX_RULE_DEPTH` (400) rule invocations is a syntax error
  (`input is nested too deeply`); Java parses until its stack overflows (a crash). With the
  `propertee2` CLI's default JVM stack, Java still parses and runs about 4,300 nested parentheses
  (Rust: 198), 5,900 chained unary minus or 8,800 `not` (Rust: ~397), 3,200 nested `if` blocks,
  2,400 nested calls or 2,350 nested arrays (Rust: ~133 each). The constructs of spec v0.37.0 nest
  the same way: at statement level the Rust parser takes 198 chained `otherwise`, 99 nested
  `otherwise` blocks and 132 nested handlers. At the limit it needs about 790 KB of stack in a
  debug build (`dump::to_string_tree` about 1.6 MB) and about 210 KB in release. `AstDump.java`
  prints `crash StackOverflowError` where Java overflows.
- A left-associative chain counts against the same limit, one level per operator, because it
  nests the tree (`a + b + c` is `(a + b) + c`, `a.b.c` is `(a.b).c`): at statement level a chain
  has at most 398 terms. Java parses chains of any length (they are loops in its parser) but
  overflows its stack evaluating one of about 5,000 terms (4,000 `and`). Without the bound,
  dropping the tree of a 20,000-term chain aborted the Rust process on a 2 MB thread.

## Performance parity notes

- A `-` may start the next statement (`x = 1\n-2` is `x = 1 - 2` only because ALL(*) resolves the
  ambiguity to the first alternative), so in a statement-level chain of binary minus
  (`x = a - b - c …`, `return a - b …`) every loop decision runs full-context prediction to the
  end of the statement: parsing is quadratic in that statement's length. The longest accepted
  chain (398 terms) takes about 1.9 s in release, the reference jar about 1.6 s; a 2,000-term one
  is rejected after about 16 s (the jar parses it in about 54 s). `+`, `*`, … chains and chains
  inside brackets, calls or conditions stay fast.
- A `return` with a value and an `otherwise` clause is ambiguous in the same way: `return x
  otherwise …` reads as that, or as a bare `return` followed by the statement `x otherwise …`,
  and ALL(*) settles it for the first reading only after full-context prediction to the end of
  the statement. One such `return` costs about 20 µs. In a chain of fallback returns (`return a
  otherwise return b otherwise return c …`) every `return` looks through the rest of the chain
  over contexts that grow with it, so the time grows with the cube of the length, on both sides:
  10 links take about 4 ms, 50 about 0.3 s (the jar 0.35 s), 100 about 2 s (the jar 1.7 s) and
  the longest accepted chain, 198 links in under 4 KB, about 15 s (the jar 12 s). A chain of value
  fallbacks (`x = a otherwise b otherwise c …`) stays fast.
