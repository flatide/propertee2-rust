//! Semantic conformance: run each fixture through the [`Engine`] and compare the merged output
//! byte for byte against `.expected` (Java `ConformanceTest` + `Fixtures`). The fixture list is
//! HARDCODED (not discovered) so a missing or stray fixture is a failure; the `.expected` files
//! are never edited. Host injections per fixture follow `docs/conformance-tests.md`.
//!
//! - one `#[test]` per fixture (real clock, like Java), filterable by name:
//!   `cargo test -p propertee-core --test conformance f066_sort`
//! - `all_fixtures_virtual_clock`: every fixture again under a [`VirtualClock`] (no wall time)
//! - `all_fixtures_sliced_by_every_poll_budget`: every fixture poll-driven ([`Engine::start`])
//!   with poll budgets 1 to 16 under a [`VirtualClock`]: slicing never changes the output
//! - `PROPERTEE_CONFORMANCE_REPEAT=5` repeats every run (determinism check)
//! - built without the `regex` feature, the fixtures that need it are skipped (`REGEX_FIXTURES`)

use propertee_core::coop::{Step, VirtualClock};
use propertee_core::interp::Sink;
use propertee_core::module::{ModuleRequest, ModuleSource, ResolveError};
use propertee_core::value::{Obj, Value};
use propertee_core::{Engine, EngineError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures")
}

fn read_fixture(rel: &str) -> String {
    let p = fixtures_dir().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", p.display()))
}

