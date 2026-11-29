// A scripted stand-in for propertee.wasm that speaks the same ABI (crates/propertee-wasm/ABI.md)
// through the same `pt_host` imports, so the glue's run loop — sleeps, yields, host calls,
// requests, debugger pauses, aborts, traps — is tested without the interpreter.
//
// A "source" is a JSON array of steps:
//   ["out", text] ["err", text]           one output line
//   ["sleep", ms]                          SLEEP: poll returns the remaining ms until due
//   ["yield"]                              poll returns -3 once
//   ["spin"]                               poll returns -3 until aborted
//   ["call", requestObject]                a synchronous host call; the reply is recorded
//   ["request", requestObject]             an async request; poll returns -1 until completed
//   ["debug", snapshot]                    a debugger pause (holds: an abort does not end it)
// A string in place of requestObject / snapshot / outcomeObject is that object's JSON text as is
// (the engine's own key order and its ±1e999, which JSON.stringify cannot write).
//   ["trap", message]                      panic message, then a wasm trap
// A completion whose payload is the JSON string "trap" makes pt_host_complete trap (no message);
// pt_validate of the source `trap` traps too.
//   ["outcome", outcomeObject]             finish with this outcome
// Everything the mock saw is in `mock.log` (cfg, calls, completions, breakpoints, aborts); the
// last cfg text is `mock.cfgText`.

const enc = new TextEncoder();
const dec = new TextDecoder();

export function createMock() {
    const mock = { log: [], runs: 0 };
    mock.instantiate = async (_module, imports) => ({ exports: engine(imports.pt_host, mock) });
    return mock;
}

function engine(host, mock) {
    const memory = new WebAssembly.Memory({ initial: 4, maximum: 64 });
    let top = 8;
    let result = new Uint8Array(0);
    let resultPtr = 0;
    const runs = new Map();
    let nextHandle = 1;

    const alloc = len => {
        const p = top;
        top += Math.max(len, 1) + 7 & ~7;
        while (top > memory.buffer.byteLength) memory.grow(1);
        return p;
    };
    const bytes = (p, n) => new Uint8Array(memory.buffer, p, n);
    const read = (p, n) => dec.decode(bytes(p, n));
    const put = text => {
        const b = enc.encode(text);
        const p = alloc(b.length);
        bytes(p, b.length).set(b);
        return [p, b.length];
    };
    const setResult = text => {
        result = enc.encode(text);
        resultPtr = alloc(result.length);
        bytes(resultPtr, result.length).set(result);
        return result.length;
    };

    function step(h, run) {
        for (;;) {
            if (run.aborted && !run.held) return finish(run, { ok: false, error: { kind: 'aborted', message: 'Run aborted' } }, -2);
            const s = run.steps[run.pc];
            if (!s) return finish(run, run.final ?? { ok: true, result: {} }, 0);
            const [op, arg] = s;
            if (op === 'out' || op === 'err') {
                host[op](h, ...put(arg));
            } else if (op === 'sleep') {
                run.wakeAt ??= performance.now() + arg;
                const left = Math.ceil(run.wakeAt - performance.now());
                if (left > 0) return left;
                run.wakeAt = undefined;
            } else if (op === 'yield') {
                if (!run.yielded) {
                    run.yielded = true;
                    return -3;
                }
                run.yielded = false;
            } else if (op === 'spin') {
                return -3;
            } else if (op === 'call') {
                const n = host.call(h, ...put(JSON.stringify(arg)));
                if (n >= 0) {
                    const dst = alloc(n);
                    host.reply(dst);
                    const r = bytes(dst, n);
                    mock.log.push(['reply', r[0], dec.decode(r.subarray(1))]);
                } else {
                    mock.log.push(['reply', n]);
                }
            } else if (op === 'request' || op === 'debug') {
                if (run.waiting === undefined) {
                    const req = ++run.lastReq;
                    run.waiting = req;
                    run.held = op === 'debug';
                    const text = typeof arg === 'string' ? arg : JSON.stringify(arg);
                    const body = op === 'debug' ? `{"kind":"debug","snapshot":${text}}` : text;
                    const accepted = host.request(h, req, ...put(body));
                    mock.log.push(['request', req, accepted]);
                    if (!accepted) run.done.set(req, [false, 'refused']);
                }
                if (!run.done.has(run.waiting)) return -1;
                const [ok, payload] = run.done.get(run.waiting);
                mock.log.push(['completed', run.waiting, ok, payload]);
                run.waiting = undefined;
                run.held = false;
                if (op === 'debug' && payload === 'quit') {
                    return finish(run, { ok: false, error: { kind: 'debugQuit', message: 'Run aborted from the debugger' } }, 0);
                }
            } else if (op === 'trap') {
                host.panic(...put(arg));
                throw new WebAssembly.RuntimeError('unreachable');
            } else if (op === 'outcome') {
                run.final = arg;
            }
            run.pc++;
        }
    }

    function finish(run, outcome, code) {
        run.outcome = typeof outcome === 'string' ? outcome : JSON.stringify(outcome);
        run.code = code;
        return code;
    }

    return {
        memory,
        pt_alloc: alloc,
        pt_free: () => {},
        pt_result_ptr: () => resultPtr,
        pt_result_len: () => result.length,
        pt_version: () => setResult(JSON.stringify({ version: '0.0.0-mock', specVersion: '0.37.0', javaBaseline: '0.47.0', abi: 2 })),
        pt_validate: (sp, sn) => {
            if (read(sp, sn) === 'trap') throw new WebAssembly.RuntimeError('unreachable'); // a validate that traps
            return setResult(JSON.stringify({ ok: true, problems: [], violations: [] }));
        },
        pt_run_new: (sp, sn, cp, cn) => {
            const cfg = read(cp, cn);
            mock.cfgText = cfg; // the last cfg as sent (its key order)
            mock.log.push(['cfg', JSON.parse(cfg)]);
            let steps;
            try {
                steps = JSON.parse(read(sp, sn));
            } catch {
                setResult('mock: the source must be a JSON array of steps');
                return 0;
            }
            const h = nextHandle++;
            mock.runs++;
            runs.set(h, { steps, pc: 0, done: new Map(), lastReq: 0, aborted: false, held: false });
            return h;
        },
        pt_run_poll: h => {
            const run = runs.get(h);
            if (!run) return -4;
            if (run.code !== undefined) return run.code;
            return step(h, run);
        },
        pt_run_outcome: h => {
            const run = runs.get(h);
            if (!run) return -4;
            if (run.outcome === undefined) return -6;
            return setResult(run.outcome);
        },
        pt_host_complete: (h, req, ok, p, n) => {
            const run = runs.get(h);
            if (!run) return -4;
            if (read(p, n) === '"trap"') throw new WebAssembly.RuntimeError('unreachable'); // an engine bug, no panic message
            if (run.waiting !== req || run.done.has(req)) return 0;
            run.done.set(req, [ok === 1, read(p, n)]);
            return 1;
        },
        pt_run_abort: h => {
            const run = runs.get(h);
            if (!run) return -4;
            run.aborted = true;
            mock.log.push(['abort', h]);
            return 1;
        },
        pt_run_free: h => (runs.delete(h) ? 1 : -4),
        pt_run_breakpoints: (h, p, n) => {
            mock.log.push(['breakpoints', JSON.parse(read(p, n))]);
            return runs.has(h) ? 1 : -4;
        },
    };
}
