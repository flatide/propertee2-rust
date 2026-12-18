//! Spec v0.45.0 — `PROGRESS` (Java `interp/ProgressTest`): the corners the conformance fixture
//! (198) does not reach — modules, a block without a result variable, and a monitor inside a
//! monitor. Java's `FacadeTest.progressReachesTheHostListener` has no counterpart: the host side
//! of `PROGRESS` is the v1 façade's thread observer, which is not ported.

use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use propertee_core::{Engine, Obj};
use std::sync::Arc;

fn run(engine: &Engine, source: &str) -> String {
    engine.run(source, &Obj::new()).expect("the run completes")
}

/// The progress is the thread's, whichever module the function that gives it is in.
#[test]
fn an_imported_function_gives_the_progress_of_the_thread_it_runs_in() {
    let resolver: Arc<dyn ModuleResolver> = Arc::new(|req: &ModuleRequest| -> Result<Option<ModuleSource>, ResolveError> {
        Ok((req.display_name() == "jobs").then(|| ModuleSource {
            module_id: req.module_id.clone(),
            version: req.version,
            source_id: "module:jobs".to_string(),
            source: "function note(text) do\n\
                     \x20   PROGRESS(\"noted \" + text)\n\
                     end\n\
                     function work(name) do\n\
                     \x20   PROGRESS(name + \" in the module\")\n\
                     \x20   return name\n\
                     end\n\
                     function watched() do\n\
                     \x20   multi inner do\n\
                     \x20       thread t: work(\"t\")\n\
                     \x20   monitor 20\n\
                     \x20       PROGRESS(\"the module's monitor saw \" + inner.t.status)\n\
                     \x20   end\n\
                     \x20   return \"watched\"\n\
                     end\n"
                .to_string(),
        }))
    });
    let mut engine = Engine::new();
    engine.set_module_resolver(Some(resolver));
    let out = run(
        &engine,
        "import jobs as jobs\n\
         function local() do\n\
         \x20   jobs::note(\"from a local function\")\n\
         \x20   return \"local\"\n\
         end\n\
         multi r do\n\
         \x20   thread a: jobs::work(\"a\")\n\
         \x20   thread b: local()\n\
         \x20   thread c: jobs::watched()\n\
         monitor 20\n\
         \x20   if r.a.status == \"done\" and r.b.status == \"done\" and r.c.status == \"done\" then\n\
         \x20       PRINT(r.a.value.progress)\n\
         \x20       PRINT(r.b.value.progress)\n\
         \x20       PRINT(r.c.value.progress)\n\
         \x20   end\n\
         end\n",
    );
    assert_eq!(out, "a in the module\nnoted from a local function\nthe module's monitor saw done\n");
}

/// A monitor's `PROGRESS` is the progress of the thread that runs the block, however deep: a
/// block a monitor body runs has a monitor too, and its `PROGRESS` goes where the outer monitor's
/// does.
#[test]
fn a_monitor_inside_a_monitor_gives_the_same_threads_progress() {
    let out = run(
        &Engine::new(),
        "function quick() do\n\
         \x20   return 1\n\
         end\n\
         function owner() do\n\
         \x20   multi outer do\n\
         \x20       thread q: quick()\n\
         \x20   monitor 20\n\
         \x20       multi inner do\n\
         \x20           thread q: quick()\n\
         \x20       monitor 20\n\
         \x20           PROGRESS(\"from the inner monitor\")\n\
         \x20       end\n\
         \x20   end\n\
         \x20   return \"owner\"\n\
         end\n\
         multi r do\n\
         \x20   thread o: owner()\n\
         monitor 20\n\
         \x20   if r.o.status == \"done\" then\n\
         \x20       PRINT(r.o.value.progress)\n\
         \x20   end\n\
         end\n",
    );
    assert_eq!(out, "from the inner monitor\n");
}

/// A block without a result variable has nothing for its monitor to read; `PROGRESS` still works
/// in it.
#[test]
fn a_block_without_a_result_variable_takes_progress_too() {
    let out = run(
        &Engine::new(),
        "function work() do\n\
         \x20   PRINT(PROGRESS(1))\n\
         end\n\
         multi do\n\
         \x20   thread a: work()\n\
         monitor 20\n\
         \x20   PRINT(PROGRESS(\"ticked\"))\n\
         end\n\
         PRINT(PROGRESS([1, 2, 3]))\n",
    );
    assert_eq!(out, "{}\n{}\n{}\n");
}
