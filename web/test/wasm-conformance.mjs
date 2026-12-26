#!/usr/bin/env node
// Wasm conformance harness: the 198 fixtures of crates/propertee-core/tests/fixtures run through
// web/propertee.js + propertee.wasm in Node, compared byte for byte with `.expected` — the same
// files and host injections as crates/propertee-core/tests/conformance.rs (`engine_for`), with
// file I/O over Node's fs, ENV from process.env and the module resolver over fixtures/util and
// fixtures/shop.
//
//   node web/test/wasm-conformance.mjs [--wasm dist/wasm/propertee.wasm] [--smoke]
//        [--repeat N] [--clock real|virtual|both] [--only 01_variables_types,66_sort]
//        [--multi auto|prefix|full]
//
// --smoke runs only the smoke checks — ABI, glue, validate, handle lifecycle, the playground page,
// and, when the build has an interpreter, the engine checks (engine-checks.mjs: call-depth limit,
// deep values, poll budget and Stop, debugger stepping, the fetch adapter) and a few seeds of the
// ABI fuzzer (abi-fuzz.mjs); without it they run first and then every fixture.
//
// --multi (or PROPERTEE_WASM_MULTI) handles the 43 fixtures of the 136 that need `multi`/`thread`/
// `monitor` (the interpreter's stage 2; STAGE2_MULTI in stage2.mjs): `full` compares
// them like every other fixture; `prefix` only checks that the run stops at its first `multi`
// with `multi is not implemented yet` after printing exactly the lines `.expected` starts with;
// `auto` (the default) picks `prefix` for a build whose `multi` is still that stage-1 stub and
// `full` otherwise — so the full set runs as soon as a build has stage 2, with no edits here.

import { load, hostCall, hostError } from '../propertee.js';
import { GLUE_TESTS } from './glue-run.mjs';
import { pageTests } from './playground-page.mjs';
import { engineTests } from './engine-checks.mjs';
import { fuzzSeeds } from './abi-fuzz.mjs';
import { STAGE2_MULTI, MULTI_STUB, isStubOutcome, isLinePrefix, multiMode } from './stage2.mjs';
import { nodeFs } from './node-fs.mjs';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '../..');
const FIXTURES = path.join(ROOT, 'crates/propertee-core/tests/fixtures');

