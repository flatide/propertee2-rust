#!/usr/bin/env node
// Randomized ABI fuzzing (crates/propertee-wasm/ABI.md): seeded, reproducible sequences of export
// calls on one instance — runs created, polled, aborted, freed and completed in any order, host
// calls and requests answered well, badly or never, exports re-entered from inside the imports —
// against a model of every run, checking:
//   - no trap, ever (each deliberate trap gets an instance of its own, and a fresh one works);
//   - every return code is the one ABI.md gives for the model's state (handles, requests, busy);
//   - outcomes parse and have the documented shape; a finished run keeps its code and outcome;
//   - a run that waits for the host (-1) has a request pending; every run can be finished;
//   - deterministic runs (virtual clock, well-behaved host) print and return the same each time,
//     whatever else the instance does meanwhile — except where the stack budget ends a script
//     (`stack`) and one of its polls was made from inside another run's poll: the two share the
//     JS stack, the outer poll's budget still applies (the stricter limit wins, ABI.md), and the
//     recursion can stop a level or more earlier there;
//   - handles freed in an earlier round stay unknown, whatever ran since;
//   - nothing leaks: the rounds repeat one sequence on the same instance, and every round after
//     round 1 ends with exactly the live heap of round 1, while linear memory does not keep growing.
//
// The memory checks are only sound if the rounds really are the same: every round starts from the
// same seeds, clock and model state (the `random` import has a generator of its own, and earlier
// rounds' handles are checked outside the picks), and every round must replay round 0's trace —
// its export calls and codes, imports and answers, handles as ordinals of the round — event by
// event; the first difference fails the seed. Memory is then checked in two parts:
//   1. exact: the live bytes of the module's allocator (the diagnostic export `pt_heap_live`) at
//      the end of every round after round 1 equal those at the end of round 1, so a leak of any
//      size fails at round 2. The baseline is round 1, not round 0: a cache or pool may keep what
//      round 0 left it until it reaches its fixed point (in every seed measured so far, on this
//      build and with the deep-copy pool, round 0 already ended with round 1's live bytes).
//   2. pages: with the live bytes exact, linear memory can still grow once after round 1 — a large
//      transient request (the parse of a deeply nested host reply) finds no free block big enough
//      in the layout earlier rounds left, and memory never shrinks. So a seed whose memory grows
//      after round 1 runs again with 8 rounds, and fails only if memory grows in more than one
//      round after round 1: fragmentation grows once and stays flat, whatever keeps growing
//      fails. The seed's line shows the re-run.
// A build without `pt_heap_live` (one from before it) gets the page check only, in the strict form
// of the builds before the export: without the live bytes fragmentation cannot be told from a
// leak, so any growth after round 1 fails (no re-run). The output says so. With fewer than 3
// rounds nothing is compared (both checks need a round after round 1), and the output says that
// too.
//
//   node web/test/abi-fuzz.mjs [--wasm dist/wasm/propertee.wasm] [--seed N] [--seeds K] [--steps M] [--rounds R] [--leak BYTES]
//
// A failure prints its seed and the last actions; `--seed N --seeds 1` replays it. `--leak BYTES`
// leaks a block of that size every round, to see the memory checks fail (a negative control). The
// smoke checks (wasm-conformance.mjs --smoke) run a few seeds of this.

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const enc = new TextEncoder();
const dec = new TextDecoder();

