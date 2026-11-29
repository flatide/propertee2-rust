//! Java `interp/ImportTest`: imports, module instances, isolation, session rebinding.

use propertee_core::interp::{Sink, DebugCommand, DebugFrame};
use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use propertee_core::value::Obj;
use propertee_core::{Engine, EngineError};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Java `modules(Map)`: `request.displayName()` → source, source id `module:<name>`.
fn modules(sources: &[(&str, &str)]) -> Arc<dyn ModuleResolver> {
    let map: HashMap<String, String> = sources.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Arc::new(move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        let key = req.display_name();
        Ok(map.get(&key).map(|src| ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: format!("module:{key}"),
            source: src.clone(),
        }))
    })
}

fn run_with(resolver: Arc<dyn ModuleResolver>, src: &str) -> String {
    let mut e = Engine::new();
    e.set_module_resolver(Some(resolver));
    e.run(src, &Obj::new()).expect("run")
}

#[test]
fn import_skips_top_level_and_exposes_only_functions() {
    let out = run_with(
        modules(&[("util.file", "PRINT(\"module top level\")\nfunction greet(name) do\n    return \"hello \" + name\nend\n")]),
        "import util.file as file\nPRINT(file::greet(\"Ada\"))\n",
    );
    assert_eq!(out, "hello Ada\n");
}

#[test]
fn module_globals_are_isolated_and_init_is_explicit() {
    let out = run_with(
        modules(&[(
            "counter",
            "function init(n) do\n    ::n = n\nend\nfunction bump() do\n    ::n = ::n + 1\n    return helper()\nend\nfunction helper() do\n    return ::n\nend\n",
        )]),
        "import counter as c\nn = 100\nc::init(4)\nPRINT(c::bump())\nPRINT(n)\n",
    );
    assert_eq!(out, "5\n100\n");
}

#[test]
fn arguments_and_returns_are_copied_across_module_boundary() {
    let out = run_with(
        modules(&[("mut", "function touch(a) do\n    a.1 = 9\n    return a\nend\n")]),
        "import mut as m\na = [1, 2]\nb = m::touch(a)\nb.2 = 8\nPRINT(a)\nPRINT(b)\n",
    );
    assert_eq!(out, "[ 1, 2 ]\n[ 9, 8 ]\n");
}

#[test]
fn exact_version_is_passed_to_resolver() {
    let seen = Arc::new(Mutex::new(None));
    let s2 = Arc::clone(&seen);
    let resolver = move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        *s2.lock().unwrap() = Some(req.clone());
        Ok(Some(ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: "tool.2".into(),
            source: "function version() do return 2 end\n".into(),
        }))
    };
    let out = run_with(Arc::new(resolver), "import tool.file.2 as tool\nPRINT(tool::version())");
    assert_eq!(*seen.lock().unwrap(), Some(ModuleRequest { module_id: "tool.file".into(), version: Some(2) }));
    assert_eq!(out, "2\n");
}

#[test]
fn nested_import_fails_before_entry_side_effects() {
    let out = run_with(
        modules(&[("outer", "import inner as i\nfunction f() do return 1 end\n")]),
        "import outer as o\nPRINT(\"must not run\")\n",
    );
    assert!(out.starts_with("Runtime error: Runtime Error at module:outer line 1:1:"), "{out}");
    assert!(!out.contains("must not run"), "{out}");
}

#[test]
fn entry_import_errors_keep_the_path_free_compatibility_format() {
    let mut e = Engine::new();
    e.set_source_id("/abs/entry.tee");
    assert_eq!(
        e.run("import missing as m\n", &Obj::new()).unwrap(),
        "Runtime error: Runtime Error at line 1:1: import requires a module resolver\n"
    );
    let mut e = Engine::new();
    e.set_source_id("/abs/entry.tee").set_module_resolver(Some(modules(&[
        ("one", "function value() do return 1 end\n"),
        ("two", "function value() do return 2 end\n"),
    ])));
    assert_eq!(
        e.run("import one as m\nimport two as m\n", &Obj::new()).unwrap(),
        "Runtime error: Runtime Error at line 2:1: Duplicate import alias 'm'\n"
    );
    let resolver = |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Err(ResolveError::Resolution(format!("Module path escapes module root: {}", req.display_name())))
    };
    let mut e = Engine::new();
    e.set_source_id("/abs/entry.tee").set_module_resolver(Some(Arc::new(resolver)));
    assert_eq!(
        e.run("import escape as m\n", &Obj::new()).unwrap(),
        "Runtime error: Runtime Error at line 1:1: Module path escapes module root: escape\n"
    );
}

#[test]
fn worker_reads_module_snapshot_and_cannot_write_it() {
    let out = run_with(
        modules(&[(
            "state",
            "function init() do ::x = 1 end\nfunction read() do return ::x end\nfunction write() do ::x = 2 return ::x end\n",
        )]),
        "import state as s\ns::init()\nmulti r do\n    thread a: s::read()\n    thread b: s::write()\nend\nPRINT(r.a.value)\nPRINT(r.b.status)\n",
    );
    assert!(out.contains("1\n"), "{out}");
    assert!(out.ends_with("error\n"), "{out}");
    assert!(out.contains("module:state line 3:"), "{out}");
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn debugger_identifies_imported_source_and_still_excludes_monitor() {
    let breaks = Arc::new(Mutex::new(Vec::<String>::new()));
    let b = Arc::clone(&breaks);
    let mut e = Engine::new();
    e.set_source_id("entry.tee")
        .set_module_resolver(Some(modules(&[("worker", "function run() do\n    debug\n    return 7\nend\n")])));
    let mut s = e.session(&Obj::new(), Box::new(|_: &str| {}), Box::new(|_: &str| {}));
    s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        b.lock().unwrap().push(format!("{}:{}:{}", f.source_id(), f.line(), f.thread_id()));
        DebugCommand::Continue
    })));
    s.eval("import worker as w\nmulti r do\n    thread x: w::run()\nmonitor 1\n    debug\nend\n").unwrap();
    assert_eq!(*breaks.lock().unwrap(), vec!["module:worker:2:1".to_string()]);
}