// Java `Fixtures.ALL` (31, 79, 104, 155 and 156 are intentionally absent) — the list of conformance.rs.
const FIXTURE_LIST = [
    '01_variables_types', '02_arithmetic', '03_comparisons_logic', '04_if_else',
    '05_condition_loop', '06_value_loop', '07_keyvalue_loop', '08_break_continue',
    '09_functions', '10_recursion', '11_arrays', '12_objects',
    '13_strings', '14_scope', '15_nested_loops', '16_thread_basic',
    '17_thread_results', '18_thread_global_snapshot', '19_thread_sleep', '20_thread_monitor',
    '21_thread_no_result', '22_thread_calling_thread', '23_error_type_mismatch', '24_error_undefined_var',
    '25_error_undefined_func', '26_error_div_zero', '27_error_null_access', '28_error_not_boolean',
    '29_error_loop_limit', '30_thread_local_scope', '32_error_monitor_assign', '33_complex_expressions',
    '34_builtin_properties', '35_object_computed_keys', '36_function_with_loops', '37_thread_with_loops',
    '38_many_threads', '39_escape_strings', '40_multi_after_multi', '41_result_pattern',
    '42_global_prefix', '43_global_prefix_error', '44_global_prefix_thread', '45_global_prefix_thread_error',
    '46_thread_error_result', '47_spawn_outside_multi', '48_has_key', '49_multi_result_collection',
    '50_multi_dynamic_spawn', '51_multi_auto_keys', '52_multi_duplicate_key_error', '53_len_on_maps',
    '54_map_positional_access', '55_thread_status_field', '56_monitor_reads_result', '57_dynamic_thread_keys',
    '58_dynamic_key_digit_error', '59_dynamic_key_type_error', '60_dynamic_key_duplicate', '61_duplicate_auto_key',
    '62_range_array', '63_range_step_zero', '64_time_functions', '65_keys',
    '66_sort', '67_sort_errors', '68_cow_semantics', '69_thread_isolation',
    '70_debug_statement', '71_async_external', '72_shell', '73_keyword_ignore',
    '74_function_ignore', '75_range_step_eval_once', '76_range_tiny_float_bound', '77_range_int_overflow',
    '78_task_basic', '80_task_unique_ids', '81_string_matching', '82_map_extensions',
    '83_type_env', '84_json', '85_file_io', '86_props_object',
    '87_short_circuit', '88_error_condition_not_boolean', '89_error_loop_condition_not_boolean',
    '90_slice_count', '91_error_random_single_arg', '92_error_len_non_collection',
    '93_null_literal', '94_json_null_roundtrip', '95_error_null_condition',
    '96_error_null_member',
    '97_elseif', '98_error_elseif_condition',
    '99_fail', '100_unwrap', '101_result_brand', '102_error_unwrap_nonresult',
    '103_fail_thread',
    '105_error_reserved_function_name', '106_function_name_case',
    '107_integer_limits', '108_error_integer_overflow', '109_error_integer_literal',
    '110_error_integer_overflow_builtin', '111_thread_ignored_function',
    '112_load_reject_dead_branch', '113_number_display', '114_number_identity',
    '115_error_sum_overflow',
    '116_array_contains',
    '117_monitor_watchdog_locals', '118_monitor_captures_snapshot',
    '119_error_monitor_global_member', '120_monitor_fresh_scope',
    '121_multi_setup_global_write',
    '122_find_positions', '123_error_find_empty',
    '124_read_json_file', '125_read_file_write_json',
    '126_multi_limit_cap', '127_multi_limit_one', '128_error_multi_limit_zero',
    '129_error_multi_limit_decimal',
    '130_args', '131_args_empty',
    '132_monitor_thread_info',
    '133_import_modules',
    '134_words_whitespace', '135_error_split_empty_delimiter',
    '136_to_number_numerals', '137_error_to_number_hex',
    '138_file_lines', '139_error_file_lines_missing',
    '140_list_dir_pattern',
    '141_regex_find_object', '142_regex_find_all', '143_error_regex_find_old_index',
    '144_error_regex_invalid_pattern',
    '145_round_digits', '146_round_ties', '147_error_round_args', '148_format',
    '149_printf', '150_error_format', '151_error_math_args',
    '152_text', '153_align', '154_error_text_align',
    '157_integer_range_builtins',
    '158_error_positions',
    '159_json_parse_strict',
    '160_error_loop_limit_hint',
    '161_error_number_overflow', '162_min_max_sum_lists',
    '163_on_error', '164_on_error_handler_error', '165_on_error_normal_end',
    '166_on_error_threads', '167_on_error_otherwise_block', '168_error_on_error_place',
    '169_error_on_error_twice', '171_error_monitor_interval',
    '172_otherwise', '173_otherwise_threads', '174_error_otherwise',
    '175_error_return_same_line', '176_error_continue_in_function', '177_error_otherwise_set_in_call',
    // spec v0.38.0: HAS_KEY follows keys into nested data, and GET reads what may not be there
    '178_has_key_path', '179_get', '180_error_get_arguments',
    // spec v0.39.0: STOP_THREAD, KILL_THREAD and onstop
    '181_stop_thread', '182_kill_thread', '183_on_stop_scope', '184_stop_nested_multi',
    '185_stop_from_monitor', '186_error_stop_thread_arguments', '187_error_on_stop_place',
    '188_error_on_stop_twice',
    // spec v0.40.0: onerror and onstop are one word each and name what happened; STOP_THREAD and
    // KILL_THREAD take a key or an array of keys, and a reason
    '189_handler_names', '190_stop_thread_reason',
    // spec v0.40.0: the end of a thread's function, and of its onstop block, is a stop point
    '191_stop_thread_at_return',
    // spec v0.41.0: null is the empty object, written the way JSON writes it
    '192_null_empty_object', '193_error_null_as_object',
    // what every runtime must agree on though no spec version changed it (Java 0.53.0): TO_STRING
    // and a computed key are the value's display text; type errors name types as TYPE_OF does
    '194_value_text', '195_error_operand_types',
    // spec v0.42.0: several LIST_DIR / LIST_DIR_NAMES name patterns in one (host-injected testDir)
    '196_list_dir_patterns',
    // spec v0.43.0: text files in an encoding other than UTF-8 (host-injected testDir)
    '197_file_encodings',
    // spec v0.45.0: PROGRESS — a thread's progress, read by its block's monitor
    '198_progress',
    // spec v0.46.0: LIST_DIR / LIST_DIR_NAMES options — type and hidden (host-injected testDir)
    '199_list_dir_options',
    // spec v0.47.0: an imported module imports other modules (host-resolved shop/*.tee)
    '200_nested_imports',
    // what every runtime must agree on though no spec version changed it (Java 0.63.0): a thread's
    // value in the result is its own, where a thread's turn ends, and what a loop goes over
    '201_thread_values', '202_thread_turns', '203_loop_over_changed_collection',
    // spec v0.48.0: a loop goes over a deep copy taken when it starts
    '204_loop_goes_over_a_copy',
];

