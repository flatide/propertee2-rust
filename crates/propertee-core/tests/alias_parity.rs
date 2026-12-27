//! Aliasing parity with the reference jar: values follow Java's reference semantics — a read
//! yields the live container, a store copies (`Values.deepCopy`), a loop goes over a copy of its
//! collection (spec v0.48.0; see `propertee_core::value`). One test per aliasing form.
//!
//! Every script in `tests/alias/` was run through the propertee2 jar (0.47.0, 3 identical runs, and
//! again with 0.63.0, whose loops and `multi` results copy: 24 changed, five were added); its
//! `.expected` file is the jar's stdout (stderr was empty; the exit code is 1 where the script
//! ends in a runtime error). A `.props` file holds the `-p` JSON, an `.args` file the arguments
//! after the script (`_ARGS`, one per line). Imports
//! resolve to `tests/alias/<module>.tee`; a `FILE_LINES` script reads the file named by the
//! property `f`, which the jar was given relative to this directory and the test absolute.

use propertee_core::interp::{DebugCommand, DebugFrame};
use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use propertee_core::value::{json, Obj, Value};
use propertee_core::Engine;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("alias")
}

fn read(name: &str) -> Option<String> {
    std::fs::read_to_string(dir().join(name)).ok()
}

/// Imports from `tests/alias/<module id>.tee`.
fn resolver() -> Arc<dyn ModuleResolver> {
    Arc::new(|req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Ok(read(&format!("{}.tee", req.module_id)).map(|source| ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: format!("module:{}", req.module_id),
            source,
        }))
    })
}

/// The run's output (stdout; a runtime error would be appended as `Runtime error: …`).
fn run(name: &str) -> String {
    let source = read(&format!("{name}.tee")).unwrap_or_else(|| panic!("no script {name}"));
    let mut props = match read(&format!("{name}.props")) {
        Some(text) => match json::parse(&text).expect("props JSON").as_object() {
            Some(o) => o.snapshot(),
            None => panic!("{name}.props is not an object"),
        },
        None => Obj::new(),
    };
    if props.contains_key("f") {
        props.insert("f", Value::from(dir().join("fl_data.txt").to_string_lossy().to_string()));
    }
    let mut e = Engine::new();
    e.set_module_resolver(Some(resolver()));
    if let Some(args) = read(&format!("{name}.args")) {
        e.set_args(args.lines().map(str::to_string).collect());
    }
    e.run(&source, &props).unwrap_or_else(|err| panic!("{name}: {err:?}"))
}

/// Each script prints what the jar printed.
fn check(names: &[&str]) {
    for name in names {
        let expected = read(&format!("{name}.expected")).unwrap_or_else(|| panic!("no transcript {name}"));
        assert_eq!(run(name), expected, "{name}");
    }
}

// ---- loops ------------------------------------------------------------------------------------

#[test]
fn loops_over_arrays_do_not_see_writes_to_later_elements() {
    check(&["a1", "lp_arr_value_top", "lp_arr_kv_top", "lp_forward_propagation"]);
}

/// The loop copies its elements one at a time (`interp/loops.rs`): each way an assignment reaches
/// one still to come, nested loops over one collection, a collection taken out of its variable.
#[test]
fn a_write_on_any_path_leaves_the_elements_to_come_as_they_were() {
    check(&["lp_paths_in_place"]);
}

#[test]
fn loops_over_objects_do_not_see_writes_to_later_values() {
    check(&["a2", "lp_obj_value_top", "lp_obj_kv_top", "lp_literal_live_var", "lp_ok_value_live"]);
}

#[test]
fn loops_in_functions_and_nested_loops() {
    check(&["lp_in_function", "lp_nested", "lp_nested_inner_outer"]);
}

#[test]
fn a_callee_mutates_the_iterated_collection_through_dynamic_scope() {
    check(&["lp_callee_dynamic_scope", "lp_multi_level_dynamic"]);
}

