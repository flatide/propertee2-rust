//! `pt_validate`: the playground's pre-run check (propertee-js `checkScript`), i.e.
//! - the first syntax error (Java `Parsing.parse`'s throwing listener; the REPL's `atEof` flag);
//! - the first violation of the load-time checks of spec v0.37.0 (Java `LoadChecks`: a misplaced
//!   `onerror`, a `return` value on a later line, a `break` or `continue` outside a loop), the one
//!   a run is refused for;
//! - every host-restriction violation, dead branches included (Java `Engine.validate`:
//!   `Validator.validate` over the parse — the same strings `line L:C: 'X' is not available in
//!   this environment`);
//! - every call of an unknown ALL-CAPS function (propertee-js `lintUnknownFunctions`: since spec
//!   v0.12.0 ALL-CAPS names belong to builtins and host functions, so such a call can only fail),
//!   with the nearest known name within edit distance 2 as a suggestion.
//!
//! Report: `{"ok", "problems":[{kind:"syntax"|"load"|"restricted"|"unknown-function", line,
//! column, message, …}], "violations":[…]}`; with a syntax error the other passes are skipped (they need
//! a tree). Lines and columns count from 1, as the messages give them (spec v0.37.0). Needs no
//! interpreter.

use crate::codec::{self, quoted, Fields};
use propertee_core::parser::lint::{known_names, unknown_functions};
use propertee_core::parser::{self, load_checks, validate::violations};
use std::collections::HashSet;
use std::fmt::Write as _;

/// The validation options (a subset of the run configuration).
#[derive(Clone, Debug, Default)]
pub struct ValidateConfig {
    /// The entry source id (Java `Engine.setSourceId`: absent or blank is `<memory>`).
    pub source_id: String,
    pub hidden_keywords: Vec<String>,
    pub ignored_functions: Vec<String>,
    /// Host functions that are known names for the lint.
    pub externals: Vec<String>,
    /// Run the unknown-function lint (default true).
    pub lint: bool,
}

impl ValidateConfig {
    pub fn parse(cfg: &str) -> Result<ValidateConfig, String> {
        let mut c = ValidateConfig { source_id: MEMORY.to_string(), lint: true, ..ValidateConfig::default() };
        if cfg.trim().is_empty() {
            return Ok(c);
        }
        let o = codec::parse_object(cfg, "cfg")?;
        let f = Fields::new(&o, "cfg");
        if let Some(id) = f.string("sourceId")?.filter(|id| !id.chars().all(java_is_whitespace)) {
            c.source_id = id.to_string();
        }
        c.hidden_keywords = f.strings("hidden")?;
        c.ignored_functions = f.strings("ignored")?;
        c.externals = f.strings("externals")?;
        c.lint = f.boolean("lint")?.unwrap_or(true);
        Ok(c)
    }
}

/// The default entry source id (Java `Engine`'s, as `pt_run_new`'s).
const MEMORY: &str = "<memory>";

/// Java `Character.isWhitespace` (`String.isBlank`, as `Engine::set_source_id` applies it).
fn java_is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}' | ' ' | '\u{1680}'
            | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{205F}' | '\u{3000}'
    )
}

