//! The prediction memo outlives a parse ([`Simulator::take`] / [`Simulator::recycle`]). It is a
//! pure memo, so a parse with a memo warmed by any number of earlier parses must give exactly what
//! a parse with a cold memo gives: the same tree (spans included) or the same error (message,
//! position, EOF flag, source name), and the same `adaptivePredict` decisions.
//!
//! The corpus: every conformance fixture, every input of the stored reference bundles
//! (`tests/parser_reference/*.bundle`: tricky, character-fuzz and adversarial inputs and random
//! programs), and any `.tee` files under the directories listed in `PROPERTEE_PARSE_CORPUS`
//! (separated by `:`).

use super::predict::Simulator;
use super::{atn::atn, dump, parse_using, DecisionTrace};
use std::path::{Path, PathBuf};

/// Inputs up to this size are also compared by the AST's `Debug` text, which repeats the whole
/// source in every span (so it grows with the square of the input).
const FULL_DEBUG_BYTES: usize = 8 * 1024;

/// One parse's observable result, in a comparable form: the ANTLR-shaped tree with every rule
/// node's position (`dump`) and for small inputs the whole AST, or the error; and the
/// `adaptivePredict` decisions (the only thing the memo influences: equal decisions mean an equal
/// parse).
struct Outcome {
    text: String,
    decisions: DecisionTrace,
}

fn outcome(source: &str, sim: Simulator) -> (Outcome, Simulator) {
    let (result, decisions, sim) = parse_using(source, "<memory>", true, sim);
    let text = match result {
        Ok(program) => {
            let mut t = format!("tree {}\npos {}\n", dump::to_string_tree(&program), dump::positions(&program));
            if source.len() <= FULL_DEBUG_BYTES {
                t.push_str(&format!("{program:?}\n"));
            }
            t
        }
        Err(e) => format!("error {e:?}\n"),
    };
    (Outcome { text, decisions }, sim)
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// `.tee` files under `dir`, recursively, in a stable order.
fn tee_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            tee_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "tee") {
            out.push(p);
        }
    }
}

/// The inputs of a reference bundle (`@@ <id> <byte length>` headers, see `tests/parser_errors.rs`).
fn bundle_inputs(path: &Path, out: &mut Vec<(String, String)>) {
    let bundle = std::fs::read(path).expect("read bundle");
    let mut i = 0;
    while i < bundle.len() {
        let nl = i + bundle[i..].iter().position(|&b| b == b'\n').expect("header");
        let header = std::str::from_utf8(&bundle[i..nl]).expect("utf-8 header");
        let (id, len) = header[3..].rsplit_once(' ').expect("header shape");
        let len: usize = len.parse().expect("length");
        let src = String::from_utf8_lossy(&bundle[nl + 1..nl + 1 + len]).into_owned();
        out.push((format!("{}#{id}", path.display()), src));
        i = nl + 1 + len + 1;
    }
}

/// (name, source) of every corpus input.
fn corpus() -> Vec<(String, String)> {
    let tests = manifest_dir().join("tests");
    let mut files = Vec::new();
    tee_files(&tests.join("fixtures"), &mut files);
    if let Ok(extra) = std::env::var("PROPERTEE_PARSE_CORPUS") {
        for dir in extra.split(':').filter(|d| !d.is_empty()) {
            tee_files(Path::new(dir), &mut files);
        }
    }
    let mut inputs: Vec<(String, String)> = files
        .into_iter()
        .filter_map(|p| std::fs::read(&p).ok().map(|b| (p.display().to_string(), String::from_utf8_lossy(&b).into_owned())))
        .collect();
    for bundle in ["tricky", "charfuzz", "adversarial", "programs"] {
        bundle_inputs(&tests.join("parser_reference").join(format!("{bundle}.bundle")), &mut inputs);
    }
    inputs
}

#[test]
fn a_warm_memo_parses_exactly_like_a_cold_one() {
    let inputs = corpus();
    assert!(inputs.len() > 4_000, "corpus too small: {}", inputs.len());
    let mut warm = Simulator::new(atn());
    // forward: the memo grows with every input; then backward, fully warm
    let order: Vec<usize> = (0..inputs.len()).chain((0..inputs.len()).rev()).collect();
    let mut mismatches = Vec::new();
    for i in order {
        let (name, source) = &inputs[i];
        let (cold, _) = outcome(source, Simulator::new(atn()));
        let (hot, sim) = outcome(source, warm);
        warm = sim;
        if cold.text != hot.text || cold.decisions != hot.decisions {
            mismatches.push(name.clone());
        }
    }
    assert!(mismatches.is_empty(), "a warm memo changed the result of: {mismatches:?}");
    if std::env::var_os("PROPERTEE_PARSE_CORPUS").is_some() {
        eprintln!(
            "memo proof: {} inputs ({} bytes), warm memo {} entries, about {} bytes",
            inputs.len(),
            inputs.iter().map(|(_, s)| s.len()).sum::<usize>(),
            warm.entries(),
            warm.heap_bytes()
        );
    }
}

/// Parses running at the same time each get their own memo; the pool keeps a few warm ones.
#[test]
fn concurrent_parses_share_the_pool() {
    let source = "x = 1 + 2 * 3\nif x > 1 then\n    PRINT(x)\nend\n";
    let (cold, _, _) = parse_using(source, "<memory>", false, Simulator::new(atn()));
    let expected = format!("{:?}", cold.expect("parses"));
    let handles: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(move || (0..50).map(|_| format!("{:?}", super::parse(source, "<memory>").expect("parses"))).collect::<Vec<_>>()))
        .collect();
    for h in handles {
        for tree in h.join().unwrap() {
            assert_eq!(tree, expected, "a pooled memo changed the tree");
        }
    }
}
