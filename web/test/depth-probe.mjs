#!/usr/bin/env node
// How deep can things nest before V8's call stack (fixed by the JS engine — `-zstack-size` only
// sizes wasm's linear-memory shadow stack) overflows? Every attempt runs in a fresh instance, since
// a "Maximum call stack size exceeded" trap leaves an instance unusable.
//
// Part A — crates/propertee-wasm/examples/depth_probe.rs (`sh build-wasm.sh --probe`): nested
// values (build+drop, equality, display, JSON, the ABI encoder, materialize, JSON_PARSE) and
// nested future polls (the shape of the interpreter's Box::pin recursion).
// Part B — the interpreter's user-call recursion through the glue (the shapes below, in a Run, a
// debug run and through an import) with both guards off (`cfg.stackBudget` 0, `cfg.maxCallDepth`
// lifted): the deepest call that still completes before V8's stack overflows.
// Part C — values json::MAX_DEPTH levels deep (arrays and objects) through every interpreter path
// a script can reach: JSON_PARSE, display, ==, JSON_FORMAT, copies, member writes, calls, an
// external, a debug snapshot, the outcome, drop.
// Part D — the stack budget (crates/propertee-wasm/src/config.rs DEFAULT_STACK_BUDGET, the core's
// DEFAULT_POLL_STACK_BUDGET), count limit lifted: per shape and mode, the shadow-stack bytes per
// call level (the budget is a shadow-stack measure, so the depth where it stops a recursion is
// the same in every V8 tier), the largest budget whose runaway recursion still ends with the
// depth error instead of a trap (bisection, 4 KiB steps), and the outcome under the defaults
// (`--check-budget BYTES`: also under that budget). The default budget must stay below the
// smallest of those with a margin.
// Part S — the shadow-stack bytes per call level alone, between two wide budgets (`--slope
// LO,HI` KiB, default 512,2048), precise for the deepest shapes too (Part D's narrow budgets
// round those); it needs a big V8 stack: `node --stack-size=7000 … --part s`. Being a shadow-stack
// measure, it is the same in every V8 tier and process.
//
//   node web/test/depth-probe.mjs [--probe PATH] [--wasm dist/wasm/propertee.wasm] [--max N]
//        [--part abcds] [--shapes direct,binary,…] [--modes run,debug,module] [--max-n N]
//        [--max-call-depth N] [--json-depth N] [--stack-budget BYTES] [--check-budget BYTES]
//        [--slope LO,HI] [--json]
// Run with `node --stack-size=…` to see how the limits move with V8's stack, and with
// `--liftoff-only` / `--no-liftoff` for V8's baseline / optimizing wasm tier alone. `--json`
// prints one JSON line per measurement instead.
//
//   node web/test/depth-probe.mjs --table N [--jobs J] [--raw FILE] [--wasm …] [--shapes …] [--modes …]
// measures BUILD.md's depth table: N processes for each V8 tier on V8's default stack (parts B,
// C, D) and on a 500 KB stack (parts C, D, with `--check-budget` SMALL_STACK_BUDGET), J at a time
// (default 3), and one Part S process; each cell is the minimum over the tiers and processes
// (`--raw FILE`: every measurement as a JSON line, with its process, tier and stack;
// `--report FILE,FILE…` prints the table of such files together, e.g. runs at different times).
// The largest trap-free budget is not the same in every process: some come out 4–8% lower, in
// streaks (BUILD.md), so the table needs several processes per cell and states their minima.

import { load, SMALL_STACK_BUDGET } from '../propertee.js';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const TARGET = process.env.CARGO_TARGET_DIR || path.join(ROOT, 'target');
const args = process.argv.slice(2);
const opt = (name, dflt) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : dflt;
};
const probePath = path.resolve(opt('--probe', path.join(TARGET, 'wasm32-unknown-unknown/wasm/examples/depth_probe.wasm')));
const wasmPath = path.resolve(opt('--wasm', path.join(ROOT, 'dist/wasm/propertee.wasm')));
const MAX = Number(opt('--max', 2000000));
const MAX_N = Number(opt('--max-n', 200000));
const JSON_OUT = args.includes('--json');
/** V8's flags of this process (the tier and the stack size), as the output names them. */
const FLAGS = process.execArgv.join(' ');

