// The glue's run loop against the scripted mock engine (mock-engine.mjs): no interpreter needed.
// One check runs the glue in a child Node process without setImmediate (the browsers' path).
// Also the PT-JSON value boundary: the raw value texts, the `ordered` decoding (Maps in the
// script's key order), a handled failure's `handler`, a host's NaN refused as the engine refuses
// ±Infinity, parsePtJson and hostJson against JSON.parse / JSON.stringify, the
// `stackBudget` load option (default 'auto') and the default `host.http`: its TRACE rule, body
// decoding, `Accept-Encoding: identity` and the timer it starts again at the head and every chunk.
// Imported by wasm-conformance.mjs (smoke checks); `node web/test/glue-run.mjs` runs them alone.

import { load, parsePtJson, hostJson, inWorker, SMALL_STACK_BUDGET, Engine, javaHttpRequest, fetchHttp } from '../propertee.js';
import { createMock } from './mock-engine.mjs';
import vm from 'node:vm';

function assert(cond, message) {
    if (!cond) throw new Error(`assertion failed: ${message}`);
}

function eq(actual, expected, message) {
    const a = JSON.stringify(actual), e = JSON.stringify(expected);
    if (a !== e) throw new Error(`${message}: expected ${e}, got ${a}`);
}

async function engine() {
    const mock = createMock();
    const pt = await load('mock', { instantiate: mock.instantiate });
    return { mock, pt };
}

const run = (pt, steps, cfg, host) => pt.createRun(JSON.stringify(steps), cfg, host);
const sleep = ms => new Promise(r => setTimeout(r, ms));

/** `v` with every Map as `{ map: [[key, value], …] }`, so eq sees a Map's order and contents. */
const shape = v => v instanceof Map ? { map: [...v].map(([k, x]) => [k, shape(x)]) }
    : Array.isArray(v) ? v.map(shape) : v !== null && typeof v === 'object' ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, shape(x)])) : v;

/** A seeded generator of JSON-like values: integer-like and other keys (`__proto__` too),
 *  escapes, astral characters, every kind of number JSON writes, nesting up to 5 levels. */
function valueGenerator(seed) {
    const rnd = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
    const pick = a => a[Math.floor(rnd() * a.length)];
    const scalars = [0, -0, 1, -1.5, 1e21, 1e-7, 2147483647, 0.1 + 0.2, 'x', '', 'é\u2028"\\\n\t\u0001\ud83d\ude00', true, false, null, '1e999', '__proto__'];
    const keys = ['a', 'b', '2', '10', '0', '__proto__', 'k k', '-1', '01', '4294967294', '4294967295', 'é', ''];
    const gen = d => {
        const r = rnd();
        if (d > 4 || r < 0.35) return pick(scalars);
        if (r < 0.65) return Array.from({ length: Math.floor(rnd() * 5) }, () => gen(d + 1));
        const o = {};
        for (let i = Math.floor(rnd() * 5); i > 0; i--) o[pick(keys)] = gen(d + 1);
        return o;
    };
    return () => gen(0);
}

