// Checks of the real engine through the glue that the fixtures do not cover: the call-depth limit
// and the stack budget (a positioned error, never a trap, for every recursion shape of
// depth-probe.mjs; SMALL_STACK_BUDGET on a 500 KB JS stack), values json::MAX_DEPTH deep, the
// poll budget and Stop, debug-run stepping like the jar's debugger, Stop while paused, between
// polls and before the start, HTTP through the default fetch adapter against a local server (the
// jar's output), a host's ±Infinity and NaN refused, a failure the `on error` handler followed, the
// script's key order through the host (the jar's), RANDOM's host seed, breakpoints changed during
// a poll, file errors worded as the jar words them (over node-fs.mjs). They need the interpreter;
// wasm-conformance.mjs runs them with its smoke checks when the build has one.
// PROPERTEE_WASM_HEAVY=1 adds an out-of-memory check (about 4 GB of RSS).
//
//   node web/test/engine-checks.mjs [--wasm dist/wasm/propertee.wasm]

import { load, parsePtJson, SMALL_STACK_BUDGET } from '../propertee.js';
import { COUNT_SHAPES, NESTED_SHAPES, SHAPES, deepValues, recursion } from './depth-probe.mjs';
import { nodeFs } from './node-fs.mjs';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

/** crates/propertee-wasm/src/config.rs DEFAULT_MAX_CALL_DEPTH (the core's MAX_CALL_DEPTH, Java
 *  0.47.0) / DEFAULT_POLL_BUDGET (the stack budget, DEFAULT_STACK_BUDGET, shows in where the
 *  nested shapes stop). */
const DEFAULT_MAX_CALL_DEPTH = 64;

/** The depth error at the call one level too deep (Java 0.47.0), naming the limit or the depth reached. */
const depthError = n => `Function calls exceeded maximum depth (${n}). Check for a function that calls itself without end.`;
const DEFAULT_POLL_BUDGET = 5000;

function assert(cond, message) {
    if (!cond) throw new Error(`assertion failed: ${message}`);
}

function eq(actual, expected, message) {
    const a = JSON.stringify(actual), e = JSON.stringify(expected);
    if (a !== e) throw new Error(`${message}: expected ${e}, got ${a}`);
}

const quiet = { out: () => {}, err: () => {} };
const sleep = ms => new Promise(r => setTimeout(r, ms));

/** The glue over a compiled module whose pt_run_poll codes are recorded in `polls`. */
async function countingEngine(wasm) {
    const state = { polls: [] };
    const module = await WebAssembly.compile(fs.readFileSync(wasm));
    state.pt = await load(module, {
        instantiate: async (m, imports) => {
            const ex = (await WebAssembly.instantiate(m, imports)).exports;
            return { exports: { ...ex, pt_run_poll: h => { const code = ex.pt_run_poll(h); state.polls.push(code); return code; } } };
        },
    });
    return state;
}

/** The glue over a compiled module that calls `state.onPoll(code)` after every pt_run_poll, so a
 *  test can act at an exact point of the poll loop (e.g. abort right after a budget yield). */
async function hookedEngine(wasm) {
    const state = { onPoll: null };
    const module = await WebAssembly.compile(fs.readFileSync(wasm));
    state.pt = await load(module, {
        instantiate: async (m, imports) => {
            const ex = (await WebAssembly.instantiate(m, imports)).exports;
            return { exports: { ...ex, pt_run_poll: h => { const code = ex.pt_run_poll(h); state.onPoll?.(code); return code; } } };
        },
    });
    return state;
}

/** `promise`'s value, or 'still running' after `ms` (an unref'd timer: it never holds the process). */
const settled = (promise, ms) => Promise.race([promise, new Promise(r => setTimeout(r, ms, 'still running').unref?.())]);

/** A debug run of `source`: the stops as the jar's debug console prints them, and the outcome. */
async function debugRun(pt, source, answers, cfg = {}) {
    const stops = [];
    const host = {
        ...quiet,
        out: line => stops.push(`out ${line}`),
        debugBreak: snap => {
            const returns = snap.returns.map(r => `${r.function} returned ${JSON.stringify(r.value)} `).join('');
            stops.push(`${returns}${snap.line}:${snap.column} ${snap.statement}`);
            return answers[stops.filter(s => !s.startsWith('out ')).length - 1] ?? 'continue';
        },
    };
    const outcome = await pt.createRun(source, { debug: { pauseAtEntry: true }, ...cfg }, host).done;
    return { stops, outcome };
}

/** A local HTTP server for the fetch adapter check: `/echo` answers what it received. */
function httpServer() {
    const server = http.createServer((req, res) => {
        let body = '';
        req.on('data', c => { body += c; });
        req.on('end', () => {
            const h = req.headers;
            const path = new URL(req.url, 'http://x').pathname;
            if (path === '/echo') {
                const seen = { method: req.method, body, ct: h['content-type'] ?? null, token: h['x-token'] ?? null, xa: h['x-a'] ?? null,
                    hostOk: h.host === `127.0.0.1:${server.address().port}`, sec: Object.keys(h).filter(k => k.startsWith('sec-') && k !== 'sec-fetch-mode').length };
                res.writeHead(200, { 'Content-Type': 'application/json' });
                res.end(JSON.stringify(seen));
            } else if (path === '/dups') {
                res.setHeader('Set-Cookie', ['a=1', 'b=2']);
                res.setHeader('X-One', 'v');
                res.writeHead(201);
                res.end('dups');
            } else if (path === '/redirect') {
                res.writeHead(302, { Location: '/echo' });
                res.end();
            } else {
                res.writeHead(404);
                res.end('nope');
            }
        });
    });
    return new Promise(resolve => server.listen(0, '127.0.0.1', () => resolve(server)));
}

/** HTTP requests the script makes, through the default host.http (fetch). */
const HTTP_TEE = `B = _PROPS.base
function hdr(h, name) do
    loop k, v in h do
        if LOWERCASE(k) == name then
            return v
        end
    end
    return null
end
function show(label, r) do
    PRINT(label, r.ok, r.value.status, r.value.body)
end
show("post", HTTP_POST(B + "/echo", {"a": 1}, {"headers": {"X-Token": "t"}}))
show("put", HTTP("PUT", B + "/echo", {"body": "raw text"}))
show("get+body", HTTP("GET", B + "/echo", {"body": "x"}))
show("delete", HTTP("delete", B + "/echo"))
show("patch", HTTP("PATCH", B + "/echo", {"body": "x"}))
show("foo", HTTP("FOO", B + "/echo"))
show("trace+body", HTTP("TRACE", B + "/echo", {"body": "x"}))
show("json", HTTP_POST(B + "/echo", "x", {"headers": {"Content-Type": "application/json"}}))
show("restricted", HTTP_POST(B + "/echo", "x", {"headers": {"content-type": "text/csv", "Connection": "keep-alive", "Host": "evil", "Content-Length": "999", "X-A": "1", "x-a": "2", "Sec-Custom": "no", "Via": "v"}}))
show("bad value", HTTP_GET(B + "/echo", {"headers": {"X-Bad": "a\nb"}}))
show("bad name", HTTP_GET(B + "/echo", {"headers": {"X:Bad": "v"}}))
r = HTTP_GET(B + "/dups")
PRINT("dups", r.ok, r.value.status, hdr(r.value.headers, "set-cookie"), hdr(r.value.headers, "x-one"))
show("redirect", HTTP_GET(B + "/redirect"))
show("missing", HTTP_GET(B + "/missing"))
show("post redirect", HTTP_POST(B + "/redirect", "data"))
show("refused", HTTP_GET(_PROPS.closed))
show("unknown host", HTTP_GET("http://nonexistent.invalid/"))
`;

