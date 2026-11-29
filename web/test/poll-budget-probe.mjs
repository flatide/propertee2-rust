#!/usr/bin/env node
// Picks the default poll budget (crates/propertee-wasm/src/config.rs DEFAULT_POLL_BUDGET): how
// long does one pt_run_poll take for N interpreter steps (statements and loop iterations)? The
// goal is ~5–10 ms per poll (the page stays responsive and Stop lands within a frame or two)
// without paying the event-loop hop too often. Times every pt_run_poll through the glue's
// instantiate seam.
//
// 1. the cost of a step on fixture-like code: every fixture that needs no `multi`, its steps
//    counted with pollBudget 1 (one step per poll), then timed in one poll (pollBudget 0);
// 2. workloads under several budgets: ms per poll that used up its budget (median / p95);
// 3. Stop latency with the default budget: abort mid-loop and during SLEEP(600000).
//
//   node web/test/poll-budget-probe.mjs [--wasm dist/wasm/propertee.wasm] [--budgets 1000,5000,…]

import { load } from '../propertee.js';
import { STAGE2_MULTI } from './stage2.mjs';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const args = process.argv.slice(2);
const opt = (name, dflt) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : dflt;
};
const wasm = path.resolve(opt('--wasm', path.join(ROOT, 'dist/wasm/propertee.wasm')));
const budgets = opt('--budgets', '1000,5000,10000,20000,30000,50000').split(',').map(Number);
const FIXTURES = path.join(ROOT, 'crates/propertee-core/tests/fixtures');
const VIRTUAL = { type: 'virtual', wallBaseMs: 1760000000000, offsetMinutes: 540 };

const WORKLOADS = {
    'tight loop': 'i = 0\nloop i < 300000 infinite do\n    i = i + 1\nend',
    'calls + strings': 'function f(n) do\n    return TO_STRING(n) + "x"\nend\ns = ""\ni = 0\nloop i < 40000 infinite do\n    s = f(i)\n    i = i + 1\nend',
    'objects + arrays': 'o = {"n": 0, "list": [0, 0, 0]}\ni = 0\nloop i < 60000 infinite do\n    o.n = o.n + i % 7\n    o.list.2 = LEN(KEYS(o)) + i\n    i = i + 1\nend',
    'branches + math': 'function score(x) do\n    if x % 3 == 0 then\n        return x / 3\n    elseif x % 5 == 0 then\n        return MAX(x, 7) - 2\n    end\n    return ABS(x - 50) * 1.5\nend\nt = 0\nloop i in [1..60000] infinite do\n    t = t + score(i)\nend',
    'growing array (quadratic)': 'a = []\ni = 0\nloop i < 5000 infinite do\n    a = PUSH(a, {"k": i, "v": [i, i * 2]})\n    i = i + 1\nend\nb = SORT_BY(a, "k")',
};

const percentile = (xs, p) => xs.slice().sort((a, b) => a - b)[Math.min(xs.length - 1, Math.floor(p * xs.length))];
const quiet = { out: () => {}, err: () => {} };

/** The glue over an instantiate seam that times every pt_run_poll into `log`. */
async function timedEngine(module) {
    const state = { log: [] };
    state.pt = await load(module, {
        instantiate: async (m, imports) => {
            const ex = (await WebAssembly.instantiate(m, imports)).exports;
            return {
                exports: {
                    ...ex,
                    pt_run_poll: h => {
                        const t = performance.now();
                        const code = ex.pt_run_poll(h);
                        state.log.push([performance.now() - t, code]);
                        return code;
                    },
                },
            };
        },
    });
    return state;
}