/** One measurement: `record` as a JSON line with `--json`, else the line `text` (if any). */
function emit(record, text) {
    if (!JSON_OUT) {
        if (text !== undefined) console.log(text);
    } else if (record) {
        console.log(JSON.stringify({ flags: FLAGS, ...record }));
    }
}

/** A header line (not with `--json`). */
const say = text => emit(undefined, text);

/** The largest depth in [lo, hi] for which `ok(depth)` holds (monotone), by bisection. */
async function maxDepth(ok, lo, hi) {
    if (!(await ok(lo))) return lo - 1;
    if (await ok(hi)) return hi;
    while (hi - lo > Math.max(1, Math.floor(lo / 100))) { // 1% resolution
        const mid = Math.floor((lo + hi) / 2);
        if (await ok(mid)) lo = mid; else hi = mid;
    }
    return lo;
}

async function partA() {
    if (!fs.existsSync(probePath)) {
        say(`Part A skipped: no probe at ${probePath} (sh build-wasm.sh --probe)`);
        return;
    }
    const module = await WebAssembly.compile(fs.readFileSync(probePath));
    const instance = async () => (await WebAssembly.instantiate(module, { pt_host: new Proxy({}, { get: () => () => 0 }) })).exports;
    const cap = (await instance()).probe_json_max_depth();
    say(`Part A — ${path.relative(ROOT, probePath)} (json::MAX_DEPTH on wasm32 = ${cap}), node ${process.version}`);
    const kinds = [
        [0, 'build + drop a nested value'],
        [1, 'equality of two nested values (then drop)'],
        [2, 'display (PRINT)'],
        [3, 'JSON_FORMAT'],
        [4, 'ABI encoder (codec::to_json)'],
        [5, 'materialize'],
        [6, 'JSON_PARSE (capped at MAX_DEPTH)'],
        [7, 'nested future polls (one boxed future per level)'],
    ];
    for (const [kind, label] of kinds) {
        let status = 0;
        const ok = async depth => {
            try {
                status = (await instance()).probe(kind, depth);
                return status !== 2;
            } catch (e) {
                if (e instanceof RangeError || e instanceof WebAssembly.RuntimeError) return false;
                throw e;
            }
        };
        const hi = kind === 6 ? Math.min(MAX, 4 * cap) : MAX;
        const d = await maxDepth(ok, 1000, hi);
        const capped = kind === 6 ? ` (JSON_PARSE returns its depth error from ${cap + 1})` : '';
        emit({ part: 'A', kind: label, maxDepth: d, atLeast: d >= hi }, `  ${label.padEnd(50)} ${d >= hi ? `>= ${hi}` : `max ~${d}`}${capped}`);
    }
}

/** The recursion shapes of crates/propertee-core/tests/interp_stack.rs (the native stack probe):
 *  ordinary recursion, which reaches the count limit (cfg.maxCallDepth) within the default stack
 *  budget. `f(n)` makes n + 1 nested calls. */
export const COUNT_SHAPES = {
    direct: 'function f(n) do\n    if n == 0 then return 0 end\n    return f(n - 1)\nend\n',
    binary: 'function f(n) do\n    if n == 0 then return 0 end\n    return 1 + f(n - 1)\nend\n',
    assign: 'function f(n) do\n    if n == 0 then return 0 end\n    x = f(n - 1)\n    return x + 1\nend\n',
    nested: 'function f(n) do\n    if n == 0 then return 0 end\n    loop i in [1] do\n        if true then\n            x = {"a": [f(n - 1)]}\n        end\n    end\n    return x.a.1 + 1\nend\n',
    arg: 'function g(x) do return x end\nfunction f(n) do\n    if n == 0 then return 0 end\n    return g(g(f(n - 1))) + 1\nend\n',
    cond: 'function f(n) do\n    if n == 0 then return 0 end\n    if f(n - 1) >= 0 then return n end\n    return 0\nend\n',
};

/** `f` recursing with its call nested `k` levels deep in one construct (the stack per call level
 *  grows with the statement and expression nesting around the recursive call). */
const nest = (pre, line, post) => `function g(x) do return x end\nfunction f(n) do\n    if n == 0 then return 0 end\n${pre}    x = ${line}\n${post}    return n\nend\n`;
const blocksOf = (k, open = '    if true then\n') => nest(open.repeat(k), 'f(n - 1)', '    end\n'.repeat(k));