/// Java `sourceTextOfAStopInAnImportedFunctionIsTheModule` (0.49.0).
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn source_text_of_a_stop_in_an_imported_function_is_the_module() {
    let module = "function run() do\n    debug\n    return 7\nend\n";
    let texts = Arc::new(Mutex::new(Vec::<String>::new()));
    let t = Arc::clone(&texts);
    let mut e = Engine::new();
    e.set_module_resolver(Some(modules(&[("worker", module)])));
    let mut s = e.session(&Obj::new(), Box::new(|_: &str| {}), Box::new(|_: &str| {}));
    s.set_debug_handler(Some(Box::new(move |f: &mut dyn DebugFrame| {
        t.lock().unwrap().push(f.source_text());
        DebugCommand::Continue
    })));
    s.eval("import worker as w\nw::run()\n").unwrap();
    assert_eq!(*texts.lock().unwrap(), vec![module.to_string()]);
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn rejected_session_import_does_not_partially_install_earlier_aliases() {
    let output = Arc::new(Mutex::new(Vec::<String>::new()));
    let o = Arc::clone(&output);
    let mut e = Engine::new();
    e.set_module_resolver(Some(modules(&[
        ("first", "function value() do return 1 end\n"),
        ("second", "function value() do return 2 end\n"),
        ("third", "function value() do return 3 end\n"),
    ])));
    let out: Sink = Box::new(move |l: &str| o.lock().unwrap().push(l.to_string()));
    let mut s = e.session(&Obj::new(), out, Box::new(|_: &str| {}));
    s.eval("import first as one\n").unwrap();
    assert!(matches!(s.eval("import second as two\nimport third as one\n"), Err(EngineError::Runtime(_))));
    s.eval("import second as two\nPRINT(two::value())\n").unwrap();
    assert_eq!(*output.lock().unwrap(), vec!["2".to_string()]);
    assert!(matches!(s.eval("import first as another\n"), Err(EngineError::Runtime(_))));
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn re_importing_the_same_alias_rebinds_to_current_content_with_fresh_globals() {
    let output = Arc::new(Mutex::new(Vec::<String>::new()));
    let o = Arc::clone(&output);
    let sources = Arc::new(Mutex::new(HashMap::new()));
    sources.lock().unwrap().insert(
        "util".to_string(),
        "function init(n) do\n    ::n = n\nend\nfunction get() do\n    return ::n\nend\n".to_string(),
    );
    let src = Arc::clone(&sources);
    let resolver = move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        let key = req.display_name();
        Ok(src.lock().unwrap().get(&key).map(|s| ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: format!("module:{key}"),
            source: s.clone(),
        }))
    };
    let mut e = Engine::new();
    e.set_module_resolver(Some(Arc::new(resolver)));
    let out: Sink = Box::new(move |l: &str| o.lock().unwrap().push(l.to_string()));
    let mut s = e.session(&Obj::new(), out, Box::new(|_: &str| {}));
    s.eval("import util as u\nu::init(10)\nPRINT(u::get())\n").unwrap();
    // edit the stored content, then re-import the same alias: the NEW content, EMPTY globals
    sources.lock().unwrap().insert(
        "util".to_string(),
        "function tag() do\n    return \"v2\"\nend\nfunction get() do\n    ::calls = 1\n    return ::calls\nend\n".to_string(),
    );
    s.eval("import util as u\nPRINT(u::tag())\nPRINT(u::get())\n").unwrap();
    assert_eq!(*output.lock().unwrap(), vec!["10".to_string(), "v2".to_string(), "1".to_string()]);
}

/// Module-level diagnostics: syntax errors, reserved names, unknown functions, entry aliases.
#[test]
fn module_diagnostics_carry_the_module_source_id() {
    let r = modules(&[
        ("bad", "function f( do\nend\n"),
        ("upper", "function LEN2() do return 1 end\n"),
        ("calls", "function f() do return x::g() end\n"),
    ]);
    assert_eq!(
        run_with(Arc::clone(&r), "import bad as b\n"),
        "Runtime error: Runtime Error at module:bad line 1:13: Invalid module 'bad': syntax error at 1:13 - mismatched input 'do' expecting {')', ID}\n"
    );
    assert_eq!(
        run_with(Arc::clone(&r), "import upper as u\n"),
        "Runtime error: Runtime Error at module:upper line 1:1: Cannot define function 'LEN2': all-uppercase names are reserved for built-in and host functions\n"
    );
    assert_eq!(
        run_with(Arc::clone(&r), "import calls as c\nPRINT(c::f())\n"),
        "Runtime error: Runtime Error at module:calls line 1:24: Imported modules cannot call entry import aliases\n"
    );
    assert_eq!(
        run_with(Arc::clone(&r), "import calls as c\nPRINT(c::nope())\n"),
        "Runtime error: Runtime Error at line 2:7: Unknown function 'c::nope'\n"
    );
    assert_eq!(run_with(r, "PRINT(q::f())\n"), "Runtime error: Runtime Error at line 1:7: Unknown module alias 'q'\n");
}
