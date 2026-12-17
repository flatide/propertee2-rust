// ProperTee wasm glue — a dependency-free ES module, the same file for browsers and Node.
// It drives crates/propertee-wasm (propertee.wasm) through the C ABI specified in
// crates/propertee-wasm/ABI.md: strings in linear memory, a poll loop, host calls and requests.
//
//   import { load } from './propertee.js';
//   const pt = await load();                        // ./propertee.wasm next to this file
//   const run = pt.createRun('PRINT("hi")', {}, { out: line => console.log(line) });
//   const outcome = await run.done;                 // { ok, result, ... } | { ok: false, error, handler? }
//
// A failed run whose `onerror` handler ran (spec v0.37.0) has `handler` beside `error` — how the
// handler ended and what it returned. Its error was reported before the handler started, as the
// line `Runtime error: <positioned>` on `err`, so a host that shows a run's error itself skips one
// with `handler`. Lines and columns count from 1 everywhere (ABI revision 2).
//
// Every run gets its own instance of the compiled module (the module is compiled once): the wasm
// build aborts on panic, and a trapped instance is unusable, so runs never share a fate.
//
// Script values reach the host as JSON values (ABI.md §Values). By default their objects are
// plain JS objects, which list integer-like keys ("2", "10") first, while ProperTee keeps
// insertion order; `load(source, { ordered: true })` decodes the objects of values as Maps in the
// script's order instead (outcome values, external-function arguments, debug-snapshot values). The
// PT-JSON text is there in both modes — `outcome.resultJson`, and `argsJson` / `snapshotJson` in
// the second argument of an external / `debugBreak` — and `parsePtJson` decodes such text into
// Maps. Values the host sends (cfg, external results) may hold Maps in either mode (`hostJson`).

const ABI = 2;
const DONE = 0, WAIT_HOST = -1, ABORTED = -2, YIELD = -3, BUSY = -5;
/** The engine's own outcome of an aborted run (also given when Stop came before the first poll). */
const abortedOutcome = () => ({ ok: false, error: { kind: 'aborted', message: 'Run aborted' } });
const REPLY_OK = 0, REPLY_ERR = 1;
const enc = new TextEncoder();
// ignoreBOM: a line that starts with U+FEFF keeps it, as the jar prints it (the WHATWG default
// drops it); the engine's JSON texts never start with one
const dec = new TextDecoder('utf-8', { ignoreBOM: true });
const IS_NODE = typeof process === 'object' && process?.versions?.node != null && typeof window === 'undefined';

/** An error a host function throws to choose what the run sees (ABI.md §Calls): its io error
 *  kind, its message — for a file operation the path that failed, which the engine words as Java
 *  does (`No such file or directory: <path>`, spec v0.27.0) — and, optionally, a reason of the
 *  host's own (the C library's text, such as `Operation not permitted`) in place of the kind's. */
export function hostError(kind, message, reason) {
    const e = new Error(message);
    e.kind = kind;
    e.ptMessage = message;
    if (reason != null) e.ptReason = String(reason);
    return e;
}

// Node fs error codes: the io error kinds, and the reasons of those Java names by the C
// library's text (EPERM is not an AccessDeniedException there)
const CODE_KINDS = {
    ENOENT: 'NotFound', EACCES: 'PermissionDenied', EEXIST: 'AlreadyExists',
    EISDIR: 'IsADirectory', ENOTDIR: 'NotADirectory', ENOTEMPTY: 'DirectoryNotEmpty', EINVAL: 'InvalidInput',
};
const CODE_REASONS = { EPERM: 'Operation not permitted' };
const errorKind = e => (e && (e.kind || CODE_KINDS[e.code])) || 'Other';
/** The path of a Node fs error the engine words itself (a path's failure), else undefined. */
const fsErrorPath = e => (e && e.ptMessage === undefined && typeof e.path === 'string' && e.code !== 'EINVAL'
    && (Object.hasOwn(CODE_KINDS, e.code) || Object.hasOwn(CODE_REASONS, e.code)) ? e.path : undefined);
const errorText = e => String((e && (e.ptMessage ?? fsErrorPath(e) ?? e.message)) ?? e);
const errorReason = e => e?.ptReason ?? (fsErrorPath(e) === undefined ? undefined : CODE_REASONS[e.code]);
/** A bad argument `v` as a TypeError message shows it. */
const describe = v => (typeof v === 'string' ? `'${v}'` : typeof v === 'bigint' ? `${v}n` : Array.isArray(v) ? 'an array'
    : typeof v === 'function' ? 'a function' : v !== null && typeof v === 'object' ? 'an object' : String(v));
/** The largest `u32`: the engine's limit for a stack budget and a line number. */
const U32_MAX = 0xffffffff;

// ---- loading ---------------------------------------------------------------------------------

/** Compile propertee.wasm (a URL, path, bytes, Response or WebAssembly.Module; default: next to
 *  this file) and open an engine on it. Options:
 *  - `instantiate(module, imports)` replaces `WebAssembly.instantiate` (a worker, a test double);
 *    `source` is then passed through as is.
 *  - `ordered: true` decodes the objects of script values as Maps, in the script's key order
 *    (`Engine.ordered`; see the header).
 *  - `stackBudget`: the `cfg.stackBudget` of every run whose cfg sets none (ABI.md §Config): a
 *    number of bytes, or `'auto'` (the default) — `SMALL_STACK_BUDGET` in a browser worker
 *    (`inWorker()`), the engine's default (sized for a main thread's stack) elsewhere. An explicit
 *    `stackBudget: undefined` (or `null`) gives the engine's default everywhere. */
export async function load(source = new URL('./propertee.wasm', import.meta.url), options = {}) {
    stackBudgetOption(options); // a bad option fails before the compile
    const instantiate = options.instantiate || ((module, imports) => WebAssembly.instantiate(module, imports));
    return Engine.create(options.instantiate ? await source : await compile(source), instantiate, options);
}

/** `cfg.stackBudget` for a small JS stack: the glue's default (`stackBudget: 'auto'`) picks it in
 *  a browser worker.
 *  Measured with the recursion shapes of `web/test/depth-probe.mjs` (part D: the largest budget
 *  whose runaway recursion still ends with the depth error instead of a trap): in Chrome 154 on
 *  macOS that limit is 487 KiB on the main thread but 247 KiB in a dedicated worker, which has
 *  about half the stack (2026-11-17, two runs) — the engine's default of 256 KiB does not fit there
 *  (four shapes trap below it), this budget does with 1.54x; on a 500 KB V8 stack
 *  (`node --stack-size=500`; 2026-11-17) the default traps for some shapes, this budget in none
 *  and in no V8 tier (engine-checks.mjs), with 1.09x to spare in the lowest process seen. */
export const SMALL_STACK_BUDGET = 160 * 1024;

/** True in a browser worker (dedicated, shared or service worker: a WorkerGlobalScope), whose JS
 *  stack can be smaller than a main thread's (Chrome's dedicated workers: about half). Node's
 *  worker_threads are not browser workers (their stack is 4 MB by default). */
export function inWorker() {
    return typeof WorkerGlobalScope === 'function' && globalThis instanceof WorkerGlobalScope;
}

/** The `stackBudget` load option as the cfg value runs get (`undefined`: the engine's default).
 *  Without the option it is `'auto'`; an explicit `undefined` or `null` is the engine's default.
 *  A number must be one the engine takes (0 to 4294967295), or every run would be a `config`
 *  outcome. */