/** propertee2.jar's output for HTTP_TEE (with -p '{"base":…,"closed":…}' against the same server),
 *  recorded on OpenJDK 25.0.3: on 25.0.4.1 the jar's `refused` line ends `Connection refused
 *  (connect failed)` (R-HOST-1). */
const HTTP_JAR = `post true 200 {"method":"POST","body":"{\\"a\\":1}","ct":"application/x-www-form-urlencoded","token":"t","xa":null,"hostOk":true,"sec":0}
put true 200 {"method":"PUT","body":"raw text","ct":null,"token":null,"xa":null,"hostOk":true,"sec":0}
get+body true 200 {"method":"POST","body":"x","ct":"application/x-www-form-urlencoded","token":null,"xa":null,"hostOk":true,"sec":0}
delete true 200 {"method":"DELETE","body":"","ct":null,"token":null,"xa":null,"hostOk":true,"sec":0}
patch false 0 HTTP request failed: Invalid HTTP method: PATCH
foo false 0 HTTP request failed: Invalid HTTP method: FOO
trace+body false 0 HTTP request failed: HTTP method TRACE doesn't support output
json true 200 {"method":"POST","body":"x","ct":"application/json","token":null,"xa":null,"hostOk":true,"sec":0}
restricted true 200 {"method":"POST","body":"x","ct":"text/csv","token":null,"xa":"2","hostOk":true,"sec":0}
bad value false 0 HTTP request failed: Illegal character(s) in message header value: a
b
bad name false 0 HTTP request failed: Illegal character(s) in message header field: X:Bad
dups true 201 a=1 v
redirect true 200 {"method":"GET","body":"","ct":null,"token":null,"xa":null,"hostOk":true,"sec":0}
missing false 404 nope
post redirect true 200 {"method":"GET","body":"","ct":null,"token":null,"xa":null,"hostOk":true,"sec":0}
refused false 0 HTTP request failed: Connection refused
unknown host false 0 HTTP request failed: nonexistent.invalid
`;

const STEPS_TEE = 'function f(n) do\n    y = n * 2\n    return y\nend\na = f(1)\nb = f(2)\nPRINT(a + b)\n';

/** Scripts whose objects list integer-like keys out of ascending order (a plain JS object would
 *  reorder them) and hold decimals JavaScript writes with an exponent, with propertee2.jar's
 *  output (0.47.0): what PRINT shows and what `--result-only` prints (JSON_FORMAT of the result;
 *  3 runs each). A script holds no ±Infinity any more: JSON_PARSE refuses `1e999` (spec v0.35.0)
 *  and arithmetic that would give one is an error (spec v0.36.0). */
export const ORDER_PROBES = [
    ['v = UNWRAP(JSON_PARSE("[1e308, -1e308]"))\no = {"b": 1, "10": 2, "a": 3, "2": 4}\nPRINT(o)\nreturn {"v": v, "o": o}\n',
        '{ "b": 1, "10": 2, "a": 3, "2": 4 }\n', '{"v":[1e+308,-1e+308],"o":{"b":1,"10":2,"a":3,"2":4}}'],
    ['o = {"b": 1, "10": 2, "a": 3, "2": 4}\nn = {"z": {"9": "nine", "1": "one"}, "list": [{"5": 5, "x": 0, "4": 4}]}\nk = "0"\no.$k = "zero"\nPRINT(o)\nPRINT(n)\nPRINT(KEYS(o))\nPRINT(JSON_FORMAT(n))\nreturn {"o": o, "n": n, "big": [UNWRAP(JSON_PARSE("1e308")), -UNWRAP(JSON_PARSE("1e308"))]}\n',
        '{ "b": 1, "10": 2, "a": 3, "2": 4, "0": \'zero\' }\n{ "z": { "9": \'nine\', "1": \'one\' }, "list": [ { "5": 5, "x": 0, "4": 4 } ] }\n[ \'b\', \'10\', \'a\', \'2\', \'0\' ]\n{"z":{"9":"nine","1":"one"},"list":[{"5":5,"x":0,"4":4}]}\n',
        '{"o":{"b":1,"10":2,"a":3,"2":4,"0":"zero"},"n":{"z":{"9":"nine","1":"one"},"list":[{"5":5,"x":0,"4":4}]},"big":[1e+308,-1e+308]}'],
    ['function w(x) do\n    return x\nend\nmulti r do\n    thread 7: w(1)\n    thread 0: w(2)\n    thread 2147483647: w(3)\nend\nPRINT(KEYS(r))\nPRINT(r)\nreturn r\n',
        '[ \'7\', \'0\', \'2147483647\' ]\n{ "7": { "status": \'done\', "ok": true, "value": 1 }, "0": { "status": \'done\', "ok": true, "value": 2 }, "2147483647": { "status": \'done\', "ok": true, "value": 3 } }\n',
        '{"7":{"status":"done","ok":true,"value":1},"0":{"status":"done","ok":true,"value":2},"2147483647":{"status":"done","ok":true,"value":3}}'],
];

/** JSON_FORMAT of a decoded value, as the jar writes it: objects (Maps, or plain objects in their
 *  own order) in order, ±Infinity as Infinity / -Infinity. */
const jsonFormat = v => v === null ? 'null'
    : Array.isArray(v) ? `[${v.map(jsonFormat).join(',')}]`
    : typeof v === 'object' ? `{${(v instanceof Map ? [...v] : Object.entries(v)).map(([k, x]) => `${JSON.stringify(k)}:${jsonFormat(x)}`).join(',')}}`
    : typeof v === 'string' ? JSON.stringify(v) : String(v);

/** Run Node with `args`: `{ code, stdout, stderr }`. */
function node(args) {
    return new Promise(resolve => {
        const child = spawn(process.execPath, args, { stdio: ['ignore', 'pipe', 'pipe'] });
        let stdout = '', stderr = '';
        child.stdout.on('data', d => { stdout += d; });
        child.stderr.on('data', d => { stderr += d; });
        child.on('exit', code => resolve({ code, stdout, stderr }));
    });
}