/** Recursion nested more deeply per level: in 10 and 64 blocks, and in the deepest nesting of each
 *  construct the parser accepts (its 400-rule limit: 129 blocks, loops, arrays, calls or member
 *  chains, 194 parens, 389 unary minus, 97 objects, a 392-term sum). These meet the stack budget
 *  before the count limit. */
export const NESTED_SHAPES = {
    blocks10: blocksOf(10),
    blocks64: blocksOf(64),
    blocks: blocksOf(129),
    loops: blocksOf(129, '    loop i in [1] do\n'),
    parens: nest('', `${'('.repeat(194)}f(n - 1)${')'.repeat(194)}`, ''),
    unary: nest('', `${'- '.repeat(389)}f(n - 1)`, ''),
    arrays: nest('', `${'['.repeat(129)}f(n - 1)${']'.repeat(129)}`, ''),
    objects: nest('', `${'{"a": '.repeat(97)}f(n - 1)${'}'.repeat(97)}`, ''),
    calls: nest('', `${'g('.repeat(129)}f(n - 1)${')'.repeat(129)}`, ''),
    plus: nest('', `f(n - 1)${' + 1'.repeat(392)}`, ''),
    members: nest('', `${'['.repeat(129)}f(n - 1)${']'.repeat(129)}${'.1'.repeat(129)}`, ''),
};

/** Every shape. */
export const SHAPES = { ...COUNT_SHAPES, ...NESTED_SHAPES };

/** The module the `module` mode imports: the binary shape behind an import. */
const MODULE = 'function f(n) do\n    if n == 0 then return 0 end\n    return 1 + f(n - 1)\nend\n';

/** How deep can a user recursion go before the JS stack overflows (`cfg.maxCallDepth` lifted)?
 *  Modes: `run` (Run), `debug` (a debug run with a debugger attached — the playground's Debug
 *  button), `module` (the recursion calls itself through an import). */
async function partB() {
    if (!fs.existsSync(wasmPath)) {
        say(`Part B skipped: no ${wasmPath} (sh build-wasm.sh)`);
        return;
    }
    const pt = await load(wasmPath);
    const shapes = opt('--shapes', Object.keys(SHAPES).join(',')).split(',');
    const modes = opt('--modes', 'run,debug,module').split(',');
    const limit = Number(opt('--max-call-depth', 4294967295));
    const budget = Number(opt('--stack-budget', 0));
    say(`Part B — user recursion through the glue, maxCallDepth ${limit}, stackBudget ${budget}, node ${process.version} ${FLAGS}`);
    say('  shape     mode    max n  bytes/level (of 984 KB)  just beyond');
    let missing = false;
    for (const shape of shapes) {
        for (const mode of modes) {
            let last = null;
            const ok = async n => {
                const cfg = { pollBudget: 0, maxCallDepth: limit, stackBudget: budget };
                const host = { out: () => {}, err: () => {} };
                let source = `${SHAPES[shape]}return f(${n})\n`;
                if (mode === 'debug') cfg.debug = { pauseAtEntry: false };
                if (mode === 'module') {
                    if (shape !== 'binary') return null;
                    host.resolveModule = ({ moduleId }) => ({ moduleId, version: null, sourceId: 'm.tee', source: MODULE });
                    source = `import m as m\nreturn m::f(${n})\n`;
                }
                const outcome = await pt.createRun(source, cfg, host).done;
                last = outcome;
                if (outcome.ok) return true;
                if (outcome.error.kind === 'trap' && outcome.error.message.includes('not yet implemented')) missing = true;
                return false;
            };
            if ((await ok(10)) === null) continue;
            if (missing) {
                say('Part B skipped: the interpreter is missing in this build (runs trap with todo!())');
                return;
            }
            const d = await maxDepth(ok, 10, MAX_N);
            await ok(d + Math.max(10, Math.floor(d / 50)));
            const why = !last ? '-' : last.ok ? 'ok' : `${last.error.kind}: ${last.error.message.split('\n')[0]}`;
            const perLevel = Math.round((984 * 1024) / (d + 1));
            emit({ part: 'B', shape, mode, maxN: d, perLevel, beyond: why },
                `  ${shape.padEnd(9)} ${mode.padEnd(7)} ${String(d).padStart(6)}  ${String(perLevel).padStart(5)}  ${why}`);
        }
    }
}

