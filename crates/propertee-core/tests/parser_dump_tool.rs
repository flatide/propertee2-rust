//! Rust side of the parser diff (`tools/ast/diff.sh`): prints every listed input in the format
//! of `tools/ast/AstDump.java` (see `propertee_core::parser::dump::reference_format`).
//!
//! ```text
//! PARSER_DUMP_OUT=rust.out [PARSER_DUMP_LIST=files.txt] [PARSER_DUMP_BUNDLE=a.bundle] \
//!   [PARSER_DUMP_TRACE=1] [PARSER_DUMP_CHECKS='HIDDEN;IGNORED'] [PARSER_DUMP_ID=x] \
//!   cargo test -p propertee-core --test parser_dump_tool -- --ignored
//! ```
//!
//! A bundle holds many inputs: repeated `@@ <name> <byte length>\n<bytes>\n` (`gen_corpus.py`).
//! `PARSER_DUMP_CHECKS` adds the load-time verdicts (`AstDump --checks HIDDEN IGNORED`): two
//! comma-separated lists, hidden keywords and ignored functions, separated by `;`.

use propertee_core::parser::dump::reference_format;
use std::collections::HashSet;
use std::fmt::Write as _;

fn names(csv: &str) -> HashSet<String> {
    csv.split(',').filter(|n| !n.is_empty()).map(str::to_string).collect()
}

#[test]
#[ignore = "diff tool helper; run through tools/ast/diff.sh"]
fn dump_listed_files() {
    let Ok(out) = std::env::var("PARSER_DUMP_OUT") else {
        eprintln!("PARSER_DUMP_OUT not set; nothing to do");
        return;
    };
    let trace = std::env::var("PARSER_DUMP_TRACE").is_ok_and(|v| v == "1");
    let id = std::env::var("PARSER_DUMP_ID").unwrap_or_else(|_| "<memory>".to_string());
    let restrictions = std::env::var("PARSER_DUMP_CHECKS").ok().map(|c| {
        let (hidden, ignored) = c.split_once(';').unwrap_or((c.as_str(), ""));
        (names(hidden), names(ignored))
    });
    let checks = restrictions.as_ref().map(|(hidden, ignored)| (hidden, ignored));
    let mut text = String::new();
    if let Ok(list) = std::env::var("PARSER_DUMP_LIST") {
        let files = std::fs::read_to_string(&list).expect("read file list");
        for path in files.lines().filter(|l| !l.is_empty()) {
            let Ok(src) = std::fs::read_to_string(path) else {
                continue;
            };
            let _ = write!(text, "== {path}\n{}", reference_format(&src, &id, trace, checks));
        }
    }
    if let Ok(bundle) = std::env::var("PARSER_DUMP_BUNDLE") {
        let all = std::fs::read(&bundle).expect("read bundle");
        let mut i = 0;
        while i < all.len() {
            let nl = i + all[i..].iter().position(|&b| b == b'\n').expect("bundle header");
            let header = std::str::from_utf8(&all[i..nl]).expect("bundle header utf-8");
            let (name, len) = header[3..].rsplit_once(' ').expect("bundle header shape");
            let len: usize = len.parse().expect("bundle length");
            let data = &all[nl + 1..nl + 1 + len];
            i = nl + 1 + len + 1;
            let Ok(src) = std::str::from_utf8(data) else {
                continue;
            };
            let _ = write!(text, "== {name}\n{}", reference_format(src, &id, trace, checks));
        }
    }
    std::fs::write(&out, text).expect("write output");
}