export function engineTests(wasm) {
    let shared = null;
    const engine = async () => (shared ??= await countingEngine(wasm));
    const heavy = process.env.PROPERTEE_WASM_HEAVY !== '1' ? {} : {
        // PROPERTEE_WASM_HEAVY=1: an instance that runs out of its 4 GiB of linear memory (about
        // 4 GB of RSS for half a second) traps with the failed allocation's size as the message.
        'engine: out of memory is a trap that says so (heavy)': async () => {
            const { pt } = await engine();
            const lines = [];
            const source = 's = "0123456789abcdef"\nloop i in [1..25] infinite do\n    s = s + s\nend\nkeep = []\n' +
                'loop i in [1..20] infinite do\n    keep = PUSH(keep, s + TO_STRING(i))\n    PRINT(i)\nend';
            const outcome = await pt.createRun(source, {}, { out: l => lines.push(l) }).done;
            assert(outcome.error?.kind === 'trap' && /^memory allocation of \d+ bytes failed$/.test(outcome.error.message), JSON.stringify(outcome));
            assert(lines.length > 0 && lines.length < 20, `${lines.length} lines before the trap`);
            eq((await pt.createRun('return 1', {}, quiet).done).result, 1, 'the next run is unaffected');
        },
    };
    return {
        ...heavy,
        'engine: a deep recursion is the positioned depth error, never a trap (every shape, Run, Debug, a multi worker)': async () => {
            const { pt } = await engine();
            for (const debug of [false, true]) {
                const mode = debug ? 'debug' : 'run';
                // ordinary recursion reaches the count limit, within the stack budget
                for (const shape of Object.keys(COUNT_SHAPES)) {
                    const deepest = await recursion(pt, shape, mode, DEFAULT_MAX_CALL_DEPTH - 1);
                    eq(deepest, { kind: 'ok' }, `${shape} (${mode}): f(${DEFAULT_MAX_CALL_DEPTH - 1})`);
                    const beyond = await recursion(pt, shape, mode, 100000);
                    assert(beyond.kind === 'depth' && beyond.n === DEFAULT_MAX_CALL_DEPTH, `${shape} (${mode}): ${JSON.stringify(beyond)}`);
                }
                // a call nested in 10 `if` blocks reaches the count; one in 64 blocks or in the
                // deepest nesting the parser accepts meets the stack budget first (parens leave no
                // frames: those reach the count): still the positioned error, at the recursive call
                for (const [shape, source] of Object.entries(NESTED_SHAPES)) {
                    const beyond = await recursion(pt, shape, mode, 100000);
                    const line = source.split('\n').findIndex(l => l.includes('f(n - 1)')) + 1;
                    assert(beyond.kind === 'depth' && beyond.n >= 1 && beyond.n <= DEFAULT_MAX_CALL_DEPTH && beyond.at.startsWith(`${line}:`),
                        `${shape} (${mode}): ${JSON.stringify(beyond)}`);
                }
            }
            // the jar: `Runtime Error at line 3:16: Function calls exceeded maximum depth (64). Check
            // for a function that calls itself without end.` at the call one level too deep
            const binary = await pt.createRun(`${SHAPES.binary}PRINT("start")\nPRINT(f(5000))\n`, {}, quiet).done;
            eq([binary.error.positioned, binary.error.line, binary.error.column], [`Runtime Error at line 3:16: ${depthError(DEFAULT_MAX_CALL_DEPTH)}`, 3, 16], 'binary');
            const lifted = await pt.createRun(`${SHAPES.binary}return f(250)\n`, { maxCallDepth: 400 }, quiet).done;
            eq(lifted.result, 250, 'cfg.maxCallDepth lifts the limit');
            const lowered = await pt.createRun(`${SHAPES.binary}return f(10)\n`, { maxCallDepth: 10 }, quiet).done;
            eq(lowered.error.positioned, `Runtime Error at line 3:16: ${depthError(10)}`, 'cfg.maxCallDepth lowers it');
            // cfg.stackBudget moves where the budget stops a recursion (the count lifted); 0 turns
            // the guard off, and then V8's stack overflows first (the trap this guard prevents)
            const deep = { maxCallDepth: 100000 };
            const atDefault = await recursion(pt, 'blocks10', 'run', 100000, deep);
            const wider = await recursion(pt, 'blocks10', 'run', 100000, { ...deep, stackBudget: 384 * 1024 });
            const narrower = await recursion(pt, 'blocks10', 'run', 100000, { ...deep, stackBudget: 64 * 1024 });
            assert(wider.kind === 'depth' && narrower.kind === 'depth' && narrower.n < atDefault.n && atDefault.n < wider.n,
                `cfg.stackBudget: ${JSON.stringify([narrower, atDefault, wider])}`);
            const off = await recursion(pt, 'blocks', 'run', 100000, { stackBudget: 0, maxCallDepth: 1000000 });
            eq(off.kind, 'trap', 'no stack budget, no count: the JS stack overflows');
            // in a multi worker (a fiber of its own, polled from the same place): the worker that goes
            // too deep fails alone with the error as its thread error; its sibling and the run go on
            for (const shape of ['binary', 'blocks', 'arrays']) {
                const errs = [];
                const source = `${SHAPES[shape]}multi r do\n    thread a: f(100000)\n    thread b: f(3)\nend\nreturn [r.a.status, r.b.status]\n`;
                const outcome = await pt.createRun(source, {}, { out: () => {}, err: l => errs.push(l) }).done;
                eq([outcome.ok && outcome.result, errs.length], [['error', 'done'], 1], `${shape} in a worker`);
                assert(/^\[THREAD ERROR\] Runtime Error at line \d+:\d+: Function calls exceeded maximum depth \(\d+\)\. Check for a function that calls itself without end\.$/.test(errs[0]), `${shape}: ${errs[0]}`);
            }
        },

        'engine: values json::MAX_DEPTH (1,000) deep take every interpreter path': async () => {
            const { pt } = await engine();
            const [problems] = await deepValues(pt, 1000, false);
            eq(problems, [], 'arrays');
        },

        'engine: the default poll budget slices a long loop; Stop lands mid-loop and in SLEEP': async () => {
            const state = await engine();
            state.polls = [];
            const outcome = await state.pt.createRun('i = 0\nloop i < 20000 infinite do\n    i = i + 1\nend\nreturn i', {}, quiet).done;
            eq(outcome.result, 20000, 'result');
            // 20,000 iterations are 40,000 steps (a loop checkpoint and a statement each)
            const yields = state.polls.filter(c => c === -3).length;
            assert(Math.abs(yields - 40000 / DEFAULT_POLL_BUDGET) <= 1, `${yields} budget yields`);
            for (const source of ['i = 0\nloop true infinite do\n    i = i + 1\nend', 'PRINT("start")\nSLEEP(600000)']) {
                const run = state.pt.createRun(source, {}, quiet);
                await sleep(20);
                const t = performance.now();
                run.abort();
                const stopped = await run.done;
                eq(stopped.error, { kind: 'aborted', message: 'Run aborted' }, source);
                assert(performance.now() - t < 250, `Stop took ${performance.now() - t} ms`); // 0.1–0.4 ms when idle
            }
        },

        'engine: debug runs pause at entry, step over/into/out like the jar': async () => {
            const { pt } = await engine();
            // the jar (0.47.0, columns from 1): `:debug steps.tee` then `:n :s :r :n :c`
            const a = await debugRun(pt, STEPS_TEE, ['step_over', 'step_into', 'step_out', 'step_over', 'continue']);
            eq(a.stops, ['1:1 function f(n) do …', '5:1 a = f(1)', '2:5 y = n * 2', 'f returned 2 6:1 b = f(2)', 'f returned 4 7:1 PRINT(a + b)', 'out 6'], 'stops');
            eq(a.outcome, { ok: true, result: {}, echo: {} }, 'outcome');
            // the jar: `:s` eight times
            const b = await debugRun(pt, STEPS_TEE, Array(8).fill('step_into'));
            eq(b.stops, ['1:1 function f(n) do …', '5:1 a = f(1)', '2:5 y = n * 2', '3:5 return y', 'f returned 2 6:1 b = f(2)',
                '2:5 y = n * 2', '3:5 return y', 'f returned 4 7:1 PRINT(a + b)', 'out 6'], 'step into');
            const q = await debugRun(pt, STEPS_TEE, ['step_over', 'quit']);
            eq(q.stops, ['1:1 function f(n) do …', '5:1 a = f(1)'], 'quit stops');
            eq(q.outcome, { ok: false, error: { kind: 'debugQuit', message: 'Run aborted from the debugger' } }, 'quit');
        },

        'engine: Stop while paused in the debugger ends the run as a debugger quit': async () => {
            const { pt } = await engine();
            let paused = null;
            const host = { ...quiet, debugBreak: snap => new Promise(resolve => { paused = { snap, resolve }; }) };
            const run = pt.createRun('x = 1\nPRINT("never")', { debug: { pauseAtEntry: true } }, host);
            for (let i = 0; i < 200 && !paused; i++) await sleep(1);
            assert(paused && paused.snap.line === 1, 'paused at line 1');
            run.abort(); // the glue answers the pause with `quit`, then aborts
            eq(await run.done, { ok: false, error: { kind: 'debugQuit', message: 'Run aborted from the debugger' } }, 'outcome');
        },

        'engine: after Stop no debugger pause is shown and no host function is called': async () => {
            const hooked = await hookedEngine(wasm);
            // Stop lands while a poll-budget yield keeps the baton right before a breakpoint line or
            // an external call (budget 3: the yield comes at a statement boundary). The fiber may
            // still reach that statement: the glue answers the pause `quit` / fails the request
            // itself, without asking the host, so the run ends at once.
            for (const [line4, breakpoints] of [['x = n', [4]], ['x = SIDE(n)', []], ['x = HTTP_GET("http://h/")', []]]) {
                for (const stopAt of [1, 2, 3, 5, 8]) {
                    const late = [];
                    let run, yields = 0, stopped = false;
                    hooked.onPoll = code => {
                        if (code === -3 && ++yields === stopAt) {
                            stopped = true;
                            run.abort();
                        }
                    };
                    const host = {
                        ...quiet,
                        debugBreak: snap => { if (stopped) late.push(`pause ${snap.line}`); return 'continue'; },
                        external: { SIDE: () => { if (stopped) late.push('SIDE'); return 0; } },
                        http: async () => { if (stopped) late.push('HTTP'); return { status: 200, body: '' }; },
                    };
                    run = hooked.pt.createRun(`n = 0\nloop i in [1..50] do\n  n = n + i\n  ${line4}\nend\nPRINT(n)`, { debug: { breakpoints }, pollBudget: 3 }, host);
                    const outcome = await settled(run.done, 2000);
                    hooked.onPoll = null;
                    eq(late, [], `${line4} (Stop at yield ${stopAt}): shown or called after Stop`);
                    assert(stopped && outcome.ok === false && ['aborted', 'debugQuit'].includes(outcome.error.kind), `${line4} (Stop at yield ${stopAt}): ${JSON.stringify(outcome)}`);
                }
            }
            // Stop from a host callback made while the run is being created (an import resolution)
            {
                const shown = [];
                let run = null;
                const resolveModule = () => { run.abort(); return { moduleId: 'm', version: null, sourceId: 'module:m', source: 'function f() do\n  return 1\nend' }; };
                run = hooked.pt.createRun('import m as m\nPRINT("ran")', {}, { out: l => shown.push(l), resolveModule });
                const outcome = await settled(run.done, 2000);
                eq([outcome.error?.kind, shown], ['aborted', []], 'Stop during pt_run_new');
            }
            // Stop before the run started: nothing runs, no pause at entry
            for (const cfg of [{}, { debug: { pauseAtEntry: true } }]) {
                const shown = [];
                const run = hooked.pt.createRun('PRINT("first")\nPRINT("second")', cfg, { out: l => shown.push(l), debugBreak: snap => { shown.push(`pause ${snap.line}`); return new Promise(() => {}); } });
                run.abort();
                eq(await settled(run.done, 2000), { ok: false, error: { kind: 'aborted', message: 'Run aborted' } }, `${JSON.stringify(cfg)}: outcome`);
                eq(shown, [], `${JSON.stringify(cfg)}: nothing ran`);
            }
        },

        // One fiber: the one that paused for the budget starts nothing more. (With several, a
        // worker parked in a hand-off still runs one statement, as in Java, and one not started yet
        // none, as in Java since 0.46.1: multi_coop.rs
        // an_abort_between_polls_lets_each_worker_run_at_most_one_statement.)
        'engine: Stop between two polls runs no further statement of the paused fiber (nothing printed after Stop)': async () => {
            const hooked = await hookedEngine(wasm);
            const source = 'n = 0\nloop i in [1..50] do\n    n = n + i\n    PRINT("line", i)\nend';
            for (const debug of [false, true]) {
                for (let budget = 1; budget <= 8; budget++) {
                    for (const stopAt of [1, 2, 3]) {
                        const lines = [];
                        let run, yields = 0, before = null;
                        hooked.onPoll = code => {
                            if (code === -3 && ++yields === stopAt) {
                                before = lines.length;
                                run.abort();
                            }
                        };
                        const cfg = { pollBudget: budget, clock: { type: 'virtual' }, ...(debug ? { debug: true } : {}) };
                        run = hooked.pt.createRun(source, cfg, { out: l => lines.push(l), err: () => {} });
                        const outcome = await settled(run.done, 2000);
                        hooked.onPoll = null;
                        const what = `${debug ? 'debug, ' : ''}budget ${budget}, Stop at yield ${stopAt}`;
                        assert(before !== null && outcome.ok === false && outcome.error.kind === 'aborted', `${what}: ${JSON.stringify(outcome)}`);
                        eq(lines.slice(before), [], `${what}: printed after Stop`);
                    }
                }
            }
        },

        'engine: HTTP over the default fetch adapter follows Java HttpURLConnection (like the jar)': async () => {
            const { pt } = await engine();
            const server = await httpServer();
            const closed = await httpServer();
            const closedUrl = `http://127.0.0.1:${closed.address().port}/`;
            await new Promise(r => closed.close(r));
            try {
                const lines = [];
                const props = { base: `http://127.0.0.1:${server.address().port}`, closed: closedUrl };
                const outcome = await pt.createRun(HTTP_TEE, { props }, { out: l => lines.push(l) }).done;
                eq(outcome.ok, true, JSON.stringify(outcome));
                const got = lines.map(l => `${l}\n`).join('');
                if (got !== HTTP_JAR) throw new Error(`output differs from the jar\n--- jar\n${HTTP_JAR}--- glue\n${got}`);
            } finally {
                server.close();
                server.closeAllConnections(); // fetch keeps sockets alive: let the process exit now
            }
        },

        'engine: a host number the language cannot hold is refused as Java refuses it (spec v0.36.0): ±Infinity by the engine, NaN by the glue (JSON has none)': async () => {
            const { pt } = await engine();
            // the texts of the jar's own classes (0.47.0: Engine.registerExternal returning these
            // values, Engine.run with these props as Java doubles; 2026-11-17)
            const refusal = what => `${what}, which ProperTee numbers cannot represent`;
            const lines = [];
            const host = {
                out: l => lines.push(l),
                external: { INF: () => Infinity, NAN: () => [1, NaN], MIXED: () => ({ a: -Infinity, b: NaN }), KEY: () => ({ 'my key': [NaN, Infinity] }), ECHO: args => args[0] },
            };
            const outcome = await pt.createRun('PRINT(INF().value)\nPRINT(NAN().value)\nPRINT(MIXED().value)\nPRINT(KEY().value)\nreturn ECHO("1e999").value', {}, host).done;
            eq(lines, [refusal('INF() result is Infinity'), refusal('NAN() result.2 is NaN'), refusal('MIXED() result.a is -Infinity'), refusal('KEY() result."my key".1 is NaN')], 'external results');
            // a string that looks like the glue's own encoding of Infinity stays a string
            eq(outcome.result, '1e999', 'string');
            for (const debug of [false, true]) {
                for (const [props, what] of [[{ p: -Infinity }, 'p is -Infinity'], [{ a: 1, q: { list: [1, NaN, Infinity] } }, 'q.list.2 is NaN'], [new Map([['a', [Infinity, NaN]]]), 'a.1 is Infinity'], [{ m: NaN }, 'm is NaN']]) {
                    const refused = await pt.createRun('PRINT("never")', { props, debug }, host).done;
                    const message = refusal(what);
                    eq(refused, { ok: false, error: { kind: 'runtime', message, positioned: `Runtime Error: ${message}`, line: null, column: null, sourceId: null } }, `props (debug ${debug}): ${what}`);
                }
            }
        },

        'engine: integers inside ±(2^53 − 1) cross the glue exactly and stay integers; one past the range arrives as a decimal (spec v0.33.0, like the jar)': async () => {
            const { pt } = await engine();
            const ordered = await load(pt.module, { ordered: true });
            // the jar's own classes (0.47.0: Engine.run with these props as Java Longs, ECHO returning
            // its second argument, PAST the Long 2^53; 2026-11-17): these two lines, ECHO sees the two
            // Longs, and the run ends at `e.value - 1` with the integer overflow: e.value is an integer
            const max = Number.MAX_SAFE_INTEGER;
            const source = 'e = ECHO(p, q)\nPRINT(p, q, r + 1, e.value, PAST().value + 1)\nPRINT(JSON_FORMAT([p, q, r, e.value]))\nx = e.value - 1\n';
            for (const [mode, e] of [['plain', pt], ['ordered', ordered]]) {
                const lines = [], seen = [];
                const host = { out: l => lines.push(l), external: { ECHO: (args, { argsJson }) => { seen.push(args, argsJson); return args[1]; }, PAST: () => max + 1 } };
                const outcome = await e.createRun(source, { props: { p: max, q: -max, r: max + 1 } }, host).done;
                eq(lines, [`${max} ${-max} ${max + 1} ${-max} ${max + 1}`, `[${max},${-max},${max + 1},${-max}]`], `${mode}: output`);
                eq(seen, [[max, -max], `[${max},${-max}]`], `${mode}: the external's arguments`);
                eq(outcome.error?.positioned, 'Runtime Error at line 4:5: Integer overflow: the result is outside ±9,007,199,254,740,991', `${mode}: e.value - 1`);
            }
            const back = await ordered.createRun('return [9007199254740991, -9007199254740991, 9007199254740990 + 1]', {}, quiet).done;
            eq([back.resultJson, back.result], [`[${max},${-max},${max}]`, [max, -max, max]], 'the outcome');
        },

        'engine: a decimal literal past the double range is ±Infinity, as in Java: it crosses as ±1e999 and decodes as ±Infinity (outcome, an external\'s arguments, a pause); arithmetic on it is Number overflow': async () => {
            const { pt } = await engine();
            const ordered = await load(pt.module, { ordered: true });
            // the jar (0.47.0): PRINT shows `Infinity -Infinity`, `x + 1` is `Number overflow: the
            // result is too large to represent` (spec v0.36.0), and JSON_FORMAT refuses the value
            const big = `1${'0'.repeat(400)}.0`;
            const source = `x = ${big}\nPRINT(x, -x)\ne = ECHO({"n": -x})\ndebug\nreturn [x, -x]`;
            for (const [mode, e] of [['plain', pt], ['ordered', ordered]]) {
                const get = (v, k) => v instanceof Map ? v.get(k) : v[k];
                const lines = [], seen = [];
                const host = {
                    out: l => lines.push(l),
                    external: { ECHO: (args, { argsJson }) => { seen.push(get(args[0], 'n'), argsJson); return 1; } },
                    debugBreak: (snapshot, { snapshotJson }) => { seen.push(get(snapshot.globals, 'x'), snapshotJson.includes('"globals":{"x":1e999,')); return 'continue'; },
                };
                const outcome = await e.createRun(source, { debug: true }, host).done;
                eq(lines, ['Infinity -Infinity'], `${mode}: output`);
                assert(seen[0] === -Infinity && seen[1] === '[{"n":-1e999}]' && seen[2] === Infinity && seen[3] === true, `${mode}: the external's arguments and the pause: ${seen.map(String)}`);
                eq(outcome.resultJson, '[1e999,-1e999]', `${mode}: resultJson`);
                assert(outcome.result[0] === Infinity && outcome.result[1] === -Infinity, `${mode}: the result decodes as ±Infinity: ${outcome.result.map(String)}`);
                const overflow = await e.createRun(`x = ${big}\nreturn x - x`, {}, quiet).done;
                eq(overflow.error?.positioned, 'Runtime Error at line 2:8: Number overflow: the result is too large to represent', `${mode}: x - x`);
            }
        },

        'engine: file errors name their reason as the jar words them (spec v0.27.0), over Node fs': async () => {
            if (process.getuid?.() === 0) return; // root may read and write everything: no permission errors
            const { pt } = await engine();
            // the jar (0.47.0) ran these in a directory laid out the same (2026-11-17): each prints
            // the error Result's text; MKDIR names the absolute path of the directory it could not make
            const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pt-file-errors-'));
            for (const d of ['sub', 'full', 'closed']) fs.mkdirSync(path.join(dir, d));
            for (const f of ['file.txt', 'locked.txt', 'frozen.txt', 'full/a.txt', 'closed/in.txt']) fs.writeFileSync(path.join(dir, f), 'hello\n');
            fs.chmodSync(path.join(dir, 'locked.txt'), 0o000);
            fs.chmodSync(path.join(dir, 'closed'), 0o000);
            const frozen = process.platform === 'darwin'; // chflags uchg: EPERM without root
            if (frozen) execFileSync('chflags', ['uchg', path.join(dir, 'frozen.txt')]);
            const home = process.cwd();
            process.chdir(dir);
            try {
                const cwd = process.cwd(); // what Java's user.dir is: the real path
                const cases = [
                    ['READ_FILE("nofile.txt")', 'No such file or directory: nofile.txt'], ['READ_FILE("sub")', 'Is a directory'],
                    ['READ_FILE("file.txt/x")', 'Not a directory: file.txt/x'], ['READ_FILE("locked.txt")', 'Permission denied: locked.txt'],
                    ['READ_FILE("closed/in.txt")', 'Permission denied: closed/in.txt'], ['WRITE_FILE("sub", "x")', 'Is a directory: sub'],
                    ['WRITE_FILE("missingdir/x.txt", "x")', 'No such file or directory: missingdir/x.txt'], ['WRITE_FILE("file.txt/x", "x")', 'Not a directory: file.txt/x'],
                    ['WRITE_FILE("locked.txt", "x")', 'Permission denied: locked.txt'], ['APPEND_FILE("sub", "x")', 'Is a directory: sub'],
                    ['APPEND_FILE("missingdir/x.txt", "x")', 'No such file or directory: missingdir/x.txt'], ['APPEND_FILE("locked.txt", "x")', 'Permission denied: locked.txt'],
                    ['DELETE_FILE("sub")', 'is a directory: sub'], ['DELETE_FILE("full")', 'is a directory: full'], ['DELETE_FILE("nofile")', 'No such file or directory: nofile'],
                    ['DELETE_FILE("file.txt/x")', 'Not a directory: file.txt/x'], ['DELETE_FILE("locked.txt/x")', 'Not a directory: locked.txt/x'],
                    ['MKDIR("file.txt")', 'File exists: file.txt'], ['MKDIR("file.txt/x")', `Not a directory: ${cwd}/file.txt/x`], ['MKDIR("file.txt/x/y")', `Not a directory: ${cwd}/file.txt/x`],
                    ['FILE_INFO("nofile")', 'No such file or directory: nofile'], ['FILE_INFO("file.txt/x")', 'No such file or directory: file.txt/x'],
                    ['READ_LINES("nofile")', 'No such file or directory: nofile'], ['READ_LINES("sub")', 'Is a directory'], ['READ_LINES("locked.txt")', 'Permission denied: locked.txt'],
                    ['LIST_DIR("file.txt")', 'Not a directory: file.txt'], ['LIST_DIR("nofile")', 'No such file or directory: nofile'], ['LIST_DIR("closed")', 'Permission denied: closed'],
                    ['LIST_DIR_NAMES("file.txt")', 'Not a directory: file.txt'], ['LIST_DIR_NAMES("nofile")', 'No such file or directory: nofile'],
                    ['READ_JSON_FILE("nofile")', 'No such file or directory: nofile'], ['READ_JSON_FILE("sub")', 'Is a directory'], ['WRITE_JSON_FILE("sub", {})', 'Is a directory: sub'],
                    ['WRITE_JSON_FILE("missingdir/x.json", {})', 'No such file or directory: missingdir/x.json'],
                    ['READ_FILE("missing//nofile.txt")', 'No such file or directory: missing/nofile.txt'], ['FILE_INFO("missing//nofile.txt")', 'No such file or directory: missing//nofile.txt'],
                    ['DELETE_FILE("sub//")', 'is a directory: sub//'], ['WRITE_FILE("sub//", "x")', 'Is a directory: sub'], ['LIST_DIR("file.txt//")', 'Not a directory: file.txt'],
                    ['READ_FILE("./nofile.txt")', 'No such file or directory: ./nofile.txt'],
                    ...(frozen ? ['WRITE_FILE("frozen.txt", "y")', 'APPEND_FILE("frozen.txt", "y")', 'DELETE_FILE("frozen.txt")'].map(c => [c, 'Operation not permitted: frozen.txt']) : []),
                ];
                const lines = [];
                const source = cases.map(([call]) => `PRINT(${call}.value)`).join('\n') + '\nx = READ_FILE("nofile.txt") otherwise e do\n    PRINT(e.message)\n    x = ""\nend\n';
                const outcome = await pt.createRun(source, {}, { out: l => lines.push(l), fs: nodeFs() }).done;
                eq([outcome.ok, lines], [true, [...cases.map(([, text]) => text), 'No such file or directory: nofile.txt']], 'the Results');
                // FILE_LINES words its own: `FILE_LINES() cannot read '<path>': <why>`
                for (const [file, why] of [['nofile', 'no such file'], ['file.txt/x', 'no such file'], ['locked.txt', 'permission denied'], ['sub', 'it is a directory'], ['closed/in.txt', 'no such file']]) {
                    const failed = await pt.createRun(`x = FILE_LINES("${file}")`, {}, { out: () => {}, fs: nodeFs() }).done;
                    eq(failed.error?.positioned, `Runtime Error at line 1:5: FILE_LINES() cannot read '${file}': ${why}`, `FILE_LINES("${file}")`);
                }
            } finally {
                process.chdir(home);
                if (frozen) execFileSync('chflags', ['nouchg', path.join(dir, 'frozen.txt')]);
                fs.chmodSync(path.join(dir, 'closed'), 0o755);
                fs.chmodSync(path.join(dir, 'locked.txt'), 0o644);
                fs.rmSync(dir, { recursive: true, force: true });
            }
        },

        'engine: a failed run whose on error handler ran reports the error on err first and has handler beside it (returned, failed, stopped), like the jar': async () => {
            const { pt } = await engine();
            const ordered = await load(pt.module, { ordered: true });
            const fixtures = path.join(ROOT, 'crates/propertee-core/tests/fixtures');
            const fixture = name => [fs.readFileSync(path.join(fixtures, `${name}.tee`), 'utf8'), fs.readFileSync(path.join(fixtures, `${name}.expected`), 'utf8')];
            // the jar's merged output (the .expected files) and its HandlerOutcome (the jar's own
            // classes: RETURNED {"failed":true}, FAILED {} with the handler's error at 5:11)
            for (const [name, kind, value, handlerError] of [['163_on_error', 'returned', '{"failed":true}', null], ['164_on_error_handler_error', 'failed', '{}', 'Runtime Error at line 5:11: Property \'missing\' does not exist']]) {
                const [source, expected] = fixture(name);
                for (const [mode, e] of [['plain', pt], ['ordered', ordered]]) {
                    for (const debug of [false, true]) {
                        const lines = [];
                        const outcome = await e.createRun(source, { debug }, { out: l => lines.push(l), err: l => lines.push(l) }).done;
                        const what = `${name} (${mode}${debug ? ', debug' : ''})`;
                        eq(lines.map(l => `${l}\n`).join(''), expected, `${what}: output, the error reported before the handler`);
                        eq([outcome.ok, outcome.error.kind, outcome.handler.kind, outcome.handler.valueJson, outcome.handler.error?.positioned ?? null], [false, 'runtime', kind, value, handlerError], `${what}: outcome`);
                        assert(lines.includes(`Runtime error: ${outcome.error.positioned}`), `${what}: the reported line is the outcome's error`);
                        if (mode === 'ordered') eq(jsonFormat(outcome.handler.value), value, `${what}: the value decoded`);
                    }
                }
            }
            // Stop while the handler runs (the glue's abort): the handler ends, the run stays failed
            for (const debug of [false, true]) {
                const lines = [];
                let run = null;
                const host = { out: l => { lines.push(l); if (l === 'handler') setTimeout(() => run.abort(), 5); }, err: l => lines.push(l) };
                run = pt.createRun('on error do\n    PRINT("handler")\n    SLEEP(600000)\n    PRINT("never")\nend\nPRINT("start")\nx = 1 / 0\n', { debug }, host);
                const outcome = await settled(run.done, 5000);
                eq(lines, ['start', 'Runtime error: Runtime Error at line 7:5: Division by zero', 'handler'], `stopped (debug ${debug}): output`);
                eq([outcome.error?.positioned, outcome.handler], ['Runtime Error at line 7:5: Division by zero', { kind: 'stopped', value: {} }], `stopped (debug ${debug}): outcome`);
            }
            // no handler, or none that ran: no key
            const plain = await pt.createRun('x = 1 / 0', {}, quiet).done;
            eq(Object.hasOwn(plain, 'handler'), false, 'a failure without a handler');
        },

        'engine: objects keep the script\'s key order through the host with ordered: true (results, external arguments and answers, snapshots), like the jar': async () => {
            const { pt } = await engine();
            const ordered = await load(pt.module, { ordered: true });
            for (const [mode, e] of [['plain', pt], ['ordered', ordered]]) {
                for (const [source, out, jar] of ORDER_PROBES) {
                    const lines = [];
                    const outcome = await e.createRun(source, {}, { out: l => lines.push(`${l}\n`) }).done;
                    eq(lines.join(''), out, `${mode}: PRINT output`);
                    // the value texts are the engine's JSON_FORMAT text (±Infinity as ±1e999) in both modes
                    eq(jsonFormat(parsePtJson(outcome.resultJson)), jar, `${mode}: outcome.resultJson`);
                    if (mode === 'ordered') eq(jsonFormat(outcome.result), jar, 'ordered: outcome.result');
                }
            }
            // the default decoding is unchanged: JSON.parse's objects (integer-like keys first)
            const plain = await pt.createRun(ORDER_PROBES[0][0], {}, quiet).done;
            eq(Object.keys(plain.result.o), ['2', '10', 'b', 'a'], 'plain: JSON.parse\'s order');
            // through an external and back the script sees its own order (Java's callExternal hands the
            // host Values.materialize copies and deep-copies the answer: an identity external keeps
            // it), and so does a snapshot
            const source = 'o = {"b": 1, "10": 2, "a": 3, "2": 4}\nPRINT(UNWRAP(ECHO(o)))\nPRINT(KEYS(UNWRAP(ECHO(o))))\nr = ECHO([o, {"9": [o], "1": 1}])\ndebug\nreturn r.value';
            const seen = [];
            const host = {
                out: l => seen.push(l),
                external: { ECHO: (args, ctx) => { seen.push(`args ${ctx.argsJson}`); return args[0]; } },
                debugBreak: snap => { seen.push(`globals.o ${jsonFormat(snap.globals.o)}`); return 'continue'; },
            };
            const echoed = await ordered.createRun(source, { debug: { pauseAtEntry: false } }, host).done;
            const o = '{"b":1,"10":2,"a":3,"2":4}';
            eq(seen, [`args [${o}]`, ORDER_PROBES[0][1].trim(), `args [${o}]`, "[ 'b', '10', 'a', '2' ]", `args [[${o},{"9":[${o}],"1":1}]]`, `globals.o ${o}`], 'ordered: ECHO and back, a snapshot');
            eq(jsonFormat(echoed.result), `[${o},{"9":[${o}],"1":1}]`, 'ordered: the result');
        },

        'engine: on a 500 KB JS stack (node --stack-size=500) SMALL_STACK_BUDGET ends every recursion shape with the depth error, in each V8 tier': async () => {
            const { pt } = await engine();
            // the load option reaches every run (a run's own cfg.stackBudget wins)
            const small = await load(pt.module, { stackBudget: SMALL_STACK_BUDGET });
            const deep = { maxCallDepth: 100000 }; // the count lifted: the budget stops these
            const [atDefault, atSmall, overridden] = [await recursion(pt, 'blocks10', 'run', 100000, deep), await recursion(small, 'blocks10', 'run', 100000, deep),
                await recursion(small, 'blocks10', 'run', 100000, { ...deep, stackBudget: 262144 })];
            assert(atSmall.kind === 'depth' && atSmall.n < atDefault.n && overridden.n === atDefault.n, JSON.stringify([atDefault, atSmall, overridden]));
            // every shape of depth-probe.mjs, f(100000) in a Run, a debug run and through an import, in
            // a Node whose V8 stack is 500 KB (V8's default is 984 KB): the engine's default budget
            // is sized for the default stack and traps there for some shapes; SMALL_STACK_BUDGET
            // must not (its measurement, BUILD.md: 0 traps in 2,520 runs, 24 processes per tier;
            // 2026-11-17)
            const url = f => JSON.stringify(new URL(f, import.meta.url).href);
            const code = `const { load, SMALL_STACK_BUDGET } = await import(${url('../propertee.js')});
                const { SHAPES, recursion } = await import(${url('./depth-probe.mjs')});
                const pt = await load(${JSON.stringify(wasm)}, { stackBudget: SMALL_STACK_BUDGET });
                const outcomes = [];
                for (const shape of Object.keys(SHAPES)) for (const mode of ['run', 'debug', 'module']) {
                    const r = await recursion(pt, shape, mode, 100000);
                    if (r) outcomes.push(r.kind === 'depth' ? 'depth' : shape + ' ' + mode + ': ' + r.kind + ' ' + r.message);
                }
                const depth = n => { try { return depth(n + 1); } catch { return n; } };
                console.log(JSON.stringify({ outcomes, jsDepth: depth(0) }));`;
            const depth = n => { try { return depth(n + 1); } catch { return n; } };
            const here = depth(0);
            for (const tier of [[], ['--liftoff-only'], ['--no-liftoff']]) {
                const r = await node(['--stack-size=500', ...tier, '--input-type=module', '-e', code]);
                assert(r.code === 0, `${tier}: exit ${r.code}\n${r.stderr}`);
                const { outcomes, jsDepth } = JSON.parse(r.stdout);
                // the smaller stack took effect (a plain JS recursion reaches about half as deep)
                assert(jsDepth < 0.7 * here, `JS recursion depth ${jsDepth} at 500 KB vs ${here} here`);
                eq([outcomes.length, outcomes.filter(k => k !== 'depth')], [35, []], `${tier.join(' ') || 'default tier'}: runs that did not end with the depth error`);
            }
        },

        'engine: RANDOM is seeded from the host (crypto), per run': async () => {
            const { pt } = await engine();
            const source = 'a = []\nloop i in [1..20] do\n    a = PUSH(a, RANDOM(1, 6))\nend\nreturn [RANDOM(), a]';
            const [x, y] = await Promise.all([pt.createRun(source, {}, quiet).done, pt.createRun(source, {}, quiet).done]);
            assert(x.ok && y.ok && x.result[0] !== y.result[0], `two runs draw the same: ${JSON.stringify([x, y])}`);
            for (const [r, dice] of [x.result, y.result]) assert(r >= 0 && r < 1 && dice.every(d => Number.isInteger(d) && d >= 1 && d <= 6), JSON.stringify(dice));
            // the catalog's draw (spec v0.34.0): every integer of a span past 2^53 comes up, even and odd
            const wide = await pt.createRun('a = []\nloop i in [1..40] do\n    a = PUSH(a, RANDOM(-9007199254740991, 9007199254740991) % 2 == 0)\nend\nreturn a', {}, quiet).done;
            assert(wide.ok && wide.result.includes(true) && wide.result.includes(false), `the whole range drew one parity: ${JSON.stringify(wide)}`);
            // a host whose random() is constant gets the same sequence every run: the seed is the host's
            const module = await WebAssembly.compile(fs.readFileSync(wasm));
            const fixed = await load(module, {
                instantiate: (m, imports) => WebAssembly.instantiate(m, { pt_host: { ...imports.pt_host, random: () => 0.25 } }),
            });
            const [p, q] = await Promise.all([fixed.createRun(source, {}, quiet).done, fixed.createRun(source, {}, quiet).done]);
            eq(p.result, q.result, 'same host seed, same sequence');
        },

        'engine: breakpoints changed from a host callback during a poll take effect': async () => {
            const { pt } = await engine();
            const pauses = [];
            let run = null;
            const host = {
                // the run is being polled (pt_run_breakpoints says busy): applied when the poll returns
                out: line => { if (line === 'go') run.setBreakpoints([4]); },
                debugBreak: snap => { pauses.push(snap.line); return 'continue'; },
            };
            run = pt.createRun('PRINT("go")\nx = 1\nSLEEP(1)\ny = 2\nPRINT("end")', { debug: true }, host);
            eq((await run.done).ok, true, 'outcome');
            eq(pauses, [4], 'paused at the breakpoint set during the poll');
        },

        // ABI.md §Instances: pt_run_new may be called from an import (abi-fuzz.mjs re-enters every
        // other export at random): a run created, run to its end and freed inside another run's
        // `out` import (during its poll) and inside the `module.resolve` call of a pt_run_new; the
        // outer run is busy meanwhile and ends as if nothing had happened.
        'engine: pt_run_new may be called re-entrantly, from a poll\'s import and from pt_run_new\'s own': async () => {
            const module = await WebAssembly.compile(fs.readFileSync(wasm));
            const enc = new TextEncoder(), dec = new TextDecoder();
            let ex = null, hook = null, reply = null;
            const log = [];
            const text = (p, n) => dec.decode(new Uint8Array(ex.memory.buffer, p >>> 0, n >>> 0));
            const MODULE = 'function f(n) do\n    return n * 2\nend';
            ex = (await WebAssembly.instantiate(module, { pt_host: {
                now_ms: () => 0, wall_ms: () => 0, tz_offset_min: () => 0, random: () => 0.5,
                out: (h, p, n) => { log.push(`out ${h} ${text(p, n)}`); const f = hook; hook = null; f?.(h); },
                err: (h, p, n) => log.push(`err ${h} ${text(p, n)}`),
                call: (h, p, n) => {
                    const req = JSON.parse(text(p, n));
                    log.push(`call ${h} ${req.op}`);
                    const f = hook;
                    hook = null;
                    f?.(h);
                    const body = enc.encode(req.op === 'module.resolve' ? JSON.stringify({ moduleId: req.moduleId, version: null, sourceId: `module:${req.moduleId}`, source: MODULE }) : 'null');
                    reply = new Uint8Array(body.length + 1);
                    reply.set(body, 1);
                    return reply.length;
                },
                reply: dst => new Uint8Array(ex.memory.buffer, dst >>> 0, reply.length).set(reply),
                request: () => 0,
                panic: (p, n) => log.push(`panic ${text(p, n)}`),
            } })).exports;
            const put = s => { const b = enc.encode(s); const p = ex.pt_alloc(b.length); new Uint8Array(ex.memory.buffer, p >>> 0, b.length).set(b); return [p, b.length]; };
            const create = (src, cfg) => { const [sp, sn] = put(src), [cp, cn] = put(cfg); const h = ex.pt_run_new(sp, sn, cp, cn); ex.pt_free(sp, sn); ex.pt_free(cp, cn); return h; };
            const finish = h => {
                let code;
                for (let i = 0; i < 100 && (code = ex.pt_run_poll(h)) !== 0 && code !== -2; i++);
                const n = ex.pt_run_outcome(h); // before pt_result_ptr: it writes the result buffer
                return [text(ex.pt_result_ptr(), n), ex.pt_run_free(h)];
            };
            const done = n => `{"ok":true,"result":${n},"returnValue":${n},"hasExplicitReturn":true}`;
            // 1. inside run A's out import, during A's poll
            let inner = null;
            const a = create('PRINT("a1")\nPRINT("a2")\nreturn 1', '{"modules":true}');
            hook = h => { const b = create('import m as m\nPRINT("b", m::f(21))\nreturn 2', '{"modules":true}'); inner = [h, b, ...finish(b), ex.pt_run_poll(h)]; };
            eq(finish(a), [done(1), 1], 'run A');
            eq(inner, [a, a + 1, done(2), 1, -5], 'run B inside A\'s out: created, finished, freed; A busy');
            // 2. inside the module.resolve call that C's pt_run_new makes
            inner = null;
            hook = h => { const d = create('PRINT("d")\nreturn 3', '{}'); inner = [h, ...finish(d), ex.pt_run_poll(h)]; };
            const c = create('import m as m\nPRINT("c", m::f(1))\nreturn 4', '{"modules":true}');
            eq(finish(c), [done(4), 1], 'run C');
            eq([inner[0], inner[1], inner[2], inner[3]], [c, done(3), 1, -5], 'run D inside C\'s module resolution; C busy');
            eq(log, [`out ${a} a1`, `call ${a + 1} module.resolve`, `out ${a + 1} b 42`, `out ${a} a2`, `call ${c} module.resolve`, `out ${c + 1} d`, `out ${c} c 2`], 'imports in order');
            eq(ex.pt_version() > 0, true, 'the instance is fine');
        },
    };
}

if (import.meta.url === `file://${process.argv[1]}`) {
    const i = process.argv.indexOf('--wasm');
    const wasm = path.resolve(i >= 0 ? process.argv[i + 1] : path.join(ROOT, 'dist/wasm/propertee.wasm'));
    let failed = 0;
    for (const [name, fn] of Object.entries(engineTests(wasm))) {
        try {
            await fn();
            console.log(`ok    ${name}`);
        } catch (e) {
            failed++;
            console.log(`FAIL  ${name}\n      ${e.message}`);
        }
    }
    process.exitCode = failed ? 1 : 0;
}
