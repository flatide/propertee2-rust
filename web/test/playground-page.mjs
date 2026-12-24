// The playground page's engine integration (where it looks for the engine, with no request that
// fails in the repository or a deployed copy; run / Debug / Step / Continue / Stop — also before
// the run started and while paused in a multi — syntax errors and the unknown-function lint
// through engine.validate, positions counted from 1, a failure the `onerror` handler followed
// shown once, the error its name holds in the variables panel, values 1,000 levels deep in the inspector and the
// result, the script's key order in every value display, the SHELL mocks, the keyword bar, the
// highlighter and the function panel, wide characters boxed to the engine's columns in the output
// and the width table that decides them — width.rs's, see width-table.mjs), exercised in Node:
// the page's inline script runs in a sandbox with a minimal DOM, its output and toolbar calls
// captured. Imported by wasm-conformance.mjs (smoke); adapts to builds without the interpreter
// (runs trap there).
//
//   node web/test/playground-page.mjs [--wasm dist/wasm/propertee.wasm]

import * as glue from '../propertee.js';
import { ORDER_PROBES } from './engine-checks.mjs';
import { pageWidthTable, widthSegments, widthTableLines } from './width-table.mjs';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

function assert(cond, message) {
    if (!cond) throw new Error(`assertion failed: ${message}`);
}

function eq(actual, expected, message) {
    const a = JSON.stringify(actual), e = JSON.stringify(expected);
    if (a !== e) throw new Error(`${message}: expected ${e}, got ${a}`);
}

/** `engine`'s compiled module opened with the page's engine options (PLAYGROUND_ENGINE: objects
 *  as Maps), once per engine — what the page's own getEngine loads. */
const pageEngines = new WeakMap();
function pageEngine(engine, options) {
    if (!pageEngines.has(engine)) pageEngines.set(engine, glue.load(engine.module, { ...options }));
    return pageEngines.get(engine);
}

/** A sandboxed copy of the page wired to `engine` (its module, with the page's engine options);
 *  `page.log` collects output and UI calls.
 *  `options.inspector` keeps the page's own variable inspector (its HTML in `page.element`),
 *  `options.output` its own appendOutput (`page.layoutReads` counts the output's scrollHeight reads;
 *  `page.nodes` holds the nodes appended to the output, elements with their `childNodes`). */
export function openPage(engine, options = {}) {
    const html = fs.readFileSync(path.join(ROOT, 'web/playground/index.html'), 'utf8');
    const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];
    const elements = {};
    const classList = () => {
        const classes = new Set();
        return { add: c => classes.add(c), remove: c => classes.delete(c), toggle: (c, on = !classes.has(c)) => (on ? classes.add(c) : classes.delete(c), on), contains: c => classes.has(c) };
    };
    const element = id => (elements[id] ??= {
        id, value: '', textContent: '', innerHTML: '', style: {}, disabled: false, scrollTop: 0, scrollHeight: 0,
        classList: classList(), appendChild() {}, addEventListener() {}, querySelectorAll: () => [],
    });
    const document = { getElementById: element, querySelector: () => element('q'), querySelectorAll: () => [], createElement: () => element('new'), createTextNode: () => ({}), baseURI: 'http://localhost/' };
    const quiet = { ...console, error: () => {} }; // the page logs engine errors to the console too
    // In a browser the page and the glue share one realm; here the page runs in a vm context of
    // its own, so it gets the glue's Map (the glue's Maps are then Maps to the page, and back)
    const ctx = { window: { addEventListener() {}, matchMedia: () => ({ matches: false }) }, document, console: quiet, URL, fetch, TextEncoder, TextDecoder, setTimeout, clearTimeout, Map, getComputedStyle: () => ({ lineHeight: '20', paddingTop: '0' }) };
    vm.createContext(ctx);
    vm.runInContext(script, ctx);
    const page = { ctx, log: [], toolbar: [], highlights: [], pauses: [], layoutReads: 0, nodes: [] };
    vm.runInContext('ptGlue = __glue;', Object.assign(ctx, { __glue: glue }));
    page.engineOptions = vm.runInContext("typeof PLAYGROUND_ENGINE === 'undefined' ? {} : PLAYGROUND_ENGINE", ctx);
    /** The page's own getEngine, which fetches the engine (`ctx.fetch`, from `ctx.document.baseURI`);
     *  the page itself gets `engine`. */
    page.ownGetEngine = ctx.getEngine;
    ctx.getEngine = () => (engine ? pageEngine(engine, page.engineOptions) : Promise.resolve(engine));
    /** Evaluate `code` in the page's script scope (its `let` bindings: breakpointSet, …). */
    page.eval = code => vm.runInContext(code, ctx);
    if (options.output) {
        // a DOM whose output element counts layout reads and collects the appended nodes and text
        const output = element('output');
        Object.defineProperty(output, 'scrollHeight', { get: () => { page.layoutReads++; return 0; } });
        output.appendChild = node => {
            page.nodes.push(node);
            page.log.push(node.textContent);
        };
        document.createTextNode = text => ({ textContent: String(text) });
        document.createElement = tag => {
            const e = { tag, style: {}, className: '', childNodes: [], appendChild: node => (e.childNodes.push(node), node) };
            Object.defineProperty(e, 'textContent', {
                get: () => e.childNodes.map(node => node.textContent).join(''),
                set: text => { e.childNodes = [{ textContent: String(text) }]; },
            });
            return e;
        };
    } else {
        ctx.appendOutput = text => page.log.push(text);
    }
    ctx.clearOutput = () => {};
    ctx.highlightErrorLines = lines => page.highlights.push([...lines]);
    ctx.clearErrorHighlights = () => {};
    ctx.setToolbarState = state => page.toolbar.push(state);
    ctx.updateDebugHighlight = line => line && page.pauses.push(line);
    if (!options.inspector) ctx.updateVariableInspector = () => {};
    page.element = element;
    page.setScript = text => { element('script').value = text; };
    page.text = () => page.log.join('');
    return page;
}

