//! The command's entry point (Java `cli/Main.main`): dispatch on the parsed command line and
//! return the exit code (spec v0.37.0) — 0 the run completed (a REPL session ends so, whatever
//! its inputs did); 1 it failed or was refused: a script runtime error (still printed on stdout,
//! or on stderr under `--result-only`; on stdout under `--show-result`), a syntax error, a refusal at load, a module or
//! module-root error, unreadable input, a DAP stream failure; 2 bad usage. `--check` keeps the
//! meaning: 0 the script would run, 1 it would be refused or could not be read.

use crate::args::{self, Invocation, Options};
use crate::console::{self, Output};
use crate::repl::{self, ReplIo, ReplOptions};
use crate::script::{self, ScriptRun};
use crate::{dap, java, lsp};
use std::path::{Path, PathBuf};

/// Run the command with the process's stdin/stdout/stderr (call it on a big-stack thread, see
/// [`crate::run_main`]); `stack_bytes` sizes the DAP server's script thread. Returns the exit
/// code.
pub fn main(argv: &[String], stack_bytes: usize) -> i32 {
    let out = Output::stdout();
    let err = Output::stderr();
    match args::parse(argv) {
        Invocation::Help => {
            out.println(args::USAGE);
            0
        }
        Invocation::Version => {
            out.println(&args::version_line());
            0
        }
        Invocation::Usage(message) => {
            err.println(&format!("propertee2: {message}"));
            err.println(args::USAGE);
            2
        }
        Invocation::Dap { show_shell, show_result } => {
            // Debug Adapter Protocol server on stdio (0.24.0) — spawned by the VS Code extension;
            // the script, its props and its arguments arrive in the DAP launch request.
            // --show-shell and --show-result (Java 0.58.0) are read from this command line: an
            // IDE keeps them among the runtime's arguments, where its plain run finds them too.
            match dap::serve_stdio(stack_bytes, dap::DapOptions { show_shell, show_result }) {
                Ok(()) => 0,
                Err(message) => {
                    err.println(&format!("propertee2: --dap: {message}"));
                    1
                }
            }
        }
        Invocation::Lsp { module_root } => {
            // Language Server Protocol server on stdio (this build's own): an editor spawns it
            match lsp::serve_stdio(lsp::LspOptions { module_root }) {
                Ok(code) => code,
                Err(message) => {
                    err.println(&format!("propertee2: --lsp: {message}"));
                    1
                }
            }
        }
        Invocation::Run(opts) if opts.check => {
            // the parser makes sure a script was given, without -i or --result-only
            let Some(file) = opts.file.as_deref() else { return 2 };
            script::check(file, opts.module_root.as_deref(), &err)
        }
        Invocation::Run(opts) if opts.is_repl() => {
            let io = ReplIo {
                input: console::shared_input(std::io::stdin()),
                out,
                err: err.clone(),
                interactive: console::is_interactive(),
            };
            run_repl(opts, io, &err)
        }
        Invocation::Run(opts) => {
            let Some(file) = opts.file.as_deref() else { return 2 };
            script::run(
                ScriptRun {
                    file,
                    props: &opts.props,
                    args: opts.script_args.clone(),
                    module_root: opts.module_root.as_deref(),
                    result_only: opts.result_only,
                    show_result: opts.show_result,
                    show_shell: opts.show_shell,
                },
                &out,
                &err,
            )
        }
    }
}

/// Interactive REPL (0.18.0): bare `propertee2`, or `-i script.tee` (0.22.0), which runs the
/// script in the session first — with the debugger live — then stays in the REPL sharing its
/// state, like `python -i`. Prompts only when stdin and stdout are terminals.
pub fn run_repl(opts: Options, io: ReplIo, err: &Output) -> i32 {
    // module root: --module-root, else the script's directory, else the current directory
    let module_root: PathBuf = match (&opts.module_root, &opts.file) {
        (Some(root), _) => PathBuf::from(root),
        (None, Some(file)) => java::parent_of(&java::absolute_normalized(Path::new(file))),
        (None, None) => PathBuf::from("."),
    };
    let options = ReplOptions {
        props: opts.props,
        args: opts.script_args,
        preload: opts.file,
        module_root,
        version: args::VERSION.to_string(),
        show_shell: opts.show_shell,
        show_result: opts.show_result,
    };
    match repl::run(options, io) {
        Ok(()) => 0,
        Err(message) => {
            err.println(&format!("propertee2: {message}"));
            1
        }
    }
}