/// Java `Fixtures.ALL` (31, 79, 104, 155 and 156 are intentionally absent).
const FIXTURES: &[&str] = &[
    "01_variables_types", "02_arithmetic", "03_comparisons_logic", "04_if_else",
    "05_condition_loop", "06_value_loop", "07_keyvalue_loop", "08_break_continue",
    "09_functions", "10_recursion", "11_arrays", "12_objects",
    "13_strings", "14_scope", "15_nested_loops", "16_thread_basic",
    "17_thread_results", "18_thread_global_snapshot", "19_thread_sleep", "20_thread_monitor",
    "21_thread_no_result", "22_thread_calling_thread", "23_error_type_mismatch", "24_error_undefined_var",
    "25_error_undefined_func", "26_error_div_zero", "27_error_null_access", "28_error_not_boolean",
    "29_error_loop_limit", "30_thread_local_scope", "32_error_monitor_assign", "33_complex_expressions",
    "34_builtin_properties", "35_object_computed_keys", "36_function_with_loops", "37_thread_with_loops",
    "38_many_threads", "39_escape_strings", "40_multi_after_multi", "41_result_pattern",
    "42_global_prefix", "43_global_prefix_error", "44_global_prefix_thread", "45_global_prefix_thread_error",
    "46_thread_error_result", "47_spawn_outside_multi", "48_has_key", "49_multi_result_collection",
    "50_multi_dynamic_spawn", "51_multi_auto_keys", "52_multi_duplicate_key_error", "53_len_on_maps",
    "54_map_positional_access", "55_thread_status_field", "56_monitor_reads_result", "57_dynamic_thread_keys",
    "58_dynamic_key_digit_error", "59_dynamic_key_type_error", "60_dynamic_key_duplicate", "61_duplicate_auto_key",
    "62_range_array", "63_range_step_zero", "64_time_functions", "65_keys",
    "66_sort", "67_sort_errors", "68_cow_semantics", "69_thread_isolation",
    "70_debug_statement", "71_async_external", "72_shell", "73_keyword_ignore",
    "74_function_ignore", "75_range_step_eval_once", "76_range_tiny_float_bound", "77_range_int_overflow",
    "78_task_basic", "80_task_unique_ids", "81_string_matching", "82_map_extensions",
    "83_type_env", "84_json", "85_file_io", "86_props_object",
    "87_short_circuit", "88_error_condition_not_boolean", "89_error_loop_condition_not_boolean",
    "90_slice_count", "91_error_random_single_arg", "92_error_len_non_collection",
    "93_null_literal", "94_json_null_roundtrip", "95_error_null_condition",
    "96_error_null_member",
    "97_elseif", "98_error_elseif_condition",
    "99_fail", "100_unwrap", "101_result_brand", "102_error_unwrap_nonresult",
    "103_fail_thread",
    "105_error_reserved_function_name", "106_function_name_case",
    "107_integer_limits", "108_error_integer_overflow", "109_error_integer_literal",
    "110_error_integer_overflow_builtin", "111_thread_ignored_function",
    "112_load_reject_dead_branch", "113_number_display", "114_number_identity",
    "115_error_sum_overflow",
    "116_array_contains",
    "117_monitor_watchdog_locals", "118_monitor_captures_snapshot",
    "119_error_monitor_global_member", "120_monitor_fresh_scope",
    "121_multi_setup_global_write",
    "122_find_positions", "123_error_find_empty",
    "124_read_json_file", "125_read_file_write_json",
    "126_multi_limit_cap", "127_multi_limit_one", "128_error_multi_limit_zero",
    "129_error_multi_limit_decimal",
    "130_args", "131_args_empty",
    "132_monitor_thread_info",
    "133_import_modules",
    "134_words_whitespace", "135_error_split_empty_delimiter",
    "136_to_number_numerals", "137_error_to_number_hex",
    "138_file_lines", "139_error_file_lines_missing",
    "140_list_dir_pattern",
    "141_regex_find_object", "142_regex_find_all", "143_error_regex_find_old_index",
    "144_error_regex_invalid_pattern",
    "145_round_digits", "146_round_ties", "147_error_round_args", "148_format",
    "149_printf", "150_error_format", "151_error_math_args",
    "152_text", "153_align", "154_error_text_align",
    "157_integer_range_builtins",
    "158_error_positions",
    "159_json_parse_strict",
    "160_error_loop_limit_hint",
    "161_error_number_overflow", "162_min_max_sum_lists",
    "163_on_error", "164_on_error_handler_error", "165_on_error_normal_end",
    "166_on_error_threads", "167_on_error_otherwise_block", "168_error_on_error_place",
    "169_error_on_error_twice", "171_error_monitor_interval",
    "172_otherwise", "173_otherwise_threads", "174_error_otherwise",
    "175_error_return_same_line", "176_error_continue_in_function", "177_error_otherwise_set_in_call",
    // spec v0.38.0: HAS_KEY follows keys into nested data, and GET reads what may not be there
    "178_has_key_path", "179_get", "180_error_get_arguments",
    // spec v0.39.0: STOP_THREAD, KILL_THREAD and onstop
    "181_stop_thread", "182_kill_thread", "183_on_stop_scope", "184_stop_nested_multi",
    "185_stop_from_monitor", "186_error_stop_thread_arguments", "187_error_on_stop_place",
    "188_error_on_stop_twice",
    // spec v0.40.0: onerror and onstop are one word each and name what happened (170, a word
    // other than `error` after `on`, was removed: that is a syntax error now)
    "189_handler_names",
    // spec v0.40.0: STOP_THREAD/KILL_THREAD take a key or an array of keys, and a reason
    "190_stop_thread_reason",
    // spec v0.40.0: the end of a thread's function is a stop point (Java 634443f)
    "191_stop_thread_at_return",
    // spec v0.41.0: null is the empty object, written the way JSON writes it
    "192_null_empty_object", "193_error_null_as_object",
    // What every runtime must agree on though no spec version changed it (Java 0.53.0): TO_STRING
    // and a computed key are the value's display text; type errors name types as TYPE_OF does
    "194_value_text", "195_error_operand_types",
    // spec v0.42.0: several LIST_DIR / LIST_DIR_NAMES name patterns in one (host-injected testDir)
    "196_list_dir_patterns",
    // spec v0.43.0: text files in an encoding other than UTF-8 (host-injected testDir)
    "197_file_encodings",
    // spec v0.45.0: PROGRESS — a thread's progress, read by its block's monitor
    "198_progress",
    // spec v0.46.0: LIST_DIR / LIST_DIR_NAMES options — type and hidden (host-injected testDir)
    "199_list_dir_options",
    // spec v0.47.0: an imported module imports other modules (host-resolved shop/*.tee)
    "200_nested_imports",
    // What every runtime must agree on though no spec version changed it (Java 0.63.0): a thread's
    // value in the result is its own, where a thread's turn ends, and what a loop goes over
    "201_thread_values", "202_thread_turns", "203_loop_over_changed_collection",
    // spec v0.48.0: a loop goes over a deep copy taken when it starts
    "204_loop_goes_over_a_copy",
];