/** A script taking a value nested `n` levels deep (`[[…]]`, or `{"k": {…}}` with `object`)
 *  through the interpreter's value paths; each PRINT line is checked by deepValueChecks. */
export function deepValueScript(n, object = false) {
    const [open, close, key] = object ? ['{\\"k\\": ', '}', 'k'] : ['[', ']', '1'];
    return `function deep(n) do
    open = ""
    close = ""
    i = 0
    loop i < n infinite do
        open = open + "${open}"
        close = close + "${close}"
        i = i + 1
    end
    return open + "1" + close
end
text = deep(${n})
r = JSON_PARSE(text)
PRINT("parse", r.ok)
v = r.value
w = JSON_PARSE(text).value
PRINT("equal", v == w, v != w, CONTAINS([v], w))
PRINT("display", LEN(TO_STRING(v)) > ${2 * n})
PRINT("json", JSON_FORMAT(v) == REPLACE(text, " ", ""))
y = v
y.${key} = [y.${key}, 2]
z = v
z.${key}.${key}.${key}.${key} = 5
PRINT("member writes", y == v, LEN(y.${key}), z == v, z.${key}.${key}.${key}.${key})
function id(x) do
    return x
end
o = {"a": v}
PRINT("copies", id(v) == v, o.a == w)
e = ECHO(v)
PRINT("external", e.ok, e.ok and e.value == v)
over = JSON_PARSE(deep(${n + 1}))
PRINT("over the cap", over.ok, over.value)
debug
result = v
v = null
w = null
`;
}

/** The lines deepValueScript must print at depth `n` (= json::MAX_DEPTH, Java's JsonParser.MAX_DEPTH). */
export function deepValueExpected(n, object = false) {
    return ['parse true', 'equal true false true', 'display true', 'json true', 'member writes false 2 false 5',
        'copies true true', 'external true true', `over the cap false Invalid JSON: nested more than ${n} levels deep at position ${object ? 6 * n : n}`];
}

/** Run deepValueScript (run and debug) and return [problems, ms]. */
export async function deepValues(pt, n, object = false) {
    const problems = [];
    const started = performance.now();
    for (const mode of ['run', 'debug']) {
        const lines = [];
        let snapshots = 0;
        const host = {
            out: l => lines.push(l), err: l => lines.push(`ERR ${l}`),
            external: { ECHO: args => args[0] },
            debugBreak: () => { snapshots++; return 'continue'; },
        };
        const cfg = { loopLimit: 0, ...(mode === 'debug' ? { debug: { pauseAtEntry: false } } : {}) };
        const outcome = await pt.createRun(deepValueScript(n, object), cfg, host).done;
        let depth = 0;
        if (outcome.ok) for (let x = outcome.result; x !== null && typeof x === 'object'; x = object ? x.k : x[0]) depth++;
        const want = deepValueExpected(n, object);
        if (!outcome.ok) problems.push(`${mode}: ${outcome.error.kind}: ${outcome.error.positioned || outcome.error.message}`);
        else if (depth !== n) problems.push(`${mode}: result depth ${depth}`);
        if (JSON.stringify(lines) !== JSON.stringify(want)) problems.push(`${mode}: printed ${JSON.stringify(lines)}`);
        if (mode === 'debug' && snapshots !== 1) problems.push(`debug: ${snapshots} snapshots`);
    }
    return [problems, performance.now() - started];
}

/** Values nested json::MAX_DEPTH levels through every interpreter path (the playground used to
 *  cap JSON at 2,000 levels for fear of a recursive drop; everything is iterative now). */
async function partC() {
    if (!fs.existsSync(wasmPath)) {
        say(`Part C skipped: no ${wasmPath} (sh build-wasm.sh)`);
        return;
    }
    const pt = await load(wasmPath);
    const n = Number(opt('--json-depth', 1000));
    say(`Part C — values ${n} levels deep through JSON_PARSE, display, ==, JSON_FORMAT, copies, member writes, calls, an external, a debug snapshot, the outcome and drop (run + debug), node ${process.version} ${FLAGS}`);
    for (const object of [false, true]) {
        const [problems, ms] = await deepValues(pt, n, object);
        emit({ part: 'C', values: object ? 'objects' : 'arrays', problems, ms: Math.round(ms) },
            `  ${object ? 'objects' : 'arrays '} ${problems.length ? `FAIL\n    ${problems.join('\n    ')}` : 'ok'} (${ms.toFixed(0)} ms)`);
    }
}

