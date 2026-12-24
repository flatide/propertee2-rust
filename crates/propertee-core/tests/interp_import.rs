//! Java `interp/ImportTest`: imports, modules that import (spec v0.47.0), module instances,
//! isolation, session rebinding. The last tests are this runtime's own.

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

/// Java `aModuleImportsAnotherAndKeepsItsAliasesToItself` (spec v0.47.0): a module imports too, sees
/// its own aliases only, and passes nothing on.
#[test]
fn a_module_imports_another_and_keeps_its_aliases_to_itself() {
    let r = modules(&[
        (
            "outer",
            r#"import inner as i
PRINT("outer top level")
function f(list) do
    changed = i::touch(list)
    changed.2 = "outer"
    return [list, changed]
end
function entrys() do return e::anything() end
"#,
        ),
        (
            "inner",
            r#"PRINT("inner top level")
function touch(list) do
    list.1 = "inner"
    return list
end
"#,
        ),
    ]);
    assert_eq!(run_with(Arc::clone(&r), "import outer as o\nPRINT(o::f([1, 2]))\n"), "[ [ 1, 2 ], [ 'inner', 'outer' ] ]\n");
    assert_eq!(
        run_with(Arc::clone(&r), "import outer as o\ni::touch([1])\n"),
        "Runtime error: Runtime Error at line 2:1: Unknown module alias 'i'\n"
    );
    assert_eq!(
        run_with(r, "import outer as o\nimport inner as e\no::entrys()\n"),
        "Runtime error: Runtime Error at module:outer line 8:29: Unknown module alias 'e'\n"
    );
}

/// Java `everyImporterSharesTheModule`: one instance of a module and version in a run, whoever
/// imports it; another version is another module.
#[test]
fn every_importer_shares_the_module() {
    let r = modules(&[
        ("config", "function init(v) do ::v = v end\nfunction get() do return ::v end\n"),
        ("config.1", "function get() do return \"version 1\" end\n"),
        (
            "report",
            r#"import config as settings
import config.1 as old
function make() do return settings::get() + ", " + old::get() end
function change(v) do settings::init(v) end
"#,
        ),
    ]);
    let out = run_with(
        r,
        r#"import report as r
import config as c
c::init("/etc/app")
PRINT(r::make())
r::change("/tmp")
PRINT(c::get())
"#,
    );
    assert_eq!(out, "/etc/app, version 1\n/tmp\n");
}

/// Java `aRunAsksTheHostOnceForEachImport`: an import without a version is one version all through
/// the run.
#[test]
fn a_run_asks_the_host_once_for_each_import() {
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let a = Arc::clone(&asked);
    let resolver = move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        let mut asked = a.lock().unwrap();
        asked.push(req.display_name());
        let source = match req.module_id.as_str() {
            "util" => format!("function version() do return {} end\n", asked.len()),
            _ => "import util as u\nfunction version() do return u::version() end\n".to_string(),
        };
        let version = req.version.unwrap_or(7);
        Ok(Some(ModuleSource {
            module_id: req.module_id.clone(),
            version: Some(version),
            source_id: format!("module:{}", req.module_id),
            source,
        }))
    };
    let r: Arc<dyn ModuleResolver> = Arc::new(resolver);
    let out = run_with(
        Arc::clone(&r),
        "import a as a\nimport b as b\nimport util as u\nPRINT(a::version(), b::version(), u::version())\n",
    );
    assert_eq!(out, "2 2 2\n");
    assert_eq!(*asked.lock().unwrap(), ["a", "util", "b"]);
    // the active version, named by its number, is that same module
    assert_eq!(
        run_with(r, "import util as u\nimport util.7 as v\n"),
        "Runtime error: Runtime Error at line 2:1: Duplicate import of module 'util.7'\n"
    );
}

/// Java `errorsInTheImportsOfAModuleNameThatModule`.
#[test]
fn errors_in_the_imports_of_a_module_name_that_module() {
    let r = modules(&[
        ("missing", "import nowhere as n\n"),
        ("lead", "import b as b\n"),
        ("twice", "import leaf as a\nimport leaf as b\n"),
        ("alias", "import leaf as a\nimport missing as a\n"),
        ("broken", "import syntax as s\n"),
        ("syntax", "function f( do\n"),
        ("leaf", "function f() do return 1 end\n"),
        ("b", "\nimport c as c\n"),
        ("c", "import leaf as l\n import b as b\n"),
    ]);
    for (module, error) in [
        ("missing", "module:missing line 1:1: Module 'nowhere' was not found"),
        ("twice", "module:twice line 2:1: Duplicate import of module 'leaf'"),
        ("alias", "module:alias line 2:1: Duplicate import alias 'a'"),
        ("b", "module:c line 2:2: Circular import: b -> c -> b"),
        ("lead", "module:c line 2:2: Circular import: b -> c -> b"), // the circle, not the way to it
    ] {
        assert_eq!(
            run_with(Arc::clone(&r), &format!("import {module} as x\nPRINT(\"must not run\")\n")),
            format!("Runtime error: Runtime Error at {error}\n")
        );
    }
    let out = run_with(r, "import broken as x\n");
    assert!(out.starts_with("Runtime error: Runtime Error at module:syntax line 1:13: Invalid module 'syntax': "), "{out}");
}

