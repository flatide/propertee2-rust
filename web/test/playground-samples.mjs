#!/usr/bin/env node
// Every playground sample (web/playground/index.html `examples`) through the wasm engine with the
// playground's own host (createPlaygroundHost: in-memory FS, ENV, HTTP and SHELL mocks, module
// repository), compared with the reference runtime: samples 01–16 and 22–26 are the output of
// propertee2.jar (Java 0.47.0, and 0.52.0 for 24 and 26, written in spec v0.40.0's `onerror` and
// `onstop`; `--module-root` over the playground modules; the result is what `--result-only` prints); 17–19 the jar on a real directory with the same layout (`/data`
// exists) and ENV — 17 with the 0.61.0 jar since it lists with options (spec v0.46.0); 20–21 follow the playground mocks. Sample 24 fails on purpose: its `onerror`
// handler runs, and the error and the handler's value (`--result-only` prints it after a failure)
// are compared. Err lines are shown as the page shows them (errLineText). The page's inline script
// is evaluated in a sandbox with DOM stubs, so this checks the page's own code, and the engine is
// loaded with the page's options (PLAYGROUND_ENGINE: objects as Maps). Results are compared as
// text (outcome.resultJson), so their key order counts.
//
//   node web/test/playground-samples.mjs [--wasm dist/wasm/propertee.wasm] [--clock virtual]
//        [--multi auto|prefix|full]
//
// --multi (or PROPERTEE_WASM_MULTI) as in wasm-conformance.mjs: while the build's `multi` is the
// interpreter's stage-1 stub (`auto`, the default, detects it), the samples that use `multi` are
// checked up to their first `multi` block only (stage2.mjs).

import { load } from '../propertee.js';
import * as glue from '../propertee.js';
import { MULTI_STUB, isStubOutcome, isLinePrefix, multiMode } from './stage2.mjs';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const args = process.argv.slice(2);
const opt = (name, dflt) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : dflt;
};
const wasm = path.resolve(opt('--wasm', path.join(ROOT, 'dist/wasm/propertee.wasm')));
const clock = opt('--clock', 'real');

/** The samples that use `multi` (the interpreter's stage 2). */
const STAGE2_SAMPLES = ['11_threads_basic', '12_threads_sleep', '13_threads_monitor', '14_threads_results', '22_worker_pool', '23_import', '26_on_stop'];