const sleep = ms => new Promise(r => setTimeout(r, ms));

/** `promise`'s value, or 'still running' after `ms` (the timer holds the process: a run stuck in a
 *  pause holds nothing else). */
const settled = (promise, ms) => new Promise(resolve => {
    const timer = setTimeout(resolve, ms, 'still running');
    promise.then(v => { clearTimeout(timer); resolve(v); });
});

/** Wait (up to 2 s) until the page has paused `n` times. */
async function pausedTimes(page, n) {
    for (let i = 0; i < 1000 && page.pauses.length < n; i++) await sleep(2);
    assert(page.pauses.length >= n, `${page.pauses.length} pauses, waiting for ${n}`);
}


async function interpreterPresent(engine) {
    const outcome = await engine.createRun('PRINT(1)', {}, { out: () => {} }).done;
    return outcome.ok;
}

export function pageTests(loadEngine) {
    return {
        'page: the engine is looked for where the page is, with no request that fails': async () => {
            // the page's own getEngine; fetch records the addresses asked for and finds the engine
            // only at `found` (null: nowhere). The sandbox cannot import the glue, so a found
            // engine ends the lookup there, with that error.
            const lookups = async (address, found) => {
                const page = openPage(null);
                const asked = [];
                page.ctx.document.baseURI = address;
                page.ctx.fetch = async url => {
                    asked.push(String(url));
                    return String(url) === found ? { ok: true, status: 200 } : { ok: false, status: 404 };
                };
                const error = await page.ownGetEngine().then(() => null, e => e);
                eq(/propertee\.wasm not found/.test(error?.message), found === null, `${address}: ${error?.message}`);
                return asked;
            };
            // the repository (python3 -m http.server at its root, GitHub Pages from the branch):
            // only the engine in dist/wasm is asked for
            const repo = 'http://localhost:8000/dist/wasm/propertee.wasm';
            eq(await lookups('http://localhost:8000/web/playground/', repo), [repo], 'repository');
            eq(await lookups('http://localhost:8000/web/playground/index.html?x=1#top', repo), [repo], 'repository, the file named');
            const branch = 'https://flatide.github.io/propertee2-rust/dist/wasm/propertee.wasm';
            eq(await lookups('https://flatide.github.io/propertee2-rust/web/playground/', branch), [branch], 'repository on Pages');
            // a deployed copy (index.html, propertee.js and propertee.wasm side by side)
            const site = 'https://flatide.github.io/propertee2-rust/propertee.wasm';
            eq(await lookups('https://flatide.github.io/propertee2-rust/', site), [site], 'deployed');
            const local = 'http://localhost:8000/playground/propertee.wasm';
            eq(await lookups('http://localhost:8000/playground/index.html', local), [local], 'deployed, the file named');
            // a deployed copy in a directory web/playground/: the repository layout first, in vain
            const copy = 'http://example.com/web/playground/propertee.wasm';
            eq(await lookups('http://example.com/web/playground/', copy), ['http://example.com/dist/wasm/propertee.wasm', copy], 'deployed in web/playground/');
            // no engine: both layouts, then the error
            eq(await lookups('http://localhost:8000/web/playground/', null), [repo, 'http://localhost:8000/web/playground/propertee.wasm'], 'no engine');
        },

        'page: syntax errors come from validate': async () => {
            const page = openPage(await loadEngine());
            page.setScript('x = (1 +\n');
            await page.ctx.run();
            // the jar: `syntax error at 2:1 - mismatched input '<EOF>' …` (columns from 1)
            assert(page.text().includes("Parser Error:\nLine 2:1 - mismatched input '<EOF>'"), page.text());
            assert(JSON.stringify(page.highlights) === '[[2]]', JSON.stringify(page.highlights));
            assert(JSON.stringify(page.toolbar) === '["running","idle"]', JSON.stringify(page.toolbar));
        },

        'page: the unknown-function lint blocks the run': async () => {
            const page = openPage(await loadEngine());
            page.setScript('PRINT(LENN([1]))');
            await page.ctx.run();
            // the jar runs it and fails at the call: `Runtime Error at line 1:7: Unknown function 'LENN'`
            assert(page.text().includes("Unknown function:\nLine 1:7 - unknown function 'LENN' (did you mean 'LEN'?)"), page.text());
            page.log.length = 0;
            page.setScript('x = @');
            await page.ctx.startDebug();
            // the jar: `syntax error at 1:5 - token recognition error at: '@'`
            assert(page.text().includes("Lexer Error:\nLine 1:5 - token recognition error at: '@'"), page.text());
            assert(page.toolbar.at(-1) === 'idle', 'debug session ended');
        },

        'page: Run prints the output and the result (or reports the engine trap)': async () => {
            const engine = await loadEngine();
            const page = openPage(engine);
            page.setScript('PRINT("hello")\nreturn {"a": [1, null]}');
            await page.ctx.run();
            if (await interpreterPresent(engine)) {
                assert(page.text().includes('hello\nFinished with result: {\n  "a": [\n    1,\n    null\n  ]\n}\n'), page.text());
            } else {
                assert(page.text().includes('Engine error: panicked at') && page.text().includes('not yet implemented'), page.text());
            }
            assert(page.toolbar.at(-1) === 'idle', 'idle again');
        },

        'page: Debug pauses, Step/Continue answer, Stop quits': async () => {
            const engine = await loadEngine();
            const page = openPage(engine);
            if (!(await interpreterPresent(engine))) {
                page.setScript('x = 1');
                await page.ctx.startDebug();
                assert(page.text().includes('Engine error:'), page.text());
                return;
            }
            page.setScript('x = 1\ny = 2\nPRINT(x + y)');
            const done = page.ctx.startDebug();
            for (let i = 0; i < 100 && page.pauses.length < 1; i++) await sleep(5);
            page.ctx.debugStep();
            for (let i = 0; i < 100 && page.pauses.length < 2; i++) await sleep(5);
            page.ctx.debugContinue();
            await done;
            assert(JSON.stringify(page.pauses) === '[1,2]', JSON.stringify(page.pauses));
            assert(page.text().includes('3\nDebug session ended.\n'), page.text());
            const quit = openPage(engine);
            quit.setScript('x = 1\nPRINT("never")');
            const quitting = quit.ctx.startDebug();
            for (let i = 0; i < 100 && quit.pauses.length < 1; i++) await sleep(5);
            quit.ctx.debugStop();
            await quitting;
            assert(quit.text().includes('Execution stopped.') && !quit.text().includes('never'), quit.text());
        },

        'page: Debug Step enters a function, Continue finishes': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine);
            page.setScript('function f(n) do\n    y = n * 2\n    return y\nend\na = f(1)\nb = f(2)\nPRINT(a + b)');
            const done = page.ctx.startDebug();
            for (const want of [1, 2, 3, 4]) { // entry, then three Steps: 5, 2 (inside f), 3
                for (let i = 0; i < 200 && page.pauses.length < want; i++) await sleep(2);
                if (want < 4) page.ctx.debugStep();
            }
            page.ctx.debugContinue();
            await done;
            assert(JSON.stringify(page.pauses) === '[1,5,2,3]', JSON.stringify(page.pauses));
            assert(page.text().endsWith('6\nDebug session ended.\n'), page.text());
        },

        'page: a runaway recursion reports the depth error': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine);
            page.setScript('function down(n) do\n    return down(n + 1) + 1\nend\nPRINT(down(0))');
            await page.ctx.run();
            // the jar: calls nest 64 deep (crates/propertee-wasm/src/config.rs DEFAULT_MAX_CALL_DEPTH,
            // Java 0.47.0), which plain recursion meets within the default stack budget
            assert(page.text().includes('Runtime error: Runtime Error at line 2:12: Function calls exceeded maximum depth (64). Check for a function that calls itself without end.'), page.text());
            assert(JSON.stringify(page.highlights) === '[[2]]', JSON.stringify(page.highlights));
        },

        'page: a failure the onerror handler followed is shown once (the engine\'s report, then the handler\'s output), its line marked, in Run and Debug; Stop in the handler says so': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            // the jar: `start`, `Runtime error: Runtime Error at line 5:5: Division by zero`,
            // `handler: Division by zero 5 5` (the report is the jar's stdout too, so not [ERROR])
            const script = 'onerror e do\n    PRINT("handler:", e.message, e.line, e.column)\nend\nPRINT("start")\nx = 1 / 0\nPRINT("never")';
            const report = 'Runtime error: Runtime Error at line 5:5: Division by zero\n';
            for (const mode of ['run', 'startDebug']) {
                const page = openPage(engine);
                page.setScript(script);
                const done = page.ctx[mode]();
                if (mode === 'startDebug') {
                    await pausedTimes(page, 1);
                    page.ctx.debugContinue();
                }
                await done;
                const text = page.text();
                assert(text.includes(`start\n${report}handler: Division by zero 5 5\n`) && !text.includes('never'), `${mode}: ${text}`);
                eq([text.split(report).length - 1, text.includes('[ERROR]')], [1, false], `${mode}: the error shown once, as an error`);
                eq(page.highlights.at(-1), [5], `${mode}: the line marked`);
                eq(page.toolbar.at(-1), 'idle', `${mode}: idle again`);
            }
            // an error in the handler: its own line, marked [ERROR] like a thread's (the jar's stderr)
            const failing = openPage(engine);
            failing.setScript('onerror e do\n    PRINT(e.missing)\nend\nx = 1 / 0');
            await failing.ctx.run();
            assert(failing.text().endsWith("Runtime error: Runtime Error at line 4:5: Division by zero\n[ERROR] [HANDLER ERROR] Runtime Error at line 2:11: Property 'missing' does not exist\n"), failing.text());
            // Stop while the handler runs ends it; the run stays failed, and the page says it stopped
            const page = openPage(engine);
            page.setScript('onerror do\n    PRINT("handler")\n    SLEEP(600000)\nend\nx = 1 / 0');
            const running = page.ctx.run();
            for (let i = 0; i < 500 && !page.text().includes('handler\n'); i++) await sleep(2);
            page.ctx.debugStop();
            eq(await settled(running.then(() => 'ended'), 2000), 'ended', 'Stop in the handler');
            assert(page.text().endsWith('Runtime error: Runtime Error at line 5:5: Division by zero\nhandler\nExecution stopped.\n'), page.text());
        },

        'page: a pause in the onerror handler shows the error its name holds among the globals (the jar\'s debugger)': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine, { inspector: true });
            page.setScript('onerror failure do\n    debug\n    PRINT("handled")\nend\nx = 1\ny = x / 0');
            const done = page.ctx.startDebug();
            await pausedTimes(page, 1);
            page.ctx.debugContinue();
            await pausedTimes(page, 2);
            eq(page.pauses, [1, 2], 'at entry, then at the debug statement in the handler');
            // the jar's `:globals` there: x = 1, failure = { "message": 'Division by zero', "line": 6,
            // "column": 5, "source": '<memory>' }
            const html = page.element('variablesContent').innerHTML;
            const entry = (name, text, cls) => `<div class="var-entry"><span class="var-name">${name}</span><span class="var-value ${cls}">${page.ctx.escapeHtml(text)}</span></div>`;
            eq(html, '<div class="var-scope-label">Globals</div>' + entry('x', '1', 'type-number') + entry('failure', '{ "message": \'Division by zero\', "line": 6, "column": 5, "source": \'<memory>\' }', 'type-object'), 'globals');
            page.ctx.debugContinue();
            await done;
            assert(page.text().includes('Runtime error: Runtime Error at line 6:5: Division by zero\nhandled\n'), page.text());
        },

        'page: values nested json::MAX_DEPTH deep pause in the inspector and print as the result': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const depth = 1000;
            const make = `r = JSON_PARSE("${'['.repeat(depth)}${']'.repeat(depth)}")\nx = r.value\n`;
            const page = openPage(engine, { inspector: true });
            page.setScript(`${make}debug\nPRINT("end")`);
            const done = page.ctx.startDebug();
            for (let i = 0; i < 400 && page.pauses.length < 1; i++) await sleep(2);
            page.ctx.debugContinue();
            for (let i = 0; i < 400 && page.pauses.length < 2; i++) await sleep(2);
            await sleep(30);
            // still paused at the debug statement: the inspector did not turn the pause into a continue
            assert(JSON.stringify(page.pauses) === '[1,3]' && !page.text().includes('end'), `${JSON.stringify(page.pauses)} ${page.text()}`);
            const html = page.element('variablesContent').innerHTML;
            assert(html.includes('<span class="var-name">x</span><span class="var-value type-object">[ [ [ ') && html.includes('[ [] ]'), html.slice(0, 200));
            page.ctx.debugContinue();
            await done;
            assert(page.text().includes('end\nDebug session ended.\n'), page.text());
            const run = openPage(engine);
            run.setScript(`${make}return x`);
            await run.ctx.run();
            const expected = `Finished with result: ${'['.repeat(depth)}${']'.repeat(depth)}\n`;
            assert(run.text().includes(expected), run.text().slice(0, 300));
            // ordinary results keep the indented form
            const small = openPage(engine);
            small.setScript('return [[1, {"a": null}]]');
            await small.ctx.run();
            assert(small.text().includes('Finished with result: [\n  [\n    1,\n    {\n      "a": null\n    }\n  ]\n]\n'), small.text());
        },

        'page: Stop while the engine loads or checks the script stops the run before it starts': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            for (const mode of ['run', 'startDebug']) {
                const page = openPage(engine);
                let release;
                page.ctx.getEngine = () => new Promise(resolve => { release = () => resolve(engine); });
                page.setScript('PRINT("ran")');
                const done = page.ctx[mode]();
                await sleep(5);
                page.ctx.debugStop(); // Stop is shown from the start, while the engine still loads
                release();
                const ended = await Promise.race([done.then(() => 'ended'), new Promise(r => setTimeout(r, 1000, 'still running').unref())]);
                if (ended !== 'ended') page.ctx.debugStop();
                assert(ended === 'ended' && page.text().includes('Execution stopped.') && !page.text().includes('ran\n'), `${mode}: ${ended}: ${page.text()}`);
                assert(page.toolbar.at(-1) === 'idle', `${mode}: idle again`);
            }
        },

        'page: the editor highlights every keyword of the lexer, and the keyword bar offers each (import, as, limit, onerror, onstop, otherwise too)': async () => {
            const page = openPage(null);
            const lexer = fs.readFileSync(path.join(ROOT, 'crates/propertee-core/src/parser/lexer.rs'), 'utf8');
            const keywords = [...lexer.match(/const KEYWORDS: \[&str; \d+\] = \[([\s\S]*?)\];/)[1].matchAll(/"([a-z]+)"/g)].map(m => m[1]);
            assert(keywords.length === 29 && ['import', 'as', 'onerror', 'onstop', 'otherwise'].every(k => keywords.includes(k)) && !keywords.includes('on'), `the lexer's keywords: ${keywords}`);
            for (const kw of keywords) {
                const cls = ['true', 'false', 'null'].includes(kw) ? 'syn-bool' : 'syn-kw';
                const html = page.ctx.highlightSyntax(`${kw} x`);
                assert(html.startsWith(`<span class="${cls}">${kw}</span> x`), `${kw}: ${html}`);
            }
            eq(page.ctx.highlightSyntax('import util.strings as s'), '<span class="syn-kw">import</span> util.strings <span class="syn-kw">as</span> s\n', 'an import line');
            eq(page.ctx.highlightSyntax('class = as_list'), 'class <span class="syn-op">=</span> as_list\n', 'only whole words');
            // spec v0.40.0: `onerror` and `onstop` are one word each; `on`, `error` and `stop` are names
            // (`on error do` is two names and a `do`), and so is the name after the keyword
            eq(page.ctx.highlightSyntax('onerror failure do'), '<span class="syn-kw">onerror</span> failure <span class="syn-kw">do</span>\n', 'onerror');
            eq(page.ctx.highlightSyntax('onstop how do'), '<span class="syn-kw">onstop</span> how <span class="syn-kw">do</span>\n', 'onstop');
            eq(page.ctx.highlightSyntax('on error do'), 'on error <span class="syn-kw">do</span>\n', 'on and error are names');
            eq(page.ctx.highlightSyntax('stop = onerrors'), 'stop <span class="syn-op">=</span> onerrors\n', 'only whole words');
            eq(page.ctx.highlightSyntax('x = f() otherwise 0'), 'x <span class="syn-op">=</span> f() <span class="syn-kw">otherwise</span> <span class="syn-num">0</span>\n', 'otherwise');
            // a chip per keyword: it inserts the keyword, or a phrase that starts with it
            // (`onerror failure do`, `onstop how do`)
            const html = fs.readFileSync(path.join(ROOT, 'web/playground/index.html'), 'utf8');
            const chips = [...html.matchAll(/<button class="ref-chip kw" onclick="insertText\('([a-z ]+)'\)">([a-z ]+)<\/button>/g)];
            assert(chips.every(([, text, label]) => text.startsWith(label)), chips.map(c => c[0]).join('\n'));
            const labels = chips.map(([, , label]) => label);
            eq([...labels].sort(), [...keywords].sort(), 'one keyword-bar chip per keyword');
        },

        'page: the function panel documents, and the editor highlights, the same built-ins, each one the engine knows': async () => {
            const page = openPage(null);
            const documented = page.eval('BUILTIN_DOCS.flatMap(g => g.fns.map(f => f.name))');
            const html = fs.readFileSync(path.join(ROOT, 'web/playground/index.html'), 'utf8');
            const highlighted = html.match(/var builtins = '([A-Z_|]+)';/)[1].split('|');
            eq([...highlighted].sort(), [...documented].sort(), 'the same names');
            for (const name of ['PRINTF', 'FORMAT', 'TEXT', 'TRUNC', 'ALIGN_LEFT', 'ALIGN_RIGHT', 'ALIGN_CENTER', 'REGEX_FIND_ALL', 'LIST_DIR_NAMES', 'GET']) {
                assert(documented.includes(name), `${name} is documented`);
                eq(page.ctx.highlightSyntax(`${name}(x)`), `<span class="syn-fn">${name}</span>(x)\n`, `${name} highlighted`);
            }
            const engine = await loadEngine();
            const check = await engine.validate(documented.map(n => `${n}()`).join('\n'), { externals: page.eval('PLAYGROUND_EXTERNALS') });
            eq(check.problems.filter(p => p.kind === 'unknown-function'), [], 'every documented name is known to the engine');
        },

        'page: the core\'s built-in reference is generated from this panel (tools/builtin-docs.mjs)': async () => {
            // propertee2 --lsp gives the panel's signatures and texts: the generated table must be the panel's
            const { generate, OUTPUT } = await import(path.join(ROOT, 'tools/builtin-docs.mjs'));
            const html = fs.readFileSync(path.join(ROOT, 'web/playground/index.html'), 'utf8');
            eq(fs.readFileSync(OUTPUT, 'utf8') === generate(html), true,
                'crates/propertee-core/src/builtin/docs_data.rs is the panel\'s (run node tools/builtin-docs.mjs)');
        },

        'page: output lines do not force a layout each (the scroll follows once per frame)': async () => {
            const page = openPage(null, { output: true });
            for (let i = 0; i < 1000; i++) page.ctx.appendOutput(`line ${i}\n`);
            page.ctx.appendOutput('done\n', '#a6e3a1');
            assert(page.layoutReads === 0, `${page.layoutReads} layout reads while appending`);
            await sleep(40);
            assert(page.layoutReads === 1, `${page.layoutReads} layout reads after the frame`);
            assert(page.log.length === 1001 && page.log[0] === 'line 0\n' && page.log[1000] === 'done\n', page.log.slice(-2).join('|'));
        },

        'page: the output\'s width table is the engine\'s own (width.rs: zero-width first, then wide), read back exactly': async () => {
            eq(pageWidthTable(), widthTableLines(widthSegments()).join(','), 'WIDTH_TABLE (regenerate: node web/test/width-table.mjs --write)');
            const page = openPage(null);
            const one = page.eval('WIDE_CHAR'), run = new RegExp(`^(?:${page.eval('WIDE_RUN').source})$`, 'u');
            // the page's columns of a code point: wide, or zero-width (it stays in a wide run), or one
            const columns = cp => one.test(String.fromCodePoint(cp)) ? 2 : run.test(`一${String.fromCodePoint(cp)}`) ? 0 : 1;
            const segments = widthSegments();
            segments.forEach(([first, width], i) => {
                const last = (segments[i + 1]?.[0] ?? 0x110000) - 1;
                for (const cp of [first, last]) {
                    if (cp < 0xd800 || cp > 0xdfff) eq(columns(cp), width, `U+${cp.toString(16).toUpperCase()}`);
                }
            });
        },

        'page: wide characters keep the engine\'s columns in the output (each run boxed 2ch per wide character, the text unchanged)': async () => {
            const engine = await loadEngine();
            const page = openPage(engine, { output: true });
            const line = '[사과  ] [  漢字] [ＡＢ  ] [😀  ] [葛\u{E0100} ] [é  ] [é ] [가나다라마바사아자차]\n';
            page.ctx.appendOutput(line);
            page.ctx.appendOutput('plain ascii\n');
            page.ctx.appendOutput('Result: "👨‍👩‍👧"\n', '#a6e3a1');
            const shape = nodes => nodes.map(n => n.className === 'wide' ? [n.textContent, n.style.width] : n.childNodes ? shape(n.childNodes) : n.textContent);
            eq(shape(page.nodes), [
                '[', ['사과', '4ch'], '  ] [  ', ['漢字', '4ch'], '] [', ['ＡＢ', '4ch'], '  ] [', ['😀', '2ch'], '  ] [', ['葛\u{E0100}', '2ch'],
                ' ] [é  ] [é ] [', ['가나다라마바사아', '16ch'], ['자차', '4ch'], ']\n',
                'plain ascii\n',
                ['Result: "', ['👨‍👩‍👧', '6ch'], '"\n'],
            ], 'output nodes (a variation selector and the joiners stay in their run; é and e + U+0301 are left alone)');
            eq(page.log.join(''), `${line}plain ascii\nResult: "👨‍👩‍👧"\n`, 'the text, which a copy gives, is unchanged');
            if (!await interpreterPresent(engine)) return;
            // every box is as wide as the engine counts its text: ALIGN_LEFT pads to 40 columns
            const boxes = [];
            const collect = nodes => nodes.forEach(n => n.className === 'wide' ? boxes.push(n) : n.childNodes && collect(n.childNodes));
            collect(page.nodes);
            for (const box of boxes) {
                const padded = await engine.createRun('return ALIGN_LEFT(s, 40)', { props: { s: box.textContent } }, { out: () => {} }).done;
                eq(box.style.width, `${40 - (padded.result.length - box.textContent.length)}ch`, `the engine's columns of ${box.textContent}`);
            }
            // sample 25's table, run in the page: the Hangul name is boxed, the rest left as text
            page.nodes.length = 0;
            page.setScript(page.eval("examples['25_formatting']"));
            await page.ctx.run();
            const row = page.nodes.findIndex(n => n.className === 'wide');
            eq([shape(page.nodes.slice(row, row + 2)), shape(page.nodes.filter(n => n.className === 'wide'))], [[['사과', '4ch'], '        12      25,000\n'], [['사과', '4ch']]], 'sample 25');
        },

        'page: the in-memory FS keeps bytes, encoding text once as it is written (FILE_LINES reads are not quadratic)': async () => {
            const page = openPage(null);
            let encodes = 0;
            page.ctx.TextEncoder = class extends TextEncoder {
                encode(text) { encodes++; return super.encode(text); }
            };
            const host = page.ctx.createPlaygroundHost({ stdout() {}, stderr() {} });
            const line = 'héllo wörld, 0123456789 — ünïcode line\n';
            const big = line.repeat(Math.ceil((4 << 20) / line.length)); // over 4 MiB of UTF-8
            host.fs.writeFile('/data/big.txt', big);
            const want = new TextEncoder().encode(big);
            const chunks = [];
            for (let at = 0; ; at += 65536) {
                const chunk = host.fs.readAt('/data/big.txt', at, 65536);
                if (chunk.length === 0) break;
                chunks.push(Buffer.from(chunk));
            }
            assert(chunks.length > 64 && Buffer.concat(chunks).equals(Buffer.from(want)), `${chunks.length} chunks`);
            assert(host.fs.info('/data/big.txt').size === want.length && host.fs.list('/data')[0].size === want.length, 'sizes');
            assert(encodes === 1, `${encodes} encodes for one file version`);
            host.fs.appendFile('/data/big.txt', 'tail\n');   // only the text appended is encoded
            const tail = host.fs.readAt('/data/big.txt', want.length, 100);
            assert(Buffer.from(tail).toString() === 'tail\n' && encodes === 2, `${encodes} encodes after a write`);
            host.fs.delete('/data/big.txt');
            let missing = null;
            try { host.fs.readAt('/data/big.txt', 0, 10); } catch (e) { missing = e; }
            assert(missing !== null, 'a deleted file cannot be read from the cache');
            // through the engine: FILE_LINES streams the whole file in 64 KiB reads
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            host.fs.writeFile('/data/big.txt', big);
            encodes = 0;
            const lines = [];
            const started = performance.now();
            const outcome = await engine.createRun('n = 0\nloop l in FILE_LINES("/data/big.txt") infinite do\n    n = n + 1\nend\nPRINT(n)',
                {}, { ...host, out: l => lines.push(l) }).done;
            assert(outcome.ok && lines[0] === String(big.length / line.length), `${JSON.stringify(outcome)} ${lines}`);
            assert(encodes <= 1, `${encodes} encodes for FILE_LINES over ${want.length} bytes (${(performance.now() - started).toFixed(0)} ms)`);
        },

        'page: the in-memory FS holds files in other encodings as their bytes (fixture 197, spec v0.43.0)': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(null);
            const host = page.ctx.createPlaygroundHost({ stdout() {}, stderr() {} });
            const fixture = name => fs.readFileSync(path.join(ROOT, 'crates/propertee-core/tests/fixtures', name), 'utf8');
            const lines = [];
            const outcome = await engine.createRun(fixture('197_file_encodings.tee'), { props: { testDir: '/t197' } },
                { ...host, out: l => lines.push(`${l}\n`), err: l => lines.push(`${l}\n`) }).done;
            assert(outcome.ok, JSON.stringify(outcome));
            eq(lines.join(''), fixture('197_file_encodings.expected'), 'fixture 197 through the page host');
            // the bytes, as Java's x-windows-949 writes them: 한글 in EUC-KR, 똠 beyond it
            eq(Array.from(host.fs.readAt('/t197/h.txt', 0, 99)), [0x8c, 0x63, 0xb9, 0xe6, 0xb0, 0xa2, 0xc7, 0xcf], 'CP949 bytes');
            eq(host.fs.info('/t197/k.txt').size, 18, 'a size in bytes');
        },

        'page: results print in the script\'s key order and their numbers as the jar\'s JSON_FORMAT writes them': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            // indented, as the page prints results up to 64 levels deep
            const page = openPage(engine);
            page.setScript(ORDER_PROBES[0][0]);
            await page.ctx.run();
            assert(page.text().endsWith(`${ORDER_PROBES[0][1]}Finished with result: {\n  "v": [\n    1e+308,\n    -1e+308\n  ],\n  "o": {\n    "b": 1,\n    "10": 2,\n    "a": 3,\n    "2": 4\n  }\n}\n`), page.text());
            // compact (the same serializer): the jar's --result-only text, for every probe
            const pageEngine = await page.ctx.getEngine();
            for (const [source, out, jar] of ORDER_PROBES) {
                const lines = [];
                const outcome = await pageEngine.createRun(source, {}, page.ctx.createPlaygroundHost({ stdout: l => lines.push(`${l}\n`), stderr: () => {} })).done;
                eq([lines.join(''), page.ctx.teeStringify(outcome.result)], [out, jar], 'PRINT output and the compact result');
            }
            // a result deeper than 64 levels prints compact: also in the script's order (the jar, 3 runs)
            const deep = openPage(engine);
            deep.setScript('big = UNWRAP(JSON_PARSE("1e308"))\nd = {"z": [big, -big]}\nloop i in [1..70] do\n    d = {"10": i, "2": d}\nend\nreturn d');
            await deep.ctx.run();
            const jar = `${Array.from({ length: 70 }, (_, k) => `{"10":${70 - k},"2":`).join('')}{"z":[1e+308,-1e+308]}${'}'.repeat(70)}`;
            assert(deep.text().endsWith(`Finished with result: ${jar}\n`), deep.text().slice(-200));
        },

        'page: the variables panel shows paused values in the script\'s key order, and clears when the session ends': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine, { inspector: true });
            page.setScript(`${ORDER_PROBES[2][0].split('PRINT')[0]}o = {"b": 1, "10": 2, "a": 3, "2": 4}\nv = UNWRAP(JSON_PARSE("[1e308, -1e308]"))\ndebug\nPRINT("end")`);
            const done = page.ctx.startDebug();
            await pausedTimes(page, 1);
            page.ctx.debugContinue();
            await pausedTimes(page, 2);
            const html = page.element('variablesContent').innerHTML;
            const entry = (name, text) => `<div class="var-entry"><span class="var-name">${name}</span><span class="var-value type-object">${page.ctx.escapeHtml(text)}</span></div>`;
            // the panel's form is PRINT's (the jar's lines above) for these values
            const want = '<div class="var-scope-label">Globals</div>' + entry('r', ORDER_PROBES[2][1].split('\n')[1]) + entry('o', ORDER_PROBES[0][1].trim()) + entry('v', '[ 1e+308, -1e+308 ]');
            eq(html, want, 'globals in their order, values in the script\'s key order');
            assert(page.element('variablesSection').classList.contains('visible'), 'the panel is shown while paused');
            page.ctx.debugContinue();
            await done;
            assert(page.text().endsWith('end\nDebug session ended.\n'), page.text());
            eq([page.element('variablesContent').innerHTML, page.element('variablesSection').classList.contains('visible')], ['', false], 'cleared and hidden after the session');
        },

        'page: the variables panel shows empty containers as the jar\'s debugger does ([] and {})': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine, { inspector: true });
            page.setScript('a = []\nb = {}\nc = [[], {}]\nd = {"x": [], "y": {}}\nfunction f() do\n    la = []\n    lb = {}\n    debug\n    return 1\nend\nf()\nPRINT("end")');
            const done = page.ctx.startDebug();
            await pausedTimes(page, 1);
            page.ctx.debugContinue();
            await pausedTimes(page, 2);
            const html = page.element('variablesContent').innerHTML;
            const entry = (name, text) => `<div class="var-entry"><span class="var-name">${name}</span><span class="var-value type-object">${page.ctx.escapeHtml(text)}</span></div>`;
            // the jar's debugger at this pause (3 runs): `:vars` la = [], lb = {}; `:globals` a = [],
            // b = {}, c = [ [], {} ], d = { "x": [], "y": {} } (PRINT's form)
            for (const [name, text] of [['la', '[]'], ['lb', '{}'], ['a', '[]'], ['b', '{}'], ['c', '[ [], {} ]'], ['d', '{ "x": [], "y": {} }']]) {
                assert(html.includes(entry(name, text)), `${name}: ${html}`);
            }
            page.ctx.debugContinue();
            await done;
            assert(page.text().endsWith('end\nDebug session ended.\n'), page.text());
        },

        'page: a pause reads no file: an unread FILE_LINES array shows as a marker, and the run goes on as without the pause (the jar\'s debugger)': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine, { inspector: true });
            page.setScript('WRITE_FILE("/data/w.txt", "a\\nb\\n")\nx = FILE_LINES("/data/w.txt")\no = {"f": x}\ndebug\nWRITE_FILE("/data/w.txt", "c\\n")\nloop l in x do\n    PRINT(l)\nend');
            const done = page.ctx.startDebug();
            await pausedTimes(page, 1);
            page.ctx.debugContinue();
            await pausedTimes(page, 2);
            const html = page.element('variablesContent').innerHTML;
            const entry = (name, text) => `<div class="var-entry"><span class="var-name">${name}</span><span class="var-value type-object">${page.ctx.escapeHtml(text)}</span></div>`;
            const marker = "<lines of '/data/w.txt', not read yet>";
            assert(html.includes(entry('x', marker)) && html.includes(entry('o', `{ "f": ${marker} }`)), html);
            page.ctx.debugContinue();
            await done;
            // the jar's `-i` debugger (`:c` at the pause) and its DAP without a variables request
            assert(page.text().includes("Runtime error: Runtime Error at line 6:1: FILE_LINES() cannot read '/data/w.txt': it was rewritten after FILE_LINES() was called — call FILE_LINES() again"), page.text());
        },

        'page: Stop while paused ends the whole session with one click, also in a multi': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            // two workers that each stop at a `debug` statement: answering the first pause `quit`
            // ends only that pause (the jar's `:q`), and the other worker would pause next
            const page = openPage(engine, { inspector: true });
            page.setScript('function work(n) do\n    debug\n    return n\nend\nmulti r do\n    thread a: work(1)\n    thread b: work(2)\nend\nPRINT("after")');
            const done = page.ctx.startDebug();
            await pausedTimes(page, 1);
            page.ctx.debugContinue();
            await pausedTimes(page, 2); // worker a at its debug statement
            page.ctx.debugStop();
            const ended = await settled(done.then(() => 'ended'), 2000);
            if (ended !== 'ended') { page.ctx.debugStop(); await settled(done, 2000); } // leave nothing running
            eq([ended, page.pauses], ['ended', [1, 2]], 'one Stop, no pause after it');
            assert(page.text().endsWith('Execution stopped.\n') && !page.text().includes('after'), page.text());
            eq([page.toolbar.at(-1), page.element('variablesContent').innerHTML], ['idle', ''], 'idle, the panel cleared');
        },

        'page: the SHELL mocks keep the script\'s key order (SHELL_CTX env through the host and back)': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine);
            page.setScript('ctx = SHELL_CTX("/", {"B": "2", "10": "x", "A": "1", "2": "y"})\nPRINT(ctx.value.env)\nPRINT(TRIM(UNWRAP(SHELL(ctx, "env"))))\nPRINT(TRIM(UNWRAP(SHELL(ctx, "whoami"))))');
            await page.ctx.run();
            const env = [['USER', 'player'], ['HOME', '/home/player'], ['LANG', 'en_US.UTF-8'], ['PT_ENV', 'playground'], ['B', '2'], ['10', 'x'], ['A', '1'], ['2', 'y']];
            const want = `{ ${env.map(([k, v]) => `"${k}": '${v}'`).join(', ')} }\n${env.map(([k, v]) => `${k}=${v}`).join('\n')}\nplayer\n`;
            assert(page.text().includes(`Starting...\n${want}Finished with result: {}\n`), page.text());
        },

        'page: the in-memory FS fails with the kind and the path, so file errors read as the jar words them (spec v0.27.0)': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine);
            // the jar's texts in a directory laid out the same (as the engine check over Node fs
            // compares them); the playground's working directory is `/`
            const cases = [
                ['READ_FILE("/data/none.txt")', 'No such file or directory: /data/none.txt'], ['READ_FILE("/data/sub")', 'Is a directory'],
                ['READ_FILE("/data/a.txt/x")', 'Not a directory: /data/a.txt/x'], ['WRITE_FILE("/data/sub", "x")', 'Is a directory: /data/sub'],
                ['APPEND_FILE("/data/sub/", "x")', 'Is a directory: /data/sub'], ['WRITE_FILE("/data/a.txt/x", "x")', 'Not a directory: /data/a.txt/x'],
                ['DELETE_FILE("/data/sub")', 'is a directory: /data/sub'], ['DELETE_FILE("/data/none.txt")', 'No such file or directory: /data/none.txt'],
                ['DELETE_FILE("/data/a.txt/x")', 'Not a directory: /data/a.txt/x'], ['MKDIR("/data/a.txt")', 'File exists: /data/a.txt'],
                ['MKDIR("data/a.txt/x/y")', 'Not a directory: /data/a.txt/x'], ['LIST_DIR("/data/a.txt")', 'Not a directory: /data/a.txt'],
                ['LIST_DIR_NAMES("/none")', 'No such file or directory: /none'], ['READ_LINES("/data/sub")', 'Is a directory'],
                ['FILE_INFO("/data//none.txt")', 'No such file or directory: /data//none.txt'], ['READ_FILE("/data//none.txt")', 'No such file or directory: /data/none.txt'],
                ['READ_FILE("data/none.txt")', 'No such file or directory: data/none.txt'],
            ];
            page.setScript(`WRITE_FILE("/data/a.txt", "x")\nMKDIR("/data/sub")\n${cases.map(([call]) => `PRINT(${call}.value)`).join('\n')}\nPRINT(LEN(LIST_DIR("data").value), FILE_EXISTS("data/a.txt"))`);
            await page.ctx.run();
            const want = `Starting...\n${cases.map(([, text]) => `${text}\n`).join('')}2 true\nFinished with result: {}\n`;
            assert(page.text().includes(want), page.text());
        },

        'page: a module of the virtual repository can import another; the script shares its globals, and an error in it names it (spec v0.47.0)': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            const page = openPage(engine);
            // util.strings as edited in its "module:" entry
            const edit = line => page.eval(`PLAYGROUND_MODULES['util.strings'] = ${JSON.stringify(`import util.tax as t\n${line}\nfunction bill(n) do\n    return "total " + t::apply(n)\nend`)}`);
            edit('');
            page.setScript('import util.strings as str\nimport util.tax as tax\ntax::configure(0.5)\nPRINT(str::bill(100))');
            await page.ctx.run();
            assert(page.text().includes('Starting...\ntotal 150\nFinished with result: {}\n'), page.text());
            page.log.length = 0;
            edit('import util.none as n');
            await page.ctx.run();
            assert(page.text().includes("Runtime Error at module:util.strings line 2:1: Module 'util.none' was not found"), page.text());
        },

        'page: Stop aborts a running computation and a SLEEP': async () => {
            const engine = await loadEngine();
            if (!(await interpreterPresent(engine))) return;
            for (const script of ['i = 0\nloop true infinite do\n    i = i + 1\nend', 'SLEEP(600000)']) {
                const page = openPage(engine);
                page.setScript(script);
                const running = page.ctx.run();
                await sleep(50);
                page.ctx.debugStop();
                await running;
                assert(page.text().includes('Execution stopped.'), page.text());
            }
        },
    };
}

if (import.meta.url === `file://${process.argv[1]}`) {
    const i = process.argv.indexOf('--wasm');
    const wasm = path.resolve(i >= 0 ? process.argv[i + 1] : path.join(ROOT, 'dist/wasm/propertee.wasm'));
    const engine = glue.load(wasm);
    console.log(`interpreter ${(await interpreterPresent(await engine)) ? 'present' : 'missing (runs trap)'}`);
    let failed = 0;
    for (const [name, fn] of Object.entries(pageTests(() => engine))) {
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