/** Fixtures that do file I/O against a fresh temp dir injected as the `testDir` property. */
const TEMP_DIR_FIXTURES = ['85_file_io', '124_read_json_file', '125_read_file_write_json', '138_file_lines', '140_list_dir_pattern',
    '196_list_dir_patterns', '197_file_encodings', '199_list_dir_options'];
/** The only fixture saved without a final newline (a file artifact, not a behavior difference). */
const NO_TRAILING_NEWLINE_ARTIFACT = '86_props_object';
/** conformance.rs `VirtualClock::new(1_760_000_000_000, 540)`. */
const VIRTUAL_CLOCK = { type: 'virtual', wallBaseMs: 1760000000000, offsetMinutes: 540 };

// ---- host injections (conformance.rs `engine_for`) -------------------------------------------

/** Java `((Number) x).intValue()`: an `int` cast (truncating, saturating, NaN → 0). */
function intValue(v) {
    if (typeof v !== 'number' || Number.isNaN(v)) return 0;
    return Math.max(-2147483648, Math.min(2147483647, Math.trunc(v)));
}

const strArg = (args, i) => (typeof args[i] === 'string' ? args[i] : null);
const later = value => new Promise(resolve => setTimeout(() => resolve(value), 1));

function propsFor(name) {
    if (name === '34_builtin_properties') return { width: 100, height: 200, name: 'test' };
    if (name === '86_props_object') return { a: 40, b: 2 };
    return {};
}

/** cfg + host for one fixture; `lines` collects both channels in order (Java `Engine.run`). */
function injectionsFor(name, clock, lines) {
    const cfg = { sourceId: '', props: propsFor(name) };
    const host = {
        out: line => lines.push(line),
        err: line => lines.push(line),
        env: n => process.env[n],
        fs: nodeFs(),
    };
    if (clock === 'virtual') cfg.clock = VIRTUAL_CLOCK;
    switch (name) {
        case '130_args':
            cfg.args = ['alpha', 'beta', '42'];
            break;
        case '41_result_pattern':
            host.external = {
                GET_BALANCE: args => {
                    const who = strArg(args, 0);
                    if (who === 'alice') return 3000;
                    if (who === 'bob') return 0;
                    throw new Error('account not found');
                },
                DIVIDE_SAFE: args => {
                    const x = intValue(args[0]), y = intValue(args[1]);
                    if (y === 0) throw new Error('division by zero');
                    return x === -2147483648 && y === -1 ? x : Math.trunc(x / y);
                },
            };
            break;
        case '71_async_external':
            host.external = {
                SLOW_FETCH: args => {
                    const n = strArg(args, 0) ?? '';
                    return n === 'error' ? later(null).then(() => { throw new Error('fetch error: error'); }) : later(`${n}_data`);
                },
                SLOW_COMPUTE: args => later(Math.imul(intValue(args[0]), 10)),
                SLOW_TIMEOUT: () => later(null).then(() => { throw new Error('timeout'); }),
            };
            break;
        case '73_keyword_ignore':
            cfg.hidden = ['if'];
            break;
        case '74_function_ignore':
        case '112_load_reject_dead_branch':
            cfg.ignored = ['SHELL'];
            break;
        case '111_thread_ignored_function':
            cfg.ignored = ['blocked_fn'];
            break;
        case '133_import_modules':
            host.resolveModule = ({ moduleId, version }) => {
                if (moduleId !== 'util.file') return null;
                const v = version ?? 2;
                if (v !== 1 && v !== 2) return null;
                const resource = `util/file.${v}.tee`;
                return { moduleId, version: v, sourceId: `fixture:${resource}`, source: fs.readFileSync(path.join(FIXTURES, resource), 'utf8') };
            };
            break;
        case '200_nested_imports':
            host.resolveModule = ({ moduleId, version }) => {
                const v = version ?? (moduleId === 'shop.text' ? 2 : null);
                const resource = `${moduleId.replaceAll('.', '/')}${v === null ? '' : `.${v}`}.tee`;
                return { moduleId, version: v, sourceId: `fixture:${resource}`, source: fs.readFileSync(path.join(FIXTURES, resource), 'utf8') };
            };
            break;
    }
    return { cfg, host };
}

// ---- running ---------------------------------------------------------------------------------

/** Java `Engine.run(source, props, platform)`: both sinks merged, then `Runtime error: …` — except
 *  after a failure the script's `onerror` handler followed: that one was reported on `err`
 *  before the handler ran (the outcome has `handler`), as Java's `run` reports it. */