/// Java `aWorkerReadsTheSnapshotOfAModuleItReachesThroughAnother`: of a module only another module
/// imports, too, and it cannot write it.
#[test]
fn a_worker_reads_the_snapshot_of_a_module_it_reaches_through_another() {
    let r = modules(&[
        ("state", "function set(x) do ::x = x end\nfunction get() do return ::x end\n"),
        (
            "middle",
            r#"import state as s
function set(x) do s::set(x) end
function get() do return s::get() end
function both() do
    multi r do
        thread a: s::get()
        thread b: get()
    end
    return [r.a.value, r.b.value]
end
"#,
        ),
    ]);
    let out = run_with(
        r,
        r#"import middle as m
m::set(1)
multi r do
    thread read: m::get()
    thread inside: m::both()
    thread write: m::set(2)
    m::set(3)
end
PRINT(r.read.value, r.inside.value, r.write.status, m::get())
"#,
    );
    assert!(out.starts_with("[THREAD ERROR] Runtime Error at module:state line 1:20: "), "{out}");
    assert!(out.ends_with("1 [ 1, 1 ] error 3\n"), "{out}");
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
        "Runtime error: Runtime Error at module:calls line 1:24: Unknown module alias 'x'\n"
    );
    assert_eq!(
        run_with(Arc::clone(&r), "import calls as c\nPRINT(c::nope())\n"),
        "Runtime error: Runtime Error at line 2:7: Unknown function 'c::nope'\n"
    );
    assert_eq!(run_with(r, "PRINT(q::f())\n"), "Runtime error: Runtime Error at line 1:7: Unknown module alias 'q'\n");
}

/// The sources a resolver answers from, which a test changes between two snippets of a session.
#[cfg(not(target_arch = "wasm32"))]
type Edited = Arc<Mutex<HashMap<String, String>>>;

#[cfg(not(target_arch = "wasm32"))]
fn edited(sources: &[(&str, &str)]) -> (Edited, Arc<dyn ModuleResolver>) {
    let map: Edited = Arc::new(Mutex::new(sources.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()));
    let read = Arc::clone(&map);
    let resolver = move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        let key = req.display_name();
        Ok(read.lock().unwrap().get(&key).map(|source| ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: format!("module:{key}"),
            source: source.clone(),
        }))
    };
    (map, Arc::new(resolver))
}

/// A session over a resolver, and the lines it prints.
#[cfg(not(target_arch = "wasm32"))]
fn session(resolver: Arc<dyn ModuleResolver>) -> (propertee_core::Session, Arc<Mutex<Vec<String>>>) {
    let output = Arc::new(Mutex::new(Vec::<String>::new()));
    let o = Arc::clone(&output);
    let mut e = Engine::new();
    e.set_module_resolver(Some(resolver));
    let out: Sink = Box::new(move |l: &str| o.lock().unwrap().push(l.to_string()));
    (e.session(&Obj::new(), out, Box::new(|_: &str| {})), output)
}

/// Java `aSessionLeavesNoOldInstanceBehind`: whatever the order of the imports, no module keeps the
/// old one of a module loaded again.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_session_leaves_no_old_instance_behind() {
    let (sources, resolver) = edited(&[
        ("config", "function get() do return \"old\" end\n"),
        ("report", "import config as c\nfunction get() do return c::get() end\n"),
        ("summary", "import report as r\nfunction get() do return r::get() end\n"),
    ]);
    let (mut s, output) = session(resolver);
    let script = "import summary as s\nimport config as c\nPRINT(c::get(), s::get())\n";
    s.eval("import report as report\nimport config as c\n").unwrap();
    s.eval(script).unwrap();
    sources.lock().unwrap().insert("config".into(), "function get() do return \"new\" end\n".into());
    s.eval(script).unwrap();
    s.eval(script).unwrap();
    s.eval("PRINT(report::get())\n").unwrap();
    assert_eq!(*output.lock().unwrap(), ["old old", "new new", "new new", "new"]);
}