#[test]
fn a_callee_mutates_the_iterated_collection_through_a_global() {
    check(&["a3", "lp_callee_global", "lp_graph_visited"]);
}

#[test]
fn an_element_replaced_mutated_or_appended_during_the_loop() {
    // the loop has the elements of its start, whatever the body does to the collection
    check(&["a5", "lp_replace_vs_mutate", "lp_append_obj_not_seen"]);
}

#[test]
fn the_collection_reassigned_in_the_body() {
    check(&["lp_reassign_collection", "lp_reassign_then_mutate_old", "lp_loopvar_independent"]);
}

// ---- operands ---------------------------------------------------------------------------------

#[test]
fn user_function_arguments_are_copied_when_the_frame_is_built() {
    check(&["op_user_fn_args", "op_user_fn_arg_copy_independent", "op_dynamic_scope_caller_local"]);
}

#[test]
fn builtin_arguments_are_the_live_values() {
    check(&["op_builtin_args_push", "op_builtin_args_merge_contains", "op_builtin_join_len"]);
}

#[test]
fn print_arguments_are_the_live_values() {
    check(&["a4", "op_print_args", "op_state_step_log"]);
}

#[test]
fn literal_elements_are_the_live_values() {
    check(&["op_list_literal", "op_object_literal"]);
}

#[test]
fn equality_and_concatenation_operands_are_the_live_values() {
    check(&["op_eq_ne", "op_string_concat"]);
}

#[test]
fn a_dynamic_member_base_is_read_after_its_key() {
    check(&["op_dynamic_member_base", "op_member_read_live_after_key"]);
}

#[test]
fn an_assignment_copies_its_value_after_the_target_key() {
    check(&["op_assign_rhs_dynamic_key"]);
}

#[test]
fn thread_arguments_are_copied_at_the_spawn() {
    check(&["op_spawn_args_copied", "op_spawn_arg_literal"]);
}

// ---- returns ----------------------------------------------------------------------------------

#[test]
fn a_returned_global_is_live_as_an_operand_and_a_loop_source() {
    check(&["ret_global_operand", "ret_global_loop_source", "ret_local_container", "ret_nested_member"]);
}

// ---- multi ------------------------------------------------------------------------------------

#[test]
fn multi_result_entries_are_copies_of_their_own() {
    check(&["mt_entries_alias", "mt_snapshot_nested_alias", "mt_result_collection_put", "mt_entry_copy_assign"]);
}

#[test]
fn a_property_a_worker_returns_is_a_copy() {
    // writing the entry changes neither `cfg` nor `_ARGS` (until Java 0.63.0 it was the property's
    // own object)
    check(&["mt_props_cfg", "mt_args_alias"]);
}

#[test]
fn monitor_captures_stay_copies() {
    check(&["mt_monitor_capture_copy"]);
}

// ---- modules ----------------------------------------------------------------------------------

#[test]
fn cross_module_arguments_and_returns_are_copies() {
    check(&["xm_return_copy", "xm_args_copy", "xm_return_list_of_globals", "xm_module_loop_alias"]);
}

// ---- assignment chains ------------------------------------------------------------------------

#[test]
fn an_assignment_chain_writes_into_the_containers_it_fetched() {
    // the former "assignment-chain re-walk" deviation: a key whose evaluation reassigns or
    // reshapes the chain — the write lands in the container fetched before the key, as in Java
    check(&[
        "ch_root_reassigned",
        "ch_mid_replaced",
        "ch_array_root_reassigned",
        "ch_keep_old_alias",
        "ch_local_reassigned",
        "ch_index_shrinks",
        "ch_index_grows",
        "ch_global_chain_in_fn",
    ]);
}

#[test]
fn chain_keys_read_the_live_container_and_self_stores_copy() {
    check(&["ch_key_reads_container", "ch_self_assign", "ch_promote_prop_key", "ms_member_write_live_container"]);
}

// ---- the Result brand -------------------------------------------------------------------------

#[test]
fn the_result_brand_survives_every_copy() {
    check(&["rb_copies", "rb_mutation_keeps_brand", "rb_multi_entries", "rb_unwrap_live"]);
}