async function runFixture(pt, name, clock) {
    const source = fs.readFileSync(path.join(FIXTURES, `${name}.tee`), 'utf8');
    const lines = [];
    const { cfg, host } = injectionsFor(name, clock, lines);
    let dir = null;
    if (TEMP_DIR_FIXTURES.includes(name)) {
        dir = fs.mkdtempSync(path.join(os.tmpdir(), `propertee-wasm-${name}-`));
        cfg.props = { testDir: dir };
    }
    try {
        const outcome = await pt.createRun(source, cfg, host).done;
        const printed = lines.map(l => `${l}\n`).join('');
        let text = printed;
        if (!outcome.ok) {
            if (outcome.error.kind !== 'runtime') throw new Error(`run failed: ${outcome.error.kind}: ${outcome.error.message}`);
            if (!outcome.handler) text += `Runtime error: ${outcome.error.positioned}\n`;
        }
        return { text, printed, outcome };
    } finally {
        if (dir) fs.rmSync(dir, { recursive: true, force: true });
    }
}

function firstDiffLine(a, b) {
    const x = a.split('\n'), y = b.split('\n');
    let i = 0;
    while (i < x.length && i < y.length && x[i] === y[i]) i++;
    return i + 1;
}

/** null when the fixture passes `repeat` rounds, else what went wrong. `prefix`: a stage-2 multi
 *  fixture in a build without `multi` — it must stop at its first `multi` block with the stub
 *  error, after printing exactly the lines `.expected` starts with. */
async function checkFixture(pt, name, clock, repeat, prefix = false) {
    const expectedRaw = fs.readFileSync(path.join(FIXTURES, `${name}.expected`), 'utf8');
    for (let round = 1; round <= repeat; round++) {
        let actual;
        try {
            const ran = await runFixture(pt, name, clock);
            if (prefix) {
                if (!isStubOutcome(ran.outcome)) return `${name} (${clock}, round ${round}): expected the stage-1 '${MULTI_STUB}' error, got ${JSON.stringify(ran.outcome)}`;
                if (!isLinePrefix(ran.printed, expectedRaw)) {
                    return `${name} (${clock}, round ${round}): the output before its first multi is not where ${name}.expected starts\n--- expected\n${expectedRaw}\n--- actual (cut short at multi)\n${ran.printed}\n--- first difference at line ${firstDiffLine(expectedRaw, ran.printed)}`;
                }
                continue;
            }
            actual = ran.text;
        } catch (e) {
            return `${name} (${clock}, round ${round}): ${e.message}`;
        }
        let expected = expectedRaw;
        if (name === NO_TRAILING_NEWLINE_ARTIFACT) {
            expected = expected.replace(/\n$/, '');
            actual = actual.replace(/\n$/, '');
        }
        if (expected !== actual) {
            return `stdout mismatch for ${name}.tee (${clock}, round ${round}/${repeat})\n--- expected\n${expected}\n--- actual\n${actual}\n--- first difference at line ${firstDiffLine(expected, actual)}`;
        }
    }
    return null;
}

// ---- smoke checks (no interpreter needed) ----------------------------------------------------

function assert(cond, message) {
    if (!cond) throw new Error(`assertion failed: ${message}`);
}

function eq(actual, expected, message) {
    const a = JSON.stringify(actual), e = JSON.stringify(expected);
    if (a !== e) throw new Error(`${message}: expected ${e}, got ${a}`);
}

/** In-memory fs for the hostCall checks. */
function memoryFs() {
    const files = new Map([['/a.txt', 'héllo\nworld']]);
    return {
        exists: p => files.has(p) || p === '/',
        mkdir: () => {},
        writeFile: (p, c) => files.set(p, c),
        appendFile: (p, c) => files.set(p, (files.get(p) ?? '') + c),
        readFile: p => {
            if (!files.has(p)) throw hostError('NotFound', p);
            return files.get(p);
        },
        info: p => ({ type: 'file', size: (files.get(p) ?? '').length, modified: 1700000000000.7 }),
        list: () => [{ name: 'b', type: 'file', size: 1 }, { name: 'a', type: 'dir', size: 9 }],
        delete: p => {
            if (!files.delete(p)) throw Object.assign(new Error('gone'), { code: 'ENOENT' });
        },
    };
}

/** The core's SPEC_VERSION and JAVA_BASELINE (crates/propertee-core/src/lib.rs): what pt_version
 *  reports for the build made from this checkout. */
function coreVersions() {
    const lib = fs.readFileSync(path.join(ROOT, 'crates/propertee-core/src/lib.rs'), 'utf8');
    return ['SPEC_VERSION', 'JAVA_BASELINE'].map(name => new RegExp(`pub const ${name}: &str = "([^"]*)";`).exec(lib)?.[1]);
}

