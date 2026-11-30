//! Runs `web/test/wasm-conformance.mjs` (the wasm build through the JS glue in Node) when `node`
//! and a prebuilt `dist/wasm/propertee.wasm` (`sh build-wasm.sh`) exist; otherwise prints why it
//! skipped and passes. Builds nothing itself. `PROPERTEE_WASM` points at another build.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `Some((node, wasm))` when the harness can run; `None` after printing why not.
fn prerequisites(test: &str) -> Option<(String, PathBuf)> {
    let wasm = std::env::var_os("PROPERTEE_WASM").map(PathBuf::from).unwrap_or_else(|| repo_root().join("dist/wasm/propertee.wasm"));
    let node = std::env::var("NODE").unwrap_or_else(|_| "node".to_string());
    match Command::new(&node).arg("--version").output() {
        Ok(out) if out.status.success() => {}
        _ => {
            eprintln!("{test}: skipped — `{node}` is not available (set NODE to a Node.js binary)");
            return None;
        }
    }
    if !wasm.exists() {
        eprintln!("{test}: skipped — no {} (build it with `sh build-wasm.sh`)", wasm.display());
        return None;
    }
    Some((node, wasm))
}

fn harness(node: &str, wasm: &Path, extra: &[&str]) {
    let script = repo_root().join("web/test/wasm-conformance.mjs");
    let out = Command::new(node).arg(&script).arg("--wasm").arg(wasm).args(extra).output().expect("run node");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    println!("{stdout}");
    eprintln!("{stderr}");
    assert!(out.status.success(), "wasm-conformance.mjs {extra:?} failed ({})\n{stdout}\n{stderr}", out.status);
}

/// The checks that need no interpreter: ABI exports, the glue, `pt_validate`, handle lifecycle,
/// trap isolation.
#[test]
fn wasm_smoke() {
    if let Some((node, wasm)) = prerequisites("wasm_smoke") {
        harness(&node, &wasm, &["--smoke"]);
    }
}

/// All 184 fixtures, 5 rounds each, under the host clock and the virtual clock. For a build whose
/// `multi` is still the interpreter's stage-1 stub, the harness (`--multi auto`, its default)
/// checks the 43 fixtures of the 136 of that era that need it only up to their first `multi`
/// block: the run must stop there with `multi is not implemented yet` after printing exactly the
/// lines the `.expected` file starts with. A build with stage 2 gets the full comparison, with no
/// change here; `PROPERTEE_WASM_MULTI=full` forces it.
#[test]
fn wasm_conformance_fixtures() {
    if let Some((node, wasm)) = prerequisites("wasm_conformance_fixtures") {
        harness(&node, &wasm, &["--repeat", "5", "--clock", "both"]);
    }
}
