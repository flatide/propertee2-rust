//! `textDocument/publishDiagnostics`. The errors are what a run of the document would be refused
//! for, as `propertee2 --check` finds them: the first syntax error, else the first load-time
//! violation or import failure (`Engine::check`). The warnings are calls of ALL-CAPS functions the
//! runtime does not have, which can only fail when they run (the playground's lint,
//! `propertee_core::parser::lint`), each with the nearest known name.

use super::text::runtime_offset;
use propertee_core::error::{EngineError, TeeError};
use propertee_core::module::{ModuleRequest, ModuleResolver};
use propertee_core::parser::{self, lint, load_checks, pieces};
use propertee_core::Engine;
use std::collections::BTreeSet;
use std::sync::Arc;

/// LSP `DiagnosticSeverity`.
pub const ERROR: i32 = 1;
pub const WARNING: i32 = 2;

/// One problem: bytes `start..end` of the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: i32,
    pub message: String,
}

/// The problems of `text`, in document order. `source_id` names the document as a run would (its
/// path); `resolver` finds its imports (`None`: imports are not looked for); `known` holds the
/// function names the runtime has.
pub fn diagnose(
    text: &str,
    source_id: &str,
    resolver: Option<Arc<dyn ModuleResolver>>,
    known: &BTreeSet<String>,
) -> Vec<Diagnostic> {
    let program = match parser::parse(text, source_id) {
        Ok(program) => program,
        Err(e) => {
            let start = runtime_offset(text, e.line, e.col);
            // the message without its position: `syntax error at L:C - <detail>`
            let detail = e.message.split_once(" - ").map_or(e.message.as_str(), |(_, d)| d);
            return vec![Diagnostic { start, end: token_end(text, start), severity: ERROR, message: detail.to_string() }];
        }
    };
    let mut out = Vec::new();
    let refused = match &resolver {
        Some(resolver) => {
            let mut engine = Engine::new();
            engine.set_source_id(source_id).set_stack_size(crate::stack::stack_size());
            engine.set_module_resolver(Some(Arc::clone(resolver)));
            match engine.check(text) {
                Err(EngineError::Runtime(e)) | Err(EngineError::Handled { error: e, .. }) => Some(e),
                _ => None,
            }
        }
        // no resolver (a document that is no file, a module root that is not there): the imports
        // cannot be looked for, the load-time rules still hold
        None => load_checks::first_violation(&program),
    };
    if let Some(e) = refused {
        out.push(refusal(text, &program, &e, resolver.as_deref()));
    }
    for u in lint::unknown_functions(&program, known) {
        let mut message = format!("unknown function '{}'", u.name);
        if let Some(s) = &u.suggestion {
            message.push_str(&format!(" (did you mean '{s}'?)"));
        }
        out.push(Diagnostic { start: u.start as usize, end: u.end as usize, severity: WARNING, message });
    }
    out.sort_by_key(|d| d.start);
    out
}

/// Where a refusal goes: its position in the document. An error inside an imported module (named
/// by its source id) goes on the import of that module, one with no position on the imports (the
/// first line when there are none), the message then giving the position.
fn refusal(
    text: &str,
    program: &propertee_core::ast::Program,
    e: &TeeError,
    resolver: Option<&dyn ModuleResolver>,
) -> Diagnostic {
    let in_document = e.source_id.as_deref().is_none_or(|id| id == "<memory>");
    if e.has_position() && in_document {
        let start = runtime_offset(text, e.line, e.col);
        // an import's error is at its first token: the whole statement is marked
        let end = match program.imports.iter().find(|i| i.span.start as usize == start) {
            Some(import) => import.span.end as usize,
            None => token_end(text, start),
        };
        return Diagnostic { start, end, severity: ERROR, message: e.message.clone() };
    }
    let module = e.source_id.as_deref().zip(resolver).and_then(|(id, resolver)| {
        program.imports.iter().find(|import| {
            let request = ModuleRequest { module_id: import.module_id(), version: import.version.as_ref().and_then(|v| v.digits.parse().ok()) };
            matches!(resolver.resolve(&request), Ok(Some(m)) if m.source_id == id)
        })
    });
    let (start, end) = match (module, program.imports.first(), program.imports.last()) {
        (Some(import), _, _) => (import.span.start as usize, import.span.end as usize),
        (None, Some(first), Some(last)) => (first.span.start as usize, last.span.end as usize),
        _ => (0, line_end(text, 0)),
    };
    Diagnostic { start, end, severity: ERROR, message: e.positioned() }
}

/// The end of the token at byte `start`, within its line (at the end of the text, `start`).
fn token_end(text: &str, start: usize) -> usize {
    let end = pieces(text).into_iter().find(|p| p.start <= start && start < p.end).map_or(start, |p| p.end);
    end.min(line_end(text, start)).max(start)
}

fn line_end(text: &str, from: usize) -> usize {
    text[from..].find(['\r', '\n']).map_or(text.len(), |i| from + i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> BTreeSet<String> {
        lint::known_names(&[])
    }

    fn found(text: &str) -> Vec<(String, i32, String)> {
        diagnose(text, "/x/main.tee", None, &known())
            .into_iter()
            .map(|d| (text[d.start..d.end].to_string(), d.severity, d.message))
            .collect()
    }

    #[test]
    fn a_syntax_error_alone() {
        assert_eq!(found("x = 1\ny = )\nPRNT(1)"), vec![(")".to_string(), ERROR, "extraneous input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}".to_string())]);
        // an unterminated string: marked to the end of its line
        let got = found("x = \"abc\ny = 2");
        assert_eq!((got[0].0.as_str(), got[0].1), ("\"abc", ERROR));
    }

    #[test]
    fn a_load_time_refusal_and_warnings() {
        let got = found("PRNT(1)\nloop i in [1] do\nend\nbreak\nx = LENN(\"a\")");
        assert_eq!(
            got,
            vec![
                ("PRNT".to_string(), WARNING, "unknown function 'PRNT' (did you mean 'PRINT'?)".to_string()),
                ("break".to_string(), ERROR, "'break' must be inside a loop".to_string()),
                ("LENN".to_string(), WARNING, "unknown function 'LENN' (did you mean 'LEN'?)".to_string()),
            ]
        );
    }

    /// With no resolver the imports are not looked for; the load-time rules still hold.
    #[test]
    fn imports_need_a_resolver() {
        assert_eq!(found("import a.b as m\nm::f()"), vec![]);
        let got = found("import a.b as m\nbreak\n");
        assert_eq!(got, vec![("break".to_string(), ERROR, "'break' must be inside a loop".to_string())]);
    }
}