export const GLUE_TESTS = {
    'glue: output lines, cfg defaults from the host, outcome': async () => {
        const { mock, pt } = await engine();
        const lines = [];
        const host = { out: l => lines.push(`out:${l}`), err: l => lines.push(`err:${l}`), external: { A: () => 1, B: () => 2 }, resolveModule: () => null };
        const outcome = await run(pt, [['out', 'one'], ['err', 'two'], ['out', 'ü3'], ['outcome', { ok: true, result: [1e999, 2] }]], { props: { k: 1 } }, host).done;
        eq(lines, ['out:one', 'err:two', 'out:ü3'], 'lines in order');
        eq(outcome, { ok: true, result: [null, 2] }, 'outcome (JSON.stringify of Infinity is null)');
        eq(mock.log[0], ['cfg', { props: { k: 1 }, externals: ['A', 'B'], modules: true }], 'cfg sent');
        const explicit = await run(pt, [], { externals: [], modules: false }, host).done;
        eq(explicit.ok, true, 'explicit cfg');
        eq(mock.log.at(-1), ['cfg', { externals: [], modules: false }], 'explicit cfg wins');
        eq((await pt.createRun('[]', null, null).done).ok, true, 'null cfg and host are the defaults');
        eq(mock.log.at(-1), ['cfg', { externals: [], modules: false }], 'defaults for a null host');
    },

    'glue: output lines keep a leading U+FEFF, as the jar prints it (the decoder ignores no BOM)': async () => {
        const { pt } = await engine();
        const lines = [];
        const points = l => [...l].map(c => c.codePointAt(0).toString(16)).join(' ');
        await run(pt, [['out', '﻿abc'], ['err', '﻿'], ['out', 'x﻿y'], ['out', '﻿﻿']], {}, { out: l => lines.push(points(l)), err: l => lines.push(`err ${points(l)}`) }).done;
        eq(lines, ['feff 61 62 63', 'err feff', '78 feff 79', 'feff feff'], 'code points of the lines');
    },

    'glue: sleeps wait in real time, yields let the event loop run': async () => {
        const { pt } = await engine();
        const t0 = performance.now();
        await run(pt, [['sleep', 40]], {}).done;
        assert(performance.now() - t0 >= 38, `slept ${performance.now() - t0} ms`);
        // a macrotask queued before the run gets its turn while the run is still yielding
        const lines = [];
        let seenDuringRun = null;
        (typeof setImmediate === 'function' ? setImmediate : setTimeout)(() => { seenDuringRun = lines.length === 0; });
        const steps = [];
        for (let i = 0; i < 50; i++) steps.push(['yield']);
        steps.push(['out', 'end']);
        await run(pt, steps, {}, { out: l => lines.push(l) }).done;
        eq([seenDuringRun, lines], [true, ['end']], 'the event loop ran between yields');
    },

    'glue: external requests complete with values and errors': async () => {
        const { mock, pt } = await engine();
        const seen = [];
        const host = {
            external: {
                GET: async (args, { signal }) => {
                    seen.push(args);
                    assert(signal instanceof AbortSignal, 'signal');
                    await sleep(5);
                    return { balance: 3000, list: [1, 'x', null] };
                },
                NONE: () => undefined,
                FAIL: () => {
                    throw new Error('account not found');
                },
            },
        };
        const steps = [
            ['request', { kind: 'external', name: 'GET', args: ['alice', 2] }],
            ['request', { kind: 'external', name: 'NONE', args: [] }],
            ['request', { kind: 'external', name: 'FAIL', args: [] }],
            ['request', { kind: 'external', name: 'MISSING', args: [] }],
        ];
        await run(pt, steps, {}, host).done;
        eq(seen, [['alice', 2]], 'args');
        const done = mock.log.filter(e => e[0] === 'completed').map(e => e.slice(2));
        eq(done, [
            [true, '{"balance":3000,"list":[1,"x",null]}'],
            [true, '{}'],
            [false, 'account not found'],
            [false, "no host function 'MISSING'"],
        ], 'completions');
    },

    'glue: http requests use host.http and normalize the response': async () => {
        const { mock, pt } = await engine();
        const host = {
            http: async req => {
                eq([req.method, req.url, req.headers, req.body, req.timeoutMs], ['POST', 'http://x/', [['A', '1']], 'b', 30000], 'request');
                return { status: 201, body: 'ok', headers: new Map([['content-type', 'text/plain']]) };
            },
        };
        await run(pt, [['request', { kind: 'http', method: 'POST', url: 'http://x/', headers: [['A', '1']], body: 'b', timeoutMs: 30000 }]], {}, host).done;
        eq(mock.log.find(e => e[0] === 'completed').slice(2), [true, '{"status":201,"body":"ok","headers":[["content-type","text/plain"]]}'], 'payload');
        const failing = { http: async () => { throw new Error('Connection refused'); } };
        await run(pt, [['request', { kind: 'http', method: 'GET', url: 'http://y/', headers: [], body: null, timeoutMs: 1 }]], {}, failing).done;
        eq(mock.log.filter(e => e[0] === 'completed').at(-1).slice(2), [false, 'Connection refused'], 'transport failure');
    },

    'glue: synchronous calls reach host.fs and host.env': async () => {
        const { mock, pt } = await engine();
        const host = { env: { USER: 'player' }, fs: { readFile: p => `content of ${p}`, exists: () => true } };
        await run(pt, [['call', { op: 'env', name: 'USER' }], ['call', { op: 'file.read', path: '/a' }], ['call', { op: 'file.list', path: '/' }]], {}, host).done;
        eq(mock.log.filter(e => e[0] === 'reply'), [
            ['reply', 0, '"player"'],
            ['reply', 0, '"content of /a"'],
            ['reply', 1, '{"kind":"Other","message":"fs.list is not a function"}'],
        ], 'replies');
    },

    'glue: without setImmediate (browsers) yields go through MessageChannel and let the process exit': async () => {
        // A fresh Node process with setImmediate removed takes the glue's browser path. It must
        // finish the run and then exit: an idle MessageChannel must not keep the event loop alive.
        const { spawn } = await import('node:child_process');
        const glue = new URL('../propertee.js', import.meta.url).href;
        const mockUrl = new URL('./mock-engine.mjs', import.meta.url).href;
        const code = `delete globalThis.setImmediate;
            const { load } = await import(${JSON.stringify(glue)});
            const { createMock } = await import(${JSON.stringify(mockUrl)});
            const pt = await load('mock', { instantiate: createMock().instantiate });
            const steps = [];
            for (let i = 0; i < 20; i++) steps.push(['yield']);
            steps.push(['out', 'end']);
            const lines = [];
            const runs = [0, 1, 2].map(() => pt.createRun(JSON.stringify(steps), {}, { out: l => lines.push(l) }).done);
            const outcomes = await Promise.all(runs);
            console.log(JSON.stringify([outcomes.map(o => o.ok), lines]));`;
        const child = spawn(process.execPath, ['--input-type=module', '-e', code], { stdio: ['ignore', 'pipe', 'pipe'] });
        let stdout = '', stderr = '';
        child.stdout.on('data', d => { stdout += d; });
        child.stderr.on('data', d => { stderr += d; });
        const exited = await Promise.race([new Promise(r => child.on('exit', c => r(`exit ${c}`))), new Promise(r => setTimeout(r, 5000, 'timeout').unref())]);
        if (exited === 'timeout') child.kill();
        eq([exited, stdout.trim(), stderr.trim()], ['exit 0', '[[true,true,true],["end","end","end"]]', ''], 'child process');
    },

    'glue: debugger pauses resolve with the host answer': async () => {
        const { mock, pt } = await engine();
        const snaps = [];
        const host = { debugBreak: async snap => { snaps.push(snap.line); return snap.line === 1 ? 'step_into' : 'continue'; } };
        host.out = () => {};
        await run(pt, [['debug', { line: 1 }], ['debug', { line: 2 }], ['out', 'after']], { debug: { pauseAtEntry: true } }, host).done;
        eq(snaps, [1, 2], 'snapshots');
        eq(mock.log.filter(e => e[0] === 'completed').map(e => e[3]), ['step_into', 'continue'], 'answers');
        const silent = await run(pt, [['debug', { line: 3 }]], {}, {}).done;
        eq([silent.ok, mock.log.filter(e => e[0] === 'completed').at(-1)[3]], [true, 'continue'], 'no debugBreak continues');
    },

    'glue: abort during a long sleep ends the run at once': async () => {
        const { mock, pt } = await engine();
        const r = run(pt, [['out', 'start'], ['sleep', 10000], ['out', 'never']], {}, { out: () => {} });
        await sleep(20);
        const t0 = performance.now();
        r.abort();
        const outcome = await r.done;
        assert(performance.now() - t0 < 500, 'prompt');
        eq(outcome, { ok: false, error: { kind: 'aborted', message: 'Run aborted' } }, 'outcome');
        assert(mock.log.some(e => e[0] === 'abort'), 'pt_run_abort called');
    },

    'glue: abort mid-computation (poll budget yields) and before the instance exists': async () => {
        const { pt } = await engine();
        const r = run(pt, [['spin']], {});
        setTimeout(() => r.abort(), 15);
        eq((await r.done).error.kind, 'aborted', 'spin aborted');
        const early = run(pt, [['spin']], {});
        early.abort();
        eq((await early.done).error.kind, 'aborted', 'aborted before start');
    },

    'glue: abort while paused in the debugger answers quit': async () => {
        const { mock, pt } = await engine();
        let paused;
        const atPause = new Promise(r => { paused = r; });
        const r = run(pt, [['debug', { line: 1 }], ['out', 'never']], { debug: {} }, { debugBreak: () => { paused(); return new Promise(() => {}); } });
        await atPause;
        r.abort();
        eq(await r.done, { ok: false, error: { kind: 'debugQuit', message: 'Run aborted from the debugger' } }, 'outcome');
        eq(mock.log.filter(e => e[0] === 'completed').at(-1).slice(2), [true, 'quit'], 'answered quit');
    },

    'glue: a trap ends only its run, with the panic message': async () => {
        const { pt } = await engine();
        const lines = [];
        const outcome = await run(pt, [['out', 'before'], ['trap', 'panicked at x.rs:1:1:\nboom']], {}, { out: l => lines.push(l) }).done;
        eq(lines, ['before'], 'output before the trap');
        eq(outcome, { ok: false, error: { kind: 'trap', message: 'panicked at x.rs:1:1:\nboom' } }, 'trap outcome');
        eq((await run(pt, [['out', 'x']], {}, { out: () => {} }).done).ok, true, 'next run unaffected');
        eq((await pt.validate('x')).ok, true, 'tool instance unaffected');
        // a trap inside a completion (outside the poll loop) still explains itself
        const inCompletion = await run(pt, [['request', { kind: 'external', name: 'T', args: [] }]], {}, { external: { T: () => 'trap' } }).done;
        eq(inCompletion, { ok: false, error: { kind: 'trap', message: 'engine trap: unreachable' } }, 'trap in pt_host_complete');
        // the validate/version instance is replaced after a trap
        let rejected = null;
        try {
            await pt.validate('trap');
        } catch (e) {
            rejected = e.message;
        }
        eq(rejected, 'engine trap: unreachable', 'validate trap');
        eq((await pt.validate('x')).ok, true, 'a fresh tool instance');
    },

    'glue: breakpoints are applied at start and live': async () => {
        const { mock, pt } = await engine();
        let release;
        const gate = new Promise(r => { release = r; });
        const r = run(pt, [['debug', { line: 1 }]], { debug: {} }, { debugBreak: () => gate.then(() => 'continue') });
        r.setBreakpoints([3, 4], { 'module:m': [2] });
        await sleep(10);
        r.setBreakpoints([5]);
        release();
        await r.done;
        eq(mock.log.filter(e => e[0] === 'breakpoints').map(e => e[1]), [
            { breakpoints: [3, 4], sourceBreakpoints: { 'module:m': [2] } },
            { breakpoints: [5], sourceBreakpoints: {} },
        ], 'breakpoints');
    },

    'glue: setBreakpoints takes whole line numbers from 1 to 4294967295; any other set is a TypeError and the breakpoints stay': async () => {
        const { mock, pt } = await engine();
        let release;
        const gate = new Promise(r => { release = r; });
        const r = run(pt, [['debug', { line: 1 }]], { debug: {} }, { debugBreak: () => gate.then(() => 'continue') });
        await sleep(10); // paused: the run is live
        r.setBreakpoints([2]);
        const seen = [];
        // the engine refuses such a set as a whole (pt_run_breakpoints -8), and the cfg path makes
        // it a config outcome; line numbers read from the DOM are strings
        for (const [lines, source] of [[[0, 3]], [[3, 1.5]], [['3']], ['3'], [null], [[2 ** 32]], [[3], { m: [0] }], [[3], []], [[3], { m: 'x' }]]) {
            try {
                r.setBreakpoints(lines, source);
                seen.push('accepted');
            } catch (e) {
                seen.push(e instanceof TypeError ? e.message : String(e));
            }
        }
        r.setBreakpoints([4, 4294967295], new Map([['module:m', [1]]]));
        release();
        await r.done;
        const whole = what => `setBreakpoints: ${what} must hold whole numbers from 1 to 4294967295, got`;
        eq(seen, [`${whole('lines')} 0`, `${whole('lines')} 1.5`, `${whole('lines')} '3'`, "setBreakpoints: lines must be an array of line numbers, got '3'",
            'setBreakpoints: lines must be an array of line numbers, got null', `${whole('lines')} 4294967296`, `${whole("sourceBreakpoints['m']")} 0`,
            'setBreakpoints: sourceBreakpoints must be an object of line arrays by source id, got an array',
            "setBreakpoints: sourceBreakpoints['m'] must be an array of line numbers, got 'x'"], 'refused sets');
        eq(mock.log.filter(e => e[0] === 'breakpoints').map(e => e[1]), [
            { breakpoints: [2], sourceBreakpoints: {} },
            { breakpoints: [4, 4294967295], sourceBreakpoints: { 'module:m': [1] } },
        ], 'only the valid sets reach the engine (a Map of source ids too)');
    },

    'glue: value texts: outcome.resultJson, an external\'s argsJson, a pause\'s snapshotJson (the engine\'s order and ±1e999; not enumerable)': async () => {
        const { pt } = await engine();
        const value = '{"b":1,"10":[1e999,-1e999],"a":{"2":null,"1":"x"}}';
        const snapshot = `{"reason":"debug","line":3,"vars":{},"globals":{"o":${value}},"returns":[],"callStack":[]}`;
        const seen = [];
        const host = {
            external: { ECHO: (args, ctx) => { seen.push(ctx.argsJson, Object.keys(args[0])); return args[0]; } },
            debugBreak: (snap, ctx) => { seen.push(ctx.snapshotJson, Object.keys(snap.globals.o)); return 'continue'; },
        };
        const steps = [
            ['request', `{"kind":"external","name":"ECHO","args":[${value},"s"]}`],
            ['debug', snapshot],
            ['outcome', `{"ok":true,"result":${value},"returnValue":${value},"hasExplicitReturn":true}`],
        ];
        const outcome = await run(pt, steps, { debug: {} }, host).done;
        eq([outcome.resultJson, outcome.returnValueJson], [value, value], 'outcome value texts');
        // by default values stay JSON.parse's plain objects (integer-like keys first), as before
        eq(seen, [`[${value},"s"]`, ['10', 'b', 'a'], snapshot, ['10', 'b', 'a']], 'argsJson and snapshotJson (and the plain decoding)');
        eq(Object.keys(outcome), ['ok', 'result', 'returnValue', 'hasExplicitReturn'], 'the texts are not enumerable');
        eq(JSON.stringify(outcome), '{"ok":true,"result":{"10":[null,null],"b":1,"a":{"1":"x","2":null}},"returnValue":{"10":[null,null],"b":1,"a":{"1":"x","2":null}},"hasExplicitReturn":true}', 'JSON.stringify(outcome) unchanged');
        eq(Object.keys(structuredClone(outcome)), ['ok', 'result', 'returnValue', 'hasExplicitReturn'], 'structured clone unchanged');
        const debugOutcome = await run(pt, [['outcome', '{"ok":true,"result":{},"echo":null}']], {}).done;
        eq([debugOutcome.resultJson, debugOutcome.echoJson, debugOutcome.returnValueJson], ['{}', 'null', undefined], 'a debug run: result and echo');
        const failed = await run(pt, [['outcome', { ok: false, error: { kind: 'runtime', message: 'x' } }]], {}).done;
        eq(['resultJson' in failed, failed.error.kind], [false, 'runtime'], 'an error outcome has no value texts');
    },

    'glue: ordered: true decodes values as Maps in the script\'s key order; Maps go back in their order (in either mode)': async () => {
        const mock = createMock();
        const pt = await load('mock', { instantiate: mock.instantiate, ordered: true });
        const value = '{"b":1,"10":[1e999,-1e999],"a":{"2":null,"1":"x"}}';
        const decoded = { map: [['b', 1], ['10', [Infinity, -Infinity]], ['a', { map: [['2', null], ['1', 'x']] }]] };
        let args, snap;
        const back = () => new Map([['z', 1], ['2', new Map([['y', [Infinity, { k: -Infinity }]], ['1', null]])]]);
        const host = {
            external: { ECHO: a => { args = a; return a[0]; }, BACK: back },
            debugBreak: s => { snap = s; return 'continue'; },
        };
        const steps = [
            ['request', `{"kind":"external","name":"ECHO","args":[${value},"s",2]}`],
            ['request', { kind: 'external', name: 'BACK', args: [] }],
            ['debug', `{"reason":"step","threadId":0,"threadName":"main","sourceId":"<memory>","line":2,"column":1,"statement":"x = 1","callStack":[{"function":"f","sourceId":"<memory>","line":1,"column":1}],"returns":[{"function":"f","value":${value}}],"vars":{"n":${value}},"globals":{"o":${value},"__proto__":[{"2":2,"1":1}]}}`],
            ['outcome', `{"ok":true,"result":${value},"returnValue":{"9":9,"8":8},"hasExplicitReturn":false}`],
        ];
        const outcome = await run(pt, steps, { debug: {} }, host).done;
        eq(pt.ordered, true, 'Engine.ordered');
        // the outcome: a plain envelope, its values Maps (the texts as in the plain mode)
        eq(Object.keys(outcome), ['ok', 'result', 'returnValue', 'hasExplicitReturn'], 'outcome keys');
        eq([shape(outcome.result), shape(outcome.returnValue), outcome.resultJson], [decoded, { map: [['9', 9], ['8', 8]] }, value], 'outcome values');
        // external arguments: an array of values
        eq(shape(args), [decoded, 's', 2], 'external args');
        // a snapshot: the envelope plain (its scopes keyed by variable names), the values Maps
        eq([snap.reason, snap.line, snap.callStack[0].function, snap.returns[0].function, Object.keys(snap.vars), Object.keys(snap.globals)],
            ['step', 2, 'f', 'f', ['n'], ['o', '__proto__']], 'snapshot envelope');
        eq([shape(snap.returns[0].value), shape(snap.vars.n), shape(snap.globals.o)], [decoded, decoded, decoded], 'snapshot values');
        eq(shape(Object.getOwnPropertyDescriptor(snap.globals, '__proto__').value), [{ map: [['2', 2], ['1', 1]] }], 'a variable named __proto__ is an own member, as with JSON.parse');
        // the answers: ECHO's Map goes back exactly as it came, BACK's nested Maps in their order
        const done = mock.log.filter(e => e[0] === 'completed').map(e => e.slice(2));
        const backText = '{"z":1,"2":{"y":[1e999,{"k":-1e999}],"1":null}}';
        eq(done.slice(0, 2), [[true, value], [true, backText]], 'Map answers');
        // a plain-mode engine sends Maps the same way (answers, cfg)
        const plain = await engine();
        await run(plain.pt, [['request', { kind: 'external', name: 'BACK', args: [] }]], { props: new Map([['2', 'b'], ['1', new Map([['y', 1], ['x', 2]])]]) }, host).done;
        eq(plain.mock.log.find(e => e[0] === 'completed').slice(2), [true, backText], 'a Map answer in the plain mode');
        eq(plain.mock.cfgText, '{"props":{"2":"b","1":{"y":1,"x":2}},"externals":["ECHO","BACK"],"modules":false}', 'Map props in their order');
    },

    'glue: a failed run whose on error handler ran has handler beside error: its value decodes like a result (a Map with ordered: true), its text in handler.valueJson': async () => {
        const value = '{"b":1,"10":[2,3],"2":null}';
        const error = '{"kind":"runtime","message":"Division by zero","positioned":"Runtime Error at line 6:5: Division by zero","line":6,"column":5,"sourceId":null}';
        const returned = `{"ok":false,"error":${error},"handler":{"kind":"returned","value":${value}}}`;
        const failed = `{"ok":false,"error":${error},"handler":{"kind":"failed","value":{},"error":${error}}}`;
        const { pt } = await engine();
        const plain = await run(pt, [['outcome', returned]], {}).done;
        eq([plain.handler.kind, Object.keys(plain.handler.value), plain.handler.valueJson, plain.error.column], ['returned', ['2', '10', 'b'], value, 5], 'plain: JSON.parse\'s value, the text in valueJson');
        eq(Object.keys(plain.handler), ['kind', 'value'], 'valueJson is not enumerable');
        eq(JSON.stringify(plain), JSON.stringify(JSON.parse(returned)), 'JSON.stringify(outcome) unchanged');
        const mock = createMock();
        const ordered = await load('mock', { instantiate: mock.instantiate, ordered: true });
        const o = await run(ordered, [['outcome', returned]], {}).done;
        eq([shape(o.handler.value), o.handler.valueJson], [{ map: [['b', 1], ['10', [2, 3]], ['2', null]] }, value], 'ordered: the value a Map in the script\'s order');
        eq([Object.keys(o), Object.keys(o.error), Object.keys(o.handler)], [['ok', 'error', 'handler'], ['kind', 'message', 'positioned', 'line', 'column', 'sourceId'], ['kind', 'value']], 'ordered: the envelope stays plain');
        const f = await run(ordered, [['outcome', failed]], {}).done;
        eq([f.handler.kind, shape(f.handler.value), f.handler.valueJson, f.handler.error.positioned, Object.keys(f.handler.error).length], ['failed', { map: [] }, '{}', 'Runtime Error at line 6:5: Division by zero', 6], 'a handler that failed');
        const none = await run(pt, [['outcome', `{"ok":false,"error":${error}}`]], {}).done;
        eq(Object.hasOwn(none, 'handler'), false, 'no handler ran: no key');
    },

    'glue: a host value holding NaN, which JSON cannot carry, is refused as the engine refuses ±Infinity: an external\'s result, props': async () => {
        const { mock, pt } = await engine();
        const host = {
            external: {
                NAN: () => [1, NaN],
                INF_FIRST: () => ({ a: -Infinity, b: NaN }),
                KEY: () => new Map([['my key', [NaN]]]),
                BOXED: () => ({ n: new Number(NaN) }),
                SKIPPED: () => ({ f: () => NaN, u: undefined, x: [undefined, NaN] }),
                PLAIN: () => ({ n: 1 }),
            },
        };
        const names = Object.keys(host.external);
        await run(pt, names.map(name => ['request', { kind: 'external', name, args: [] }]), {}, host).done;
        eq(mock.log.filter(e => e[0] === 'completed').map(e => e.slice(2)), [
            [false, 'NAN() result.2 is NaN, which ProperTee numbers cannot represent'],
            [true, '{"a":-1e999,"b":null}'], // the first is an Infinity: the engine's to refuse
            [false, 'KEY() result."my key".1 is NaN, which ProperTee numbers cannot represent'],
            [false, 'BOXED() result.n is NaN, which ProperTee numbers cannot represent'],
            [false, 'SKIPPED() result.x.2 is NaN, which ProperTee numbers cannot represent'], // a left-out member is no place
            [true, '{"n":1}'],
        ], 'completions');
        // props: one property at a time, by its name; a NaN first fails the run without asking the engine
        const runs = mock.runs;
        const refused = await run(pt, [['out', 'never']], { props: { a: 1, q: { list: [1, NaN, Infinity] } } }).done;
        const message = 'q.list.2 is NaN, which ProperTee numbers cannot represent';
        eq(refused, { ok: false, error: { kind: 'runtime', message, positioned: `Runtime Error: ${message}`, line: null, column: null, sourceId: null } }, 'props');
        eq(mock.runs, runs, 'pt_run_new not called');
        await run(pt, [], { props: new Map([['a', [Infinity, NaN]]]) }).done;
        eq([mock.runs, mock.cfgText], [runs + 1, '{"props":{"a":[1e999,null]},"externals":[],"modules":false}'], 'an Infinity first: the engine refuses it');
    },

    'glue: parsePtJson reads exactly JSON, objects as Maps in the text\'s order (iterative)': async () => {
        // every JSON text: the same value as JSON.parse, in the text's order (round trip)
        const next = valueGenerator(7);
        for (let i = 0; i < 3000; i++) {
            const text = JSON.stringify(next(), null, i % 3 === 0 ? 2 : undefined);
            const back = hostJson(parsePtJson(text));
            if (back !== JSON.stringify(JSON.parse(text))) throw new Error(`round trip of ${text}: ${back}`);
        }
        eq(shape(parsePtJson(' {"2" : 1 ,\n"1":[1e999, -1e999, -0, 1E2, 0.5e-3, "\\u00e9\\n\\ud83d\\ude00"],"__proto__":{}} ')),
            { map: [['2', 1], ['1', [Infinity, -Infinity, -0, 100, 0.0005, 'é\n😀']], ['__proto__', { map: [] }]] }, 'a value');
        assert(Object.is(parsePtJson('-0'), -0), '-0');
        // what JSON.parse rejects, parsePtJson rejects
        const invalid = ['', ' ', '{', '[', ']', '[1,]', '[,1]', '[1,,2]', '{"a":1,}', '{,}', '{"a" 1}', '{"a":1 "b":2}', '{a:1}', "{'a':1}", '[1 2]', '[]]', '{}x',
            '01', '-01', '+1', '.5', '1.', '1e', '1e+', '-', '--1', '0x10', 'NaN', 'Infinity', '-Infinity', 'tru', 'nul', 'True', 'undefined',
            '"abc', '"\\x"', '"\\u12"', '"\\u12g4"', '"a\u0001b"', '"a\nb"', '"\\', ' []', '﻿[]', '[1] '];
        for (const text of invalid) {
            let jsonParse = null, ours = null;
            try { JSON.parse(text); } catch (e) { jsonParse = e.name; }
            try { parsePtJson(text); } catch (e) { ours = e.name; }
            eq([jsonParse, ours], ['SyntaxError', 'SyntaxError'], `rejected: ${JSON.stringify(text)}`);
        }
        // nesting far deeper than JSON_PARSE's json::MAX_DEPTH (1,000), as a script can build: no recursion
        for (const depth of [10000, 200000]) {
            const deep = `${'['.repeat(depth)}{"2":1,"1":[]}${']'.repeat(depth)}`;
            let v = parsePtJson(deep);
            for (let i = 0; i < depth; i++) v = v[0];
            eq(shape(v), { map: [['2', 1], ['1', []]] }, `${depth} levels`);
        }
    },

    'glue: hostJson is JSON.stringify, but writes Maps in their order and ±Infinity as ±1e999 (iterative)': async () => {
        const next = valueGenerator(11);
        for (let i = 0; i < 3000; i++) {
            const v = next();
            if (hostJson(v) !== JSON.stringify(v)) throw new Error(`differs from JSON.stringify: ${JSON.stringify(v)}`);
        }
        // what JSON.stringify does with odd values, hostJson does too (also next to a Map, which
        // sends the value through its own writer)
        class Point { constructor() { this.x = 1; this.y = undefined; } }
        const odd = {
            date: new Date(86400000), boxed: [new Number(2), new String('s'), new Boolean(false)], fn: () => 1, sym: Symbol('s'), undef: undefined,
            holes: [1, , undefined, () => 2], proto: Object.assign(Object.create(null), { a: 1 }), point: new Point(), json: { toJSON: key => `key ${key}` },
            nan: NaN, typed: new Uint8Array([1, 2]), set: new Set([1]), nested: [[{ '2': 2, '1': 1 }]],
        };
        const want = JSON.stringify(odd);
        eq([hostJson(odd), hostJson({ ...odd, m: new Map() })], [want, `${want.slice(0, -1)},"m":{}}`], 'odd values');
        eq([hostJson(undefined), hostJson(() => 1), hostJson(Symbol('x')), hostJson(new Map())], [undefined, undefined, undefined, '{}'], 'top level');
        eq(hostJson([Infinity, -Infinity, NaN, { a: Infinity }]), '[1e999,-1e999,null,{"a":1e999}]', '±Infinity');
        eq(hostJson(new Map([['b', 1], ['10', 2], [3, [new Map([['2', null], ['1', Infinity]])]]])), '{"b":1,"10":2,"3":[{"2":null,"1":1e999}]}', 'Maps');
        // a Map of another realm (an iframe, a vm context) is a Map too
        eq(hostJson(vm.runInNewContext('new Map([["2", 1], ["1", [Infinity, new Map([["k", "v"]])]]])')), '{"2":1,"1":[1e999,{"k":"v"}]}', 'a foreign Map');
        // JSON.stringify's errors: a cycle (through a Map too), a BigInt
        const cyclic = new Map();
        cyclic.set('self', [cyclic]);
        const plainCycle = {};
        plainCycle.self = plainCycle;
        for (const bad of [cyclic, plainCycle, { a: [new Map([['n', 1n]])] }, { n: 1n }]) {
            let error = null;
            try { hostJson(bad); } catch (e) { error = e; }
            assert(error instanceof TypeError, `TypeError for ${String(error)}`);
        }
        // 10,000 nested Maps (ten times json::MAX_DEPTH, which the engine then refuses): no recursion
        let deep = new Map([['leaf', Infinity]]);
        for (let i = 0; i < 10000; i++) deep = new Map([[String(i % 3), deep]]);
        const outer = Array.from({ length: 10000 }, (_, i) => `{"${(9999 - i) % 3}":`).join('');
        eq(hostJson(deep) === `${outer}{"leaf":1e999}${'}'.repeat(10000)}`, true, '10,000 nested Maps');
    },

    'glue: hostJson tells a Map by its brand: a Proxy of a Map or an object tagged Map is an object, as in JSON.stringify': async () => {
        const proxy = () => new Proxy(new Map([['k', 1]]), {});
        const tagged = () => ({ [Symbol.toStringTag]: 'Map', x: 1 });
        // alone, and next to an Infinity (which sends the whole value through the writer)
        eq([hostJson(proxy()), hostJson([proxy()]), hostJson({ inf: Infinity, p: proxy() })], ['{}', '[{}]', '{"inf":1e999,"p":{}}'], 'a Proxy of a Map');
        eq([hostJson(tagged()), hostJson({ inf: Infinity, t: tagged() })], ['{"x":1}', '{"inf":1e999,"t":{"x":1}}'], 'an object tagged Map');
        eq(hostJson(vm.runInNewContext('[new Proxy(new Map([["k", 1]]), {}), Infinity]')), '[{},1e999]', 'a foreign Proxy of a Map');
        // a real Map keeps its entries in their order: a subclass's, one with its own `entries`
        class Dict extends Map {}
        const own = new Map([['2', 'b'], ['1', 'a']]);
        own.entries = () => { throw new Error('not called'); };
        eq([hostJson(new Dict([['2', 1], ['1', 2]])), hostJson(own)], ['{"2":1,"1":2}', '{"2":"b","1":"a"}'], 'real Maps');
        // through the run loop: an external answer and cfg props (were Result.error / a config outcome)
        const { mock, pt } = await engine();
        const host = { external: { PM: proxy, TAGGED: () => ({ inf: Infinity, t: tagged() }) } };
        const outcome = await run(pt, [['request', { kind: 'external', name: 'PM', args: [] }], ['request', { kind: 'external', name: 'TAGGED', args: [] }]],
            { props: { p: proxy(), t: tagged(), inf: -Infinity } }, host).done;
        eq(mock.cfgText, '{"props":{"p":{},"t":{"x":1},"inf":-1e999},"externals":["PM","TAGGED"],"modules":false}', 'cfg props');
        eq(mock.log.filter(e => e[0] === 'completed').map(e => e.slice(2)), [[true, '{}'], [true, '{"inf":1e999,"t":{"x":1}}']], 'external answers');
        eq(outcome.ok, true, 'the run');
    },

    'glue: the stackBudget load option (bytes, or auto — the default: SMALL_STACK_BUDGET in a browser worker); a run\'s cfg wins': async () => {
        const mock = createMock();
        const lastCfg = () => mock.log.filter(e => e[0] === 'cfg').at(-1)[1];
        const sized = await load('mock', { instantiate: mock.instantiate, stackBudget: 4096 });
        await sized.createRun('[]', {}).done;
        eq(lastCfg(), { externals: [], modules: false, stackBudget: 4096 }, 'the option fills cfg.stackBudget');
        await sized.createRun('[]', { stackBudget: 0 }).done;
        eq(lastCfg().stackBudget, 0, 'a run\'s cfg.stackBudget wins');
        const unset = await load('mock', { instantiate: mock.instantiate });
        await unset.createRun('[]', {}).done;
        eq(['stackBudget' in lastCfg(), unset.stackBudget], [false, undefined], 'no option (auto) outside a worker: the engine\'s default');
        // auto: the engine's default on a main thread (and in Node), SMALL_STACK_BUDGET in a browser
        // worker (a WorkerGlobalScope global: dedicated, shared and service workers)
        const auto = await load('mock', { instantiate: mock.instantiate, stackBudget: 'auto' });
        await auto.createRun('[]', {}).done;
        eq([inWorker(), 'stackBudget' in lastCfg()], [false, false], 'auto outside a worker');
        globalThis.WorkerGlobalScope = class WorkerGlobalScope {
            static [Symbol.hasInstance](o) { return o === globalThis; }
        };
        try {
            const worker = await load('mock', { instantiate: mock.instantiate, stackBudget: 'auto' });
            await worker.createRun('[]', {}).done;
            eq([inWorker(), lastCfg().stackBudget, worker.stackBudget], [true, SMALL_STACK_BUDGET, 160 * 1024], 'auto in a worker');
            // auto is the default: no option, and an Engine made without options
            const plain = await load('mock', { instantiate: mock.instantiate });
            await plain.createRun('[]', {}).done;
            eq([lastCfg().stackBudget, plain.stackBudget], [SMALL_STACK_BUDGET, SMALL_STACK_BUDGET], 'no option in a worker: auto');
            const bare = await Engine.create('mock', mock.instantiate);
            await bare.createRun('[]', {}).done;
            eq(lastCfg().stackBudget, SMALL_STACK_BUDGET, 'Engine.create without options: auto');
            await plain.createRun('[]', { stackBudget: 262144 }).done;
            eq(lastCfg().stackBudget, 262144, 'a run\'s cfg.stackBudget wins in a worker too');
            // an explicit undefined or null keeps the engine's default, a number its bytes
            for (const none of [undefined, null]) {
                const opted = await load('mock', { instantiate: mock.instantiate, stackBudget: none });
                await opted.createRun('[]', {}).done;
                eq(['stackBudget' in lastCfg(), opted.stackBudget], [false, undefined], `stackBudget: ${none} in a worker`);
            }
            const bytes = await load('mock', { instantiate: mock.instantiate, stackBudget: 4096 });
            await bytes.createRun('[]', {}).done;
            eq(lastCfg().stackBudget, 4096, 'a number in a worker');
        } finally {
            delete globalThis.WorkerGlobalScope;
        }
        // what the engine refuses is refused before the compile (above 4294967295 every run would
        // be a config outcome)
        const refusals = [];
        for (const bad of ['small', -1, 1.5, NaN, Infinity, '4096', {}, 2 ** 32, 1e21, 2n, []]) {
            let error = null;
            try { await load('mock', { instantiate: mock.instantiate, stackBudget: bad }); } catch (e) { error = e; }
            assert(error instanceof TypeError && error.message.startsWith("options.stackBudget must be 'auto' or a whole number of bytes from 0 to 4294967295, got "), `${String(bad)}: ${error}`);
            refusals.push(error.message.split(', got ')[1]);
        }
        eq(refusals, ["'small'", '-1', '1.5', 'NaN', 'Infinity', "'4096'", 'an object', '4294967296', '1e+21', '2n', 'an array'], 'what the messages show');
        const top = await load('mock', { instantiate: mock.instantiate, stackBudget: 4294967295 });
        await top.createRun('[]', {}).done;
        eq(lastCfg().stackBudget, 4294967295, 'the largest budget the engine takes');
    },

    'glue: TRACE with a body is refused over http only, as Java\'s getOutputStream0 (over https Java connects)': async () => {
        const refused = "HTTP method TRACE doesn't support output";
        const request = (method, url, body) => ({ method, url, headers: [], body, timeoutMs: 1000 });
        const shaped = req => {
            try {
                const r = javaHttpRequest(req);
                return [r.method, r.headers, r.body && new TextDecoder().decode(r.body)];
            } catch (e) {
                return e.message;
            }
        };
        const form = [['Content-type', 'application/x-www-form-urlencoded']];
        eq(shaped(request('TRACE', 'http://h/', 'q')), refused, 'http');
        eq(shaped(request('trace', 'HTTP://h/', 'q')), refused, 'the method and the protocol ignore case');
        eq(shaped(request('TRACE', 'https://h/', 'q')), ['TRACE', form, 'q'], 'https');
        eq(shaped(request('TRACE', 'HTTPS://h/', 'q')), ['TRACE', form, 'q'], 'HTTPS');
        eq(shaped(request('TRACE', 'http://h/', null)), ['TRACE', [], null], 'no body');
        eq(shaped(request('TRACE', 'http://h/', '')), ['TRACE', [], null], 'an empty body is none');
        // the default host.http: over http refused before fetch (also through a run), over https
        // the request reaches fetch
        const realFetch = globalThis.fetch;
        const seen = [];
        globalThis.fetch = async (url, init) => {
            seen.push([url, init.method, init.body ? new TextDecoder().decode(init.body) : null]);
            return new Response('traced');
        };
        try {
            let error = null;
            try { await fetchHttp(request('TRACE', 'http://h/', 'q')); } catch (e) { error = e.message; }
            eq([error, seen], [refused, []], 'http: refused, fetch not called');
            const res = await fetchHttp(request('TRACE', 'https://h/', 'q'));
            eq([res.status, res.body, seen], [200, 'traced', [['https://h/', 'TRACE', 'q']]], 'https: fetch called');
            const { mock, pt } = await engine();
            await run(pt, [['request', { kind: 'http', method: 'TRACE', url: 'http://x/', headers: [], body: 'b', timeoutMs: 30000 }]], {}, {}).done;
            eq(mock.log.find(e => e[0] === 'completed').slice(2), [false, refused], 'through a run');
            eq(seen.length, 1, 'fetch not called for the run');
        } finally {
            globalThis.fetch = realFetch;
        }
    },

    'glue: the default host.http decodes a body as the jar does: a leading U+FEFF kept, malformed UTF-8 by Java\'s rules': async () => {
        // hex body → the code points of Java's `new String(bytes, UTF_8)`: the JDK 25 vectors of
        // `lossy_matches_jdk_25_vectors` (crates/propertee-core/src/host/default/jstring.rs), then
        // a BOM-led body and the malformed body the final validation served to the jar
        const JDK = [
            ['41', '0041'], ['C3A9', '00E9'], ['E282AC', '20AC'], ['F09F9880', '1F600'], ['FF', 'FFFD'], ['80', 'FFFD'],
            ['C0', 'FFFD'], ['C080', 'FFFD FFFD'], ['C1BF', 'FFFD FFFD'], ['C2', 'FFFD'], ['C241', 'FFFD 0041'],
            ['C2C3A9', 'FFFD 00E9'], ['E0', 'FFFD'], ['E080', 'FFFD FFFD'], ['E08080', 'FFFD FFFD FFFD'],
            ['E09F80', 'FFFD FFFD FFFD'], ['E0A0', 'FFFD'], ['E0A080', '0800'], ['E0A041', 'FFFD 0041'],
            ['E28241', 'FFFD 0041'], ['E282', 'FFFD'], ['E241', 'FFFD 0041'], ['ED', 'FFFD'], ['EDA0', 'FFFD'],
            ['EDA080', 'FFFD'], ['EDBFBF', 'FFFD'], ['ED9FBF', 'D7FF'], ['EDA041', 'FFFD 0041'], ['ED41', 'FFFD 0041'],
            ['EDA0ED', 'FFFD FFFD'], ['EDA080EDB080', 'FFFD FFFD'], ['EFBF', 'FFFD'], ['EFBFBF', 'FFFF'], ['F0', 'FFFD'],
            ['F09F', 'FFFD'], ['F09F98', 'FFFD'], ['F09F9841', 'FFFD 0041'], ['F09F41', 'FFFD 0041'], ['F041', 'FFFD 0041'],
            ['F080', 'FFFD FFFD'], ['F08080', 'FFFD FFFD FFFD'], ['F0808080', 'FFFD FFFD FFFD FFFD'],
            ['F08FBFBF', 'FFFD FFFD FFFD FFFD'], ['F090808041', '10000 0041'], ['F4', 'FFFD'], ['F48F', 'FFFD'],
            ['F48FBFBF', '10FFFF'], ['F490', 'FFFD FFFD'], ['F4908080', 'FFFD FFFD FFFD FFFD'], ['F5', 'FFFD'],
            ['F58080', 'FFFD FFFD FFFD'], ['F5808080', 'FFFD FFFD FFFD FFFD'], ['F7BFBFBF', 'FFFD FFFD FFFD FFFD'],
            ['F888808080', 'FFFD FFFD FFFD FFFD FFFD'], ['FF41', 'FFFD 0041'], ['41FF42', '0041 FFFD 0042'],
            ['61EDA0', '0061 FFFD'], ['61F09F', '0061 FFFD'], ['F0E282AC', 'FFFD 20AC'], ['E2F09F9880', 'FFFD 1F600'],
            ['EDA0F09F9880', 'FFFD 1F600'], ['F1808080', '40000'], ['F1BFBF', 'FFFD'], ['F18041', 'FFFD 0041'],
            ['E180', 'FFFD'], ['EC80', 'FFFD'], ['ED8080', 'D000'],
            ['EFBBBF68656C6C6F', 'FEFF 0068 0065 006C 006C 006F'],
            ['FFFE61E28278EDA08079F09F9880C3', 'FFFD FFFD 0061 FFFD 0078 FFFD 0079 1F600 FFFD'],
        ];
        const bytes = hex => Uint8Array.from(hex.match(/../g), h => parseInt(h, 16));
        const points = s => [...s].map(c => c.codePointAt(0).toString(16).toUpperCase().padStart(4, '0')).join(' ');
        const realFetch = globalThis.fetch;
        let body = null;
        globalThis.fetch = async () => new Response(body);
        try {
            const get = async b => { body = b; return (await fetchHttp({ method: 'GET', url: 'http://h/', headers: [], body: null, timeoutMs: 1000 })).body; };
            for (const [hex, want] of JDK) eq(points(await get(bytes(hex))), want, hex);
            // a long well-formed body (the fast path) and a long one with a malformed byte at the
            // end (the scanner, past its 8,192-unit chunks) are the same text up to that byte
            const long = 'abé€😀'.repeat(5000);
            eq(await get(new TextEncoder().encode(long)), long, 'a long well-formed body');
            eq(await get(new Uint8Array([...new TextEncoder().encode(long), 0xff])), long + '�', 'a long body with a malformed end');
            eq(await get(new Uint8Array(0)), '', 'an empty body');
        } finally {
            globalThis.fetch = realFetch;
        }
    },

    'glue: the default host.http asks for no content coding (Accept-Encoding: identity) unless the script names one': async () => {
        // the jar sends no Accept-Encoding and hands a compressed body over as its bytes; fetch
        // decodes one, and Node's fetch would ask for gzip
        const realFetch = globalThis.fetch;
        let sent = null;
        globalThis.fetch = async (url, init) => {
            sent = init.headers;
            return new Response('ok');
        };
        try {
            const get = async headers => {
                await fetchHttp({ method: 'GET', url: 'http://h/', headers, body: null, timeoutMs: 1000 });
                return sent;
            };
            eq(await get([]), [['Accept-Encoding', 'identity']], 'no headers');
            eq(await get([['X-A', '1']]), [['X-A', '1'], ['Accept-Encoding', 'identity']], 'after the script\'s headers');
            eq(await get([['accept-encoding', 'gzip']]), [['accept-encoding', 'gzip']], 'the script\'s own, in any case');
            eq(await get({ 'ACCEPT-ENCODING': 'br' }), [['ACCEPT-ENCODING', 'br']], 'an object of headers');
            eq(javaHttpRequest({ method: 'GET', url: 'http://h/', headers: [], body: null }).headers, [], 'not part of Java\'s request');
        } finally {
            globalThis.fetch = realFetch;
        }
    },

    'glue: the default host.http restarts its timeout when the head arrives and at every body chunk, not once for the whole exchange': async () => {
        // a mock fetch: the head after `headMs`, then the body's chunks `everyMs` apart (`stallMs`
        // more before the last one); the stream fails when the request is aborted, as fetch's does
        const realFetch = globalThis.fetch;
        let plan = null;
        globalThis.fetch = (url, init) => new Promise((resolve, reject) => {
            const aborted = () => new DOMException('This operation was aborted', 'AbortError');
            const timers = [];
            init.signal.addEventListener('abort', () => {
                timers.forEach(clearTimeout);
                reject(aborted());
            });
            timers.push(setTimeout(() => resolve(new Response(new ReadableStream({
                start(controller) {
                    init.signal.addEventListener('abort', () => {
                        timers.forEach(clearTimeout);
                        controller.error(aborted());
                    });
                    let n = 0;
                    const next = () => {
                        controller.enqueue(new TextEncoder().encode('x'));
                        if (++n === plan.chunks) controller.close();
                        else timers.push(setTimeout(next, n === plan.chunks - 1 ? plan.stallMs : plan.everyMs));
                    };
                    timers.push(setTimeout(next, plan.everyMs));
                },
            }))), plan.headMs));
        });
        try {
            const get = async (p, timeoutMs) => {
                plan = p;
                const t0 = Date.now();
                try {
                    const res = await fetchHttp({ method: 'GET', url: 'http://h/', headers: [], body: null, timeoutMs });
                    return [res.body, Date.now() - t0];
                } catch (e) {
                    return [e.message, Date.now() - t0];
                }
            };
            // 12 chunks 50 ms apart take 600 ms, twice the 300 ms timeout: no wait is longer than 50 ms
            const [slow, slowMs] = await get({ headMs: 50, chunks: 12, everyMs: 50, stallMs: 50 }, 300);
            eq(slow, 'x'.repeat(12), 'a body that keeps coming is read to its end');
            assert(slowMs >= 600, `the whole exchange took ${slowMs} ms`);
            // the head after 450 ms, its one chunk 450 ms later under an 800 ms timeout: the timer starts
            // again when the head arrives
            eq((await get({ headMs: 450, chunks: 1, everyMs: 450, stallMs: 50 }, 800))[0], 'x', 'the wait for the first chunk');
            eq((await get({ headMs: 50, chunks: 3, everyMs: 50, stallMs: 1200 }, 300))[0], 'Read timed out', 'a stall between chunks');
            eq((await get({ headMs: 1200, chunks: 1, everyMs: 50, stallMs: 50 }, 300))[0], 'Read timed out', 'a head that does not come');
        } finally {
            globalThis.fetch = realFetch;
        }
    },

    'glue: a configuration error is an outcome, late completions are ignored': async () => {
        const { pt } = await engine();
        const bad = await pt.createRun('not json', {}).done;
        eq(bad, { ok: false, error: { kind: 'config', message: 'mock: the source must be a JSON array of steps' } }, 'config');
        // a cfg JSON cannot carry is a config outcome too (run.done never rejects for a run)
        const cyclic = {};
        cyclic.self = cyclic;
        for (const cfg of [{ props: { n: 1n } }, { props: cyclic }]) {
            const outcome = await run(pt, [], cfg).done;
            assert(outcome.ok === false && outcome.error.kind === 'config' && outcome.error.message.startsWith('cfg cannot be sent: '), JSON.stringify(outcome));
        }
        let finish;
        const host = { external: { SLOW: () => new Promise(r => { finish = r; }) } };
        const r = run(pt, [['request', { kind: 'external', name: 'SLOW', args: [] }]], {}, host);
        await sleep(5);
        r.abort();
        await r.done;
        finish(1); // completes after the run ended: must not throw
        await sleep(5);
    },
};

if (import.meta.url === `file://${process.argv[1]}`) {
    let failed = 0;
    for (const [name, fn] of Object.entries(GLUE_TESTS)) {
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