function stackBudgetOption(options) {
    const v = 'stackBudget' in Object(options) ? options.stackBudget : 'auto';
    if (v === undefined || v === null) return undefined;
    if (v === 'auto') return inWorker() ? SMALL_STACK_BUDGET : undefined;
    if (Number.isInteger(v) && v >= 0 && v <= U32_MAX) return v;
    throw new TypeError(`options.stackBudget must be 'auto' or a whole number of bytes from 0 to ${U32_MAX}, got ${describe(v)}`);
}

async function compile(source) {
    source = await source;
    if (source instanceof WebAssembly.Module) return source;
    if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) return WebAssembly.compile(source);
    if (typeof Response === 'function' && source instanceof Response) {
        if (!source.ok) throw new Error(`cannot load propertee.wasm: HTTP ${source.status}`);
        const typed = (source.headers.get('content-type') || '').startsWith('application/wasm');
        return typed && WebAssembly.compileStreaming ? WebAssembly.compileStreaming(source)
            : WebAssembly.compile(await source.arrayBuffer());
    }
    const url = source instanceof URL ? source : null;
    const remote = /^https?:/i.test(url ? url.protocol : String(source));
    if (IS_NODE && !remote) {
        const { readFile } = await import('node:fs/promises');
        return WebAssembly.compile(await readFile(url ?? String(source)));
    }
    return compile(await fetch(source));
}

// ---- instances -------------------------------------------------------------------------------

/** Thrown inside the glue when an export traps; turned into a `trap` outcome. */
class Trap extends Error {}

const randomBits = new Uint32Array(2);
function randomDouble() {
    if (globalThis.crypto?.getRandomValues) {
        globalThis.crypto.getRandomValues(randomBits);
        return (randomBits[0] * 2097152 + (randomBits[1] >>> 11)) / 9007199254740992; // 53 bits
    }
    return Math.random();
}

/** One instance: its exports, its runs by handle, and the pending `call` reply. */
class Instance {
    static async create(module, instantiate) {
        const inst = new Instance();
        const { exports } = await instantiate(module, { pt_host: inst.imports() });
        inst.ex = exports;
        return inst;
    }

    constructor() {
        this.ex = null;
        this.runs = new Map();
        this.creating = null; // the run whose pt_run_new is in progress (imports before the handle)
        this.reply = null;
        this.panic = null;
        this.dead = null; // the trap message once an export trapped: the instance is unusable
        this.depth = 0; // export calls in progress (host callbacks may call exports again)
    }

    bytes(ptr, len) {
        return new Uint8Array(this.ex.memory.buffer, ptr >>> 0, len >>> 0);
    }

    text(ptr, len) {
        return dec.decode(this.bytes(ptr, len));
    }

    /** Call an export; any exception is a trap that kills the instance. A `panic` report belongs
     *  to the outermost call it came in (a failed allocation the engine could do without is
     *  reported too, and must not explain a later trap). */
    guard(fn) {
        if (this.dead) throw new Trap(this.dead);
        if (this.depth++ === 0) this.panic = null;
        try {
            return fn(this.ex);
        } catch (e) {
            this.dead = this.panic || `engine trap: ${e && e.message ? e.message : e}`; // later calls report it too
            throw new Trap(this.dead);
        } finally {
            this.depth--;
        }
    }

    /** Copy `strings` into fresh buffers, call `fn(ex, ptr0, len0, ptr1, len1, …)`, free them. */
    withStrings(strings, fn) {
        return this.guard(ex => {
            const bufs = strings.map(s => {
                const b = enc.encode(s);
                const p = ex.pt_alloc(b.length);
                if (p === 0) throw new Error(`out of memory: ${b.length} bytes of input do not fit`);
                this.bytes(p, b.length).set(b);
                return [p, b.length];
            });
            const result = fn(ex, ...bufs.flat()); // a trap here skips the frees: the instance is dead
            for (const [p, n] of bufs) ex.pt_free(p, n);
            return result;
        });
    }

    result(len) {
        return this.text(this.ex.pt_result_ptr(), len);
    }

    imports() {
        const ctx = h => this.runs.get(h) || this.creating;
        return {
            now_ms: () => performance.now(),
            wall_ms: () => Date.now(),
            tz_offset_min: ms => -new Date(ms).getTimezoneOffset() || 0,
            random: randomDouble,
            out: (h, p, n) => ctx(h)?.line('out', this.text(p, n)),
            err: (h, p, n) => ctx(h)?.line('err', this.text(p, n)),
            call: (h, p, n) => {
                const run = ctx(h);
                if (!run) return -1;
                this.reply = hostCall(run.host, this.text(p, n));
                return this.reply.length;
            },
            reply: dst => {
                const r = this.reply || new Uint8Array(0);
                this.reply = null;
                this.bytes(dst, r.length).set(r);
            },
            request: (h, req, p, n) => {
                const run = ctx(h);
                if (!run) return 0;
                run.dispatch(req, this.text(p, n));
                return 1;
            },
            panic: (p, n) => { this.panic = this.text(p, n); },
        };
    }
}

// ---- PT-JSON values (ABI.md §Values) ---------------------------------------------------------

/** Whether the object `v` is a Map, also one of another realm (an iframe's, a vm context's), by
 *  Map's own brand check: a Proxy (even of a Map) or an object tagged 'Map' is not one, and
 *  JSON.stringify's rules write it as an object. The tag test keeps the throwing check to those. */
function isMap(v) {
    if (!(v instanceof Map) && Object.prototype.toString.call(v) !== '[object Map]') return false;
    try {
        Map.prototype.has.call(v);
        return true;
    } catch {
        return false;
    }
}

/** JSON text of a JS value sent to the engine (cfg, host-function results, call replies) —
 *  JSON.stringify, except that ±Infinity is written ±1e999, which the engine's JSON parser reads
 *  as ±Infinity, so the engine refuses it as a host's number the language cannot hold (ABI.md
 *  §Values; NaN stays null: the glue refuses it itself where the engine would, `nanRefusal`), and
 *  that a Map is an object with the Map's keys (`String(key)`) in the Map's order, which a plain
 *  object cannot keep for integer-like keys. A value of plain objects, arrays and finite
 *  primitives takes JSON.stringify itself; any other `writeJson`, JSON.stringify's rules written
 *  out without recursion (the engine reads json::MAX_DEPTH, 1,000 levels; deeper is refused).
 *  `undefined` for a value JSON cannot represent at the top level. */
export function hostJson(value) {
    return plainJson(value) ? JSON.stringify(value) : writeJson(value);
}

/** Whether JSON.stringify(root) is already root's PT-JSON: `root` holds only plain objects,
 *  arrays and primitives other than ±Infinity — no Map, no other class instance, no `toJSON`
 *  (iterative; each object visited once). */
function plainJson(root) {
    const stack = [root];
    const seen = new Set();
    while (stack.length > 0) {
        const v = stack.pop();
        if (v === Infinity || v === -Infinity) return false;
        if (v === null || typeof v !== 'object' || seen.has(v)) continue;
        const array = Array.isArray(v);
        if (!array) {
            const proto = Object.getPrototypeOf(v);
            if (proto !== Object.prototype && proto !== null) return false;
        }
        if (typeof v.toJSON === 'function') return false;
        seen.add(v);
        for (const item of array ? v : Object.values(v)) stack.push(item);
    }
    return true;
}