/** mulberry32: a small seeded PRNG. */
function rng(seed) {
    let a = seed >>> 0;
    let draws = 0;
    const next = () => {
        draws++;
        a = (a + 0x6d2b79f5) >>> 0;
        let t = a;
        t = Math.imul(t ^ (t >>> 15), t | 1);
        t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
    return {
        next,
        int: n => Math.floor(next() * n),
        pick: list => list[Math.floor(next() * list.length)],
        chance: p => next() < p,
        draws: () => draws,
    };
}

/** FNV-1a (32 bits) over a trace's events: the fingerprint the summary line shows. */
function fingerprint(events) {
    let h = 0x811c9dc5;
    for (const e of events) {
        for (let i = 0; i < e.length; i++) h = Math.imul(h ^ e.charCodeAt(i), 0x01000193);
        h = Math.imul(h ^ 10, 0x01000193);
    }
    return (h >>> 0).toString(16).padStart(8, '0');
}

// ---- the corpus ------------------------------------------------------------------------------

const FILES = { '/a.txt': 'alpha\nbeta\r\ngamma', '/big.txt': Array.from({ length: 300 }, (_, i) => `line ${i} é😀`).join('\n') };
const MODULE = 'function f(n) do\n    return n * 2\nend\nfunction g() do\n    return "mod"\nend';
const deep = n => `${'['.repeat(n)}${']'.repeat(n)}`;

/** Scripts and cfgs. `det`: deterministic under the virtual clock with the well-behaved host. */
const SCRIPTS = [
    { src: 'PRINT("a")\nx = 1 + 2\nPRINT(x)\nreturn x' },
    { src: 'total = 0\nloop i in [1..60] do\n    total = total + i\n    if i % 20 == 0 then\n        PRINT(i, total)\n    end\nend\nreturn total' },
    { src: 'function f(n) do\n    if n == 0 then\n        return 0\n    end\n    return f(n - 1) + 1\nend\nPRINT(f(40))' },
    { src: 'SLEEP(5)\nPRINT("woke")\nSLEEP(0)\nPRINT(MILTIME() >= 0)' },
    { src: 'r = GET_X(1, "two")\nPRINT(r.ok, r.value)\ns = GET_X([1, {"k": null}])\nPRINT(s.ok)', cfg: { externals: ['GET_X'] } },
    { src: 'r = HTTP_GET("http://h/x", {"headers": {"A": "1"}})\nPRINT(r.ok, r.value.status, r.value.body)' },
    { src: 'PRINT(ENV("HOME"), ENV("NOPE"))\nPRINT(FILE_EXISTS("/a.txt"), FILE_EXISTS("/zz"))\nr = READ_FILE("/a.txt")\nPRINT(r.ok, LEN(r.value))\nq = READ_LINES("/a.txt")\nPRINT(q.value)' },
    { src: 'n = 0\nloop l in FILE_LINES("/big.txt") infinite do\n    n = n + 1\nend\nPRINT(n)\nPRINT(LEN(FILE_LINES("/big.txt")))' },
    { src: 'x = 1\ny = 2\ndebug\nPRINT(x + y)', cfg: { debug: { pauseAtEntry: true, breakpoints: [2] } } },
    { src: 'function f(n) do\n    y = n * 2\n    return y\nend\na = f(1)\nb = f(2)\nPRINT(a + b)', cfg: { debug: { breakpoints: [2, 6] } } },
    { src: 'x = 10\ny = x / 0\nPRINT("never")' },
    { src: 'PRINT(undefined_var)' },
    { src: 'x = (1 +\n' },
    { src: 'if true then\n    PRINT("hidden")\nend', cfg: { hidden: ['if'] } },
    { src: 'import m as m\nPRINT(m::f(21), m::g())', cfg: { modules: true } },
    { src: `r = JSON_PARSE("${deep(300)}")\nPRINT(r.ok)\nreturn r.value` },
    { src: 's = ""\nloop i in [1..200] do\n    s = s + TO_STRING(i)\nend\nPRINT(LEN(s))\nreturn [s, {"n": LEN(s)}]' },
    { src: 'i = 0\nloop i < 3000 infinite do\n    i = i + 1\nend\nreturn i', cfg: { pollBudget: 50 } },
    { src: 'function f(n) do\n    return f(n + 1)\nend\nf(0)', cfg: { maxCallDepth: 40 } },
    // a runaway recursion nested in 30 blocks per level: the stack budget, not the count, ends it
    { src: `function f(n) do\n${'    if true then\n'.repeat(30)}    x = f(n + 1)\n${'    end\n'.repeat(30)}    return x\nend\nf(0)`, cfg: { maxCallDepth: 100000 }, stack: true },
    { src: 'r = GET_X(1)\nPRINT(r.ok)\nx = 1\ndebug\nPRINT("end")', cfg: { externals: ['GET_X'], debug: true } },
    // spec v0.37.0: a failure the `on error` handler follows (it returns, fails, or is stopped by
    // an abort while it sleeps), in a Run and a debug run, and `otherwise`
    { src: 'on error do\n    PRINT("handler", _ERROR.line, _ERROR.column)\n    return {"line": _ERROR.line, "10": [1]}\nend\nPRINT("start")\nx = 1 / 0' },
    { src: 'on error do\n    PRINT(_ERROR.missing)\nend\nUNWRAP(ERR("no"), "step")', cfg: { debug: true } },
    { src: 'on error do\n    SLEEP(5000)\n    debug\n    PRINT("slept")\nend\nx = [1].5', cfg: { debug: { breakpoints: [4] } } },
    { src: 'r = GET_X(1) otherwise "fallback"\nPRINT(r)\nloop i in [1, 2, 3] do\n    v = ERR(i) otherwise e do\n        PRINT(e.message)\n        continue\n    end\nend\nreturn OK(7) otherwise 0', cfg: { externals: ['GET_X'] } },
].map((s, i) => ({ ...s, cfg: { clock: { type: 'virtual', wallBaseMs: 1760000000000, offsetMinutes: 540 }, ...(s.cfg || {}) }, key: `s${i}` }));

/** cfg texts that pt_run_new must refuse (handle 0, a message). */
const BAD_CFGS = ['[]', '{', '{"args":[1]}', '{"debug":"on"}', '{"clock":{"type":"warp"}}', '{"maxCallDepth":0}', '{"externals":["PRINT"]}', `{"props":${deep(10001)}}`];

// ---- host behaviour --------------------------------------------------------------------------

const okReply = payload => { const b = typeof payload === 'string' ? enc.encode(payload) : payload; const r = new Uint8Array(b.length + 1); r.set(b, 1); return r; };
const errReply = (kind, message) => { const r = okReply(JSON.stringify({ kind, message })); r[0] = 1; return r; };

/** The well-behaved answer to a synchronous `call`. */
function goodCall(req) {
    const path = req.path;
    switch (req.op) {
        case 'env': return okReply(JSON.stringify(req.name === 'HOME' ? '/home/fuzz' : null));
        case 'file.exists': return okReply(JSON.stringify(path in FILES));
        case 'file.read': return path in FILES ? okReply(JSON.stringify(FILES[path])) : errReply('NotFound', path);
        case 'file.info': return path in FILES ? okReply(JSON.stringify({ type: 'file', size: enc.encode(FILES[path]).length, modified: 0 })) : errReply('NotFound', path);
        case 'file.readAt': {
            if (!(path in FILES)) return errReply('NotFound', path);
            const all = enc.encode(FILES[path]);
            return okReply(all.subarray(Math.min(req.offset, all.length), Math.min(req.offset + req.length, all.length)));
        }
        case 'module.resolve': return okReply(JSON.stringify(req.moduleId === 'm' ? { moduleId: 'm', version: null, sourceId: 'module:m', source: MODULE } : null));
        default: return errReply('Unsupported', `no ${req.op}`);
    }
}

/** The well-behaved completion of an asynchronous request: [ok, payload]. */
function goodCompletion(request) {
    if (request.kind === 'external') return [true, JSON.stringify({ echo: request.args })];
    if (request.kind === 'http') return [true, JSON.stringify({ status: 200, body: `${request.method} ${request.url}`, headers: [['X', '1']] })];
    return [true, 'continue'];
}

/** Garbage the engine must survive: bad framing, bad JSON, bad UTF-8. */
const GARBAGE = [new Uint8Array(0), new Uint8Array([7]), new Uint8Array([0, 0xff, 0xfe]), okReply('{"type":"socket"}'), okReply('not json'), okReply(deep(12000)), new Uint8Array([1, 0xc3]), okReply('"\\ud800"')];
const BAD_PAYLOADS = ['', 'null', '{', '[]', '{"status":"x"}', '\u0000', deep(10001), 'step_into', 'quit', '1e999', '"x"'];

// ---- the fuzzer ------------------------------------------------------------------------------

class Failure extends Error {}

/** The rounds of the re-run that tells allocator fragmentation (memory grows once, then stays
 *  flat) from memory that keeps growing. */
const RERUN_ROUNDS = 8;

/** The rounds after round 1 that end with more linear memory than the round before. */
const growthAfterRound1 = memory => memory.flatMap((m, i) => (i >= 2 && m > memory[i - 1] ? [i] : []));

/**
 * One seed: the rounds, their identity, the exact live-heap check and every other check (the
 * header), then the page check — memory that grows after round 1 gets a re-run with
 * `RERUN_ROUNDS` rounds, and fails if it grows in more than one round after round 1 (without
 * `pt_heap_live` it fails at once: no re-run). The result's `rerun` describes the run that
 * decided (null when memory did not grow after round 1).
 */
export async function fuzz(module, { seed, steps = 1500, rounds = 3, leak = 0 } = {}) {
    const result = await fuzzRounds(module, { seed, steps, rounds, leak });
    const grew = growthAfterRound1(result.memory);
    if (grew.length === 0) return { ...result, rerun: null };
    // without the live bytes the growth may be a leak: no re-run excuses it
    if (!result.live) throw new Failure(`seed ${seed}: linear memory grows across identical rounds: ${result.memory.join(' → ')} bytes, grows in round ${grew.join(', ')} (without pt_heap_live a leak cannot be told from allocator fragmentation, so no re-run excuses it)`);
    let decisive = result;
    if (grew.length === 1 && rounds < RERUN_ROUNDS) {
        try {
            decisive = await fuzzRounds(module, { seed, steps, rounds: RERUN_ROUNDS, leak });
        } catch (e) {
            if (!(e instanceof Failure)) throw e;
            const [head, ...rest] = e.message.split('\n');
            throw new Failure([`${head} (in the ${RERUN_ROUNDS}-round re-run, after memory grew in round ${grew[0]}: ${result.memory.join(' → ')} bytes)`, ...rest].join('\n'));
        }
        const same = decisive.memory.slice(0, rounds).join() === result.memory.join();
        if (!same) throw new Failure(`seed ${seed}: the ${RERUN_ROUNDS}-round re-run does not repeat the first ${rounds} rounds' memory: ${result.memory.join(' → ')}, then ${decisive.memory.join(' → ')} bytes`);
    }
    const again = growthAfterRound1(decisive.memory);
    if (again.length > 1) {
        const runs = decisive === result ? '' : `${result.memory.join(' → ')} bytes, so ${RERUN_ROUNDS} rounds: `;
        throw new Failure(`seed ${seed}: linear memory keeps growing across identical rounds: ${runs}${decisive.memory.join(' → ')} bytes, grows in rounds ${again.join(', ')} after round 1`);
    }
    return { ...result, rerun: { rounds: decisive.memory.length, memory: decisive.memory, live: decisive.live, grew: again } };
}

async function fuzzRounds(module, { seed, steps, rounds, leak }) {
    const log = [];
    const fail = message => { throw new Failure(`seed ${seed}: ${message}\nlast actions:\n  ${log.slice(-25).join('\n  ')}`); };
    const check = (cond, message) => { if (!cond) fail(message); };
    const references = new Map(); // script key → [outcome text, output] of its first deterministic run
    const stats = {};
    const count = what => { stats[what] = (stats[what] ?? 0) + 1; };
    let ex = null;
    let hostNow = 0;
    const st = { reply: null, runs: new Map(), freed: [], creating: null, inImport: 0 };
    let r = rng(seed); // the actions
    let hostRandom = null; // the `random` import's own generator: a script's RANDOM() shifts no action

    // The round's trace: export calls with their codes, imports with their answers. Run handles
    // appear as ordinals of the round (the engine numbers handles per instance, so their values
    // differ between rounds), addresses not at all.
    let round = 0, stepNo = 0;
    let trace = null, first = null; // this round's events (null: not recording); round 0's
    let ordinals = new Map(); // run handle → its ordinal in this round
    const learn = h => { if (h > 0 && !ordinals.has(h)) ordinals.set(h, ordinals.size); };
    const H = h => (ordinals.has(h) ? `#${ordinals.get(h)}` : String(h));
    const note = event => {
        if (!trace) return;
        const j = trace.length;
        if (first && first[j] !== event) {
            const where = stepNo < steps ? `step ${stepNo}` : 'the final drain';
            fail(`round ${round} is not a replay of round 0, so the memory check would compare different work: event ${j} (${where}) is ${JSON.stringify(event)}, round 0 had ${first[j] === undefined ? 'no more events' : JSON.stringify(first[j])} (after ${JSON.stringify(trace.slice(-3))})`);
        }
        trace.push(event);
    };

    const view = (p, n) => new Uint8Array(ex.memory.buffer, p >>> 0, n >>> 0);
    const text = (p, n) => dec.decode(view(p, n));
    const result = len => text(ex.pt_result_ptr(), len);
    /** Export arguments as the trace shows them: h = run handle (an ordinal), p = address (left out). */
    const ARGS = { pt_free: 'pn', pt_run_new: 'pnpn', pt_validate: 'pnpn', pt_run_breakpoints: 'hpn', pt_host_complete: 'hnnpn', pt_run_poll: 'h', pt_run_abort: 'h', pt_run_free: 'h', pt_run_outcome: 'h' };
    const call = (name, ...args) => {
        let ret;
        try {
            ret = ex[name](...args);
        } catch (e) {
            if (e instanceof Failure) throw e; // a check failed inside an import
            fail(`${name}(${args.join(', ')}) trapped: ${e && e.message}`);
        }
        if (name === 'pt_run_new') learn(ret);
        if (trace) {
            const kinds = ARGS[name] ?? '';
            note(`${name}(${args.map((a, i) => (kinds[i] === 'p' ? '*' : kinds[i] === 'h' ? H(a) : a)).join(', ')}) -> ${name === 'pt_alloc' ? (ret === 0 ? 0 : '*') : name === 'pt_run_new' ? H(ret) : ret}`);
        }
        return ret;
    };
    const put = bytes => {
        const p = call('pt_alloc', bytes.length);
        check(p !== 0, `pt_alloc(${bytes.length}) failed`);
        view(p, bytes.length).set(bytes);
        return [p, bytes.length];
    };
    const withBytes = (list, fn) => {
        const bufs = list.map(b => put(typeof b === 'string' ? enc.encode(b) : b));
        const out = fn(...bufs.flat());
        for (const [p, n] of bufs) call('pt_free', p, n);
        return out;
    };
    const runOf = h => st.runs.get(h);
    /** Forget a freed run (its handle stays in `st.freed` for the stale-handle checks). */
    const freed = run => {
        run.state = 'freed';
        st.runs.delete(run.h);
        st.freed.push(run);
        if (st.freed.length > 64) st.freed.shift();
    };
    const REENTER = 0.15;
    /** An import made while pt_run_new is creating run `h` (module resolution). */
    const creating = h => {
        if (st.creating && h > 0) {
            st.creating.h = h;
            learn(h);
        }
        return st.creating;
    };

    /** An export called from inside an import of run `self` (busy), with the code ABI.md gives. */
    function reenter(self) {
        const others = [...st.runs.values()].filter(x => x.state === 'live' && x !== self);
        const kind = r.pick(['abort', 'free', 'pollSelf', 'pollOther', 'outcome', 'complete', 'breakpoints', 'version', 'validate', 'alloc']);
        log.push(`  reenter ${kind} from run ${self ? self.h : '-'}`);
        note(`reenter ${kind} from ${self ? H(self.h) : '-'}`);
        count(`reenter ${kind}`);
        if (!self) return;
        switch (kind) {
            case 'abort': check(call('pt_run_abort', self.h) === 1, 're-entrant abort'); self.aborted = true; break;
            case 'free': check(call('pt_run_free', self.h) === 1, 're-entrant free'); self.freeRequested = true; break;
            case 'pollSelf': check(call('pt_run_poll', self.h) === -5, 're-entrant poll of the run itself is busy'); break;
            case 'pollOther': {
                if (!others.length) break;
                const other = r.pick(others);
                other.nested = true; // polled on top of this run's poll: its stack budget too applies
                poll(other);
                break;
            }
            case 'outcome': check(call('pt_run_outcome', self.h) === -6, 're-entrant outcome is "not finished"'); break;
            case 'complete': {
                const req = [...self.pending.keys()][0];
                if (req !== undefined) complete(self, req, true);
                break;
            }
            case 'breakpoints': {
                const code = withBytes(['{"breakpoints":[1]}'], (p, n) => call('pt_run_breakpoints', self.h, p, n));
                check(code === -5, `re-entrant breakpoints are busy, got ${code}`);
                break;
            }
            case 'version': check(call('pt_version') > 0, 'version'); break;
            case 'validate': check(withBytes(['x = (', ''], (a, b, c, d) => call('pt_validate', a, b, c, d)) > 0, 'validate'); break;
            case 'alloc': { const p = call('pt_alloc', 33); call('pt_free', p, 33); break; }
        }
    }

    const imports = {
        pt_host: {
            now_ms: () => { note(`now_ms -> ${hostNow}`); return hostNow; },
            wall_ms: () => { note(`wall_ms -> ${hostNow}`); return 1760000000000 + hostNow; },
            tz_offset_min: ms => { note(`tz_offset_min(${ms})`); return 540; },
            random: () => { const x = hostRandom.next(); note(`random -> ${x}`); return x; },
            out: (h, p, n) => {
                const run = runOf(h) ?? creating(h);
                check(run, `out for unknown handle ${h}`);
                const line = text(p, n);
                note(`out ${H(h)} ${n} ${JSON.stringify(line.slice(0, 60))}`);
                run.out.push(line);
                if (run.chaos && st.inImport === 0 && r.chance(REENTER)) { st.inImport++; reenter(run); st.inImport--; }
            },
            err: (h, p, n) => {
                const run = runOf(h) ?? creating(h);
                check(run, `err for unknown handle ${h}`);
                const line = text(p, n);
                note(`err ${H(h)} ${n} ${JSON.stringify(line.slice(0, 60))}`);
                run.out.push(`ERR ${line}`);
            },
            call: (h, p, n) => {
                const run = runOf(h) ?? creating(h);
                check(run, `call for unknown handle ${h}`);
                let req;
                try {
                    req = JSON.parse(text(p, n));
                } catch {
                    fail(`call request is not JSON: ${text(p, n)}`);
                }
                note(`call ${H(h)} ${n} ${text(p, n).slice(0, 100)}`);
                count(`call ${req.op}`);
                if (run.chaos && st.inImport === 0 && r.chance(REENTER)) { st.inImport++; reenter(run); st.inImport--; }
                if (run.chaos && r.chance(0.15)) {
                    if (r.chance(0.2)) { note('call -> -1'); return -1; }
                    st.reply = r.pick(GARBAGE);
                    note(`call -> garbage ${GARBAGE.indexOf(st.reply)}`);
                } else {
                    st.reply = goodCall(req);
                    note(`call -> ${st.reply.length}`);
                }
                return st.reply.length;
            },
            reply: dst => { note(`reply ${st.reply.length}`); view(dst, st.reply.length).set(st.reply); st.reply = null; },
            request: (h, req, p, n) => {
                const run = runOf(h) ?? creating(h);
                check(run, `request for unknown handle ${h}`);
                let request;
                try {
                    request = JSON.parse(text(p, n));
                } catch {
                    fail(`request is not JSON: ${text(p, n)}`);
                }
                note(`request ${H(h)}/${req} ${request.kind} ${n}`);
                check(['external', 'http', 'debug'].includes(request.kind), `request kind ${request.kind}`);
                check(!run.pending.has(req) && req !== 0, `request id ${req} reused while pending`);
                if (run.chaos && r.chance(0.08)) { note('request -> 0'); return 0; } // refused: the engine fails it at once
                run.pending.set(req, request);
                if (run.chaos && st.inImport === 0 && r.chance(REENTER)) { st.inImport++; reenter(run); st.inImport--; }
                if (r.chance(0.1)) complete(run, req, true); // answered synchronously, inside the import
                note('request -> 1');
                return 1;
            },
            panic: (p, n) => fail(`panic: ${text(p, n)}`),
        },
    };

    function poll(run) {
        const code = call('pt_run_poll', run.h);
        log.push(`poll ${run.h} -> ${code}`);
        run.polls++;
        if (run.freeRequested) { // freed during its own poll: gone as soon as the poll returned
            check(call('pt_run_poll', run.h) === -4, 'a run freed during its poll is unknown afterwards');
            freed(run);
            return code;
        }
        if (code === 0 || code === -2) {
            const n = call('pt_run_outcome', run.h);
            check(n > 0, `outcome of a finished run: ${n}`);
            const outcomeText = result(n);
            let o;
            try {
                o = JSON.parse(outcomeText);
            } catch {
                fail(`outcome is not JSON: ${outcomeText.slice(0, 200)}`);
            }
            if (o.ok) check('result' in o && (run.debug ? 'echo' in o : 'returnValue' in o && typeof o.hasExplicitReturn === 'boolean'), `ok outcome shape ${outcomeText.slice(0, 200)}`);
            else check(['syntax', 'runtime', 'aborted', 'debugQuit'].includes(o.error?.kind) && typeof o.error.message === 'string', `error outcome shape ${outcomeText.slice(0, 200)}`);
            if (o.ok === false && o.error.kind === 'runtime') check(typeof o.error.positioned === 'string', 'runtime errors carry `positioned`');
            // lines and columns count from 1 (ABI revision 2); a positionless runtime error has null
            const position = e => (e.line === null && e.column === null) || (Number.isInteger(e.line) && e.line >= 1 && Number.isInteger(e.column) && e.column >= 1);
            if (o.ok === false && ['syntax', 'runtime'].includes(o.error.kind)) check(position(o.error), `error position from 1: ${outcomeText.slice(0, 200)}`);
            // a failure the `on error` handler followed: how it ended, its value, its error (failed only)
            if (o.ok === false && 'handler' in o) {
                const h = o.handler;
                check(o.error.kind === 'runtime' && ['returned', 'failed', 'stopped'].includes(h?.kind) && 'value' in h, `handler shape ${outcomeText.slice(0, 200)}`);
                check((h.kind === 'failed') === ('error' in h) && (h.kind !== 'failed' || (typeof h.error.positioned === 'string' && position(h.error))), `handler error ${outcomeText.slice(0, 200)}`);
                check(h.kind === 'returned' || JSON.stringify(h.value) === '{}', `a handler that failed or was stopped returns {}: ${outcomeText.slice(0, 200)}`);
                count(`handler ${h.kind}`);
            }
            check((code === -2) === (o.ok === false && o.error.kind === 'aborted'), `code ${code} vs outcome ${outcomeText.slice(0, 120)}`);
            check(call('pt_run_poll', run.h) === code, 'a finished run keeps its code');
            check(result(call('pt_run_outcome', run.h)) === outcomeText, 'a finished run keeps its outcome');
            run.state = 'finished';
            count(o.ok ? 'finished ok' : `finished ${o.error.kind}`);
            run.code = code;
            run.outcome = outcomeText;
            if (!run.chaos && !run.aborted && !(run.stack && run.nested)) {
                const ref = references.get(run.key);
                const mine = [outcomeText, run.out.join('\n')];
                if (!ref) references.set(run.key, mine);
                else check(ref[0] === mine[0] && ref[1] === mine[1], `run of ${run.key} differs from its first run:\n${ref.join('\n')}\n---\n${mine.join('\n')}`);
            }
            return code;
        }
        check(code === -1 || code === -3 || code > 0, `poll code ${code}`);
        if (code === -1) check(run.pending.size > 0, `waiting for the host with nothing pending (run ${run.h}, ${run.key})`);
        if (code > 0) run.sleepMs = code;
        return code;
    }

    function complete(run, req, good) {
        const request = run.pending.get(req);
        let ok = true, payload = '';
        if (request && good) [ok, payload] = goodCompletion(request);
        else {
            ok = r.chance(0.7);
            payload = r.pick(BAD_PAYLOADS);
        }
        if (request?.kind === 'debug' && good) payload = run.chaos ? r.pick(['continue', 'step_into', 'step_over', 'step_out', 'quit', 'bogus']) : 'continue';
        const code = withBytes([payload], (p, n) => call('pt_host_complete', run.h, req, ok ? 1 : 0, p, n));
        log.push(`complete ${run.h}/${req} ${ok} ${JSON.stringify(payload).slice(0, 40)} -> ${code}`);
        count(`complete -> ${code}`);
        if (run.state === 'freed') check(code === -4, `completion for a freed run: ${code}`);
        else if (!request) check(code === 0, `completion of an unknown request: ${code}`);
        else if (run.state === 'live' && !run.aborted) check(code === 1, `completion of a pending request: ${code}`);
        else check(code === 0 || code === 1, `completion after abort/finish: ${code}`);
        if (request) run.pending.delete(req);
        if (code === 1 && request?.kind === 'debug' && payload === 'quit') run.quit = true;
    }

    function newRun(chaos) {
        const script = r.pick(SCRIPTS);
        const bad = chaos && r.chance(0.1);
        const cfg = { ...script.cfg };
        if (chaos && r.chance(0.5)) cfg.clock = 'host'; // the fuzzer's own clock: SLEEP waits (codes > 0)
        if (chaos && r.chance(0.3)) cfg.pollBudget = 1 + r.int(8); // many budget yields (-3)
        const cfgText = bad ? r.pick(BAD_CFGS) : JSON.stringify(cfg);
        const run = { h: 0, key: script.key, chaos, debug: !!script.cfg.debug, stack: !!script.stack, nested: false, state: 'live', pending: new Map(), out: [], polls: 0, aborted: false, freeRequested: false };
        st.creating = run;
        const h = withBytes([script.src, cfgText], (a, b, c, d) => call('pt_run_new', a, b, c, d));
        st.creating = null;
        log.push(`new ${script.key}${chaos ? ' (chaos)' : ''}${bad ? ` bad cfg ${cfgText.slice(0, 30)}` : ''} -> ${h}`);
        if (bad) {
            check(h === 0 && call('pt_result_len') > 0, `a bad cfg is refused with a message (${cfgText.slice(0, 40)})`);
            return null;
        }
        check(h > 0 && !st.runs.has(h) && (run.h === 0 || run.h === h), `pt_run_new -> ${h}`);
        run.h = h;
        st.runs.set(h, run);
        if (run.freeRequested) { // freed from an import of pt_run_new: gone once it returned
            check(call('pt_run_poll', h) === -4, 'a run freed while being created is unknown afterwards');
            freed(run);
            return null;
        }
        return run;
    }

    /** Drive every live run to its end, answering everything well. */
    function finishAll() {
        for (const run of [...st.runs.values()]) {
            for (let i = 0; run.state === 'live'; i++) {
                check(i < 200000, `run ${run.h} (${run.key}) does not finish`);
                for (const req of [...run.pending.keys()]) complete(run, req, true);
                const code = poll(run);
                if (code > 0) hostNow += code;
            }
            if (run.state === 'finished') {
                check(call('pt_run_free', run.h) === 1, 'free');
                freed(run);
            }
            for (const name of ['pt_run_poll', 'pt_run_abort', 'pt_run_free', 'pt_run_outcome']) check(call(name, run.h) === -4, `${name} of a freed handle`);
            check(withBytes(['1'], (p, n) => call('pt_host_complete', run.h, 1, 1, p, n)) === -4, 'completion of a freed handle');
        }
        check(st.runs.size === 0, 'every run freed');
    }

    /** A run freed in an earlier round: its handle stays unknown, whatever ran since. */
    function staleChecks(run) {
        for (const name of ['pt_run_poll', 'pt_run_abort', 'pt_run_free', 'pt_run_outcome']) check(call(name, run.h) === -4, `${name} of a handle freed in an earlier round`);
        check(withBytes(['1'], (p, n) => call('pt_host_complete', run.h, 1, 1, p, n)) === -4, 'completion for a handle freed in an earlier round');
        const code = withBytes(['{"breakpoints":[2,3]}'], (p, n) => call('pt_run_breakpoints', run.h, p, n));
        check(code === -4, `breakpoints of a handle freed in an earlier round -> ${code}`);
        count('stale handle checks');
    }

    function step() {
        const live = [...st.runs.values()].filter(x => x.state === 'live');
        const any = [...st.runs.values(), ...st.freed.slice(-8)];
        const roll = r.next();
        if (roll < 0.12 || live.length === 0) {
            if (live.length < 12) newRun(r.chance(0.5));
            else if (r.chance(0.5)) { // make room: free a finished run
                const done = [...st.runs.values()].find(x => x.state === 'finished');
                if (done) { check(call('pt_run_free', done.h) === 1, 'free'); freed(done); }
            }
        } else if (roll < 0.55) {
            const run = r.pick(live);
            const code = poll(run);
            if (code > 0) hostNow += r.chance(0.5) ? code : r.int(code + 1);
        } else if (roll < 0.72) {
            const run = r.chance(0.9) || st.freed.length === 0 ? r.pick(live) : r.pick(st.freed); // late completions too
            const reqs = [...run.pending.keys()];
            if (reqs.length) complete(run, r.pick(reqs), !run.chaos || r.chance(0.6));
            else if (run.chaos || run.state === 'freed') complete(run, r.int(5) + 1, false); // never issued
        } else if (roll < 0.78) {
            const run = r.pick(live);
            if (run.chaos) {
                check(call('pt_run_abort', run.h) === 1, 'abort');
                run.aborted = true;
                log.push(`abort ${run.h}`);
            }
        } else if (roll < 0.83) {
            const run = r.pick(any);
            if (run.chaos || run.state !== 'live') {
                const code = call('pt_run_free', run.h);
                check(code === (run.state === 'freed' ? -4 : 1), `free -> ${code}`);
                log.push(`free ${run.h} -> ${code}`);
                if (run.state !== 'freed') freed(run);
            }
        } else if (roll < 0.88) {
            const run = r.pick(any);
            const json = r.pick(['{"breakpoints":[2,3]}', '{"breakpoints":[],"sourceBreakpoints":{"module:m":[1]}}', '[]', '{"breakpoints":[0]}', '{']);
            const code = withBytes([json], (p, n) => call('pt_run_breakpoints', run.h, p, n));
            const malformed = json === '[]' || json === '{' || json === '{"breakpoints":[0]}';
            const want = malformed ? -8 : run.state === 'freed' ? -4 : run.state === 'live' && run.debug ? 1 : -7;
            check(code === want, `breakpoints ${json} on a ${run.state}${run.debug ? ' debug' : ''} run -> ${code}, want ${want}`);
        } else if (roll < 0.92) {
            const n = call('pt_run_outcome', r.pick(any.length ? any : [{ h: 0x7fffffff }]).h);
            check(n > 0 || n === -6 || n === -4, `outcome -> ${n}`);
        } else if (roll < 0.95) {
            const src = r.chance(0.2) ? new Uint8Array([0x78, 0xff, 0x3d]) : r.pick(SCRIPTS).src;
            const cfg = r.pick(['', '{"lint":false}', '{"hidden":3}', '{"externals":["GET_X"],"sourceId":"main.tee"}']);
            const n = withBytes([src, cfg], (a, b, c, d) => call('pt_validate', a, b, c, d));
            if (n >= 0) JSON.parse(result(n));
            else check(n === -8 && call('pt_result_len') > 0, `validate -> ${n}`);
        } else if (roll < 0.97) {
            const h = r.pick([0, 0xffffffff, 0x7fffffff, 3_000_000_000]);
            for (const name of ['pt_run_poll', 'pt_run_abort', 'pt_run_free', 'pt_run_outcome']) check(call(name, h) === -4, `${name}(${h})`);
        } else {
            const sizes = [0, 1, 17, 4096, 65536 + r.int(4096)];
            const bufs = sizes.map(n => [call('pt_alloc', n), n]);
            for (const [p, n] of r.chance(0.5) ? bufs.reverse() : bufs) call('pt_free', p, n);
        }
    }

    const instance = await WebAssembly.instantiate(module, imports);
    ex = instance.exports;
    // the allocator's live bytes: a diagnostic export (ABI.md) that a build predating it lacks
    const heapLive = typeof ex.pt_heap_live === 'function' ? () => ex.pt_heap_live() >>> 0 : null;
    const memory = [];
    const live = heapLive ? [] : null;
    for (round = 0; round < rounds; round++) {
        // the same starting conditions every round: earlier rounds' handles are checked here, in a
        // fixed order and outside the trace, and do not enter this round's picks
        for (const run of st.freed) staleChecks(run);
        st.freed = [];
        if (leak > 0) check(call('pt_alloc', leak) !== 0, `pt_alloc(${leak}) failed`); // never freed (--leak)
        r = rng(seed); // every round repeats the same sequence
        hostRandom = rng(seed ^ 0x5bd1e995);
        hostNow = 0;
        ordinals = new Map();
        trace = [];
        for (stepNo = 0; stepNo < steps; stepNo++) step();
        finishAll();
        note(`end of round: ${r.draws()} draws, ${hostRandom.draws()} random`);
        if (first) check(trace.length === first.length, `round ${round} is not a replay of round 0: ${trace.length} events, round 0 had ${first.length}`);
        else first = trace;
        trace = null;
        memory.push(ex.memory.buffer.byteLength);
        if (live) live.push(heapLive());
    }
    // the exact check: every round after round 1 ends with round 1's live bytes (the page check
    // is fuzz()'s, after this)
    for (let i = 2; live && i < live.length; i++) {
        check(live[i] === live[1], `the live heap differs across identical rounds (a leak): ${live.join(' → ')} bytes at the round ends`);
    }
    // deliberate traps, each in an instance of its own: they end that instance only
    for (const [what, provoke] of [
        ['stack overflow', x => {
            // both guards off (the call depth and the stack budget), so V8's stack overflows; a run
            // that ends instead (a guard still on) fails the trap check below rather than looping
            const src = 'function f(n) do\n    return f(n + 1) + 1\nend\nf(0)';
            const h = trapRunNew(x, src, '{"maxCallDepth":1000000,"stackBudget":0}');
            for (let i = 0; i < 1000 && x.pt_run_poll(h) !== 0; i++);
        }],
        ['double free', x => { const p = x.pt_alloc(64); x.pt_free(p, 64); x.pt_free(p, 64); }],
    ]) {
        const victim = (await WebAssembly.instantiate(module, quietImports())).exports;
        let trapped = null;
        try {
            provoke(victim);
        } catch (e) {
            trapped = e;
        }
        check(trapped instanceof WebAssembly.RuntimeError || trapped instanceof RangeError, `${what}: expected a trap, got ${trapped}`);
    }
    const fresh = (await WebAssembly.instantiate(module, quietImports())).exports;
    check(fresh.pt_version() > 0, 'a fresh instance after the traps');
    check(ex.pt_version() > 0, 'the fuzzed instance after the traps');
    return { memory, live, references: references.size, stats, events: first ? first.length : 0, fingerprint: fingerprint(first ?? []) };
}

function quietImports() {
    return { pt_host: { now_ms: () => 0, wall_ms: () => 0, tz_offset_min: () => 0, random: () => 0.5, out() {}, err() {}, call: () => -1, reply() {}, request: () => 0, panic() {} } };
}

function trapRunNew(ex, src, cfg) {
    const put = s => { const b = enc.encode(s); const p = ex.pt_alloc(b.length); new Uint8Array(ex.memory.buffer, p, b.length).set(b); return [p, b.length]; };
    const [sp, sn] = put(src);
    const [cp, cn] = put(cfg);
    return ex.pt_run_new(sp, sn, cp, cn);
}

/** `seeds` consecutive seeds from `seed`; null when all pass, else the first failure's text. */
export async function fuzzSeeds(module, { seed = 1, seeds = 3, steps, rounds } = {}) {
    for (let s = seed; s < seed + seeds; s++) {
        try {
            await fuzz(module, { seed: s, steps, rounds });
        } catch (e) {
            if (e instanceof Failure) return e.message;
            throw e;
        }
    }
    return null;
}

if (import.meta.url === `file://${process.argv[1]}`) {
    const args = process.argv.slice(2);
    const opt = (name, dflt) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : dflt; };
    const wasm = path.resolve(opt('--wasm', path.join(ROOT, 'dist/wasm/propertee.wasm')));
    const module = await WebAssembly.compile(fs.readFileSync(wasm));
    const seed = Number(opt('--seed', String(Date.now() % 100000)));
    const seeds = Number(opt('--seeds', '10'));
    const steps = Number(opt('--steps', '1500'));
    const rounds = Number(opt('--rounds', '3'));
    const leak = Number(opt('--leak', '0'));
    const exact = WebAssembly.Module.exports(module).some(e => e.name === 'pt_heap_live');
    if (!exact) console.log(`note  ${wasm} has no pt_heap_live export (a build from before it): the exact live-heap check is skipped, memory is checked by pages only, and any growth after round 1 fails (without the live bytes a leak cannot be told from allocator fragmentation)`);
    const compared = rounds >= 3; // both memory checks compare the rounds after round 1 with round 1
    if (!compared) console.log(`note  --rounds ${rounds}: memory is not checked (the checks compare the rounds after round 1 with round 1, so they need 3 rounds or more)`);
    const t0 = performance.now();
    let failed = 0, reruns = 0;
    for (let s = seed; s < seed + seeds; s++) {
        try {
            const { memory, live, references, stats, events, fingerprint, rerun } = await fuzz(module, { seed: s, steps, rounds, leak });
            const heap = (live ? `live heap ${live.join(' → ')} bytes` : 'live heap not checked (no pt_heap_live)') + (compared ? '' : ', not compared (fewer than 3 rounds)');
            let pages = '';
            if (rerun) {
                reruns += rerun.rounds > rounds ? 1 : 0;
                const runs = rerun.rounds > rounds ? `, so ${rerun.rounds} rounds: ${rerun.memory.join(' → ')} bytes` : '';
                pages = `; memory grew after round 1${runs}, in round ${rerun.grew.join(', ')} only, then flat (allocator fragmentation, live heap exact)`;
            }
            console.log(`ok    seed ${s}: ${steps} steps x ${rounds} identical rounds (${events} events, ${fingerprint}), memory ${memory.join(' → ')} bytes, ${heap}${pages}, ${references} deterministic scripts compared`);
            if (args.includes('--stats')) console.log(`      ${Object.entries(stats).sort().map(([k, v]) => `${k}: ${v}`).join(', ')}`);
        } catch (e) {
            failed++;
            console.log(`FAIL  ${e instanceof Failure ? e.message : e.stack}`);
        }
    }
    const checks = `${compared ? '' : ', memory not checked (fewer than 3 rounds)'}${exact ? '' : ', page check only (no pt_heap_live)'}${reruns ? `, ${reruns} re-run with ${RERUN_ROUNDS} rounds` : ''}`;
    console.log(`${seeds - failed}/${seeds} seeds passed (${Math.round(performance.now() - t0)} ms${checks}); replay one with --seed N --seeds 1`);
    process.exitCode = failed ? 1 : 0;
}