/** Part 1: steps and ns per step of every fixture that runs without multi (virtual clock). */
async function stepCosts(engine, report = true) {
    const names = fs.readdirSync(FIXTURES).filter(f => f.endsWith('.tee')).map(f => f.slice(0, -4))
        .filter(n => !STAGE2_MULTI.includes(n)).sort();
    const rows = [];
    for (const name of names) {
        const source = fs.readFileSync(path.join(FIXTURES, `${name}.tee`), 'utf8');
        const cfg = { clock: VIRTUAL, props: { testDir: fs.mkdtempSync(path.join(os.tmpdir(), 'propertee-pb-')) } };
        engine.log = [];
        await engine.pt.createRun(source, { ...cfg, pollBudget: 1 }, quiet).done;
        const steps = engine.log.filter(([, code]) => code === -3).length;
        let best = Infinity;
        for (let round = 0; round < 5; round++) {
            engine.log = [];
            await engine.pt.createRun(source, { ...cfg, pollBudget: 0 }, quiet).done;
            best = Math.min(best, engine.log.reduce((s, [ms]) => s + ms, 0));
        }
        fs.rmSync(cfg.props.testDir, { recursive: true, force: true });
        if (steps >= 20) rows.push({ name, steps, ms: best, ns: (best * 1e6) / steps });
    }
    const ns = rows.map(r => r.ns);
    if (!report) return null;
    console.log(`1. fixtures without multi (>= 20 steps): ${rows.length}; ns per step median ${percentile(ns, 0.5).toFixed(0)}, p90 ${percentile(ns, 0.9).toFixed(0)}, max ${Math.max(...ns).toFixed(0)}`);
    for (const r of rows.sort((a, b) => b.ns - a.ns).slice(0, 8)) {
        console.log(`   ${r.name.padEnd(32)} ${String(r.steps).padStart(6)} steps ${r.ms.toFixed(2).padStart(7)} ms ${r.ns.toFixed(0).padStart(6)} ns/step`);
    }
    return { median: percentile(ns, 0.5), p90: percentile(ns, 0.9) };
}

/** Part 2: ms per budget-limited poll under each budget. */
async function workloads(engine) {
    console.log('2. ms per pt_run_poll that used up its budget (-3), median / p95; polls, total');
    for (const [name, source] of Object.entries(WORKLOADS)) {
        const row = [];
        for (const budget of budgets) {
            engine.log = [];
            const t0 = performance.now();
            const outcome = await engine.pt.createRun(source, { pollBudget: budget, loopLimit: 0 }, quiet).done;
            const total = performance.now() - t0;
            const sliced = engine.log.filter(([, code]) => code === -3).map(([ms]) => ms);
            row.push(`${budget}: ${sliced.length ? `${percentile(sliced, 0.5).toFixed(1)}/${percentile(sliced, 0.95).toFixed(1)}` : '-'} (${engine.log.length}, ${total.toFixed(0)} ms${outcome.ok ? '' : ` ${outcome.error.kind}`})`);
        }
        console.log(`   ${name.padEnd(26)} ${row.join('  ')}`);
    }
}

/** Part 3: how long Stop takes with the default budget. */
async function stopLatency(engine) {
    for (const [what, source, wait] of [['mid-loop', 'i = 0\nloop true infinite do\n    i = i + 1\nend', 30], ['in SLEEP(600000)', 'SLEEP(600000)', 30]]) {
        const lat = [];
        for (let round = 0; round < 5; round++) {
            const run = engine.pt.createRun(source, {}, quiet);
            await new Promise(r => setTimeout(r, wait));
            const t = performance.now();
            run.abort();
            const outcome = await run.done;
            lat.push(performance.now() - t);
            if (outcome.ok || outcome.error.kind !== 'aborted') throw new Error(`${what}: ${JSON.stringify(outcome)}`);
        }
        console.log(`3. Stop ${what.padEnd(17)} aborted in ${Math.min(...lat).toFixed(2)}–${Math.max(...lat).toFixed(2)} ms (5 runs, default budget)`);
    }
}

async function main() {
    const module = await WebAssembly.compile(fs.readFileSync(wasm));
    const engine = await timedEngine(module);
    const probe = await engine.pt.createRun('PRINT(1)', {}, quiet).done;
    if (!probe.ok) {
        console.log(`interpreter missing (${probe.error.kind}: ${probe.error.message.split('\n')[1] ?? probe.error.message}) — nothing to measure`);
        return 1;
    }
    console.log(`node ${process.version} ${process.execArgv.join(' ')}`);
    await stepCosts(engine, false); // warm-up: V8 tiers hot wasm functions up across runs
    const cost = await stepCosts(engine);
    for (const ms of [5, 10]) {
        console.log(`   a ${ms} ms poll ≈ ${Math.round((ms * 1e6) / cost.median)} steps at the median cost, ${Math.round((ms * 1e6) / cost.p90)} at p90`);
    }
    await workloads(engine);
    await stopLatency(engine);
    return 0;
}

process.exitCode = await main();