const SMOKE = {
    'version()': async pt => {
        const v = pt.version();
        eq([v.specVersion, v.javaBaseline, v.abi], [...coreVersions(), 2], 'version fields');
        assert(/^\d+\.\d+\.\d+/.test(v.version), 'crate version');
    },

    'pt_alloc/pt_free round trips keep memory flat, and pt_heap_live counts them exactly': async pt => {
        const inst = await pt.rawInstance();
        const { ex } = inst;
        const live = () => ex.pt_heap_live() >>> 0;
        ex.pt_free(ex.pt_alloc(1), 1); // the first export call installs the panic hook
        const live0 = live();
        for (const size of [0, 1, 7, 4096, 1 << 20]) {
            const p = ex.pt_alloc(size);
            eq(live() - live0, size, `pt_heap_live counts pt_alloc(${size})`);
            const view = inst.bytes(p, size);
            for (let i = 0; i < size; i++) view[i] = i & 0xff;
            const back = inst.bytes(p, size);
            for (let i = 0; i < size; i += 997) assert(back[i] === (i & 0xff), `byte ${i} of ${size}`);
            ex.pt_free(p, size);
            eq(live(), live0, `pt_heap_live after pt_free(${size})`);
        }
        for (let i = 0; i < 2000; i++) ex.pt_free(ex.pt_alloc(64 + (i % 512)), 64 + (i % 512));
        const before = ex.memory.buffer.byteLength;
        for (let i = 0; i < 20000; i++) ex.pt_free(ex.pt_alloc(64 + (i % 512)), 64 + (i % 512));
        eq(ex.memory.buffer.byteLength, before, 'no growth after warm-up');
        eq(live(), live0, 'pt_heap_live after 22,000 round trips');
    },

    'pt_alloc answers 0 for a size it cannot allocate; the instance stays usable': async pt => {
        const inst = await pt.rawInstance();
        const { ex } = inst;
        for (const size of [0xffffffff, 0x80000000, 0xfffffff0]) eq(ex.pt_alloc(size) >>> 0, 0, `pt_alloc(${size})`);
        eq(JSON.parse(inst.result(ex.pt_version())).abi, 2, 'still usable');
        const p = ex.pt_alloc(16);
        assert(p !== 0, 'small allocations still work');
        ex.pt_free(p, 16);
        ex.pt_free(0, 0xffffffff); // freeing the null answer is a no-op
    },

    'result buffer': async pt => {
        const inst = await pt.rawInstance();
        const { ex } = inst;
        const n = ex.pt_version();
        eq(ex.pt_result_len(), n, 'pt_result_len');
        const text = inst.result(n);
        eq(JSON.parse(text).abi, 2, 'version JSON');
        // it stays valid until the next export that produces a result
        const h = inst.withStrings(['PRINT(1)', '{"pollBudget":1}'], (x, sp, sn, cp, cn) => x.pt_run_new(sp, sn, cp, cn));
        eq(inst.result(ex.pt_result_len()), text, 'pt_run_new with a handle leaves it');
        for (let i = 0; i < 5; i++) ex.pt_run_poll(h);
        ex.pt_free(ex.pt_alloc(100), 100);
        eq([ex.pt_host_complete(h, 9, 1, 0, 0), ex.pt_run_abort(77), ex.pt_run_poll(77)], [0, -4, -4], 'codes');
        eq(inst.result(ex.pt_result_len()), text, 'polls, frees, completions and unknown handles leave it');
        const m = ex.pt_run_outcome(h);
        assert(m > 0 && inst.result(m) !== text, 'pt_run_outcome replaces it');
        eq(ex.pt_run_free(h), 1, 'free');
    },

    'unknown handles are rejected': async pt => {
        const { ex } = await pt.rawInstance();
        for (const h of [0, 1, 77, 0xffffffff]) {
            eq(ex.pt_run_poll(h), -4, `poll ${h}`);
            eq(ex.pt_run_outcome(h), -4, `outcome ${h}`);
            eq(ex.pt_run_abort(h), -4, `abort ${h}`);
            eq(ex.pt_run_free(h), -4, `free ${h}`);
            eq(ex.pt_host_complete(h, 1, 1, 0, 0), -4, `complete ${h}`);
        }
    },

    'pt_run_new rejects malformed input without starting anything': async pt => {
        const inst = await pt.rawInstance();
        const h = inst.withStrings(['PRINT(1)', '[1]'], (ex, sp, sn, cp, cn) => ex.pt_run_new(sp, sn, cp, cn));
        eq(h, 0, 'handle');
        eq(inst.result(inst.ex.pt_result_len()), 'cfg must be a JSON object, got array', 'message');
        const p = inst.ex.pt_alloc(2);
        inst.bytes(p, 2).set([0xff, 0xfe]);
        eq(inst.ex.pt_run_new(p, 2, 0, 0), 0, 'invalid UTF-8 source');
        assert(inst.result(inst.ex.pt_result_len()).startsWith('source is not valid UTF-8'), 'utf8 message');
        eq(inst.ex.pt_validate(p, 2, 0, 0), -8, 'validate invalid UTF-8');
        inst.ex.pt_free(p, 2);
        const r = pt.createRun('PRINT(1)', { args: [1] });
        const outcome = await r.done;
        eq(outcome, { ok: false, error: { kind: 'config', message: 'cfg.args must be an array of strings, got a number element' } }, 'config outcome');
    },

    'validate(): syntax, restrictions, unknown functions': async pt => {
        const syntax = await pt.validate('x = (1 +\n', { sourceId: 'main.tee' });
        // lines and columns count from 1 (spec v0.37.0): the jar's `syntax error at 2:1 - …`
        eq([syntax.ok, syntax.problems[0].kind, syntax.problems[0].line, syntax.problems[0].column, syntax.problems[0].atEof], [false, 'syntax', 2, 1, true], 'syntax');
        assert(syntax.problems[0].fullMessage.startsWith('syntax error at 2:1 - '), syntax.problems[0].fullMessage);
        const restricted = await pt.validate('PRINT("reachable")\nif false then\n    x = SHELL("never runs")\nend', { ignored: ['SHELL'] });
        eq(restricted.violations, ["line 3:9: 'SHELL' is not available in this environment"], 'violations (fixture 112)');
        eq(restricted.problems.map(p => [p.kind, p.line, p.column]), [['restricted', 3, 9]], 'restricted');
        const lint = await pt.validate('x = LENN([1])\nGET_X(1)', { externals: ['GET_X'] });
        eq(lint.problems.map(p => [p.kind, p.name, p.line, p.column, p.suggestion]), [['unknown-function', 'LENN', 1, 5, 'LEN']], 'lint');
        eq(await pt.validate('PRINT(LEN([1, 2]))'), { ok: true, problems: [], violations: [] }, 'clean');
        // a huge unknown name is no reason for a slow check (the suggestion search skips names whose
        // length alone puts them out of reach)
        const t0 = performance.now();
        const huge = await pt.validate(`x = ${'A'.repeat(1000000)}(1)`);
        eq([huge.problems[0].kind, huge.problems[0].suggestion], ['unknown-function', null], 'huge name');
        assert(performance.now() - t0 < 500, `validate of a 1,000,000-character name took ${Math.round(performance.now() - t0)} ms`);
        let threw = false;
        try {
            await pt.validate('x = 1', { hidden: 'if' });
        } catch (e) {
            threw = e.message === 'cfg.hidden must be an array, got string';
        }
        assert(threw, 'cfg errors throw');
    },

    'hostCall(): platform operations and error kinds': async () => {
        const call = (host, req) => {
            const r = hostCall(host, JSON.stringify(req));
            return [r[0], new TextDecoder().decode(r.subarray(1))];
        };
        const host = { fs: memoryFs(), env: { USER: 'player' } };
        eq(call(host, { op: 'env', name: 'USER' }), [0, '"player"'], 'env hit');
        eq(call(host, { op: 'env', name: 'NOPE' }), [0, 'null'], 'env miss');
        eq(call({ env: n => (n === 'X' ? 1 : undefined) }, { op: 'env', name: 'X' }), [0, '"1"'], 'env function');
        eq(call(host, { op: 'file.read', path: '/a.txt' }), [0, '"héllo\\nworld"'], 'read');
        eq(call(host, { op: 'file.readAt', path: '/a.txt', offset: 1, length: 3 }), [0, 'é' + 'l'], 'readAt by UTF-8 bytes');
        eq(call(host, { op: 'file.readAt', path: '/a.txt', offset: 99, length: 3 }), [0, ''], 'readAt past the end');
        // host.fs.readAt may answer bytes in any common shape
        const readAt = answer => call({ fs: { readAt: () => answer } }, { op: 'file.readAt', path: '/a', offset: 0, length: 8 });
        eq(readAt(new Uint8Array([104, 105])), [0, 'hi'], 'readAt: Uint8Array');
        eq(readAt(new Uint8Array([104, 105]).buffer), [0, 'hi'], 'readAt: ArrayBuffer');
        eq(readAt(new DataView(new Uint8Array([0, 104, 105]).buffer, 1)), [0, 'hi'], 'readAt: DataView');
        eq(readAt(Buffer.from('hé')), [0, 'hé'], 'readAt: Buffer');
        eq(readAt([104, 105]), [0, 'hi'], 'readAt: array of bytes');
        eq(readAt('hé'), [0, 'hé'], 'readAt: a string is its UTF-8 bytes');
        eq(readAt(null), [0, ''], 'readAt: null is the end of the file');
        eq(call(host, { op: 'file.info', path: '/a.txt' }), [0, '{"type":"file","size":11,"modified":1700000000000}'], 'info');
        eq(call(host, { op: 'file.list', path: '/' }), [0, '[{"name":"b","type":"file","size":1},{"name":"a","type":"dir","size":9}]'], 'list');
        eq(call(host, { op: 'file.exists', path: '/a.txt' }), [0, 'true'], 'exists');
        eq(call(host, { op: 'file.read', path: '/nope' }), [1, '{"kind":"NotFound","message":"/nope"}'], 'NotFound');
        eq(call(host, { op: 'file.delete', path: '/nope' }), [1, '{"kind":"NotFound","message":"gone"}'], 'errno code');
        // a file operation's error names its path (ABI.md §Calls): Node fs errors give theirs, and a
        // reason travels beside it (EPERM: Java's FileSystemException text, not PermissionDenied)
        const throwing = e => ({ fs: { readFile: () => { throw e; } } });
        const nodeError = (code, p) => Object.assign(new Error(`${code}: some text, open '${p}'`), { code, path: p });
        eq(call(throwing(nodeError('ENOTDIR', 'f.txt/x')), { op: 'file.read', path: 'f.txt/x' }), [1, '{"kind":"NotADirectory","message":"f.txt/x"}'], 'Node ENOTDIR: its path');
        eq(call(throwing(nodeError('EPERM', 'f.txt')), { op: 'file.read', path: 'f.txt' }), [1, '{"kind":"Other","message":"f.txt","reason":"Operation not permitted"}'], 'Node EPERM: a reason');
        eq(call(throwing(nodeError('EBUSY', 'f.txt')), { op: 'file.read', path: 'f.txt' }), [1, '{"kind":"Other","message":"EBUSY: some text, open \'f.txt\'"}'], 'another code keeps its text');
        eq(call(throwing(hostError('Other', 'f.txt', 'Read-only file system')), { op: 'file.read', path: 'f.txt' }), [1, '{"kind":"Other","message":"f.txt","reason":"Read-only file system"}'], 'hostError with a reason');
        eq(call({}, { op: 'file.read', path: '/a' }), [1, '{"kind":"Unsupported","message":"file I/O is not available in this environment"}'], 'no fs');
        eq(call({}, { op: 'module.resolve', moduleId: 'm', version: null }), [1, '{"kind":"Other","message":"this host does not resolve modules"}'], 'no resolver');
        eq(call({ resolveModule: () => null }, { op: 'module.resolve', moduleId: 'm', version: 1 }), [0, 'null'], 'not found');
        eq(call({ resolveModule: async () => null }, { op: 'module.resolve', moduleId: 'm' })[0], 1, 'async resolvers are refused');
        eq(call(host, { op: 'file.chmod' }), [1, '{"kind":"Unsupported","message":"unknown host operation \'file.chmod\'"}'], 'unknown op');
        const raw = hostCall(host, '{oops');
        eq([raw[0], new TextDecoder().decode(raw.subarray(1))], [1, '{"kind":"InvalidInput","message":"malformed host request"}'], 'malformed request');
    },

    'a run completes (or, without an interpreter, traps cleanly)': async pt => {
        const lines = [];
        const outcome = await pt.createRun('PRINT("smoke")', {}, { out: l => lines.push(l) }).done;
        if (outcome.ok) {
            eq(lines, ['smoke'], 'output');
            SMOKE.interpreter = 'present';
        } else {
            eq(outcome.error.kind, 'trap', 'outcome kind');
            assert(outcome.error.message.includes('not yet implemented'), `trap message: ${outcome.error.message}`);
            SMOKE.interpreter = 'missing';
        }
        // the engine stays usable after a trap: fresh instances for runs, the tool instance intact
        eq((await pt.validate('PRINT(1)')).ok, true, 'validate after the run');
        const again = await pt.createRun('PRINT("smoke")', {}, { out: () => {} }).done;
        eq(again.ok, outcome.ok, 'second run behaves the same');
    },

    'all 198 fixtures are listed': async () => {
        eq(FIXTURE_LIST.length, 198, 'count');
        const onDisk = fs.readdirSync(FIXTURES).filter(f => f.endsWith('.tee')).map(f => f.slice(0, -4)).sort();
        eq(onDisk, [...FIXTURE_LIST].sort(), 'directory vs list');
        for (const name of FIXTURE_LIST) assert(fs.existsSync(path.join(FIXTURES, `${name}.expected`)), `${name}.expected`);
    },
};

