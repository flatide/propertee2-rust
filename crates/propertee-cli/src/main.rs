//! `propertee2` (Java `cli/Main`): the logic lives in the `propertee_cli` library; this runs it
//! on a big-stack thread and exits with its code. A still-running DAP script thread dies with the
//! process, like Java's daemon thread.
#![forbid(unsafe_code)]

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::io::Write;
    let code = propertee_cli::run_main();
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::exit(code);
}

#[cfg(target_arch = "wasm32")]
fn main() {}