const EXPECTED = {
    "01_hello": {
        "out": "Hello, World!\n",
        "result": {}
    },
    "02_variables": {
        "out": "First color: red\nThird color: blue\nName: Alice\nAge: 30\nLead: Bob\nSecond member: Charlie\n",
        "result": {}
    },
    "03_arithmetic": {
        "out": "a + b = 13\na - b = 7\na * b = 30\na / b = 3.3333333333333335\na % b = 1\nNegative a: -10\nHello World\nScore: 100\nABS(-5): 5\nFLOOR(3.7): 3\nCEIL(3.2): 4\nROUND(3.5): 4\nMIN(4, 2, 7): 2\nMAX(4, 2, 7): 7\nSUM(1, 2, 3, 4): 10\n",
        "result": {}
    },
    "04_comparisons": {
        "out": "x == 10: true\nx != y: true\nx > y: false\nx < y: true\nx >= 10: true\ny <= 15: false\na and b: false\na or b: true\nnot a: false\nIs adult (18-65): true\n",
        "result": {}
    },
    "05_if_else": {
        "out": "Grade: B\nWelcome back!\n",
        "result": {}
    },
    "06_loops": {
        "out": "count = 0\ncount = 1\ncount = 2\ncount = 3\ncount = 4\n---\nFruit: apple\nFruit: banana\nFruit: cherry\n---\nStudent 1: 95\nStudent 2: 82\nStudent 3: 71\n---\nhost = localhost\nport = 8080\ndebug = true\n---\n1\n2\n4\n5\n",
        "result": {}
    },
    "07_functions": {
        "out": "Hello, World!\n3 + 4 = 7\n5! = 120\nfib(10) = 55\n>> no return value\nresult: {}\n",
        "result": {}
    },
    "08_strings": {
        "out": "Length: 27\nTrimmed: Hello, ProperTee World!\nUpper: HELLO, PROPERTEE WORLD!\nLower: hello, propertee world!\nFirst 5 chars: Hello\nFrom position 8: ProperTee World!\nSplit: [ 'apple', 'banana', 'cherry', 'date' ]\nSecond item: banana\nJoined: apple | banana | cherry | date\nChars: [ 'A', 'B', 'C' ]\nAs number: 50\nAs string: 3.14 is pi\n",
        "result": {}
    },
    "09_arrays": {
        "out": "Array: [ 10, 20, 30, 40, 50 ]\nLength: 5\nFirst: 10\nThird: 30\nAfter PUSH(60): [ 10, 20, 30, 40, 50, 60 ]\nAfter POP: [ 10, 20, 30, 40, 50 ]\nSlice(2,4): [ 20, 30, 40, 50 ]\nSlice(3): [ 30, 40, 50 ]\nConcat: [ 1, 2, 3, 4, 5, 6 ]\nAfter items.2 = 999: [ 10, 999, 30, 40, 50 ]\nTotal: 1129\n",
        "result": {}
    },
    "10_objects": {
        "out": "Name: Alice\nCity: Seoul\nAge via $field: 30\nname: Alice\nage: 30\ncity: Seoul\nUpdated age: 31\nEmail: alice@example.com\nStreet: 123 Main St\nname => Alice\nage => 31\ncity => Seoul\nemail => alice@example.com\n",
        "result": {}
    },
    "11_threads_basic": {
        "out": "Alpha step 1\nBeta step 1\nAlpha step 2\nBeta step 2\nAlpha step 3\nBeta step 3\n---\nAlpha status: done\nAlpha returned: Alpha done\nBeta returned: Beta done\n",
        "result": {
            "resultA": {
                "status": "done",
                "ok": true,
                "value": "Alpha done"
            },
            "resultB": {
                "status": "done",
                "ok": true,
                "value": "Beta done"
            }
        }
    },
    "12_threads_sleep": {
        "out": "Sleepy: start, sleeping 200ms\nSpeedy: start\nSpeedy: working...\nSpeedy: done!\nSleepy: woke up, done!\n---\nSleepy: slow\nSpeedy: fast\n",
        "result": {
            "r1": {
                "status": "done",
                "ok": true,
                "value": "slow"
            },
            "r2": {
                "status": "done",
                "ok": true,
                "value": "fast"
            }
        }
    },
    "13_threads_monitor": {
        "out": "B counted to 15\nA counted to 20\n[monitor] A:done B:done\n---\nA: done 20\nB: done 15\n",
        "result": {
            "rA": {
                "status": "done",
                "ok": true,
                "value": 20
            },
            "rB": {
                "status": "done",
                "ok": true,
                "value": 15
            }
        }
    },
    "14_threads_results": {
        "out": "compute(5) = 30\ncompute(3) = 12\nBuilt report #42\n---\nval1: 30\nval2: 12\nreport.id: 42\nreport.value: 4200\nreport.status: complete\nSum of computations: 42\n",
        "result": {
            "val1": {
                "status": "done",
                "ok": true,
                "value": 30
            },
            "val2": {
                "status": "done",
                "ok": true,
                "value": 12
            },
            "report": {
                "status": "done",
                "ok": true,
                "value": {
                    "id": 42,
                    "value": 4200,
                    "status": "complete"
                }
            }
        }
    },
    "15_infinite_loop": {
        "out": "tick 0\ntick 1\ntick 2\ntick 3\ntick 4\n---\nloop 1\nloop 2\nloop 3\nBroke out at i = 4\n",
        "result": {}
    },
    "16_comments": {
        "out": "Comments don't affect execution\nx = 42\n",
        "result": {}
    },
    "17_file_io": {
        "out": "exists /data/logs: true\nwrite ok: true\nline count: 3\nfirst line: alpha\nslice: beta\nwhole file chars: 17\nEUC-KR bytes: 10\nread as EUC-KR: 한글 text\nread as UTF-8: READ_FILE() cannot read '/data/legacy.txt': line 1 is not valid UTF-8\nafter append: 4\nlist lines: 3\ntype: file size>0: true\n   legacy.txt (file)\n   list.txt (file)\n   logs (dir)\n   notes.txt (file)\n  txt: legacy.txt (file)\n  txt: list.txt (file)\n  txt: notes.txt (file)\nfiles: 3\nwith hidden ones: 4 first: .settings\nexists list.txt: false\n",
        "result": {}
    },
    "18_env": {
        "out": "USER: player\nHOME: /home/player\nLANG: en_US.UTF-8\nREGION: us-east-1\nmissing type: object\ncreated: true\n",
        "result": {}
    },
    "19_json_file": {
        "out": "write ok: true\non disk: {\"service\":\"teebox\",\"port\":18080,\"tags\":[\"prod\",\"api\"],\"owner\":null}\nservice: teebox\nport: 18080\nfirst tag: prod\nowner is null: true\n",
        "result": {
            "service": "teebox",
            "port": 18080,
            "tags": [
                "prod",
                "api"
            ],
            "owner": null
        }
    },
    "20_shell": {
        "out": "echo ok: true\nstdout: hello world\nls: [ 'data.txt', 'notes.txt' ]\ncat ok: true lines: 2\nmissing ok: false\nerror: cat: /work/missing.txt: No such file or directory\nctx ok: true\nfirst line: alpha\n",
        "result": {}
    },
    "21_http": {
        "out": "GET ok: true\nstatus: 200\nbody: {\"method\":\"GET\",\"url\":\"http://api.example/data\"}\nechoed method: GET\nPOST status: 200\nPOST body: {\"method\":\"POST\",\"url\":\"http://api.example/submit\",\"received\":\"payload42\"}\n404 ok: false status: 404\nGEN status: 200\nbad ok: false status: 0\n",
        "result": {}
    },
    "22_worker_pool": {
        "out": "resize-image -> resize-image (400ms)\nsend-mail -> send-mail (250ms)\nbuild-report -> build-report (600ms)\nsync-db -> sync-db (300ms)\ncompress-logs -> compress-logs (200ms)\nwarm-cache -> warm-cache (350ms)\nscan-files -> scan-files (150ms)\njobs done: 7 / 7 ( limit: 3 )\nran in parallel: true\n",
        "result": {
            "resize-image": {
                "status": "done",
                "ok": true,
                "value": "resize-image (400ms)"
            },
            "send-mail": {
                "status": "done",
                "ok": true,
                "value": "send-mail (250ms)"
            },
            "build-report": {
                "status": "done",
                "ok": true,
                "value": "build-report (600ms)"
            },
            "sync-db": {
                "status": "done",
                "ok": true,
                "value": "sync-db (300ms)"
            },
            "compress-logs": {
                "status": "done",
                "ok": true,
                "value": "compress-logs (200ms)"
            },
            "warm-cache": {
                "status": "done",
                "ok": true,
                "value": "warm-cache (350ms)"
            },
            "scan-files": {
                "status": "done",
                "ok": true,
                "value": "scan-files (150ms)"
            }
        }
    },
    "23_import": {
        "out": "HELLO!\nababab\nv2 rate: 0.2\nv2 on 100: 120\nv1 rate: 0.1\nv1 on 100: 110\nparallel: 60 55\n",
        "result": {}
    },
    "24_on_error": {
        "out": "port: 8080\nrecord 1\nskipped: Invalid JSON: invalid literal at position 0\nrecord 3\nflag: false\nRuntime error: Runtime Error at line 37:9: save report: disk full\nhandler: save report: disk full\nat line 37 column 9\nrecords before the error: 2\n",
        "error": "Runtime Error at line 37:9: save report: disk full",
        "handler": {
            "kind": "returned",
            "value": {
                "failed": true,
                "saved": 2
            }
        }
    },
    "25_formatting": {
        "out": "2.68 -3 3.4 1300 -3\n1,234,567.89 007 45.7% 3.5\n3 items cost 45,000 won\nTotal: 1,234.50 (45.6% of the budget)\nitem       qty       price\napple        3       1,500\n사과        12      25,000\nbanana     100   1,234,567\n[   end   ]\n",
        "result": {}
    },
    "26_on_stop": {
        "out": "watch: the source went away\ncopy stopped after 2 of 5 parts: source gone\nwatch -> done source lost\ncopy -> stopped copy: 2 parts kept\nindex -> stopped Stopped by thread 'watch'\nreport -> stopped source gone\n",
        "result": {
            "watch": {
                "status": "done",
                "ok": true,
                "value": "source lost"
            },
            "copy": {
                "status": "stopped",
                "ok": false,
                "value": "copy: 2 parts kept"
            },
            "index": {
                "status": "stopped",
                "ok": false,
                "value": "Stopped by thread 'watch'"
            },
            "report": {
                "status": "stopped",
                "ok": false,
                "value": "source gone"
            }
        }
    }
};