/** JSON.stringify's SerializeJSONProperty, steps 2 and 4: `toJSON`, then boxed primitives. */
function jsonValue(v, key) {
    if ((v !== null && typeof v === 'object') || typeof v === 'bigint') {
        const toJSON = v.toJSON;
        if (typeof toJSON === 'function') v = toJSON.call(v, key);
    }
    if (v instanceof Number) return Number(v);
    if (v instanceof String) return String(v);
    if (v instanceof Boolean || v instanceof BigInt) return v.valueOf();
    return v;
}

const SKIP = Symbol('skip');

/** The JSON of a scalar; `null` for a container; SKIP for undefined, a function or a symbol. */
function scalarJson(v) {
    if (v === null) return 'null';
    switch (typeof v) {
        case 'string': return JSON.stringify(v);
        case 'number': return Number.isFinite(v) ? String(v) : v === Infinity ? '1e999' : v === -Infinity ? '-1e999' : 'null';
        case 'boolean': return v ? 'true' : 'false';
        case 'bigint': throw new TypeError('Do not know how to serialize a BigInt');
        case 'object': return null;
        default: return SKIP;
    }
}

/** JSON.stringify(root) with ±Infinity as ±1e999 and Maps as objects, without recursion: one
 *  frame per open container. A cycle is a TypeError, as in JSON.stringify. */
function writeJson(root) {
    const out = [];
    const frames = [];
    const open = new Set();
    let value = jsonValue(root, '');
    let text = scalarJson(value);
    if (text === SKIP) return undefined;
    for (;;) {
        if (text !== null) {
            out.push(text);
        } else {
            if (open.has(value)) throw new TypeError('Converting circular structure to JSON');
            open.add(value);
            const array = Array.isArray(value), map = !array && isMap(value);
            out.push(array ? '[' : '{');
            const it = array ? Array.prototype.entries.call(value) : map ? Map.prototype.entries.call(value) : Object.keys(value)[Symbol.iterator]();
            frames.push({ c: value, array, map, n: 0, it });
        }
        // the next member of the innermost open container
        for (;;) {
            const f = frames.at(-1);
            if (!f) return out.join('');
            const step = f.it.next();
            if (step.done) {
                out.push(f.array ? ']' : '}');
                open.delete(f.c);
                frames.pop();
                continue;
            }
            const [key, raw] = f.array || f.map ? [String(step.value[0]), step.value[1]] : [step.value, f.c[step.value]];
            value = jsonValue(raw, key);
            text = scalarJson(value);
            if (f.array) {
                if (f.n++ > 0) out.push(',');
                if (text === SKIP) text = 'null';
            } else {
                if (text === SKIP) continue;
                out.push(`${f.n++ > 0 ? ',' : ''}${JSON.stringify(key)}:`);
            }
            break;
        }
    }
}

/** A plain name in a value's path (Java `TeeFormat.member`): written as it is, any other key as
 *  JSON writes a string. */
const PLAIN_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

/** The first number JSON has no form for (±Infinity, NaN) in the host value `root`, in the order
 *  hostJson writes it, as `{ path, number }`, or null — the engine's `first_non_finite` (Java
 *  `TeeFormat.firstNonFinite`): the path starts at `name` and goes down one member at a time, an
 *  array's 1-based (`value.list.2`), a key that is not a plain name quoted (`value."my key"`); the
 *  number as PRINT shows it. `key` is the root's key for `toJSON`. Iterative. */
function firstNonFinite(root, name, key = '') {
    const frames = []; // open containers: { c, it, array, map, n, member }
    const open = new Set();
    let value = jsonValue(root, key);
    for (;;) {
        if (typeof value === 'number' && !Number.isFinite(value)) {
            const number = Number.isNaN(value) ? 'NaN' : value > 0 ? 'Infinity' : '-Infinity';
            return { path: [name, ...frames.map(f => f.member)].join('.'), number };
        }
        if (value !== null && typeof value === 'object' && !open.has(value)) {
            open.add(value);
            const array = Array.isArray(value), map = !array && isMap(value);
            const it = array ? Array.prototype.entries.call(value) : map ? Map.prototype.entries.call(value) : Object.keys(value)[Symbol.iterator]();
            frames.push({ c: value, it, array, map, n: 0, member: null });
        }
        // the next member of the innermost open container
        for (;;) {
            const f = frames.at(-1);
            if (!f) return null;
            const step = f.it.next();
            if (step.done) {
                open.delete(f.c);
                frames.pop();
                continue;
            }
            const [k, raw] = f.array || f.map ? [String(step.value[0]), step.value[1]] : [step.value, f.c[step.value]];
            value = jsonValue(raw, k);
            // JSON.stringify leaves such a member of an object out (an array's is null)
            if (!f.array && (value === undefined || typeof value === 'function' || typeof value === 'symbol')) continue;
            f.n++;
            f.member = f.array ? String(f.n) : PLAIN_NAME.test(k) ? k : JSON.stringify(k);
            break;
        }
    }
}

/** The engine's refusal of a host value whose first non-finite number (firstNonFinite) is NaN,
 *  which JSON cannot carry (hostJson writes null): `<path> is NaN, which ProperTee numbers cannot
 *  represent` (Java `Values.hostNonFinite`, spec v0.36.0); null for any other value — ±Infinity
 *  goes to the engine as ±1e999 and is refused there with the same words. */
function nanRefusal(found) {
    return found && found.number === 'NaN' ? `${found.path} is NaN, which ProperTee numbers cannot represent` : null;
}

/** nanRefusal for a cfg's `props`, as the engine adopts them: one property at a time in their
 *  order, each named by its key, the first one that holds a non-finite number deciding. */
function propsRefusal(props) {
    props = jsonValue(props, 'props');
    if (props === null || typeof props !== 'object' || Array.isArray(props)) return null;
    const entries = isMap(props) ? [...Map.prototype.entries.call(props)].map(([k, v]) => [String(k), v]) : Object.keys(props).map(k => [k, props[k]]);
    for (const [k, v] of entries) {
        const found = firstNonFinite(v, k, k);
        if (found) return nanRefusal(found);
    }
    return null;
}

