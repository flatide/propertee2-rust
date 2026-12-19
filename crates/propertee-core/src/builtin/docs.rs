//! The reference of every built-in function — its signature, what it does, what it returns and
//! when it fails, in English and Korean: what the playground's function panel shows, for editors
//! (`propertee2 --lsp`: completion and signature help) and other hosts — and its [`Brief`], the
//! short form an editor shows over a call (`propertee2 --lsp`: hover).
//!
//! The data (`docs_data.rs`) is generated from the panel (`web/playground/index.html`) by
//! `tools/builtin-docs.mjs`, which `web/test/playground-page.mjs` checks; tests here check that
//! every name a script can call without a host — the catalog of [`super::Builtins::standard`] and
//! the interpreter-dispatched names — has its entry, and that every example that says what a call
//! gives is what the call gives.

use super::docs_data::DOCS;

/// The short reference of a built-in function, for a reader who knows what it is for: its
/// parameters, what it returns, when it fails, and one example.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Brief {
    /// Each parameter as the signature names it (`start`; `args...`, and `key, ...` for any number
    /// more), with what to give there.
    pub params: &'static [(&'static str, &'static str)],
    /// What it returns.
    pub returns: &'static str,
    /// When it fails: a runtime error, unless it says `.ok=false` — the Result the call returns
    /// tells.
    pub fails: &'static str,
    /// One use: `CALL → VALUE`, the value the call gives, or `CODE  // note`.
    pub example: &'static str,
}

/// The reference of one built-in function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BuiltinDoc {
    /// The function's name (`SUBSTRING`).
    pub name: &'static str,
    /// How it is called (`SUBSTRING(s, start, [length])`): optional parameters in brackets, a
    /// parameter that takes the rest of the arguments ending in `...`; a function called in more
    /// than one way has each form, joined by ` | ` or ` / ` (`RANDOM() | RANDOM(min, max)`).
    pub signature: &'static str,
    /// The panel's category (`String`).
    pub category: &'static str,
    /// What it does.
    pub description: &'static str,
    /// What it returns.
    pub returns: &'static str,
    /// When it fails, and how.
    pub failure: &'static str,
    /// [`BuiltinDoc::category`] in Korean.
    pub category_ko: &'static str,
    /// [`BuiltinDoc::description`] in Korean.
    pub description_ko: &'static str,
    /// [`BuiltinDoc::returns`] in Korean.
    pub returns_ko: &'static str,
    /// [`BuiltinDoc::failure`] in Korean.
    pub failure_ko: &'static str,
    /// The short reference, for a hover.
    pub brief: Brief,
    /// [`BuiltinDoc::brief`] in Korean (its example the English one, unless a note is in words).
    pub brief_ko: Brief,
}

impl BuiltinDoc {
    /// The forms of [`BuiltinDoc::signature`], each a call (`["RANDOM()", "RANDOM(min, max)"]`);
    /// one for most functions.
    pub fn forms(&self) -> Vec<&'static str> {
        self.signature.split(" | ").flat_map(|f| f.split(" / ")).collect()
    }
}

/// The parameters of one form of a signature, as written there (`SUBSTRING(s, start, [length])`
/// gives `["s", "start", "[length]"]`; `MILTIME()` none).
pub fn parameters(form: &str) -> Vec<&str> {
    let Some((_, rest)) = form.split_once('(') else {
        return Vec::new();
    };
    let inner = rest.strip_suffix(')').unwrap_or(rest);
    if inner.trim().is_empty() {
        return Vec::new();
    }
    inner.split(", ").collect()
}

/// Every documented built-in function, in the panel's order.
pub fn docs() -> &'static [BuiltinDoc] {
    DOCS
}