// ---- builtins ---------------------------------------------------------------------------------

#[test]
fn copying_builtins_copy_their_elements() {
    check(&[
        "bi_push",
        "bi_push_source_elements",
        "bi_pop",
        "bi_concat",
        "bi_slice",
        "bi_reverse",
        "bi_sort_by",
        "bi_sort_scalars",
        "bi_values",
        "bi_entries",
        "bi_keys",
        "bi_merge",
        "bi_remove_key",
        "bi_shell_ctx_env_copy",
        "bi_json_roundtrip",
        "bi_loop_over_values_copy",
        "bi_push_assign_loop",
    ]);
}

#[test]
fn sharing_builtins_hand_back_the_live_value() {
    check(&["bi_ok_shares", "bi_err_shares", "bi_unwrap_shares", "bi_env_default_shares", "bi_max_min_numbers"]);
}

#[test]
fn reading_builtins_see_the_live_value() {
    check(&["bi_contains_identity", "bi_has_key_len_live"]);
}

// ---- FILE_LINES -------------------------------------------------------------------------------

#[test]
fn file_lines_copies_share_the_recipe_and_loaded_copies_are_shallow() {
    check(&[
        "fl_loaded_copy_shallow_prop",
        "fl_loaded_param_shallow_prop",
        "fl_loop_unread_streams_prop",
        "fl_loop_loaded_list_prop",
        // the loop's copy of a loaded array is shallow too: an object the script put into it is the
        // loop variable's as well (Java `LazyLines.copy()`; until 0.63.0 the variable got a copy)
        "fl_loop_loaded_objects_prop",
        // what such a copy shares can be written into past the collection of a loop
        "fl_loop_shared_elements_prop",
        "fl_loop_elements_read_ahead_prop",
        "fl_eq_identity_prop",
        "fl_multi_snapshot_prop",
        "fl_multi_loaded_objects_prop",
    ]);
}

// ---- equality, properties, display --------------------------------------------------------------

#[test]
fn equality_shortcuts_on_identity() {
    check(&["eq_identity_containers", "eq_shared_element_twice"]);
}

#[test]
fn properties_are_promoted_by_copy() {
    check(&["pr_promote_copy", "pr_props_alias_read", "pr_props_object_separate"]);
}

#[test]
fn a_container_held_twice_displays_twice() {
    check(&["ms_display_shared_twice", "ms_nested_object_build"]);
}

// ---- host boundaries ----------------------------------------------------------------------------

/// Java `callExternal`: the host gets materialized copies of the arguments and the run a copy of
/// what it returns, so neither side can change the other's values afterwards.
#[test]
fn externals_get_copies_and_their_returns_are_copied() {
    let kept: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let mut e = Engine::new();
    let k = Arc::clone(&kept);
    e.register_pure("HOST_KEEP", move |args| {
        let arg = args.first().cloned().unwrap_or(Value::Null);
        if let Some(a) = arg.array_ref() {
            a.push(Value::Int(999)).map_err(|e| e.message)?; // the host mutates its argument
        }
        let ret = Value::array(vec![Value::Int(1)]);
        k.lock().unwrap().extend([arg, ret.clone()]);
        Ok(ret)
    })
    .unwrap();
    let k = Arc::clone(&kept);
    e.register_pure("HOST_POKE", move |_| {
        // later, the host changes what it handed out and what it received
        for v in k.lock().unwrap().iter() {
            if let Some(a) = v.array_ref() {
                a.set(0, Value::from("poked")).map_err(|e| e.message)?;
            }
        }
        Ok(Value::Null)
    })
    .unwrap();
    let out = e
        .run("arr = [1, 2]\nr = HOST_KEEP(arr)\nPRINT(arr, r.value)\nHOST_POKE()\nPRINT(arr, r.value, UNWRAP(HOST_KEEP(arr)))\n", &Obj::new())
        .unwrap();
    assert_eq!(out, "[ 1, 2 ] [ 1 ]\n[ 1, 2 ] [ 1 ] [ 1 ]\n");
}