/** JSON's number grammar (sticky). */
const NUMBER = /-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?/y;
/** What ends the plain run of a JSON string: a quote, a backslash or a control character. */
const STRING_SPECIAL = /["\\\u0000-\u001f]/g;

const isSpace = c => c === 0x20 || c === 0x0a || c === 0x0d || c === 0x09;

function skipSpace(text, i) {
    while (isSpace(text.charCodeAt(i))) i++;
    return i;
}

/** What is at `i`, for an error message. */
const found = (text, i) => (i < text.length ? `'${text[i]}' at position ${i}` : `end of text at position ${i}`);

/** The index past the string literal whose opening quote is at `i`, negated when the literal
 *  holds an escape (so it needs decoding). */
function stringEnd(text, i) {
    let escaped = false;
    for (let j = i + 1; ;) {
        STRING_SPECIAL.lastIndex = j;
        if (!STRING_SPECIAL.test(text)) throw new SyntaxError(`unterminated string at position ${i}`);
        const k = STRING_SPECIAL.lastIndex - 1;
        const c = text.charCodeAt(k);
        if (c === 0x22) return escaped ? -(k + 1) : k + 1;
        if (c !== 0x5c) throw new SyntaxError(`unescaped control character at position ${k}`);
        escaped = true;
        j = k + 2;
    }
}

/** The string literal at `i` and the index past it (escapes decoded, and checked, by JSON.parse). */
function readString(text, i) {
    const end = stringEnd(text, i);
    return end > 0 ? [text.slice(i + 1, end - 1), end] : [JSON.parse(text.slice(i, -end)), -end];
}

/** A number, `true`, `false` or `null` at `i` and the index past it. */
function readLiteral(text, i) {
    if (text.startsWith('true', i)) return [true, i + 4];
    if (text.startsWith('false', i)) return [false, i + 5];
    if (text.startsWith('null', i)) return [null, i + 4];
    NUMBER.lastIndex = i;
    if (!NUMBER.test(text)) throw new SyntaxError(`unexpected ${found(text, i)}`);
    return [Number(text.slice(i, NUMBER.lastIndex)), NUMBER.lastIndex];
}

/** Decode PT-JSON text — what the engine sends: an outcome, a request, or one value's raw text
 *  (`outcome.resultJson`, an external's `argsJson`, a pause's `snapshotJson`) — as JSON.parse
 *  does, except that every object becomes a Map in the text's key order, the order the script
 *  sees (a plain object lists integer-like keys first). ±1e999 is ±Infinity; arrays, strings,
 *  numbers, booleans and null are JSON.parse's. Accepts exactly JSON (anything else is a
 *  SyntaxError). Iterative: a script can build a value nested deeper than the JS stack allows
 *  (JSON_PARSE stops at json::MAX_DEPTH, 1,000 levels; other values have no limit). */
export function parsePtJson(text) {
    text = String(text);
    const stack = []; // open containers: { c, key } (key: the pending member's key of a Map)
    let i = 0;
    for (;;) {
        let value;
        i = skipSpace(text, i);
        const c = text.charCodeAt(i);
        if (c === 0x7b || c === 0x5b) { // { [
            i = skipSpace(text, i + 1);
            const map = c === 0x7b;
            if (text.charCodeAt(i) === (map ? 0x7d : 0x5d)) {
                value = map ? new Map() : [];
                i++;
            } else {
                const frame = { c: map ? new Map() : [], key: null };
                if (map) i = memberKey(text, i, frame);
                stack.push(frame);
                continue;
            }
        } else if (c === 0x22) {
            [value, i] = readString(text, i);
        } else {
            [value, i] = readLiteral(text, i);
        }
        // the value completes the open containers it closes
        for (;;) {
            const top = stack.at(-1);
            if (!top) {
                i = skipSpace(text, i);
                if (i < text.length) throw new SyntaxError(`unexpected ${found(text, i)}`);
                return value;
            }
            if (top.key === null) top.c.push(value);
            else top.c.set(top.key, value);
            i = skipSpace(text, i);
            const d = text.charCodeAt(i);
            if (d === 0x2c) { // ,
                i = skipSpace(text, i + 1);
                if (top.key !== null) i = memberKey(text, i, top);
                break;
            }
            if (d !== (top.key === null ? 0x5d : 0x7d)) throw new SyntaxError(`unexpected ${found(text, i)}`);
            i++;
            stack.pop();
            value = top.c;
        }
    }
}

/** Read a member's `"key":` at `i` into `frame.key`; returns the index past the colon. */
function memberKey(text, i, frame) {
    if (text.charCodeAt(i) !== 0x22) throw new SyntaxError(`expected a key, found ${found(text, i)}`);
    let end;
    [frame.key, end] = readString(text, i);
    end = skipSpace(text, end);
    if (text.charCodeAt(end) !== 0x3a) throw new SyntaxError(`expected ':', found ${found(text, end)}`);
    return end + 1;
}

/** The index past the JSON value at `i` (not checked: the engine's text is valid). */
function valueEnd(text, i) {
    let depth = 0;
    for (;;) {
        i = skipSpace(text, i);
        const c = text.charCodeAt(i);
        if (c === 0x22) i = Math.abs(stringEnd(text, i));
        else if (c === 0x7b || c === 0x5b) {
            depth++;
            i++;
            continue;
        } else if (c === 0x7d || c === 0x5d) {
            depth--;
            i++;
        } else if (c === 0x2c || c === 0x3a) {
            i++;
            continue;
        } else i = readLiteral(text, i)[1];
        if (depth === 0) return i;
    }
}

/** The `[from, to)` text range of each member of the object text `text`, by key. */
function memberRanges(text) {
    const ranges = new Map();
    let i = skipSpace(text, 0);
    if (text.charCodeAt(i) !== 0x7b) return ranges;
    i = skipSpace(text, i + 1);
    while (text.charCodeAt(i) === 0x22) {
        const frame = {};
        const from = skipSpace(text, memberKey(text, i, frame));
        const to = valueEnd(text, from);
        ranges.set(frame.key, [from, to]);
        i = skipSpace(text, to);
        if (text.charCodeAt(i) === 0x2c) i = skipSpace(text, i + 1);
    }
    return ranges;
}

/** Set an own enumerable property (also one named `__proto__`, as JSON.parse does). */
function setOwn(o, key, value) {
    if (key === '__proto__') Object.defineProperty(o, key, { value, writable: true, enumerable: true, configurable: true });
    else o[key] = value;
}

/** Which members of a host-facing object hold PT values: VALUE marks a value; `'*'` stands for
 *  every key, `[spec]` for every element. */
const VALUE = 1;
const OUTCOME_VALUES = { result: VALUE, returnValue: VALUE, echo: VALUE, handler: { value: VALUE } };
const REQUEST_VALUES = {
    external: { args: VALUE },
    debug: { snapshot: { returns: [{ value: VALUE }], vars: { '*': VALUE }, globals: { '*': VALUE } } },
};

/** A parsePtJson result shaped like JSON.parse's except for its PT values (`spec`): the envelope's
 *  objects (an outcome, an error, a request, a snapshot, a call-stack frame, the `vars` and
 *  `globals` scopes, whose keys are identifiers) are plain again, the values keep their Maps.
 *  Envelopes are shallow, so this may recurse. */
function envelope(v, spec) {
    if (spec === VALUE) return v;
    if (v instanceof Map) {
        const o = {};
        const sub = spec !== null && typeof spec === 'object' && !Array.isArray(spec) ? spec : {};
        for (const [k, x] of v) setOwn(o, k, envelope(x, Object.hasOwn(sub, k) ? sub[k] : sub['*']));
        return o;
    }
    return Array.isArray(v) ? v.map(x => envelope(x, Array.isArray(spec) ? spec[0] : undefined)) : v;
}

/** The outcome object of the outcome JSON `text`: JSON.parse's, or with `ordered` the values as
 *  Maps. Each value member `name` gets a non-enumerable twin `nameJson` (`resultJson`, …) with its
 *  PT-JSON text, found when first read, and so does the value an `onerror` handler returned
 *  (`handler.valueJson`); JSON.stringify(outcome), spreads and structured clones leave them out. */
function outcomeOf(text, ordered) {
    const outcome = ordered ? envelope(parsePtJson(text), OUTCOME_VALUES) : JSON.parse(text);
    let ranges = null;
    const textOf = name => {
        ranges ??= memberRanges(text);
        const [from, to] = ranges.get(name);
        return text.slice(from, to);
    };
    for (const name of ['result', 'returnValue', 'echo']) {
        if (Object.hasOwn(outcome, name)) Object.defineProperty(outcome, `${name}Json`, { configurable: true, get: () => textOf(name) });
    }
    if (Object.hasOwn(outcome, 'handler')) {
        Object.defineProperty(outcome.handler, 'valueJson', {
            configurable: true,
            get: () => {
                const handler = textOf('handler');
                const [from, to] = memberRanges(handler).get('value');
                return handler.slice(from, to);
            },
        });
    }
    return outcome;
}

/** A request object of the request JSON `text` (§Requests), with `ordered` its values as Maps. */
function requestOf(text, ordered) {
    if (!ordered) return JSON.parse(text);
    const parsed = parsePtJson(text);
    const kind = parsed instanceof Map ? parsed.get('kind') : undefined;
    return envelope(parsed, typeof kind === 'string' && Object.hasOwn(REQUEST_VALUES, kind) ? REQUEST_VALUES[kind] : undefined);
}

/** The second argument of a host function or `debugBreak`: `{ signal }` and a getter `name`
 *  with the PT-JSON text of the request's member `member` (found when first read). */
function hostContext(signal, text, member, name) {
    let raw;
    return {
        signal,
        get [name]() {
            if (raw === undefined) {
                const [from, to] = memberRanges(text).get(member);
                raw = text.slice(from, to);
            }
            return raw;
        },
    };
}

// ---- synchronous host operations (ABI.md §Calls) ---------------------------------------------

function okReply(value) {
    if (value instanceof Uint8Array) {
        const out = new Uint8Array(value.length + 1);
        out[0] = REPLY_OK;
        out.set(value, 1);
        return out;
    }
    const json = enc.encode(hostJson(value === undefined ? null : value) ?? 'null');
    const out = new Uint8Array(json.length + 1);
    out[0] = REPLY_OK;
    out.set(json, 1);
    return out;
}

function errReply(kind, message, reason) {
    const json = enc.encode(JSON.stringify(reason === undefined ? { kind, message } : { kind, message, reason }));
    const out = new Uint8Array(json.length + 1);
    out[0] = REPLY_ERR;
    out.set(json, 1);
    return out;
}

const NO_FILES = 'file I/O is not available in this environment';

/** `host.fs.readAt`'s answer as a fresh byte array: a Uint8Array/Buffer, ArrayBuffer, other typed
 *  array or DataView, an array of bytes, or a string (its UTF-8); null/undefined = no bytes. */
function bytesOf(v) {
    if (v == null) return new Uint8Array(0);
    if (typeof v === 'string') return enc.encode(v);
    if (v instanceof ArrayBuffer) return new Uint8Array(v.slice(0));
    if (ArrayBuffer.isView(v)) return new Uint8Array(v.buffer.slice(v.byteOffset, v.byteOffset + v.byteLength));
    return Uint8Array.from(v);
}

/** One `call`: the request JSON → reply bytes. Host exceptions become error replies. */
export function hostCall(host, text) {
    let req;
    try {
        req = JSON.parse(text);
    } catch {
        return errReply('InvalidInput', 'malformed host request');
    }
    try {
        return okReply(platformOp(host || {}, req));
    } catch (e) {
        return errReply(errorKind(e), errorText(e), errorReason(e));
    }
}

function platformOp(host, req) {
    if (req.op === 'env') {
        const env = host.env;
        const v = typeof env === 'function' ? env(req.name)
            : env && Object.prototype.hasOwnProperty.call(env, req.name) ? env[req.name] : undefined;
        return v == null ? null : String(v);
    }
    if (req.op === 'module.resolve') {
        if (typeof host.resolveModule !== 'function') throw hostError('Other', 'this host does not resolve modules');
        const found = host.resolveModule({ moduleId: req.moduleId, version: req.version ?? null });
        if (found && typeof found.then === 'function') throw hostError('Other', 'resolveModule must answer synchronously');
        return found ?? null;
    }
    const fs = host.fs;
    if (!fs) throw hostError('Unsupported', NO_FILES);
    switch (req.op) {
        case 'file.exists': return Boolean(fs.exists(req.path));
        case 'file.mkdir': fs.mkdir(req.path); return null;
        case 'file.write': fs.writeFile(req.path, req.content); return null;
        case 'file.append': fs.appendFile(req.path, req.content); return null;
        // a file in an encoding other than UTF-8 (spec v0.43.0): its bytes, which a host that
        // keeps text cannot hold
        case 'file.writeBytes':
            if (typeof fs.writeBytes !== 'function') throw hostError('Unsupported', 'files in an encoding other than UTF-8 are not available in this environment');
            fs.writeBytes(req.path, Uint8Array.from(req.bytes), Boolean(req.append));
            return null;
        case 'file.read': return String(fs.readFile(req.path));
        case 'file.readAt': {
            if (fs.readAt) return bytesOf(fs.readAt(req.path, req.offset, req.length));
            const all = enc.encode(String(fs.readFile(req.path)));
            return all.subarray(Math.min(req.offset, all.length), Math.min(req.offset + req.length, all.length));
        }
        case 'file.info': {
            const i = fs.info(req.path);
            return { type: i.type === 'dir' ? 'dir' : 'file', size: Number(i.size) || 0, modified: Math.floor(Number(i.modified) || 0) };
        }
        case 'file.list':
            return Array.from(fs.list(req.path), e => ({ name: String(e.name), type: e.type === 'dir' ? 'dir' : 'file', size: Number(e.size) || 0 }));
        case 'file.delete': fs.delete(req.path); return null;
        default: throw hostError('Unsupported', `unknown host operation '${req.op}'`);
    }
}

// ---- asynchronous host requests (ABI.md §Requests) -------------------------------------------

/** Java `HttpURLConnection.setRequestMethod`'s methods. */
const HTTP_METHODS = ['GET', 'POST', 'HEAD', 'OPTIONS', 'PUT', 'DELETE', 'TRACE'];
/** `HttpURLConnection.restrictedHeaders`: silently dropped (`Connection: close` excepted), as is
 *  every `Sec-*` header. */
const RESTRICTED_HEADERS = ['access-control-request-headers', 'access-control-request-method', 'connection', 'content-length',
    'content-transfer-encoding', 'host', 'keep-alive', 'origin', 'trailer', 'transfer-encoding', 'upgrade', 'via'];

/** The request Java's HttpURLConnection sends for `req` (the native platform's rules, so a server
 *  sees the same request): the method checked, header names and values checked, restricted
 *  headers dropped, a repeated name replaced ignoring case, a body turning GET into POST (TRACE
 *  refuses one over http — Java's `getOutputStream0` checks `url.getProtocol()`, so over https
 *  it connects) and getting the form content type unless set (not for PUT). The body goes as
 *  UTF-8 bytes, so fetch adds no content type of its own. */
export function javaHttpRequest(req) {
    let method = String(req.method).toUpperCase();
    if (!HTTP_METHODS.includes(method)) throw new Error(`Invalid HTTP method: ${method}`);
    const headers = [];
    const given = Array.isArray(req.headers) ? req.headers : Object.entries(req.headers ?? {});
    for (const [key, value] of given) {
        const k = String(key), v = String(value);
        if (k.includes('\n') || k.includes(':')) throw new Error(`Illegal character(s) in message header field: ${k}`);
        if (/\n(?![ \t])/.test(v)) throw new Error(`Illegal character(s) in message header value: ${v}`);
        const lower = k.toLowerCase();
        const restricted = RESTRICTED_HEADERS.includes(lower) ? !(lower === 'connection' && v.toLowerCase() === 'close') : lower.startsWith('sec-');
        if (restricted) continue;
        const at = headers.findLastIndex(([name]) => name.toLowerCase() === lower);
        if (at >= 0) headers[at][1] = v;
        else headers.push([k, v]);
    }
    let body = null;
    if (req.body != null && req.body !== '') {
        if (method === 'GET') method = 'POST';
        if (method === 'TRACE' && urlProtocol(req.url) === 'http') throw new Error("HTTP method TRACE doesn't support output");
        if (method !== 'PUT' && !headers.some(([name]) => name.toLowerCase() === 'content-type')) headers.push(['Content-type', 'application/x-www-form-urlencoded']);
        body = enc.encode(String(req.body));
    }
    return { method, headers, body };
}

/** The protocol of `url` as Java's `URI.create(url).toURL().getProtocol()` gives it: the scheme in
 *  lower case (`HTTP://h/` is `http`), `''` without one. */
function urlProtocol(url) {
    const scheme = /^([A-Za-z][A-Za-z0-9+.-]*):/.exec(String(url));
    return scheme ? scheme[1].toLowerCase() : '';
}

/** Well-formed UTF-8 only (a leading U+FEFF kept): the fast path of `javaUtf8String`. */
const strictDec = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });

/** Java `new String(bytes, UTF_8)`, what the jar makes of an HTTP body (JDK 25
 *  `String.decodeUTF8_UTF16` with replacement, as the native platform's
 *  `host::default::jstring::decode_lossy`). Well-formed input reads as TextDecoder reads it,
 *  a leading U+FEFF kept; each malformed sequence becomes one U+FFFD by Java's sequence lengths,
 *  where the WHATWG decoder can give several (`ED A0 80`, an encoded surrogate: one, not three). */
function javaUtf8String(bytes) {
    try {
        return strictDec.decode(bytes);
    } catch {
        // malformed somewhere: the ported scanner below
    }
    const REPL = 0xfffd;
    const sb = b => (b << 24) >> 24; // Java bytes are signed; the predicates compare sign-extended values
    const notCont = b => (b & 0xc0) !== 0x80;
    let text = '';
    const units = [];
    const put = u => {
        units.push(u);
        if (units.length >= 8192) {
            text += String.fromCharCode(...units);
            units.length = 0;
        }
    };
    const sl = bytes.length;
    let sp = 0;
    while (sp < sl) {
        const b1 = sb(bytes[sp++]);
        if (b1 >= 0) {
            put(b1);
        } else if ((b1 >> 5) === -2 && (b1 & 0x1e) !== 0) {
            if (sp < sl) {
                const b2 = sb(bytes[sp++]);
                if (notCont(b2)) {
                    put(REPL);
                    sp--;
                } else {
                    put(((b1 & 0x1f) << 6) | (b2 & 0x3f));
                }
                continue;
            }
            put(REPL);
            break;
        } else if ((b1 >> 4) === -2) {
            if (sp + 1 < sl) {
                const b2 = sb(bytes[sp]), b3 = sb(bytes[sp + 1]);
                sp += 2;
                if ((b1 === sb(0xe0) && (b2 & 0xe0) === 0x80) || notCont(b2) || notCont(b3)) { // isMalformed3
                    put(REPL);
                    // malformed3: the lead alone, or the lead and its second byte
                    sp -= (b1 === sb(0xe0) && (b2 & 0xe0) === 0x80) || notCont(b2) ? 2 : 1;
                } else {
                    const c = ((b1 & 0x0f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f);
                    put(c >= 0xd800 && c <= 0xdfff ? REPL : c);
                }
                continue;
            }
            if (sp < sl && ((b1 === sb(0xe0) && (sb(bytes[sp]) & 0xe0) === 0x80) || notCont(bytes[sp]))) { // isMalformed3_2
                put(REPL);
                continue;
            }
            put(REPL);
            break;
        } else if ((b1 >> 3) === -2) {
            const u1 = b1 & 0xff;
            if (sp + 2 < sl) {
                const b2 = sb(bytes[sp]), b3 = sb(bytes[sp + 1]), b4 = sb(bytes[sp + 2]);
                sp += 3;
                const uc = ((b1 & 0x07) << 18) | ((b2 & 0x3f) << 12) | ((b3 & 0x3f) << 6) | (b4 & 0x3f);
                if (notCont(b2) || notCont(b3) || notCont(b4) || uc < 0x10000 || uc > 0x10ffff) {
                    put(REPL);
                    // malformed4: how many of the four bytes the malformed sequence takes
                    const u2 = b2 & 0xff;
                    const n = u1 > 0xf4 || (u1 === 0xf0 && (u2 < 0x90 || u2 > 0xbf)) || (u1 === 0xf4 && (u2 & 0xf0) !== 0x80) || notCont(u2) ? 1
                        : notCont(b3) ? 2 : 3;
                    sp += n - 4;
                } else {
                    put(0xd800 + ((uc - 0x10000) >> 10));
                    put(0xdc00 + ((uc - 0x10000) & 0x3ff));
                }
                continue;
            }
            if (u1 > 0xf4 || (sp < sl && ((u1 === 0xf0 && (bytes[sp] < 0x90 || bytes[sp] > 0xbf)) || (u1 === 0xf4 && (bytes[sp] & 0xf0) !== 0x80) || notCont(bytes[sp])))) { // isMalformed4_2
                put(REPL);
                continue;
            }
            sp++;
            put(REPL);
            if (sp < sl && notCont(bytes[sp])) continue; // isMalformed4_3
            break;
        } else {
            put(REPL);
        }
    }
    return text + String.fromCharCode(...units);
}

/** A response body's bytes, read chunk by chunk with `arrived()` called at every chunk (where
 *  fetchHttp starts its timer again). A bodiless response (`res.body` null) has none. */
async function bodyBytes(res, arrived) {
    if (!res.body) return new Uint8Array(0);
    const reader = res.body.getReader();
    const chunks = [];
    let size = 0;
    for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        arrived();
        chunks.push(value);
        size += value.length;
    }
    if (chunks.length === 1) return chunks[0];
    const bytes = new Uint8Array(size);
    let at = 0;
    for (const chunk of chunks) {
        bytes.set(chunk, at);
        at += chunk.length;
    }
    return bytes;
}

