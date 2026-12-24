//! [`Engine::check`] (Java `EngineCheckTest`, 0.54.0, which was ported from here): everything
//! [`Engine::start`] does before a script's first statement, and nothing after it. A check passes
//! exactly when a run would start, and refuses with exactly the error that run would be refused
//! with.

use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use propertee_core::value::{Obj, Value};
use propertee_core::{Engine, EngineError};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures")
}

/// An error's kind and text, to compare a check with a start.
fn outcome<T>(r: Result<T, EngineError>) -> Result<(), String> {
    match r {
        Ok(_) => Ok(()),
        Err(EngineError::Syntax(e)) => Err(format!("syntax: {}", e.message)),
        Err(EngineError::Runtime(e)) => Err(format!("runtime: {}", e.positioned())),
        Err(e) => Err(format!("other: {e}")),
    }
}

fn check(engine: &Engine, source: &str) -> Result<(), String> {
    outcome(engine.check(source))
}

fn start(engine: &Engine, source: &str) -> Result<(), String> {
    outcome(engine.start(source, &Obj::new(), Box::new(|_| {}), Box::new(|_| {})))
}

/// A resolver serving `sources` by display name (source id `module:<name>`), counting its calls.
fn modules(sources: &[(&str, &str)], calls: Arc<AtomicUsize>) -> Arc<dyn ModuleResolver> {
    let map: HashMap<String, String> = sources.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Arc::new(move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        calls.fetch_add(1, Ordering::SeqCst);
        let key = req.display_name();
        Ok(map.get(&key).map(|src| ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: format!("module:{key}"),
            source: src.clone(),
        }))
    })
}

/// The host restrictions and the module resolver a fixture is run with (`docs/conformance-tests.md`;
/// its host functions do not matter here: an unknown function is an error only running finds).
fn fixture_engine(name: &str) -> Engine {
    let mut e = Engine::new();
    match name {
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
            let dir = fixtures_dir();
            let resolver = move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
                let version = req.version.unwrap_or(2);
                if req.module_id != "util.file" || !(1..=2).contains(&version) {
                    return Ok(None);
                }
                let resource = format!("util/file.{version}.tee");
                let source = std::fs::read_to_string(dir.join(&resource)).expect("module fixture");
                Ok(Some(ModuleSource {
                    module_id: req.module_id.clone(),
                    version: Some(version),
                    source_id: format!("fixture:{resource}"),
                    source,
                }))
            };
            e.set_module_resolver(Some(Arc::new(resolver)));
        }
        "200_nested_imports" => {
            let dir = fixtures_dir();
            let resolver = move |req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
                let version = req.version.or((req.module_id == "shop.text").then_some(2));
                let path = req.module_id.replace('.', "/");
                let resource = version.map_or_else(|| format!("{path}.tee"), |v| format!("{path}.{v}.tee"));
                let source = std::fs::read_to_string(dir.join(&resource)).expect("module fixture");
                Ok(Some(ModuleSource { module_id: req.module_id.clone(), version, source_id: format!("fixture:{resource}"), source }))
            };
            e.set_module_resolver(Some(Arc::new(resolver)));
        }
        _ => {}
    }
    e
}

/// Every fixture: the check and the start agree — both pass, or both refuse with the same error.
/// Some fixtures are refused at load (a load-time rule, a blocked construct); the rest start.
#[test]
fn check_agrees_with_start_on_every_fixture() {
    let mut names: Vec<String> = std::fs::read_dir(fixtures_dir())
        .expect("fixtures dir")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter_map(|file| file.strip_suffix(".tee").map(str::to_string))
        .collect();
    names.sort();
    assert!(names.len() >= 194, "{} fixtures", names.len());
    let mut refused = 0;
    for name in &names {
        let source = std::fs::read_to_string(fixtures_dir().join(format!("{name}.tee"))).expect("fixture");
        let engine = fixture_engine(name);
        let checked = check(&engine, &source);
        assert_eq!(checked, start(&engine, &source), "{name}");
        refused += usize::from(checked.is_err());
    }
    // the load-time refusals among them (blocked constructs, onerror/onstop placement, return)
    assert!(refused >= 5, "{refused} fixtures refused at load");
}

/// Nothing runs: no statement, no host function, no thread; the result is not computed.
#[test]
fn nothing_runs() {
    let called = Arc::new(AtomicUsize::new(0));
    let mut engine = Engine::new();
    let seen = Arc::clone(&called);
    engine
        .register_external("TOUCH", move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
            Ok(Value::Null)
        })
        .unwrap();
    let source = "TOUCH()\nmulti r do\n    thread a: TOUCH()\nend\nloop x in [1, 2] do\n    TOUCH()\nend\nreturn 1 / 0\n";
    assert_eq!(check(&engine, source), Ok(()));
    assert_eq!(called.load(Ordering::SeqCst), 0);
}