/// Fixtures that do file I/O against a fresh temp dir injected as the `testDir` property.
const TEMP_DIR_FIXTURES: &[&str] = &[
    "85_file_io",
    "124_read_json_file",
    "125_read_file_write_json",
    "138_file_lines",
    "140_list_dir_pattern",
    "196_list_dir_patterns",
    "197_file_encodings",
    "199_list_dir_options",
];

/// The only fixture saved without a final newline (a file artifact, not a behavior difference).
const NO_TRAILING_NEWLINE_ARTIFACT: &str = "86_props_object";

/// Fixtures that need the `regex` feature (MATCHES / REGEX_FIND): without it those builtins
/// raise "not available in this environment", so such a build skips them.
const REGEX_FIXTURES: &[&str] = &[
    "81_string_matching",
    "141_regex_find_object",
    "142_regex_find_all",
    "143_error_regex_find_old_index",
    "144_error_regex_invalid_pattern",
];

/// Whether this build of the crate can run fixture `name` ([`REGEX_FIXTURES`]).
fn runnable(name: &str) -> bool {
    cfg!(feature = "regex") || !REGEX_FIXTURES.contains(&name)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClockKind {
    Real,
    Virtual,
}

fn props_for(name: &str) -> Obj {
    let mut p = Obj::new();
    match name {
        "34_builtin_properties" => {
            p.insert("width", Value::Int(100));
            p.insert("height", Value::Int(200));
            p.insert("name", Value::from("test"));
        }
        "86_props_object" => {
            p.insert("a", Value::Int(40));
            p.insert("b", Value::Int(2));
        }
        _ => {}
    }
    p
}

fn str_arg(args: &[Value], i: usize) -> Option<String> {
    args.get(i).and_then(|v| v.as_str()).map(str::to_string)
}

/// Java `((Number) x).intValue()`.
fn int_value(v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Int(i)) => *i as i32,
        Some(Value::Dec(d)) => *d as i32,
        _ => 0,
    }
}