/** The default `host.http`: fetch (https works; CORS applies in browsers), shaped like Java's
 *  HttpURLConnection (`javaHttpRequest`). The body is decoded as the jar decodes it
 *  (`javaUtf8String`). Transport failures carry Java's message where fetch tells the cause:
 *  `Connection refused`, an unknown host's name, `Read timed out`.
 *
 *  Two things bring fetch closer to Java (ABI.md lists what still differs): the request says
 *  `Accept-Encoding: identity` unless the script set an `Accept-Encoding`, because fetch decodes
 *  a compressed response that Java hands over as its bytes (and Node's fetch would ask for one);
 *  and the timer starts again when the response head arrives and at every body chunk, so after
 *  the head each chunk gets a wait of its own, as Java times each read. The first wait, though,
 *  covers the connection, the upload, every redirect hop and the whole response head, which
 *  fetch does in one call: Java times the connect on its own, does not time the upload, and
 *  times each read of the head and each redirect hop afresh, so a slowly sent head, a redirect
 *  chain or an upload that together take longer than the timeout fail with `Read timed out`
 *  here where the jar and the native platform finish (under a 1,000 ms timeout: a head sent a
 *  header line every 300 ms for 1.5 s, 3 responses that take 600 ms each, an 8 MiB upload that
 *  the server reads in about 7 s). `redirect: 'follow'` stays: browsers answer 'manual' with an
 *  opaque response, and a Node-only path would make Node and browsers differ. A host that needs
 *  the jar's HTTP passes its own `host.http`. */