/** The smoke checks; with an interpreter in the build also the engine checks (engine-checks.mjs). */
async function smoke(pt, wasm) {
    let failed = 0;
    const page = pageTests(async () => pt);
    const check = async (name, fn) => {
        try {
            await fn(pt);
            console.log(`ok    smoke: ${name}`);
        } catch (e) {
            failed++;
            console.log(`FAIL  smoke: ${name}\n      ${e.message}`);
        }
    };
    for (const [name, fn] of [...Object.entries(SMOKE), ...Object.entries(GLUE_TESTS), ...Object.entries(page)]) {
        if (typeof fn === 'function') await check(name, fn);
    }
    if (SMOKE.interpreter === 'present') {
        for (const [name, fn] of Object.entries(engineTests(wasm))) await check(name, fn);
        await check('ABI fuzz (abi-fuzz.mjs): seeds 1-4, 1,500 steps x 3 rounds each', async () => {
            const failure = await fuzzSeeds(pt.module, { seed: 1, seeds: 4, steps: 1500, rounds: 3 });
            if (failure) throw new Error(failure);
        });
    }
    return failed;
}

// ---- main ------------------------------------------------------------------------------------

function parseArgs(argv) {
    const opts = { wasm: path.join(ROOT, 'dist/wasm/propertee.wasm'), smoke: false, repeat: 1, clocks: ['real'], only: null, multi: undefined };
    for (let i = 0; i < argv.length; i++) {
        const a = argv[i];
        if (a === '--wasm') opts.wasm = path.resolve(argv[++i]);
        else if (a === '--smoke') opts.smoke = true;
        else if (a === '--repeat') opts.repeat = Math.max(1, Number(argv[++i]) || 1);
        else if (a === '--clock') {
            const c = argv[++i];
            opts.clocks = c === 'both' ? ['real', 'virtual'] : [c];
            if (!opts.clocks.every(x => x === 'real' || x === 'virtual')) throw new Error(`--clock real|virtual|both, got ${c}`);
        } else if (a === '--only') opts.only = argv[++i].split(',').filter(Boolean);
        else if (a === '--multi') opts.multi = argv[++i];
        else throw new Error(`unknown argument ${a}`);
    }
    return opts;
}

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    if (!fs.existsSync(opts.wasm)) {
        console.error(`no wasm at ${opts.wasm} — build it with: sh build-wasm.sh`);
        return 2;
    }
    const pt = await load(opts.wasm);
    console.log(`propertee.wasm ${pt.version().version} (spec ${pt.version().specVersion}) — ${opts.wasm}`);
    let failures = await smoke(pt, opts.wasm);
    if (opts.smoke) {
        console.log(`smoke: ${failures ? `${failures} failed` : 'all passed'} (interpreter ${SMOKE.interpreter})`);
        return failures ? 1 : 0;
    }
    if (SMOKE.interpreter !== 'present') {
        console.error('the interpreter is missing in this build (a run traps): fixtures not run');
        return 1;
    }
    let multi;
    try {
        multi = await multiMode(pt, opts.multi);
    } catch (e) {
        console.error(e.message);
        return 2;
    }
    const names = opts.only ?? FIXTURE_LIST;
    const problems = [];
    let prefixChecks = 0;
    const started = performance.now();
    for (const clock of opts.clocks) {
        for (const name of names) {
            const prefix = multi === 'prefix' && STAGE2_MULTI.includes(name);
            const problem = await checkFixture(pt, name, clock, opts.repeat, prefix);
            if (problem) problems.push(problem);
            if (prefix) prefixChecks++;
            console.log(`${problem ? 'FAIL' : prefix ? 'part' : 'ok  '}  ${clock.padEnd(7)} ${name}${prefix ? ' (up to its first multi)' : ''}`);
        }
    }
    const checks = names.length * opts.clocks.length;
    const runs = checks * opts.repeat;
    const partial = prefixChecks ? `; ${prefixChecks} of them only up to the first multi: '${MULTI_STUB}' in this build` : '';
    console.log(`\n${checks - problems.length}/${checks} fixture checks passed (${runs} runs, ${Math.round(performance.now() - started)} ms${partial})`);
    for (const p of problems) console.log(`\n${p}`);
    return problems.length || failures ? 1 : 0;
}

process.exitCode = await main();