/// Java `aSessionHasOneInstanceOfAModuleToo`: a module imported later joins the ones already there,
/// its globals with them.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_session_has_one_instance_of_a_module_too() {
    let (sources, resolver) = edited(&[
        ("util", "function init(n) do ::n = n end\nfunction get() do return ::n end\n"),
        ("one", "import util as u\nfunction get() do return u::get() end\n"),
        ("two", "import util as u\nfunction get() do return u::get() end\n"),
    ]);
    let (mut s, output) = session(resolver);
    s.eval("import util as u\nu::init(1)\nimported = true\n").unwrap();
    s.eval("import one as one\nPRINT(one::get())\n").unwrap();
    s.eval("import two as two\nu::init(2)\nPRINT(one::get(), two::get())\n").unwrap();
    // re-importing a module gives its new content to the modules that use it
    sources
        .lock()
        .unwrap()
        .insert("util".into(), "function init(n) do ::n = n end\nfunction get() do return \"new \" + ::n end\n".into());
    s.eval("import util as u\nu::init(3)\nPRINT(one::get(), two::get(), u::get())\n").unwrap();
    // a rejected snippet changes nothing
    assert!(matches!(s.eval("import util as u\nimport nowhere as n\n"), Err(EngineError::Runtime(_))));
    s.eval("PRINT(one::get(), u::get())\n").unwrap();
    assert_eq!(*output.lock().unwrap(), ["1", "2 2", "new 3 new 3 new 3", "new 3 new 3"]);
}

/// A module loaded again under its alias may come in a newer version: one that uses the older
/// version stays on it, with its globals, until it is loaded again itself.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_module_stays_on_the_older_version_it_uses() {
    let latest = Arc::new(Mutex::new(1));
    let l = Arc::clone(&latest);
    let resolver = move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        let (version, source) = if req.module_id == "util" {
            let v = req.version.unwrap_or(*l.lock().unwrap());
            (Some(v), format!("function init() do ::n = 0 end\nfunction next() do\n    ::n = ::n + 1\n    return \"{v}:\" + ::n\nend\n"))
        } else {
            (None, "import util as u\nfunction next() do return u::next() end\n".to_string())
        };
        Ok(Some(ModuleSource { module_id: req.module_id.clone(), version, source_id: format!("module:{}", req.module_id), source }))
    };
    let (mut s, output) = session(Arc::new(resolver));
    s.eval("import util as u\nimport one as one\nu::init()\nPRINT(one::next(), u::next())\n").unwrap();
    *latest.lock().unwrap() = 2;
    s.eval("import util as u\nu::init()\nPRINT(one::next(), u::next())\n").unwrap();
    s.eval("import one as one\nPRINT(one::next(), u::next())\n").unwrap();
    assert_eq!(*output.lock().unwrap(), ["1:1 1:2", "1:3 2:1", "2:2 2:3"]);
}

/// A run refuses a circle; in a session, a module loaded again may use one that uses it.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn modules_of_a_session_can_come_to_use_each_other() {
    let (sources, resolver) = edited(&[
        ("a", "function name() do return \"a\" end\n"),
        ("b", "import a as a\nfunction names() do return a::name() + \" b\" end\n"),
    ]);
    let (mut s, output) = session(Arc::clone(&resolver));
    s.eval("import a as a\nimport b as b\nPRINT(b::names())\n").unwrap();
    let again = "import b as b\nfunction name() do return \"new a\" end\nfunction names() do return b::names() end\n";
    sources.lock().unwrap().insert("a".into(), again.into());
    s.eval("import a as a\nPRINT(a::names(), b::names())\n").unwrap();
    assert_eq!(*output.lock().unwrap(), ["a b", "new a b new a b"]);
    assert_eq!(
        run_with(resolver, "import a as a\n"),
        "Runtime error: Runtime Error at module:b line 1:1: Circular import: a -> b -> a\n"
    );
}

/// How deep modules import each other is the host's business: a chain of them takes no stack, which
/// would end the process where Java throws a `StackOverflowError`.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn a_long_chain_of_imports_takes_no_stack() {
    const LENGTH: usize = 1_500;
    let resolver = |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        let n: usize = req.module_id[1..].parse().expect("m<N>");
        let source = match n {
            LENGTH => "function f() do return \"the end\" end\n".to_string(),
            _ => format!("import m{} as next\nfunction f() do return {n} end\nfunction last() do return next::f() end\n", n + 1),
        };
        Ok(Some(ModuleSource { module_id: req.module_id.clone(), version: None, source_id: req.module_id.clone(), source }))
    };
    let run = move || {
        let mut e = Engine::new();
        e.set_module_resolver(Some(Arc::new(resolver)));
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let l = Arc::clone(&lines);
        let out: Sink = Box::new(move |line: &str| l.lock().unwrap().push(line.to_string()));
        // `start` loads the modules on this thread
        let script = format!("import m1 as first\nimport m{} as last\nPRINT(first::last(), last::last())\n", LENGTH - 1);
        let run = e.start(&script, &Obj::new(), out, Box::new(|_: &str| {})).expect("loads");
        run.block_on().expect("runs");
        let printed = lines.lock().unwrap().clone();
        printed
    };
    let thread = std::thread::Builder::new().stack_size(256 * 1024).spawn(run).expect("a thread");
    assert_eq!(thread.join().expect("no overflow"), ["2 the end"]);
}