export async function fetchHttp(req, { signal } = {}) {
    if (signal?.aborted) throw new Error('Run aborted');
    const { method, headers, body } = javaHttpRequest(req);
    const ac = new AbortController();
    const forward = () => ac.abort();
    signal?.addEventListener('abort', forward);
    let timedOut = false;
    const timeoutMs = Number(req.timeoutMs) > 0 ? Number(req.timeoutMs) : 30000;
    let timer;
    const rearm = () => {
        clearTimeout(timer);
        timer = setTimeout(() => { timedOut = true; ac.abort(); }, timeoutMs);
    };
    rearm();
    try {
        const sent = headers.some(([name]) => name.toLowerCase() === 'accept-encoding') ? headers : [...headers, ['Accept-Encoding', 'identity']];
        const init = { method, headers: sent, signal: ac.signal, redirect: 'follow' };
        if (body) init.body = body;
        const res = await fetch(req.url, init);
        rearm();
        return { status: res.status, body: javaUtf8String(await bodyBytes(res, rearm)), headers: [...res.headers] };
    } catch (e) {
        if (timedOut) throw new Error('Read timed out');
        const cause = e && e.cause;
        if (cause && cause.code === 'ECONNREFUSED') throw new Error('Connection refused');
        if (cause && cause.code === 'ENOTFOUND' && cause.hostname) throw new Error(String(cause.hostname)); // UnknownHostException
        throw new Error((cause && cause.message) || errorText(e));
    } finally {
        clearTimeout(timer);
        signal?.removeEventListener('abort', forward);
    }
}

function httpPayload(r) {
    const headers = r.headers == null ? {} : typeof r.headers[Symbol.iterator] === 'function' && !Array.isArray(r.headers)
        ? [...r.headers] : r.headers;
    return JSON.stringify({ status: r.status, body: r.body == null ? '' : String(r.body), headers });
}

/** Serve one request (`text`: its JSON, for the raw `argsJson` / `snapshotJson`). */
async function serve(host, request, signal, text) {
    switch (request.kind) {
        case 'external': {
            const fn = host.external && host.external[request.name];
            if (typeof fn !== 'function') throw new Error(`no host function '${request.name}'`);
            const value = await fn(request.args, hostContext(signal, text, 'args', 'argsJson'));
            const result = value === undefined ? {} : value;
            // the engine's error Result for a NaN (it gives one for ±Infinity, sent as ±1e999)
            const refused = nanRefusal(firstNonFinite(result, `${request.name}() result`));
            if (refused) throw new Error(refused);
            return hostJson(result) ?? '{}';
        }
        case 'http':
            return httpPayload(await (host.http || fetchHttp)(request, { signal }));
        case 'debug':
            return typeof host.debugBreak === 'function'
                ? String((await host.debugBreak(request.snapshot, hostContext(signal, text, 'snapshot', 'snapshotJson'))) ?? 'continue') : 'continue';
        default:
            throw new Error(`unsupported host request '${request.kind}'`);
    }
}

// ---- runs ------------------------------------------------------------------------------------

const yieldToEventLoop = typeof setImmediate === 'function'
    ? () => new Promise(r => setImmediate(r))
    : typeof MessageChannel === 'function'
        ? (() => {
            // One channel, waiters in FIFO order. Where a port can be unref'd (Node, Deno) it keeps
            // the event loop alive only while a yield is pending, so an idle glue lets a process exit.
            const ch = new MessageChannel();
            const waiting = [];
            ch.port1.onmessage = () => {
                waiting.shift()?.();
                if (waiting.length === 0) ch.port1.unref?.();
            };
            ch.port1.unref?.();
            return () => new Promise(r => {
                waiting.push(r);
                ch.port1.ref?.();
                ch.port2.postMessage(0);
            });
        })()
        : () => new Promise(r => setTimeout(r, 0));

/** Breakpoint lines as the engine takes them: whole numbers from 1 to 4294967295. A set with any
 *  other entry is a TypeError — the engine would refuse the whole set (`pt_run_breakpoints` -8)
 *  and keep the old one live, as `cfg.debug` with one is a `config` outcome. */
function breakpointLines(lines, what) {
    if (lines == null || typeof lines[Symbol.iterator] !== 'function' || typeof lines === 'string') {
        throw new TypeError(`setBreakpoints: ${what} must be an array of line numbers, got ${describe(lines)}`);
    }
    const out = [...lines];
    for (const line of out) {
        if (!(Number.isInteger(line) && line >= 1 && line <= U32_MAX)) {
            throw new TypeError(`setBreakpoints: ${what} must hold whole numbers from 1 to ${U32_MAX}, got ${describe(line)}`);
        }
    }
    return out;
}

/** `{ "<sourceId>": [lines] }` (an object or a Map; null = none), checked like `breakpointLines`. */
function sourceBreakpointLines(sourceBreakpoints) {
    const out = {};
    if (sourceBreakpoints == null) return out;
    if (typeof sourceBreakpoints !== 'object' || Array.isArray(sourceBreakpoints)) {
        throw new TypeError(`setBreakpoints: sourceBreakpoints must be an object of line arrays by source id, got ${describe(sourceBreakpoints)}`);
    }
    const entries = isMap(sourceBreakpoints) ? Map.prototype.entries.call(sourceBreakpoints) : Object.entries(sourceBreakpoints);
    for (const [id, lines] of entries) setOwn(out, String(id), breakpointLines(lines, `sourceBreakpoints['${id}']`));
    return out;
}

class Run {
    constructor(host, ordered) {
        this.host = host;
        this.ordered = ordered; // values decode as Maps (Engine.ordered)
        this.inst = null;
        this.handle = 0;
        this.requests = new Map(); // req → AbortController
        this.debugRequests = new Set();
        this.aborted = false;
        this.finished = false;
        this.woken = false;
        this.wakeUp = null;
        this.breakpoints = null;
        this.breakpointsPending = false; // set during a poll: applied when the poll returns
    }

    line(channel, text) {
        try {
            const sink = this.host[channel];
            if (sink) sink(text);
            else (channel === 'out' ? console.log : console.error)(text);
        } catch (e) {
            console.error('propertee: output callback failed', e);
        }
    }

    dispatch(req, text) {
        const ac = new AbortController();
        this.requests.set(req, ac);
        let request;
        try {
            request = requestOf(text, this.ordered);
        } catch {
            request = { kind: 'malformed' };
        }
        const debug = request.kind === 'debug';
        if (debug) this.debugRequests.add(req);
        Promise.resolve()
            .then(() => {
                // A request made after Stop (the fiber may still reach one more statement): never
                // show a pause or start host work for a run that is being stopped.
                if (this.aborted || ac.signal.aborted) return debug ? 'quit' : Promise.reject(new Error('Run aborted'));
                return serve(this.host, request, ac.signal, text);
            })
            .then(payload => this.complete(req, true, payload), e => this.complete(req, false, errorText(e)));
    }

    complete(req, ok, payload) {
        this.requests.delete(req);
        this.debugRequests.delete(req);
        if (this.finished || !this.inst || this.inst.dead) return;
        try {
            this.inst.withStrings([String(payload)], (ex, p, n) => ex.pt_host_complete(this.handle, req, ok ? 1 : 0, p, n));
        } catch {
            // a trap: the poll loop reports it
        }
        this.wake();
    }

    wake() {
        if (this.wakeUp) this.wakeUp();
        else this.woken = true;
    }