/// The `pt_validate` report for `source` under `cfg`.
pub fn report(source: &str, cfg: &ValidateConfig) -> String {
    let mut problems: Vec<String> = Vec::new();
    let mut strings: Vec<String> = Vec::new();
    match parser::parse(source, &cfg.source_id) {
        Err(e) => {
            let detail = e.message.split_once(" - ").map_or(e.message.as_str(), |(_, d)| d);
            let mut p = String::new();
            let _ = write!(
                p,
                "{{\"kind\":\"syntax\",\"line\":{},\"column\":{},\"message\":{},\"fullMessage\":{},\"atEof\":{},\"sourceId\":{}}}",
                e.line,
                e.col.saturating_add(1),
                quoted(detail),
                quoted(&e.message),
                e.at_eof,
                quoted(&e.source_id)
            );
            problems.push(p);
        }
        Ok(program) => {
            // the load-time checks of spec v0.37.0: the first violation, the one a run is refused
            // for (propertee-js `checkScript` lists every one; the core's walk gives the first)
            if let Some(e) = load_checks::first_violation(&program) {
                problems.push(format!(
                    "{{\"kind\":\"load\",\"line\":{},\"column\":{},\"message\":{}}}",
                    e.line,
                    e.column(),
                    quoted(&e.message)
                ));
            }
            let hidden: HashSet<String> = cfg.hidden_keywords.iter().cloned().collect();
            let ignored: HashSet<String> = cfg.ignored_functions.iter().cloned().collect();
            for v in violations(&program, &hidden, &ignored) {
                let text = v.describe();
                problems.push(format!(
                    "{{\"kind\":\"restricted\",\"line\":{},\"column\":{},\"message\":{},\"name\":{}}}",
                    v.line,
                    v.col + 1,
                    quoted(&text),
                    quoted(&v.name)
                ));
                strings.push(text);
            }
            if cfg.lint {
                let known = known_names(&cfg.externals);
                for u in unknown_functions(&program, &known) {
                    let mut message = format!("unknown function '{}'", u.name);
                    if let Some(s) = &u.suggestion {
                        let _ = write!(message, " (did you mean '{s}'?)");
                    }
                    let suggestion = u.suggestion.as_deref().map_or_else(|| "null".to_string(), quoted);
                    problems.push(format!(
                        "{{\"kind\":\"unknown-function\",\"line\":{},\"column\":{},\"message\":{},\"name\":{},\"suggestion\":{suggestion}}}",
                        u.line,
                        u.column,
                        quoted(&message),
                        quoted(&u.name)
                    ));
                }
            }
        }
    }
    format!(
        "{{\"ok\":{},\"problems\":[{}],\"violations\":{}}}",
        problems.is_empty(),
        problems.join(","),
        codec::string_array(strings.iter().map(String::as_str))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(source: &str, cfg: &str) -> String {
        report(source, &ValidateConfig::parse(cfg).unwrap())
    }

    #[test]
    fn clean_script() {
        assert_eq!(check("PRINT(\"hi\")\nx = LEN([1, 2])", ""), r#"{"ok":true,"problems":[],"violations":[]}"#);
    }

    /// The jar: `propertee2: main.tee: syntax error at 2:1 - mismatched input '<EOF>' …`, and
    /// `syntax error at 1:5 - extraneous input ')' …` for the second script; the column counts
    /// from 1 in the problem too.
    #[test]
    fn syntax_error_first() {
        let r = check("x = (1 +\n", "{\"sourceId\":\"main.tee\"}");
        assert_eq!(
            r,
            concat!(
                r#"{"ok":false,"problems":[{"kind":"syntax","line":2,"column":1,"message":"mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}","#,
                r#""fullMessage":"syntax error at 2:1 - mismatched input '<EOF>' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}","atEof":true,"sourceId":"main.tee"}],"violations":[]}"#
            )
        );
        // mid-input errors are not at EOF
        let mid = check("x = )\nPRINT(1)", "");
        assert!(mid.contains(r#""line":1,"column":5,"message":"extraneous input ')' expecting"#), "{mid}");
        assert!(mid.contains(r#""fullMessage":"syntax error at 1:5 - extraneous input ')'"#), "{mid}");
        assert!(mid.contains("\"atEof\":false"), "{mid}");
    }

    /// Java `Engine.validate` parses under the engine's source id: `<memory>` unless set, and a
    /// blank one (`String.isBlank`) is `<memory>` too — the same id a run reports.
    #[test]
    fn syntax_errors_carry_the_engine_source_id() {
        for cfg in ["", "{}", r#"{"sourceId":""}"#, r#"{"sourceId":" \t　"}"#, r#"{"sourceId":null}"#] {
            assert!(check("x = (", cfg).contains(r#""sourceId":"<memory>""#), "{cfg}: {}", check("x = (", cfg));
        }
        assert!(check("x = (", r#"{"sourceId":" a "}"#).contains(r#""sourceId":" a ""#));
    }

    /// Java `Engine.validate` (the jar's own classes): `line 2:1: 'if' …`, `line 3:9: 'SHELL' …`;
    /// the problems give the same columns, from 1.
    #[test]
    fn restrictions_like_engine_validate() {
        // fixture 112 / 73 / 111 positions (the load-time rejection reports the first of these)
        let r = check("PRINT(\"reachable\")\nif false then\n    x = SHELL(\"never runs\")\nend", r#"{"ignored":["SHELL"],"hidden":["if"]}"#);
        assert!(r.starts_with(r#"{"ok":false,"problems":[{"kind":"restricted","line":2,"column":1,"message":"line 2:1: 'if' is not available in this environment","name":"if"},"#), "{r}");
        assert!(r.contains(r#"{"kind":"restricted","line":3,"column":9,"message":"line 3:9: 'SHELL' is not available in this environment","name":"SHELL"}"#), "{r}");
        assert!(r.contains(r#""violations":["line 2:1: 'if' is not available in this environment","line 3:9: 'SHELL' is not available in this environment"]"#), "{r}");
    }

    /// The jar refuses the first script with `Runtime Error at line 2:1: 'onerror' must come right
    /// after the imports` (its `break` outside a loop, line 8, comes later); propertee-js
    /// `checkScript` reports both as `load` problems, the core's walk gives the first.
    #[test]
    fn load_time_checks() {
        let r = check("PRINT(1)\nonerror failure do\n    PRINT(2)\nend\nloop i in [1] do\n    x = 1\nend\nbreak\n", "");
        assert_eq!(
            r,
            r#"{"ok":false,"problems":[{"kind":"load","line":2,"column":1,"message":"'onerror' must come right after the imports"}],"violations":[]}"#
        );
        // a handler in its place and otherwise are clean; the lint still looks inside both
        assert_eq!(check("onerror failure do\n    PRINT(failure.message)\nend\nx = OK(1) otherwise 0", ""), r#"{"ok":true,"problems":[],"violations":[]}"#);
        let lint = check("onerror failure do\n    PRNT(failure.message)\nend\nx = OK(1) otherwise LENN(0)", "");
        assert!(lint.contains(r#""line":2,"column":5,"message":"unknown function 'PRNT' (did you mean 'PRINT'?)""#), "{lint}");
        assert!(lint.contains(r#""line":4,"column":21,"message":"unknown function 'LENN' (did you mean 'LEN'?)""#), "{lint}");
        // spec v0.40.0: the lint looks inside an `onstop` block too
        let lint = check("function f() do\n    onstop how do\n        PRNT(how.message)\n    end\nend\n", "");
        assert!(lint.contains(r#""line":3,"column":9,"message":"unknown function 'PRNT' (did you mean 'PRINT'?)""#), "{lint}");
        // beside restrictions: the load problem first, then the restricted ones (a run is refused
        // for whichever comes first in the document, here the SHELL call)
        let both = check("x = SHELL(\"ls\")\nbreak", r#"{"ignored":["SHELL"]}"#);
        assert!(both.starts_with(r#"{"ok":false,"problems":[{"kind":"load","line":2,"column":1,"message":"'break' must be inside a loop"},{"kind":"restricted","line":1,"column":5,"#), "{both}");
    }

    #[test]
    fn unknown_functions_with_suggestions() {
        let src = "x = LENN([1])\nif false then\n  y = PRNT(1)\nend\nfunction f() do\n  return foo() + FOO_BAR(1)\nend\nmulti r do\n  thread a: SLEPE(1)\nend\nz = q.$(TO_STRNG(1))\nGET_BALANCE(1)";
        let r = check(src, r#"{"externals":["GET_BALANCE"]}"#);
        let names: Vec<&str> = r.match_indices("\"name\":\"").map(|(i, _)| &r[i + 8..i + 8 + r[i + 8..].find('"').unwrap()]).collect();
        assert_eq!(names, vec!["LENN", "PRNT", "FOO_BAR", "SLEPE", "TO_STRNG"], "{r}");
        assert!(r.contains(r#""line":1,"column":5,"message":"unknown function 'LENN' (did you mean 'LEN'?)","name":"LENN","suggestion":"LEN""#), "{r}");
        assert!(r.contains(r#""line":3,"column":7,"message":"unknown function 'PRNT' (did you mean 'PRINT'?)""#), "{r}");
        assert!(r.contains(r#""message":"unknown function 'FOO_BAR'","name":"FOO_BAR","suggestion":null"#), "{r}");
        assert!(r.contains("(did you mean 'SLEEP'?)"), "{r}");
        assert!(r.contains("(did you mean 'TO_STRING'?)"), "{r}");
        // the lint can be switched off; module calls of ALL-CAPS names are still checked
        assert_eq!(check("x = LENN(1)", r#"{"lint":false}"#), r#"{"ok":true,"problems":[],"violations":[]}"#);
        assert!(check("import a.b as m\nm::LENN(1)", "").contains("\"name\":\"LENN\""));
    }

    #[test]
    fn deep_nesting_is_walked_iteratively() {
        // as deep as the parser allows (MAX_RULE_DEPTH counts several rules per parenthesis)
        let mut depth = 400;
        let report = loop {
            let src = format!("x = {}NOPE(1){}", "(".repeat(depth), ")".repeat(depth));
            let report = check(&src, "");
            if !report.contains("nested too deeply") {
                break report;
            }
            depth -= 10;
        };
        assert!(depth >= 50, "{depth}");
        assert!(report.contains("\"name\":\"NOPE\""), "{report}");
    }

    #[test]
    fn config_errors() {
        assert_eq!(ValidateConfig::parse("[]").unwrap_err(), "cfg must be a JSON object, got array");
        assert_eq!(ValidateConfig::parse(r#"{"lint":1}"#).unwrap_err(), "cfg.lint must be a boolean, got number");
    }
}