/** One runaway recursion `f(n)` of `shape` in `mode` under `cfg` (extra keys): `{kind:'ok'}`,
 *  `{kind:'depth', n, at}` for the positioned depth error, else the error's kind and message. */
export async function recursion(pt, shape, mode, n, cfg = {}) {
    const host = { out: () => {}, err: () => {} };
    let source = `${SHAPES[shape]}return f(${n})\n`;
    const run = { pollBudget: 0, ...cfg };
    if (mode === 'debug') run.debug = { pauseAtEntry: false };
    if (mode === 'module') {
        if (shape !== 'binary') return null;
        host.resolveModule = ({ moduleId }) => ({ moduleId, version: null, sourceId: 'm.tee', source: MODULE });
        source = `import m as m\nreturn m::f(${n})\n`;
    }
    const outcome = await pt.createRun(source, run, host).done;
    if (outcome.ok) return { kind: 'ok' };
    const e = outcome.error;
    const m = e.kind === 'runtime' && /^Function calls exceeded maximum depth \((\d+)\)\. Check for a function that calls itself without end\.$/.exec(e.message);
    return m ? { kind: 'depth', n: Number(m[1]), at: `${e.line}:${e.column}` } : { kind: e.kind, message: e.message.split('\n')[0] };
}

/** The stack budget: shadow bytes per level, the largest trap-free budget, the defaults. */
async function partD() {
    if (!fs.existsSync(wasmPath)) {
        say(`Part D skipped: no ${wasmPath} (sh build-wasm.sh)`);
        return;
    }
    const pt = await load(wasmPath);
    const shapes = opt('--shapes', Object.keys(SHAPES).join(',')).split(',');
    const modes = opt('--modes', 'run,debug,module').split(',');
    const lifted = { maxCallDepth: 4294967295 };
    const checkBudget = opt('--check-budget') === undefined ? null : Number(opt('--check-budget'));
    say(`Part D — the stack budget, maxCallDepth lifted, node ${process.version} ${FLAGS}`);
    say(`  shape     mode    shadow B/level  largest trap-free budget  defaults: f(100000)${checkBudget === null ? '' : `  stackBudget ${checkBudget}: f(100000)`}`);
    for (const shape of shapes) {
        for (const mode of modes) {
            if ((await recursion(pt, shape, mode, 1)) === null) continue;
            // the depth where the budget stops a runaway recursion grows by one level per
            // `shadow` bytes (measured between two budgets small enough not to trap)
            const [lo, hi] = [32, 160];
            const a = await recursion(pt, shape, mode, 100000, { ...lifted, stackBudget: lo * 1024 });
            const b = await recursion(pt, shape, mode, 100000, { ...lifted, stackBudget: hi * 1024 });
            const shadow = a.kind === 'depth' && b.kind === 'depth' && b.n > a.n ? Math.round(((hi - lo) * 1024) / (b.n - a.n)) : '?';
            const safe = async kib => (await recursion(pt, shape, mode, 100000, { ...lifted, stackBudget: kib * 1024 })).kind === 'depth';
            let kib = 8, top = 16384;
            if (!(await safe(kib))) kib = 0;
            else if (await safe(top)) kib = top;
            else while (top - kib > 4) { const mid = Math.floor((kib + top) / 2); if (await safe(mid)) kib = mid; else top = mid; }
            const d = await recursion(pt, shape, mode, 100000);
            const c = checkBudget === null ? null : await recursion(pt, shape, mode, 100000, { stackBudget: checkBudget });
            const outcome = r => (r.kind === 'depth' ? `depth error (${r.n}) at ${r.at}` : `${r.kind}: ${r.message}`);
            emit({ part: 'D', shape, mode, shadow, trapFreeKiB: kib, defaults: d, ...(c ? { checkBudget, check: c } : {}) },
                `  ${shape.padEnd(9)} ${mode.padEnd(7)} ${String(shadow).padStart(14)}  ${`${kib} KiB`.padStart(24)}  ${outcome(d)}${c ? `  ${outcome(c)}` : ''}`);
        }
    }
}