/// Errors only running finds are not looked for: the check passes where the run fails at once.
#[test]
fn errors_found_only_by_running_are_not_reported() {
    let engine = Engine::new();
    for source in [
        "NO_SUCH_FUNCTION()\n",
        "x = no_such_function()\n",
        "function FOO() do\nend\n",
        "x = 1 + \"a\" - 2\n",
        "PRINT(undefined_variable)\n",
        "x = {}\nx.a.b = 1\n",
    ] {
        assert_eq!(check(&engine, source), Ok(()), "{source:?}");
        assert!(Engine::new().run(source, &Obj::new()).expect("runs").starts_with("Runtime error: "), "{source:?}");
    }
}

/// The imports are resolved, parsed and checked as a run's are: every error a start gives, the
/// check gives; a module's top level never runs, so it is not checked beyond its own rules.
#[test]
fn imports_are_checked_as_a_run_checks_them() {
    let calls = Arc::new(AtomicUsize::new(0));
    let sources = [
        ("good", "PRINT(\"top level\")\nFAIL_AT_ONCE()\nfunction f() do\n    return 1\nend\n"),
        ("broken", "function f() do\n    x = (\nend\n"),
        ("nested", "import good as g\nimport caps as c\n"),
        ("circle", "import circle as c\n"),
        ("loose", "break\n"),
        ("caps", "function FOO() do\nend\n"),
        ("blocked", "function f() do\n    SHELL(\"x\")\nend\n"),
    ];
    let mut engine = Engine::new();
    engine.set_module_resolver(Some(modules(&sources, Arc::clone(&calls)))).set_ignored_functions(["SHELL"]);
    let cases = [
        ("import good as g\nPRINT(g::f())\n", None),
        ("import missing as m\n", Some("runtime: Runtime Error at line 1:1: Module 'missing' was not found")),
        ("import good as g\nimport good as g\n", Some("runtime: Runtime Error at line 2:1: Duplicate import alias 'g'")),
        ("import good.0 as g\n", Some("runtime: Runtime Error at line 1:1: Module version must be a canonical positive integer")),
        (
            "import broken as b\n",
            Some("runtime: Runtime Error at module:broken line 3:1: Invalid module 'broken': syntax error at 3:1 - mismatched input 'end' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}"),
        ),
        ("import nested as n\n", Some("runtime: Runtime Error at module:caps line 1:1: Cannot define function 'FOO': all-uppercase names are reserved for built-in and host functions")),
        ("import circle as c\n", Some("runtime: Runtime Error at module:circle line 1:1: Circular import: circle -> circle")),
        ("import loose as l\n", Some("runtime: Runtime Error at module:loose line 1:1: 'break' must be inside a loop")),
        ("import caps as c\n", Some("runtime: Runtime Error at module:caps line 1:1: Cannot define function 'FOO': all-uppercase names are reserved for built-in and host functions")),
        ("import blocked as b\n", Some("runtime: Runtime Error at module:blocked line 2:5: 'SHELL' is not available in this environment")),
    ];
    for (source, want) in cases {
        let checked = check(&engine, source);
        assert_eq!(checked, start(&engine, source), "{source:?}");
        match want {
            None => assert_eq!(checked, Ok(()), "{source:?}"),
            Some(want) => assert_eq!(checked, Err(want.to_string()), "{source:?}"),
        }
    }
    assert!(calls.load(Ordering::SeqCst) > 0, "the check resolves the imports");
    // without a resolver an import is refused, as a run refuses it
    let bare = Engine::new();
    let refused = Err("runtime: Runtime Error at line 1:1: import requires a module resolver".to_string());
    assert_eq!(check(&bare, "import good as g\n"), refused);
    assert_eq!(start(&bare, "import good as g\n"), refused);
}

/// The host restrictions are the load-time gate's: a blocked construct is refused even in a
/// branch that would never run, and the first violation in document order wins.
#[test]
fn host_restrictions_are_checked() {
    let mut engine = Engine::new();
    engine.set_hidden_keywords(["multi"]).set_ignored_functions(["SHELL"]);
    let source = "if false then\n    SHELL(\"x\")\nend\nmulti r do\nend\n";
    let refused = Err("runtime: Runtime Error at line 2:5: 'SHELL' is not available in this environment".to_string());
    assert_eq!(check(&engine, source), refused);
    assert_eq!(start(&engine, source), refused);
    assert_eq!(check(&Engine::new(), source), Ok(()));
}