/** The page's inline script, evaluated with DOM stubs; returns its playground pieces. */
function playground() {
    const html = fs.readFileSync(path.join(ROOT, 'web/playground/index.html'), 'utf8');
    const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];
    const stub = new Proxy(function () {}, { get: (t, k) => (k === Symbol.toPrimitive ? () => '' : stub), apply: () => stub, set: () => true });
    // the glue's Map: in a browser the page and the glue share one realm
    const ctx = { window: { addEventListener() {}, matchMedia: () => ({ matches: false }) }, document: stub, console, URL, fetch, TextEncoder, TextDecoder, setTimeout, Map, getComputedStyle: () => stub };
    vm.createContext(ctx);
    vm.runInContext(`${script}\n;globalThis.__pt = { examples, createPlaygroundHost, errLineText, PLAYGROUND_EXTERNALS, PLAYGROUND_ENGINE, setGlue: g => { ptGlue = g; } };`, ctx);
    ctx.__pt.setGlue(glue);
    return ctx.__pt;
}

async function main() {
    if (!fs.existsSync(wasm)) {
        console.error(`no wasm at ${wasm} — build it with: sh build-wasm.sh`);
        return 2;
    }
    const page = playground();
    const pt = await load(wasm, { ...page.PLAYGROUND_ENGINE });
    const names = Object.keys(page.examples);
    if (JSON.stringify(names.slice().sort()) !== JSON.stringify(Object.keys(EXPECTED).sort())) {
        console.error('the page\'s samples and the expected table differ');
        return 1;
    }
    let multi;
    try {
        multi = await multiMode(pt, opt('--multi', undefined));
    } catch (e) {
        console.error(e.message);
        return 2;
    }
    let failed = 0;
    let partial = 0;
    for (const name of names) {
        const lines = [];
        const host = page.createPlaygroundHost({ stdout: l => lines.push(l), stderr: l => lines.push(page.errLineText(l)) });
        const cfg = { props: {}, loopLimit: 1000, externals: page.PLAYGROUND_EXTERNALS };
        if (clock === 'virtual') cfg.clock = { type: 'virtual', wallBaseMs: 1760000000000, offsetMinutes: 540 };
        const outcome = await pt.createRun(page.examples[name], cfg, host).done;
        if (!outcome.ok && outcome.error.kind === 'trap' && outcome.error.message.includes('not yet implemented')) {
            console.log('the interpreter is missing in this build (a run traps): samples not run');
            return 1;
        }
        const out = lines.map(l => `${l}\n`).join('');
        const want = EXPECTED[name];
        const problems = [];
        const prefix = multi === 'prefix' && STAGE2_SAMPLES.includes(name);
        if (prefix) {
            // stops at its first `multi` with the stub error, after the lines the reference starts with
            if (!isStubOutcome(outcome)) problems.push(`outcome: ${JSON.stringify(outcome)} (expected the stage-1 '${MULTI_STUB}' error)`);
            if (!isLinePrefix(out, want.out)) problems.push(`output before the first multi:\n--- expected (to start with it)\n${want.out}--- actual\n${out}`);
            partial++;
        } else {
            // the expected values have no integer-like keys: JSON.stringify writes them in the jar's order
            if (want.handler) {
                // a failure the `onerror` handler followed: the error, how the handler ended, its value
                if (outcome.ok || outcome.error.positioned !== want.error) problems.push(`outcome: ${JSON.stringify(outcome)} (expected the error ${want.error})`);
                else if (outcome.handler?.kind !== want.handler.kind || outcome.handler.valueJson !== JSON.stringify(want.handler.value)) {
                    problems.push(`handler: ${JSON.stringify(outcome.handler)} ${outcome.handler?.valueJson} != ${JSON.stringify(want.handler)}`);
                }
            } else if (!outcome.ok) problems.push(`outcome: ${JSON.stringify(outcome.error)}`);
            else if (outcome.resultJson !== JSON.stringify(want.result)) problems.push(`result: ${outcome.resultJson} != ${JSON.stringify(want.result)}`);
            if (out !== want.out) problems.push(`output:\n--- expected\n${want.out}--- actual\n${out}`);
        }
        console.log(`${problems.length ? 'FAIL' : prefix ? 'part' : 'ok  '}  ${name}${prefix ? ' (up to its first multi)' : ''}`);
        for (const p of problems) console.log(`      ${p}`);
        if (problems.length) failed++;
    }
    const note = partial ? ` (${partial} only up to the first multi: '${MULTI_STUB}' in this build)` : '';
    console.log(`${names.length - failed}/${names.length} samples match${note}`);
    return failed ? 1 : 0;
}

process.exitCode = await main();