/// The host integration each fixture documents (Java `ConformanceTest.engineFor`).
fn engine_for(name: &str, clock: ClockKind) -> Engine {
    let mut e = Engine::new();
    if clock == ClockKind::Virtual {
        e.set_clock(Arc::new(VirtualClock::new(1_760_000_000_000, 540)));
    }
    match name {
        "130_args" => {
            e.set_args(vec!["alpha".into(), "beta".into(), "42".into()]);
        }
        "41_result_pattern" => {
            e.register_external("GET_BALANCE", |a| match str_arg(&a, 0).as_deref() {
                Some("alice") => Ok(Value::Int(3000)),
                Some("bob") => Ok(Value::Int(0)),
                _ => Err("account not found".to_string()),
            })
            .unwrap();
            e.register_external("DIVIDE_SAFE", |a| {
                let (x, y) = (int_value(a.first()), int_value(a.get(1)));
                if y == 0 {
                    return Err("division by zero".to_string());
                }
                Ok(Value::from(x.wrapping_div(y)))
            })
            .unwrap();
        }
        "71_async_external" => {
            e.register_external_async("SLOW_FETCH", |a| {
                let n = str_arg(&a, 0).unwrap_or_default();
                if n == "error" {
                    return Err("fetch error: error".to_string());
                }
                Ok(Value::from(format!("{n}_data")))
            })
            .unwrap();
            e.register_external_async("SLOW_COMPUTE", |a| Ok(Value::from(int_value(a.first()).wrapping_mul(10))))
                .unwrap();
            e.register_external_async("SLOW_TIMEOUT", |_| Err("timeout".to_string())).unwrap();
        }
        "73_keyword_ignore" => {
            e.set_hidden_keywords(["if"]);
        }
        "74_function_ignore" | "112_load_reject_dead_branch" => {
            e.set_ignored_functions(["SHELL"]);
        }
        "111_thread_ignored_function" => {
            e.set_ignored_functions(["blocked_fn"]);
        }
        "133_import_modules" => {
            let resolver = |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
                if req.module_id != "util.file" {
                    return Ok(None);
                }
                let version = req.version.unwrap_or(2);
                if version != 1 && version != 2 {
                    return Ok(None);
                }
                let resource = format!("util/file.{version}.tee");
                Ok(Some(ModuleSource {
                    module_id: req.module_id.clone(),
                    version: Some(version),
                    source_id: format!("fixture:{resource}"),
                    source: read_fixture(&resource),
                }))
            };
            e.set_module_resolver(Some(Arc::new(resolver)));
        }
        "200_nested_imports" => {
            let resolver = |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
                let version = req.version.or((req.module_id == "shop.text").then_some(2));
                let path = req.module_id.replace('.', "/");
                let resource = version.map_or_else(|| format!("{path}.tee"), |v| format!("{path}.{v}.tee"));
                Ok(Some(ModuleSource {
                    module_id: req.module_id.clone(),
                    version,
                    source_id: format!("fixture:{resource}"),
                    source: read_fixture(&resource),
                }))
            };
            e.set_module_resolver(Some(Arc::new(resolver)));
        }
        _ => {}
    }
    e
}

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = TEMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("propertee-rust-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Run one fixture: through [`Engine::run`], or (`budget`) poll-driven with that poll budget.
fn run_fixture(name: &str, clock: ClockKind, budget: Option<u32>) -> String {
    let source = read_fixture(&format!("{name}.tee"));
    let engine = engine_for(name, clock);
    let run = |props: &Obj| match budget {
        None => engine.run(&source, props),
        Some(steps) => run_sliced(&engine, &source, props, steps),
    };
    if TEMP_DIR_FIXTURES.contains(&name) {
        let dir = temp_dir(name);
        let mut props = Obj::new();
        props.insert("testDir", Value::from(dir.to_string_lossy().to_string()));
        let out = run(&props);
        let _ = std::fs::remove_dir_all(&dir);
        out.unwrap_or_else(|e| panic!("{name}: run failed: {e}"))
    } else {
        run(&props_for(name)).unwrap_or_else(|e| panic!("{name}: run failed: {e}"))
    }
}

/// [`Engine::run`]'s merged output, from a run started with [`Engine::start`] and polled with a
/// budget of `steps` statements and loop iterations per poll (blocking work in flight is waited
/// for by polling again).
fn run_sliced(engine: &Engine, source: &str, props: &Obj, steps: u32) -> Result<String, EngineError> {
    let buffer = Arc::new(Mutex::new(String::new()));
    let sink = |b: &Arc<Mutex<String>>| -> Sink {
        let b = Arc::clone(b);
        Box::new(move |line: &str| {
            let mut s = b.lock().unwrap();
            s.push_str(line);
            s.push('\n');
        })
    };
    let r = engine.start(source, props, sink(&buffer), sink(&buffer)).and_then(|mut exec| {
        exec.set_poll_budget(steps);
        loop {
            match exec.poll() {
                Step::Done => return exec.finish(),
                Step::Sleep(0) => {}
                Step::Sleep(_) | Step::WaitHost => std::thread::sleep(std::time::Duration::from_micros(50)),
            }
        }
    });
    let mut out = std::mem::take(&mut *buffer.lock().unwrap());
    match r {
        Ok(_) => Ok(out),
        Err(EngineError::Runtime(e)) => {
            out.push_str("Runtime error: ");
            out.push_str(&e.positioned());
            out.push('\n');
            Ok(out)
        }
        // as `Engine::run`: the failure was reported before the handler ran
        Err(EngineError::Handled { .. }) => Ok(out),
        Err(e) => Err(e),
    }
}

fn strip_one_trailing_newline(s: &str) -> &str {
    s.strip_suffix('\n').unwrap_or(s)
}

/// Run one fixture (repeated `PROPERTEE_CONFORMANCE_REPEAT` times); `Err(diff text)` on mismatch.
fn check(name: &str, clock: ClockKind) -> Result<(), String> {
    let repeat: usize = std::env::var("PROPERTEE_CONFORMANCE_REPEAT").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    for round in 1..=repeat.max(1) {
        compare(name, &run_fixture(name, clock, None)).map_err(|e| format!("{e} (round {round}/{repeat})"))?;
    }
    Ok(())
}

/// `actual` against the fixture's `.expected`; `Err(diff text)` on mismatch.
fn compare(name: &str, actual_raw: &str) -> Result<(), String> {
    let expected_raw = read_fixture(&format!("{name}.expected"));
    let (expected, actual) = if name == NO_TRAILING_NEWLINE_ARTIFACT {
        (strip_one_trailing_newline(&expected_raw), strip_one_trailing_newline(actual_raw))
    } else {
        (expected_raw.as_str(), actual_raw)
    };
    if expected != actual {
        return Err(format!(
            "stdout mismatch for {name}.tee\n--- expected\n{expected}\n--- actual\n{actual}\n--- first difference at line {}",
            first_diff_line(expected, actual)
        ));
    }
    Ok(())
}

fn first_diff_line(a: &str, b: &str) -> usize {
    let mut la = a.lines();
    let mut lb = b.lines();
    let mut n = 1;
    loop {
        match (la.next(), lb.next()) {
            (Some(x), Some(y)) if x == y => n += 1,
            (None, None) => return n,
            _ => return n,
        }
    }
}

macro_rules! fixture_tests {
    ($($(#[$attr:meta])* $fn_name:ident => $fixture:literal),* $(,)?) => {
        $(
            #[test]
            $(#[$attr])*
            fn $fn_name() {
                if let Err(msg) = check($fixture, ClockKind::Real) {
                    panic!("{msg}");
                }
            }
        )*
    };
}

fixture_tests! {
    f001_variables_types => "01_variables_types", f002_arithmetic => "02_arithmetic",
    f003_comparisons_logic => "03_comparisons_logic", f004_if_else => "04_if_else",
    f005_condition_loop => "05_condition_loop", f006_value_loop => "06_value_loop",
    f007_keyvalue_loop => "07_keyvalue_loop", f008_break_continue => "08_break_continue",
    f009_functions => "09_functions", f010_recursion => "10_recursion",
    f011_arrays => "11_arrays", f012_objects => "12_objects",
    f013_strings => "13_strings", f014_scope => "14_scope",
    f015_nested_loops => "15_nested_loops", f016_thread_basic => "16_thread_basic",
    f017_thread_results => "17_thread_results", f018_thread_global_snapshot => "18_thread_global_snapshot",
    f019_thread_sleep => "19_thread_sleep", f020_thread_monitor => "20_thread_monitor",
    f021_thread_no_result => "21_thread_no_result", f022_thread_calling_thread => "22_thread_calling_thread",
    f023_error_type_mismatch => "23_error_type_mismatch", f024_error_undefined_var => "24_error_undefined_var",
    f025_error_undefined_func => "25_error_undefined_func", f026_error_div_zero => "26_error_div_zero",
    f027_error_null_access => "27_error_null_access", f028_error_not_boolean => "28_error_not_boolean",
    f029_error_loop_limit => "29_error_loop_limit", f030_thread_local_scope => "30_thread_local_scope",
    f032_error_monitor_assign => "32_error_monitor_assign", f033_complex_expressions => "33_complex_expressions",
    f034_builtin_properties => "34_builtin_properties", f035_object_computed_keys => "35_object_computed_keys",
    f036_function_with_loops => "36_function_with_loops", f037_thread_with_loops => "37_thread_with_loops",
    f038_many_threads => "38_many_threads", f039_escape_strings => "39_escape_strings",
    f040_multi_after_multi => "40_multi_after_multi", f041_result_pattern => "41_result_pattern",
    f042_global_prefix => "42_global_prefix", f043_global_prefix_error => "43_global_prefix_error",
    f044_global_prefix_thread => "44_global_prefix_thread", f045_global_prefix_thread_error => "45_global_prefix_thread_error",
    f046_thread_error_result => "46_thread_error_result", f047_spawn_outside_multi => "47_spawn_outside_multi",
    f048_has_key => "48_has_key", f049_multi_result_collection => "49_multi_result_collection",
    f050_multi_dynamic_spawn => "50_multi_dynamic_spawn", f051_multi_auto_keys => "51_multi_auto_keys",
    f052_multi_duplicate_key_error => "52_multi_duplicate_key_error", f053_len_on_maps => "53_len_on_maps",
    f054_map_positional_access => "54_map_positional_access", f055_thread_status_field => "55_thread_status_field",
    f056_monitor_reads_result => "56_monitor_reads_result", f057_dynamic_thread_keys => "57_dynamic_thread_keys",
    f058_dynamic_key_digit_error => "58_dynamic_key_digit_error", f059_dynamic_key_type_error => "59_dynamic_key_type_error",
    f060_dynamic_key_duplicate => "60_dynamic_key_duplicate", f061_duplicate_auto_key => "61_duplicate_auto_key",
    f062_range_array => "62_range_array", f063_range_step_zero => "63_range_step_zero",
    f064_time_functions => "64_time_functions", f065_keys => "65_keys",
    f066_sort => "66_sort", f067_sort_errors => "67_sort_errors",
    f068_cow_semantics => "68_cow_semantics", f069_thread_isolation => "69_thread_isolation",
    f070_debug_statement => "70_debug_statement", f071_async_external => "71_async_external",
    f072_shell => "72_shell", f073_keyword_ignore => "73_keyword_ignore",
    f074_function_ignore => "74_function_ignore", f075_range_step_eval_once => "75_range_step_eval_once",
    f076_range_tiny_float_bound => "76_range_tiny_float_bound", f077_range_int_overflow => "77_range_int_overflow",
    f078_task_basic => "78_task_basic", f080_task_unique_ids => "80_task_unique_ids",
    #[cfg_attr(not(feature = "regex"), ignore = "MATCHES/REGEX_FIND need the regex feature")]
    f081_string_matching => "81_string_matching", f082_map_extensions => "82_map_extensions",
    f083_type_env => "83_type_env", f084_json => "84_json",
    f085_file_io => "85_file_io", f086_props_object => "86_props_object",
    f087_short_circuit => "87_short_circuit", f088_error_condition_not_boolean => "88_error_condition_not_boolean",
    f089_error_loop_condition_not_boolean => "89_error_loop_condition_not_boolean", f090_slice_count => "90_slice_count",
    f091_error_random_single_arg => "91_error_random_single_arg", f092_error_len_non_collection => "92_error_len_non_collection",
    f093_null_literal => "93_null_literal", f094_json_null_roundtrip => "94_json_null_roundtrip",
    f095_error_null_condition => "95_error_null_condition", f096_error_null_member => "96_error_null_member",
    f097_elseif => "97_elseif", f098_error_elseif_condition => "98_error_elseif_condition",
    f099_fail => "99_fail", f100_unwrap => "100_unwrap",
    f101_result_brand => "101_result_brand", f102_error_unwrap_nonresult => "102_error_unwrap_nonresult",
    f103_fail_thread => "103_fail_thread", f105_error_reserved_function_name => "105_error_reserved_function_name",
    f106_function_name_case => "106_function_name_case", f107_integer_limits => "107_integer_limits",
    f108_error_integer_overflow => "108_error_integer_overflow", f109_error_integer_literal => "109_error_integer_literal",
    f110_error_integer_overflow_builtin => "110_error_integer_overflow_builtin", f111_thread_ignored_function => "111_thread_ignored_function",
    f112_load_reject_dead_branch => "112_load_reject_dead_branch", f113_number_display => "113_number_display",
    f114_number_identity => "114_number_identity", f115_error_sum_overflow => "115_error_sum_overflow",
    f116_array_contains => "116_array_contains", f117_monitor_watchdog_locals => "117_monitor_watchdog_locals",
    f118_monitor_captures_snapshot => "118_monitor_captures_snapshot", f119_error_monitor_global_member => "119_error_monitor_global_member",
    f120_monitor_fresh_scope => "120_monitor_fresh_scope", f121_multi_setup_global_write => "121_multi_setup_global_write",
    f122_find_positions => "122_find_positions", f123_error_find_empty => "123_error_find_empty",
    f124_read_json_file => "124_read_json_file", f125_read_file_write_json => "125_read_file_write_json",
    f126_multi_limit_cap => "126_multi_limit_cap", f127_multi_limit_one => "127_multi_limit_one",
    f128_error_multi_limit_zero => "128_error_multi_limit_zero", f129_error_multi_limit_decimal => "129_error_multi_limit_decimal",
    f130_args => "130_args", f131_args_empty => "131_args_empty",
    f132_monitor_thread_info => "132_monitor_thread_info", f133_import_modules => "133_import_modules",
    f134_words_whitespace => "134_words_whitespace", f135_error_split_empty_delimiter => "135_error_split_empty_delimiter",
    f136_to_number_numerals => "136_to_number_numerals", f137_error_to_number_hex => "137_error_to_number_hex",
    f138_file_lines => "138_file_lines", f139_error_file_lines_missing => "139_error_file_lines_missing",
    f140_list_dir_pattern => "140_list_dir_pattern",
    #[cfg_attr(not(feature = "regex"), ignore = "MATCHES/REGEX_FIND need the regex feature")]
    f141_regex_find_object => "141_regex_find_object",
    #[cfg_attr(not(feature = "regex"), ignore = "MATCHES/REGEX_FIND need the regex feature")]
    f142_regex_find_all => "142_regex_find_all",
    #[cfg_attr(not(feature = "regex"), ignore = "MATCHES/REGEX_FIND need the regex feature")]
    f143_error_regex_find_old_index => "143_error_regex_find_old_index",
    #[cfg_attr(not(feature = "regex"), ignore = "MATCHES/REGEX_FIND need the regex feature")]
    f144_error_regex_invalid_pattern => "144_error_regex_invalid_pattern",
    f145_round_digits => "145_round_digits", f146_round_ties => "146_round_ties",
    f147_error_round_args => "147_error_round_args", f148_format => "148_format",
    f149_printf => "149_printf", f150_error_format => "150_error_format",
    f151_error_math_args => "151_error_math_args", f152_text => "152_text",
    f153_align => "153_align", f154_error_text_align => "154_error_text_align",
    f157_integer_range_builtins => "157_integer_range_builtins", f158_error_positions => "158_error_positions",
    f159_json_parse_strict => "159_json_parse_strict", f160_error_loop_limit_hint => "160_error_loop_limit_hint",
    f161_error_number_overflow => "161_error_number_overflow", f162_min_max_sum_lists => "162_min_max_sum_lists",
    f163_on_error => "163_on_error", f164_on_error_handler_error => "164_on_error_handler_error",
    f165_on_error_normal_end => "165_on_error_normal_end", f166_on_error_threads => "166_on_error_threads",
    f167_on_error_otherwise_block => "167_on_error_otherwise_block", f168_error_on_error_place => "168_error_on_error_place",
    f169_error_on_error_twice => "169_error_on_error_twice",
    f171_error_monitor_interval => "171_error_monitor_interval", f172_otherwise => "172_otherwise",
    f173_otherwise_threads => "173_otherwise_threads", f174_error_otherwise => "174_error_otherwise",
    f175_error_return_same_line => "175_error_return_same_line", f176_error_continue_in_function => "176_error_continue_in_function",
    f177_error_otherwise_set_in_call => "177_error_otherwise_set_in_call", f178_has_key_path => "178_has_key_path",
    f179_get => "179_get", f180_error_get_arguments => "180_error_get_arguments",
    f181_stop_thread => "181_stop_thread", f182_kill_thread => "182_kill_thread",
    f183_on_stop_scope => "183_on_stop_scope", f184_stop_nested_multi => "184_stop_nested_multi",
    f185_stop_from_monitor => "185_stop_from_monitor", f186_error_stop_thread_arguments => "186_error_stop_thread_arguments",
    f187_error_on_stop_place => "187_error_on_stop_place", f188_error_on_stop_twice => "188_error_on_stop_twice",
    f189_handler_names => "189_handler_names", f190_stop_thread_reason => "190_stop_thread_reason",
    f191_stop_thread_at_return => "191_stop_thread_at_return",
    f192_null_empty_object => "192_null_empty_object", f193_error_null_as_object => "193_error_null_as_object",
    f194_value_text => "194_value_text", f195_error_operand_types => "195_error_operand_types",
    f196_list_dir_patterns => "196_list_dir_patterns", f197_file_encodings => "197_file_encodings",
    f198_progress => "198_progress", f199_list_dir_options => "199_list_dir_options",
    f200_nested_imports => "200_nested_imports",
    f201_thread_values => "201_thread_values", f202_thread_turns => "202_thread_turns",
    f203_loop_over_changed_collection => "203_loop_over_changed_collection",
    f204_loop_goes_over_a_copy => "204_loop_goes_over_a_copy",
}

#[test]
fn all_fixtures_listed() {
    assert_eq!(FIXTURES.len(), 198);
    let mut on_disk: Vec<String> = std::fs::read_dir(fixtures_dir())
        .expect("fixtures dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter_map(|n| n.strip_suffix(".tee").map(str::to_string))
        .collect();
    on_disk.sort();
    let mut listed: Vec<String> = FIXTURES.iter().map(|s| s.to_string()).collect();
    listed.sort();
    assert_eq!(on_disk, listed, "fixture directory and hardcoded list differ");
    for name in FIXTURES {
        assert!(fixtures_dir().join(format!("{name}.expected")).exists(), "{name}.expected missing");
    }
}

/// Java `checkAgreesWithTheRunOnEveryFixture` (0.54.0): [`Engine::check`] over every fixture, with
/// the fixture's host setup. A fixture it refuses is one whose run is refused before its first
/// statement — the run prints that same error and nothing else. The load-time refusals among the
/// fixtures (blocked constructs, onerror/onstop placement, `return`) are refused; the rest pass.
#[test]
fn check_agrees_with_the_run_on_every_fixture() {
    let mut refused = 0;
    for name in FIXTURES {
        let source = read_fixture(&format!("{name}.tee"));
        match engine_for(name, ClockKind::Real).check(&source) {
            Ok(()) => {}
            Err(EngineError::Runtime(e)) => {
                refused += 1;
                let ran = run_fixture(name, ClockKind::Real, None);
                assert_eq!(ran, format!("Runtime error: {}\n", e.positioned()), "{name}");
            }
            Err(e) => panic!("{name}: {e}"),
        }
    }
    assert!(refused >= 5, "{refused} fixtures refused at load");
}

/// Every fixture under a virtual clock: SLEEP/monitor timing without wall time.
#[test]
fn all_fixtures_virtual_clock() {
    let mut failures = Vec::new();
    for name in FIXTURES.iter().filter(|name| runnable(name)) {
        let result = std::panic::catch_unwind(|| check(name, ClockKind::Virtual));
        match result {
            Ok(Ok(())) => {}
            Ok(Err(msg)) => failures.push(msg),
            Err(_) => failures.push(format!("{name}: panicked")),
        }
    }
    let swept = FIXTURES.iter().filter(|name| runnable(name)).count();
    assert!(failures.is_empty(), "{} of {} fixtures failed under the virtual clock:\n{}", failures.len(), swept, failures.join("\n\n"));
}

/// Slicing never changes execution order: every fixture, poll-driven with every poll budget from 1
/// to 16 steps (statement boundaries and loop iterations), prints exactly its `.expected` (virtual
/// clock: SLEEP and monitor timing without wall time). The fixtures are shared out to a few
/// threads, each with a big stack, as `Engine::run` has.
#[test]
fn all_fixtures_sliced_by_every_poll_budget() {
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(scope, || {
                    while let Some(name) = FIXTURES.get(next.fetch_add(1, Ordering::SeqCst)) {
                        if !runnable(name) {
                            continue;
                        }
                        for budget in 1..=16 {
                            let result = std::panic::catch_unwind(|| compare(name, &run_fixture(name, ClockKind::Virtual, Some(budget))));
                            let failure = match result {
                                Ok(Ok(())) => continue,
                                Ok(Err(msg)) => format!("budget {budget}: {msg}"),
                                Err(_) => format!("{name} (budget {budget}): panicked"),
                            };
                            failures.lock().unwrap().push(failure);
                        }
                    }
                })
                .unwrap();
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{} sliced runs failed:\n{}", failures.len(), failures.join("\n\n"));
}
