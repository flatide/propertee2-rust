//! `propertee2` — the ProperTee command-line runtime (Java `propertee-cli`: `Main`, `Repl`, `Dap`,
//! `FileModuleResolver`).
//!
//! | module                  | Java                                                    |
//! |-------------------------|---------------------------------------------------------|
//! | [`cli`], [`args`]       | `Main.main`, `usage`, `version`, `parseProps`           |
//! | [`script`]              | `Main.run` (script mode, `--result-only`, `--show-result`, `--show-shell`), `Main.check` (`--check`) |
//! | [`repl`]                | `Repl` (the `pt>` loop, `:load`/`:run`/`:debug`/`:list`)|
//! | [`debug_console`]       | `Repl.debugSession` (the `debug>` console), `breakpointCommand`, `listCommand` |
//! | [`dap`], [`dap_wire`]   | `Dap` (`--dap` server, framing)                         |
//! | [`file_module_resolver`]| `FileModuleResolver`                                    |
//! | [`wiring`]              | the engine configuration shared by all modes            |
//! | [`console`], [`java`], [`breakpoints`], [`stack`] | stream, Java-library and thread helpers |
//! | `rlimit` (private)      | HotSpot's `MaxFDLimit`: the soft open-file limit raised at startup |
//!
//! Native only: the whole crate is empty on `wasm32`. No `unsafe` code except the two C calls of
//! `rlimit` (std has no `getrlimit`/`setrlimit`).
#![cfg(not(target_arch = "wasm32"))]
#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod args;
pub mod breakpoints;
pub mod cli;
pub mod console;
pub mod dap;
pub mod dap_wire;
pub mod debug_console;
pub mod file_module_resolver;
pub mod imports;
pub mod java;
pub mod lsp;
pub mod repl;
pub mod script;
pub mod stack;
pub mod wiring;

#[cfg(unix)]
#[allow(unsafe_code)]
mod rlimit;

/// The process entry: raise the soft open-file limit as the JVM does at startup (HotSpot
/// `MaxFDLimit`, see `rlimit`), then run the command on a big-stack thread and return its exit
/// code (the binary exits with it). Arguments are decoded like the Java launcher decodes them
/// (UTF-8 with replacement, [`java::decode_utf8`]).
pub fn run_main() -> i32 {
    #[cfg(unix)]
    rlimit::raise_nofile_limit();
    let argv: Vec<String> = std::env::args_os().skip(1).map(|a| decode_arg(&a)).collect();
    let stack_bytes = stack::stack_size();
    match stack::run_on_big_stack("propertee2", stack_bytes, move || cli::main(&argv, stack_bytes)) {
        Ok(code) => code,
        Err(message) => {
            console::Output::stderr().println(&format!("propertee2: {message}"));
            1
        }
    }
}

/// One command-line argument as a Java `String` (the launcher's `new String(bytes, UTF_8)`).
fn decode_arg(arg: &std::ffi::OsStr) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        java::decode_utf8(arg.as_bytes())
    }
    #[cfg(not(unix))]
    {
        arg.to_string_lossy().into_owned()
    }
}