/** Part S: the shadow-stack bytes per call level alone, between two wide budgets. */
async function partS() {
    if (!fs.existsSync(wasmPath)) {
        say(`Part S skipped: no ${wasmPath} (sh build-wasm.sh)`);
        return;
    }
    const pt = await load(wasmPath);
    const shapes = opt('--shapes', Object.keys(SHAPES).join(',')).split(',');
    const modes = opt('--modes', 'run,debug,module').split(',');
    const [lo, hi] = opt('--slope', '512,2048').split(',').map(Number);
    const lifted = { maxCallDepth: 4294967295 };
    say(`Part S — shadow-stack bytes per call level, between ${lo} and ${hi} KiB budgets, node ${process.version} ${FLAGS}`);
    say('  shape     mode    shadow B/level  N at the two budgets');
    for (const shape of shapes) {
        for (const mode of modes) {
            if ((await recursion(pt, shape, mode, 1)) === null) continue;
            const a = await recursion(pt, shape, mode, 100000, { ...lifted, stackBudget: lo * 1024 });
            const b = await recursion(pt, shape, mode, 100000, { ...lifted, stackBudget: hi * 1024 });
            const shadow = a.kind === 'depth' && b.kind === 'depth' && b.n > a.n ? Math.round(((hi - lo) * 1024) / (b.n - a.n)) : null;
            const at = r => (r.kind === 'depth' ? String(r.n) : r.kind);
            emit({ part: 'S', shape, mode, lo, hi, nLo: at(a), nHi: at(b), shadow },
                `  ${shape.padEnd(9)} ${mode.padEnd(7)} ${String(shadow ?? '?').padStart(14)}  ${at(a)} / ${at(b)}`);
        }
    }
}

/** BUILD.md's names of the shapes (its table is in Korean). */
const TABLE_NAMES = {
    direct: '`return f(n - 1)` (direct)', binary: '`return 1 + f(n - 1)` (binary)', assign: '`x = f(n - 1)` (assign)',
    nested: 'loop + if + `{"a": [f(n - 1)]}` (nested)', arg: '`g(g(f(n - 1)))` (arg)', cond: '`if f(n - 1) >= 0` (cond)',
    blocks10: 'if 블록 10겹 안의 호출', blocks64: 'if 블록 64겹', blocks: 'if 블록 129겹(파서 한계)', loops: 'loop 129겹',
    parens: '괄호 194겹', unary: '단항 `-` 389개', arrays: '배열 리터럴 129겹', objects: '객체 리터럴 97겹',
    calls: '호출 인자 129겹 `g(g(…))`', plus: '`f(n - 1) + 1 + …` 392항', members: '멤버 체인 129겹',
};

/** `--table N`: the processes (see the header), then the table and what follows from it. */
async function table(n) {
    const jobs = Number(opt('--jobs', 3));
    const script = fileURLToPath(import.meta.url);
    const pass = ['--wasm', wasmPath, ...['--shapes', '--modes'].flatMap(o => (opt(o) === undefined ? [] : [o, opt(o)]))];
    const tasks = [];
    for (let i = 1; i <= n; i++) {
        for (const tier of ['default', '--liftoff-only', '--no-liftoff']) {
            const flags = tier === 'default' ? [] : [tier];
            tasks.push({ i, tier, stack: 'default', argv: [...flags, script, '--part', 'bcd'] });
            tasks.push({ i, tier, stack: '500 KB', argv: ['--stack-size=500', ...flags, script, '--part', 'cd', '--check-budget', String(SMALL_STACK_BUDGET)] });
        }
    }
    tasks.push({ i: 0, tier: 'default', stack: '7000 KB', argv: ['--stack-size=7000', script, '--part', 's'] });
    const rows = [];
    const started = performance.now();
    let next = 0, done = 0;
    const worker = async () => {
        while (next < tasks.length) {
            const t = tasks[next++];
            const argv = [...t.argv, '--json', ...pass];
            const text = await new Promise((resolve, reject) => {
                const child = spawn(process.execPath, argv, { stdio: ['ignore', 'pipe', 'inherit'] });
                let out = '';
                child.stdout.on('data', d => { out += d; });
                child.on('error', reject);
                child.on('close', code => (code === 0 ? resolve(out) : reject(new Error(`node ${argv.join(' ')} exited with ${code}`))));
            });
            for (const line of text.split('\n')) if (line.startsWith('{')) rows.push({ ...JSON.parse(line), process: t.i, tier: t.tier, stack: t.stack });
            process.stderr.write(`\r  ${++done}/${tasks.length} processes (${Math.round((performance.now() - started) / 1000)} s)`);
        }
    };
    await Promise.all(Array.from({ length: jobs }, worker));
    process.stderr.write('\n');
    if (opt('--raw')) fs.writeFileSync(opt('--raw'), rows.map(r => `${JSON.stringify(r)}\n`).join(''));
    report(rows, n, jobs, Math.round((performance.now() - started) / 1000));
}