/// The reference of built-in function `name` (`None` for a name the runtime does not provide).
pub fn doc(name: &str) -> Option<&'static BuiltinDoc> {
    DOCS.iter().find(|d| d.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::{Builtins, BuiltinsConfig};
    use crate::interp::INTERPRETER_DISPATCHED_NAMES;
    use std::collections::BTreeSet;

    /// Every name a script can call without a host is documented, and nothing else is.
    #[test]
    fn every_built_in_function_is_documented_once() {
        let mut names: BTreeSet<String> = Builtins::standard(BuiltinsConfig::default()).names().into_iter().collect();
        names.extend(INTERPRETER_DISPATCHED_NAMES.iter().map(|n| n.to_string()));
        let documented: Vec<&str> = docs().iter().map(|d| d.name).collect();
        let unique: BTreeSet<String> = documented.iter().map(|n| n.to_string()).collect();
        assert_eq!(documented.len(), unique.len(), "a name documented twice");
        assert_eq!(unique, names);
    }

    #[test]
    fn signatures_name_their_function_and_parameters_split_on_commas() {
        for d in docs() {
            for form in d.forms() {
                assert!(form.starts_with(&format!("{}(", d.name)), "{}", d.signature);
                assert!(form.ends_with(')'), "{}", d.signature);
                for p in parameters(form) {
                    assert!(!p.is_empty() && !p.contains(['(', ')', ',']), "{}: {p:?}", d.signature);
                }
            }
            for text in [d.description, d.returns, d.failure, d.description_ko, d.returns_ko, d.failure_ko] {
                assert!(!text.is_empty(), "{}", d.name);
            }
        }
        let first = |name: &str| parameters(doc(name).expect("documented").forms()[0]);
        assert_eq!(first("SUBSTRING"), ["s", "start", "[length]"]);
        assert_eq!(first("MILTIME"), Vec::<&str>::new());
        assert_eq!(first("PRINT"), ["args..."]);
        assert_eq!(doc("RANDOM").map(BuiltinDoc::forms), Some(vec!["RANDOM()", "RANDOM(min, max)"]));
        assert_eq!(doc("CONTAINS").map(BuiltinDoc::forms), Some(vec!["CONTAINS(s, sub)", "CONTAINS(arr, item)"]));
        assert_eq!(doc("SHELL").map(BuiltinDoc::forms), Some(vec!["SHELL(cmd)", "SHELL(ctx, cmd)"]));
        assert_eq!(doc("NO_SUCH"), None);
    }

    /// A brief names the parameters of its signature (each once, in either language) and has its
    /// return, failure and example.
    #[test]
    fn every_brief_names_its_signatures_parameters() {
        for d in docs() {
            let mut want: Vec<&str> = d
                .forms()
                .into_iter()
                .flat_map(parameters)
                .map(|p| p.trim_start_matches('[').trim_end_matches(']').trim_end_matches("..."))
                .filter(|p| !p.is_empty())
                .collect();
            want.sort_unstable();
            want.dedup();
            for brief in [d.brief, d.brief_ko] {
                let mut got: Vec<&str> = brief.params.iter().map(|(n, _)| n.trim_end_matches("...").trim_end_matches(", ")).collect();
                got.sort_unstable();
                assert_eq!(got, want, "{}", d.name);
                assert!(brief.params.iter().all(|(_, what)| !what.is_empty()), "{}", d.name);
                assert!(!brief.returns.is_empty() && !brief.fails.is_empty() && !brief.example.is_empty(), "{}", d.name);
            }
            let names = |b: Brief| b.params.iter().map(|(n, _)| *n).collect::<Vec<_>>();
            assert_eq!(names(d.brief), names(d.brief_ko), "{}", d.name);
        }
    }

    /// Every example `CALL → VALUE` gives that value when it runs.
    #[test]
    fn every_example_gives_what_it_says() {
        let mut script = String::new();
        let mut checked = Vec::new();
        for d in docs() {
            for brief in [d.brief, d.brief_ko] {
                if let Some((call, value)) = brief.example.split_once(" → ") {
                    script.push_str(&format!("PRINT(({call}) == ({value}))\n"));
                    checked.push(brief.example);
                }
            }
        }
        let out = crate::Engine::new().run(&script, &crate::value::Obj::new()).expect("the examples run");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), checked.len(), "{out}");
        for (example, line) in checked.iter().zip(&lines) {
            assert_eq!(*line, "true", "{example}");
        }
        // most functions say what a call gives; the others show a use (output, time, files, …)
        assert!(checked.len() >= 2 * 50, "{}", checked.len());
    }
}