/// Java `Interpreter(props)`: the run's properties are copies of the host's map, which a script
/// can never change. A property that a `multi` worker returns is a copy as well (Java 0.63.0).
#[test]
fn host_properties_are_copied_into_the_run() {
    let cfg = Value::object(Obj::from_iter([("a", Value::Int(1))]));
    let props = Obj::from_iter([("cfg", cfg.clone())]);
    let e = Engine::new();
    let src = "function f() do\n    return ::cfg\nend\nmulti r do\n    thread a: f()\nend\nr.a.value.a = 99\nPRINT(cfg)\n";
    assert_eq!(e.run(src, &props).unwrap(), "{ \"a\": 1 }\n");
    assert_eq!(propertee_core::value::format::display(&cfg).unwrap(), "{ \"a\": 1 }");
    assert_eq!(e.run("PRINT(cfg, _PROPS)\n", &props).unwrap(), "{ \"a\": 1 } { \"cfg\": { \"a\": 1 } }\n");
}

/// Java `Session.globals()` is the live map: what a host reads aliases the session's values,
/// what it injects is used as it is.
#[test]
fn session_globals_are_live() {
    let e = Engine::new();
    let out: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let o = Arc::clone(&out);
    let mut s = e.session(&Obj::new(), Box::new(move |l: &str| o.lock().unwrap().push_str(&format!("{l}\n"))), Box::new(|_: &str| {}));
    s.eval("x = {\"a\": 1}\n").unwrap();
    let seen = s.globals().get("x").cloned().unwrap();
    seen.as_object().unwrap().insert("a", Value::Int(2)); // the host writes through what it read
    let injected = Value::array(vec![Value::Int(1)]);
    s.set_global("y", injected.clone());
    injected.array_ref().unwrap().push(Value::Int(2)).unwrap(); // and through what it injected
    s.eval("PRINT(x, y)\nx.a = 3\n").unwrap();
    assert_eq!(out.lock().unwrap().as_str(), "{ \"a\": 2 } [ 1, 2 ]\n");
    assert_eq!(propertee_core::value::format::display(&seen).unwrap(), "{ \"a\": 3 }");
    // an echo is the live value too (Java `last = eval(...)`)
    let echo = s.eval("x\n").unwrap().unwrap();
    assert!(echo.same(&s.globals().get("x").cloned().unwrap()));
}

/// Java `recordStepReturn`: the value a step reports a function returned is a copy made at the
/// return, while the frame's locals and globals are the live values (a DAP variables request or
/// `:vars` reads them as they are when paused).
#[test]
fn debugger_step_returns_are_copies_frames_are_live() {
    let returns: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let globals: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let (r, g) = (Arc::clone(&returns), Arc::clone(&globals));
    let mut stops = 0;
    let e = Engine::new();
    let mut s = e.session(&Obj::new(), Box::new(|_: &str| {}), Box::new(|_: &str| {}));
    s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        stops += 1;
        r.lock().unwrap().extend(f.returns().iter().map(|ret| ret.value.clone()));
        if let Some(v) = f.globals().get("g") {
            g.lock().unwrap().push(v.clone());
        }
        if stops < 3 {
            DebugCommand::StepOver
        } else {
            DebugCommand::Continue
        }
    })));
    s.eval("g = {\"n\": 1}\nfunction f() do\n    return ::g\nend\ndebug\nx = f()\ng.n = 2\ng.n = 3\n").unwrap();
    let returns = returns.lock().unwrap();
    assert_eq!(returns.len(), 1);
    assert_eq!(propertee_core::value::format::display(&returns[0]).unwrap(), "{ \"n\": 1 }", "copied at the return");
    let globals = globals.lock().unwrap();
    assert!(globals.len() >= 2);
    for v in globals.iter() {
        assert_eq!(propertee_core::value::format::display(v).unwrap(), "{ \"n\": 3 }", "the live global");
    }
}
