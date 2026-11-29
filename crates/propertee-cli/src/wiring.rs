//! The engine as every CLI mode wires it (Java: `new Engine().setTaskRunner(taskRunner)
//! .setArgs(args).setSourceId(id).setModuleResolver(new FileModuleResolver(root))` in
//! `Main.run`, `Repl.run` and `Dap.openSession`, on the default platform).

use crate::file_module_resolver::FileModuleResolver;
use propertee_core::host::DefaultPlatform;
use propertee_core::task::SimpleTaskRunner;
use propertee_core::Engine;
use std::sync::Arc;

/// A configured engine: the default (native) platform, the in-process `/bin/sh` task runner for
/// SHELL, `_ARGS`, the entry's source id, and the filesystem module resolver. Its runs and
/// snippets execute on the engine's own dedicated thread, sized like the command's threads
/// (`PROPERTEE_STACK_MB`, see [`crate::stack`]); the call-depth limit keeps the engine's
/// default, and on that thread the engine's stack guard turns a deep recursion into the
/// positioned depth error even when the stack is small.
pub fn engine(
    task_runner: Arc<SimpleTaskRunner>,
    args: Vec<String>,
    source_id: &str,
    resolver: Arc<FileModuleResolver>,
) -> Engine {
    let mut engine = Engine::new();
    engine
        .set_platform(Arc::new(DefaultPlatform::new()))
        .set_task_runner(task_runner)
        .set_args(args)
        .set_source_id(source_id)
        .set_module_resolver(Some(resolver))
        .set_stack_size(crate::stack::stack_size());
    engine
}