    /** Wait `ms` (Infinity = until woken): a host completion or an abort wakes early. */
    wait(ms) {
        if (this.woken) {
            this.woken = false;
            return Promise.resolve();
        }
        return new Promise(resolve => {
            const timer = ms === Infinity ? null : setTimeout(() => done(), ms);
            const done = () => {
                if (timer) clearTimeout(timer);
                this.wakeUp = null;
                this.woken = false;
                resolve();
            };
            this.wakeUp = done;
        });
    }

    abort() {
        if (this.finished || this.aborted) return;
        this.aborted = true;
        for (const req of [...this.debugRequests]) this.complete(req, true, 'quit'); // a pause holds the baton
        for (const ac of this.requests.values()) ac.abort();
        if (this.inst && this.handle && !this.inst.dead) {
            try { this.inst.guard(ex => ex.pt_run_abort(this.handle)); } catch { /* reported by the loop */ }
        }
        this.wake();
    }

    setBreakpoints(lines, sourceBreakpoints = {}) {
        // checked here: a set the engine refuses would leave the old breakpoints live
        this.breakpoints = { breakpoints: breakpointLines(lines, 'lines'), sourceBreakpoints: sourceBreakpointLines(sourceBreakpoints) };
        if (this.inst && this.handle && !this.finished) this.applyBreakpoints();
    }

    applyBreakpoints() {
        const json = JSON.stringify(this.breakpoints);
        try {
            const code = this.inst.withStrings([json], (ex, p, n) => ex.pt_run_breakpoints(this.handle, p, n));
            // busy: a host callback made during a poll changed them; retried when the poll returns
            this.breakpointsPending = code === BUSY;
        } catch { /* reported by the loop */ }
    }

    async start(engine, source, cfg) {
        try {
            let cfgText;
            try {
                cfgText = hostJson(cfg) ?? '';
            } catch (e) {
                return { ok: false, error: { kind: 'config', message: `cfg cannot be sent: ${errorText(e)}` } };
            }
            // Stop before the first poll runs nothing (the engine would run the first statement,
            // or pause at entry, before its first abort checkpoint)
            if (this.aborted) return abortedOutcome();
            this.inst = await engine.newInstance();
            if (this.aborted) return abortedOutcome();
            // props holding a NaN fail the run as the engine fails it for ±Infinity (pt_run_new's
            // first poll): the positionless runtime error that names the property
            const refused = propsRefusal(cfg.props);
            if (refused) {
                return { ok: false, error: { kind: 'runtime', message: refused, positioned: `Runtime Error: ${refused}`, line: null, column: null, sourceId: null } };
            }
            this.inst.creating = this;
            const h = this.inst.withStrings([source, cfgText], (ex, sp, sn, cp, cn) => ex.pt_run_new(sp, sn, cp, cn));
            this.inst.creating = null;
            if (!h) return { ok: false, error: { kind: 'config', message: this.inst.result(this.inst.ex.pt_result_len()) } };
            this.handle = h;
            this.inst.runs.set(h, this);
            if (this.aborted) return abortedOutcome(); // a host callback of pt_run_new (an import) stopped it
            if (this.breakpoints) this.applyBreakpoints();
            return await this.drive();
        } catch (e) {
            if (e instanceof Trap) return { ok: false, error: { kind: 'trap', message: e.message } };
            throw e;
        } finally {
            this.finished = true;
            for (const ac of this.requests.values()) ac.abort();
            this.inst = null; // drop the instance
        }
    }

    async drive() {
        for (;;) {
            const code = this.inst.guard(ex => ex.pt_run_poll(this.handle));
            if (code === DONE || code === ABORTED) {
                const text = this.inst.guard(ex => this.inst.result(ex.pt_run_outcome(this.handle)));
                this.inst.guard(ex => ex.pt_run_free(this.handle));
                return outcomeOf(text, this.ordered);
            }
            if (this.breakpointsPending) this.applyBreakpoints();
            if (code === YIELD) await yieldToEventLoop();
            else if (code === WAIT_HOST) await this.wait(Infinity);
            else if (code > 0) await this.wait(code);
            else throw new Trap(`unexpected poll code ${code}`);
        }
    }
}

// ---- the engine ------------------------------------------------------------------------------

export class Engine {
    /** An engine on a compiled module; `options` as for `load` (`ordered`, `stackBudget`). */
    static async create(module, instantiate, options = {}) {
        const engine = new Engine(module, instantiate, options);
        const tool = await engine.tool();
        engine.info = JSON.parse(tool.guard(ex => tool.result(ex.pt_version())));
        if (engine.info.abi !== ABI) throw new Error(`propertee.wasm speaks ABI ${engine.info.abi}, this glue ${ABI}`);
        return engine;
    }

    constructor(module, instantiate, options = {}) {
        this.module = module;
        this.instantiate = instantiate;
        this.toolInstance = null;
        /** Objects of script values decode as Maps (load option `ordered`). */
        this.ordered = options.ordered === true;
        /** The cfg.stackBudget of runs whose cfg sets none (load option `stackBudget`, default
         *  `'auto'`), or undefined (the engine's default). */
        this.stackBudget = stackBudgetOption(options);
    }

    /** A fresh instance of the module (each run gets one). */
    newInstance() {
        return Instance.create(this.module, this.instantiate);
    }

    /** The instance answering version/validate (replaced after a trap). */
    async tool() {
        if (!this.toolInstance || this.toolInstance.dead) this.toolInstance = await this.newInstance();
        return this.toolInstance;
    }

    /** `{ version, specVersion, javaBaseline, abi }`. */
    version() {
        return { ...this.info };
    }

    /** Syntax, host restrictions and unknown ALL-CAPS functions — no code runs.
     *  cfg: { sourceId, hidden, ignored, externals, lint }. Resolves `{ ok, problems, violations }`. */
    async validate(source, cfg = {}) {
        const tool = await this.tool();
        const len = tool.withStrings([String(source), JSON.stringify(cfg)], (ex, sp, sn, cp, cn) => ex.pt_validate(sp, sn, cp, cn));
        const text = tool.result(len < 0 ? tool.ex.pt_result_len() : len);
        if (len < 0) throw new Error(text);
        return JSON.parse(text);
    }

    /** Start a run. cfg: ABI.md §Config (externals/modules default from `host`, stackBudget from
     *  the engine's option); host: { out, err, env, fs, resolveModule, http,
     *  external: { NAME(args, { signal, argsJson }) }, debugBreak(snapshot, { signal, snapshotJson }) }.
     *  Returns { done: Promise<outcome>, abort(), setBreakpoints(lines, sourceBreakpoints) } (a
     *  line that is not a whole number from 1 to 4294967295 is a TypeError); a finished run's
     *  outcome also has `resultJson` (and `returnValueJson` / `echoJson`). */
    createRun(source, cfg = {}, host = {}) {
        host = host ?? {};
        const run = new Run(host, this.ordered);
        const full = { ...cfg };
        if (full.externals === undefined) full.externals = Object.keys(host.external || {});
        if (full.modules === undefined) full.modules = typeof host.resolveModule === 'function';
        if (full.stackBudget === undefined && this.stackBudget !== undefined) full.stackBudget = this.stackBudget;
        return {
            done: run.start(this, String(source), full),
            abort: () => run.abort(),
            setBreakpoints: (lines, sourceBreakpoints) => run.setBreakpoints(lines, sourceBreakpoints),
        };
    }

    /** A bare instance of the module, for diagnostics and the conformance smoke tests. */
    async rawInstance() {
        return this.newInstance();
    }
}
