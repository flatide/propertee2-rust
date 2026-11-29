// `multi`/`thread`/`monitor` are the interpreter's stage 2. Until a build has them, a `multi` block
// is the runtime error MULTI_STUB, and the harnesses check scripts that reach one only up to it:
// the run must stop there, after printing exactly the lines the reference output starts with.
// Shared by wasm-conformance.mjs and playground-samples.mjs.

/** The fixtures of the stage-1 era (the 136 of Java 0.35.0) that need `multi` (43). Every build
 *  since has stage 2; the fixtures added with 0.47.0 come from such builds and are not listed. */
export const STAGE2_MULTI = [
    '16_thread_basic', '17_thread_results', '18_thread_global_snapshot', '19_thread_sleep',
    '20_thread_monitor', '21_thread_no_result', '22_thread_calling_thread', '30_thread_local_scope',
    '32_error_monitor_assign', '37_thread_with_loops', '38_many_threads', '40_multi_after_multi',
    '44_global_prefix_thread', '45_global_prefix_thread_error', '46_thread_error_result',
    '49_multi_result_collection', '50_multi_dynamic_spawn', '51_multi_auto_keys', '55_thread_status_field',
    '56_monitor_reads_result', '57_dynamic_thread_keys', '58_dynamic_key_digit_error',
    '59_dynamic_key_type_error', '65_keys', '67_sort_errors', '69_thread_isolation', '71_async_external',
    '72_shell', '78_task_basic', '80_task_unique_ids', '103_fail_thread', '117_monitor_watchdog_locals',
    '118_monitor_captures_snapshot', '119_error_monitor_global_member', '120_monitor_fresh_scope',
    '121_multi_setup_global_write', '126_multi_limit_cap', '127_multi_limit_one', '130_args',
    '132_monitor_thread_info', '133_import_modules', '136_to_number_numerals', '138_file_lines',
];

/** The runtime error of a `multi` block in an interpreter without stage 2. */
export const MULTI_STUB = 'multi is not implemented yet';

/** True when this build's `multi` is the stage-1 stub (a minimal block says so). */
export async function multiIsStub(pt) {
    const source = 'function f() do\n    return 1\nend\nmulti r do\n    thread a: f()\nend';
    const outcome = await pt.createRun(source, {}, { out: () => {}, err: () => {} }).done;
    return isStubOutcome(outcome);
}

/** The outcome of a run cut short by the stage-1 `multi`. */
export function isStubOutcome(outcome) {
    return !outcome.ok && outcome.error.kind === 'runtime' && outcome.error.message === MULTI_STUB;
}

/** `actual` is whole lines `expected` starts with (what a run cut short at `multi` printed). */
export function isLinePrefix(actual, expected) {
    return expected.startsWith(actual) && (actual === '' || actual.endsWith('\n'));
}

/** `--multi auto|prefix|full` (else PROPERTEE_WASM_MULTI, else auto) → 'prefix' or 'full'. */
export async function multiMode(pt, requested = process.env.PROPERTEE_WASM_MULTI || 'auto') {
    if (requested === 'prefix' || requested === 'full') return requested;
    if (requested !== 'auto') throw new Error(`--multi auto|prefix|full, got ${requested}`);
    return (await multiIsStub(pt)) ? 'prefix' : 'full';
}