/** The table (minimum over tiers and processes in every cell) and the margins, trap counts and
 *  spread between processes behind it. */
function report(rows, n, jobs, seconds) {
    const of = (part, stack, shape, mode) => rows.filter(r => r.part === part && r.stack === stack && r.shape === shape && r.mode === mode);
    const fmt = v => (typeof v === 'number' ? v.toLocaleString('en-US') : String(v));
    const least = (list, f) => (list.length ? Math.min(...list.map(f)) : '-');
    const runs = (part, stack, shape, f, modes) => modes.map(m => fmt(least(of(part, stack, shape, m), f))).join(' / ');
    const guard = (shape, mode) => {
        const ds = of('D', 'default', shape, mode).map(r => r.defaults);
        const kinds = new Set(ds.map(d => (d.kind === 'depth' ? d.n : d.kind)));
        return kinds.size === 1 ? fmt([...kinds][0]) : [...kinds].join('|');
    };
    const shadow = (shape, mode) => fmt(of('S', '7000 KB', shape, mode)[0]?.shadow ?? '-');
    const how = jobs === null ? 'from saved measurements' : `${jobs} at a time, ${seconds} s`;
    console.log(`Depth table: ${n} processes per V8 tier (default, --liftoff-only, --no-liftoff) on each stack, ${how}; node ${process.version}, ${new Date().toISOString()}; every cell the minimum over the tiers and processes.`);
    console.log('');
    console.log('| 모양 | 가드 없이 트랩 전 최대 n (Run / 디버그) | 그림자 스택/단계 (Run / 디버그) | 트랩 없는 최대 예산 KiB (Run / 디버그) | 500 KB 스택에서 | 기본값에서 멈추는 깊이 N (Run / 디버그) |');
    console.log('|---|---|---|---|---|---|');
    const both = ['run', 'debug'];
    for (const shape of Object.keys(TABLE_NAMES)) {
        if (!rows.some(r => r.shape === shape)) continue;
        console.log(`| ${TABLE_NAMES[shape]} | ${runs('B', 'default', shape, r => r.maxN, both)} | ${both.map(m => shadow(shape, m)).join(' / ')} B | ${runs('D', 'default', shape, r => r.trapFreeKiB, both)} | ${runs('D', '500 KB', shape, r => r.trapFreeKiB, both)} | ${both.map(m => guard(shape, m)).join(' / ')} |`);
    }
    if (rows.some(r => r.mode === 'module')) {
        const m = ['module'];
        console.log(`| import한 모듈 함수의 binary 재귀 | ${runs('B', 'default', 'binary', r => r.maxN, m)} | ${shadow('binary', 'module')} B | ${runs('D', 'default', 'binary', r => r.trapFreeKiB, m)} | ${runs('D', '500 KB', 'binary', r => r.trapFreeKiB, m)} | ${guard('binary', 'module')} |`);
    }
    console.log('');
    const tiers = ['default', '--liftoff-only', '--no-liftoff'];
    for (const [stack, budget, name] of [['default', 256, 'the default 256 KiB'], ['500 KB', SMALL_STACK_BUDGET / 1024, `SMALL_STACK_BUDGET (${SMALL_STACK_BUDGET / 1024} KiB)`]]) {
        const d = rows.filter(r => r.part === 'D' && r.stack === stack);
        if (!d.length) continue;
        const worst = d.reduce((a, b) => (b.trapFreeKiB < a.trapFreeKiB ? b : a));
        const best = d.reduce((a, b) => (b.trapFreeKiB > a.trapFreeKiB ? b : a));
        console.log(`${stack} stack: the smallest largest trap-free budget is ${worst.trapFreeKiB} KiB (${worst.shape} ${worst.mode}, ${worst.tier}, process ${worst.process}): ${name} has ${(worst.trapFreeKiB / budget).toFixed(2)}x of margin; the largest is ${best.trapFreeKiB} KiB (${best.shape} ${best.mode}, ${best.tier})`);
        const traps = (list, f) => tiers.map(t => `${list.filter(r => r.tier === t && f(r).kind !== 'depth').length}`).join(' / ');
        const per = d.length / tiers.length;
        console.log(`${stack} stack: traps at the defaults ${traps(d, r => r.defaults)} of ${per} runs (${tiers.join(' / ')})${d[0].check ? `; at stackBudget ${d[0].checkBudget}: ${traps(d, r => r.check)}` : ''}`);
        // the spread between processes: cells whose processes do not agree, and how far apart
        for (const tier of tiers) {
            let cells = 0, spread = 0, worstDrop = 0, lowProcesses = new Set();
            for (const shape of Object.keys(SHAPES)) {
                for (const mode of ['run', 'debug', 'module']) {
                    const list = of('D', stack, shape, mode).filter(r => r.tier === tier);
                    if (!list.length) continue;
                    cells++;
                    const hi = Math.max(...list.map(r => r.trapFreeKiB));
                    const lo = Math.min(...list.map(r => r.trapFreeKiB));
                    if (lo < hi) {
                        spread++;
                        worstDrop = Math.max(worstDrop, 1 - lo / hi);
                        for (const r of list) if (r.trapFreeKiB < hi) lowProcesses.add(r.process);
                    }
                }
            }
            const sample = ['arrays', 'direct', 'calls'].map(shape => `${shape} ${of('D', stack, shape, 'run').filter(r => r.tier === tier).sort((a, b) => a.process - b.process).map(r => r.trapFreeKiB).join(' ')}`).join('; ');
            const low = [...lowProcesses].sort((a, b) => a - b).join(', ') || 'none';
            console.log(`  ${tier}: ${spread} of ${cells} cells differ between its processes (the lowest ${(worstDrop * 100).toFixed(1)}% below the highest; lower somewhere: processes ${low}); per process, run: ${sample}`);
        }
    }
    if (rows.some(r => r.part === 'B')) {
        const cells = Object.keys(SHAPES).flatMap(shape => ['run', 'debug', 'module'].flatMap(mode => tiers.map(t => of('B', 'default', shape, mode).filter(r => r.tier === t)))).filter(l => l.length);
        const varying = cells.filter(l => new Set(l.map(r => r.maxN)).size > 1);
        const drop = Math.max(0, ...varying.map(l => 1 - Math.min(...l.map(r => r.maxN)) / Math.max(...l.map(r => r.maxN))));
        console.log(`default stack, Part B: ${varying.length} of ${cells.length} (shape, mode, tier) cells differ between their processes (the lowest ${(drop * 100).toFixed(1)}% below the highest)`);
    }
    const c = rows.filter(r => r.part === 'C');
    console.log(`Part C: ${c.filter(r => r.problems.length === 0).length} of ${c.length} runs ok`);
}

const part = opt('--part', 'abcd');
if (import.meta.url === `file://${process.argv[1]}`) {
    if (opt('--report') !== undefined) {
        // the processes of several runs, numbered on (a run's process i stays apart from another's)
        const rows = [];
        for (const file of opt('--report').split(',')) {
            const base = Math.max(0, ...rows.map(r => r.process));
            for (const line of fs.readFileSync(file, 'utf8').split('\n')) if (line) rows.push(((r) => ({ ...r, process: r.process && r.process + base }))(JSON.parse(line)));
        }
        const per = Math.max(...rows.filter(r => r.part === 'D').map(r => r.process));
        report(rows, per, null, null);
    } else if (opt('--table') !== undefined) {
        await table(Number(opt('--table')));
    } else {
        if (part.includes('a')) await partA();
        if (part.includes('b')) await partB();
        if (part.includes('c')) await partC();
        if (part.includes('d')) await partD();
        if (part.includes('s')) await partS();
    }
}
