//! `textDocument/completion` and `textDocument/signatureHelp`, read from the document's outline
//! ([`super::outline`]) so they work while it is being typed: the built-in functions with their
//! reference (`propertee_core::builtin::docs`), the keywords, the document's functions, imports and
//! variables in scope, and after `alias::` the functions of the imported module.

use super::outline::{FunctionOutline, ImportOutline, Outline, BUILT_IN_PROPERTIES};
use propertee_core::builtin::docs::{self, BuiltinDoc};
use propertee_core::parser::PieceKind;

/// Every reserved word, in the grammar's order.
pub const KEYWORDS: [&str; 29] = [
    "if", "then", "elseif", "else", "end", "loop", "in", "do", "break", "continue", "function", "thread", "return",
    "not", "and", "or", "true", "false", "null", "infinite", "limit", "multi", "monitor", "debug", "import", "as",
    "onerror", "onstop", "otherwise",
];

/// LSP `CompletionItemKind`s used here.
pub const KIND_FUNCTION: i32 = 3;
pub const KIND_VARIABLE: i32 = 6;
pub const KIND_MODULE: i32 = 9;
pub const KIND_KEYWORD: i32 = 14;

/// One completion candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub kind: i32,
    pub detail: Option<String>,
    pub documentation: Option<String>,
}

/// What the point asks for.
#[derive(Debug)]
pub enum Want<'o> {
    /// Nothing: in a comment or a string, after `.`, naming a function, a parameter or an import.
    Nothing,
    /// The functions of the module imported as this alias (after `alias::`).
    Module(String),
    /// The globals (after `::`).
    Globals,
    /// Whatever a name there can be: in this function's body, or top-level code.
    Everything(Option<&'o FunctionOutline>),
}

/// What is wanted at byte `offset`, and where the word being typed there starts.
pub fn context<'o>(o: &'o Outline<'_>, offset: usize) -> (Want<'o>, usize) {
    let mut word_start = offset;
    // the piece holding the character before the point (the point is inside it or at its end)
    if let Some(p) = o.pieces.iter().take_while(|p| p.start < offset).last() {
        let inside = offset < p.end;
        match p.kind {
            PieceKind::LineComment => return (Want::Nothing, offset),
            PieceKind::BlockComment | PieceKind::String if inside => return (Want::Nothing, offset),
            PieceKind::Invalid if o.text[p.start..].starts_with('"') => return (Want::Nothing, offset),
            PieceKind::Identifier | PieceKind::Keyword => word_start = p.start,
            _ => {}
        }
    }
    let toks = &o.toks;
    let n = toks.partition_point(|t| t.start < word_start);
    let prev = |i: usize| n.checked_sub(i).map(|j| toks[j]);
    let is = |t: Option<super::outline::Tok<'_>>, kind: PieceKind, text: &str| t.is_some_and(|t| t.kind == kind && t.text == text);
    if is(prev(1), PieceKind::Symbol, ".")
        || is(prev(1), PieceKind::Keyword, "function")
        || is(prev(1), PieceKind::Keyword, "import")
        || is(prev(1), PieceKind::Keyword, "as")
        || o.import_at(word_start).is_some()
    {
        return (Want::Nothing, word_start);
    }
    // a parameter list being written: `function name(a, b`
    let mut j = n;
    while j > 0 && (toks[j - 1].kind == PieceKind::Identifier || toks[j - 1].text == ",") {
        j -= 1;
    }
    if j >= 3 && toks[j - 1].text == "(" && toks[j - 2].kind == PieceKind::Identifier && toks[j - 3].text == "function" {
        return (Want::Nothing, word_start);
    }
    if is(prev(1), PieceKind::Symbol, "::") {
        let before = prev(2).filter(|a| a.kind == PieceKind::Identifier && a.end == toks[n - 1].start);
        return match before {
            Some(a) if o.aliases().any(|i| i.alias.as_deref() == Some(a.text)) => (Want::Module(a.text.to_string()), word_start),
            Some(_) => (Want::Nothing, word_start),
            None => (Want::Globals, word_start),
        };
    }
    (Want::Everything(o.function_at(word_start)), word_start)
}

/// The candidates for `want`. `korean` picks the built-ins' reference language; `module` reads an
/// import's source (`None` when it cannot be resolved or read).
pub fn items(
    o: &Outline<'_>,
    want: &Want<'_>,
    word_start: usize,
    korean: bool,
    module: &dyn Fn(&ImportOutline) -> Option<String>,
) -> Vec<Item> {
    let mut out = Vec::new();
    let skip = Some(word_start);
    match want {
        Want::Nothing => {}
        Want::Module(alias) => {
            let Some(import) = o.aliases().find(|i| i.alias.as_deref() == Some(alias)) else { return out };
            let Some(source) = module(import) else { return out };
            for f in module_functions(&source) {
                out.push(Item {
                    label: f.name.clone(),
                    kind: KIND_FUNCTION,
                    detail: Some(format!("{alias}::{}({})", f.name, f.params.join(", "))),
                    documentation: None,
                });
            }
        }
        Want::Globals => {
            globals(o, skip, korean, &mut out);
        }
        Want::Everything(function) => {
            for k in KEYWORDS {
                out.push(Item { label: k.to_string(), kind: KIND_KEYWORD, detail: None, documentation: None });
            }
            for d in docs::docs() {
                out.push(Item {
                    label: d.name.to_string(),
                    kind: KIND_FUNCTION,
                    detail: Some(d.signature.to_string()),
                    documentation: Some(reference(d, korean)),
                });
            }
            let mut seen = std::collections::BTreeSet::new();
            for f in &o.functions {
                if f.name.is_empty() || f.name_span.is_some_and(|(s, _)| s == word_start) || !seen.insert(f.name.clone()) {
                    continue;
                }
                out.push(Item {
                    label: f.name.clone(),
                    kind: KIND_FUNCTION,
                    detail: Some(format!("{}({})", f.name, f.params.join(", "))),
                    documentation: None,
                });
            }
            for i in o.aliases() {
                let alias = i.alias.clone().unwrap_or_default();
                let module = match i.version {
                    Some(v) => format!("{}.{v}", i.module_id),
                    None => i.module_id.clone(),
                };
                out.push(Item { label: alias, kind: KIND_MODULE, detail: Some(format!("import {module}")), documentation: None });
            }
            match function {
                Some(f) => {
                    let parameter = if korean { "매개변수" } else { "parameter" };
                    for p in &f.params {
                        out.push(Item { label: p.clone(), kind: KIND_VARIABLE, detail: Some(parameter.to_string()), documentation: None });
                    }
                    let local = if korean { "지역 변수" } else { "local variable" };
                    for name in o.names(Some(f), skip) {
                        if !f.params.contains(&name) {
                            out.push(Item { label: name, kind: KIND_VARIABLE, detail: Some(local.to_string()), documentation: None });
                        }
                    }
                }
                None => globals(o, skip, korean, &mut out),
            }
        }
    }
    out
}

fn globals(o: &Outline<'_>, skip: Option<usize>, korean: bool, out: &mut Vec<Item>) {
    let global = if korean { "전역 변수" } else { "global variable" };
    for name in o.names(None, skip) {
        out.push(Item { label: name, kind: KIND_VARIABLE, detail: Some(global.to_string()), documentation: None });
    }
    let property = if korean { "내장 속성" } else { "built-in property" };
    for p in BUILT_IN_PROPERTIES {
        out.push(Item { label: p.to_string(), kind: KIND_VARIABLE, detail: Some(property.to_string()), documentation: None });
    }
}

/// The functions a module registers: those defined directly under its root.
fn module_functions(source: &str) -> Vec<FunctionOutline> {
    Outline::new(source).functions.into_iter().filter(|f| f.top_level && !f.name.is_empty()).collect()
}

/// A built-in's reference as the playground's panel shows it.
pub fn reference(d: &BuiltinDoc, korean: bool) -> String {
    if korean {
        format!("{}\n\n반환값: {}\n실패 시: {}", d.description_ko, d.returns_ko, d.failure_ko)
    } else {
        format!("{}\n\nReturns: {}\nOn failure: {}", d.description, d.returns, d.failure)
    }
}

/// One signature to show: its label, each parameter's byte range in it, its documentation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub label: String,
    pub params: Vec<(usize, usize)>,
    pub documentation: Option<String>,
}

/// The call the point is in: its signatures, the one that fits, and the argument the point is at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Help {
    pub signatures: Vec<Signature>,
    pub active_signature: usize,
    pub active_parameter: usize,
}

/// Signature help at byte `offset`: the innermost call whose `(` is open there.
pub fn signature_help(
    o: &Outline<'_>,
    offset: usize,
    korean: bool,
    module: &dyn Fn(&ImportOutline) -> Option<String>,
) -> Option<Help> {
    let (callee, alias, argument) = open_call(o, offset)?;
    let signatures: Vec<Signature> = match alias {
        Some(alias) => {
            let import = o.aliases().find(|i| i.alias.as_deref() == Some(alias))?;
            let source = module(import)?;
            let f = module_functions(&source).into_iter().find(|f| f.name == callee)?;
            vec![user_signature(&format!("{alias}::{}", f.name), &f.params)]
        }
        None => match o.functions.iter().find(|f| f.name == callee && f.body_start.is_some()) {
            Some(f) => vec![user_signature(&f.name, &f.params)],
            None => {
                let d = docs::doc(callee)?;
                let documentation = if korean { d.description_ko } else { d.description };
                d.forms().into_iter().map(|form| built_in_signature(form, documentation)).collect()
            }
        },
    };
    if signatures.is_empty() {
        return None;
    }
    // the first form that takes this many arguments (a parameter ending in `...` takes any number)
    let fits = |s: &Signature| {
        let names = &s.label;
        argument < s.params.len() || s.params.last().is_some_and(|&(a, b)| names[a..b].ends_with("..."))
    };
    let active_signature = signatures.iter().position(fits).unwrap_or(signatures.len().saturating_sub(1));
    let count = signatures[active_signature].params.len();
    let active_parameter = argument.min(count.saturating_sub(1));
    Some(Help { signatures, active_signature, active_parameter })
}

/// The open call around `offset`: its name, its module alias, and the index of the argument the
/// point is at (commas at the call's own depth before it).
fn open_call<'t>(o: &Outline<'t>, offset: usize) -> Option<(&'t str, Option<&'t str>, usize)> {
    let toks = &o.toks;
    let n = toks.partition_point(|t| t.start < offset);
    let mut depth = 0usize;
    let mut commas = 0usize;
    for k in (0..n).rev() {
        let t = toks[k];
        match (t.kind, t.text) {
            (PieceKind::Symbol, ")" | "]" | "}") => depth += 1,
            (PieceKind::Symbol, "(" | "[" | "{") if depth > 0 => depth -= 1,
            (PieceKind::Symbol, "(") => {
                let name = k.checked_sub(1).map(|i| toks[i]).filter(|t| t.kind == PieceKind::Identifier);
                if let Some(name) = name {
                    if k >= 2 && toks[k - 2].text == "function" {
                        return None; // a definition's parameters
                    }
                    let alias = if k >= 3 && toks[k - 2].text == "::" && toks[k - 3].kind == PieceKind::Identifier {
                        Some(toks[k - 3].text)
                    } else {
                        None
                    };
                    return Some((name.text, alias, commas));
                }
                // a parenthesized expression: part of the argument around it
                commas = 0;
            }
            // an array or object literal left open: part of the argument around it
            (PieceKind::Symbol, "[" | "{") => commas = 0,
            (PieceKind::Symbol, ",") if depth == 0 => commas += 1,
            // a statement's word: no call is open across it
            (PieceKind::Keyword, kw) if !matches!(kw, "and" | "or" | "not" | "true" | "false" | "null") => return None,
            _ => {}
        }
    }
    None
}

fn user_signature(name: &str, params: &[String]) -> Signature {
    let mut label = format!("{name}(");
    let mut ranges = Vec::new();
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            label.push_str(", ");
        }
        ranges.push((label.len(), label.len() + p.len()));
        label.push_str(p);
    }
    label.push(')');
    Signature { label, params: ranges, documentation: None }
}

fn built_in_signature(form: &str, documentation: &str) -> Signature {
    let mut ranges = Vec::new();
    if let Some(open) = form.find('(') {
        let mut at = open + 1;
        for p in docs::parameters(form) {
            if let Some(i) = form[at..].find(p) {
                ranges.push((at + i, at + i + p.len()));
                at += i + p.len();
            }
        }
    }
    Signature { label: form.to_string(), params: ranges, documentation: Some(documentation.to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(text: &str) -> String {
        let at = text.find('|').unwrap();
        let text = text.replace('|', "");
        let o = Outline::new(&text);
        match context(&o, at).0 {
            Want::Nothing => "nothing".to_string(),
            Want::Module(a) => format!("module {a}"),
            Want::Globals => "globals".to_string(),
            Want::Everything(None) => "top".to_string(),
            Want::Everything(Some(f)) => format!("in {}", f.name),
        }
    }

    #[test]
    fn what_each_point_wants() {
        assert_eq!(want("x = PR|"), "top");
        assert_eq!(want("|"), "top");
        assert_eq!(want("// PR|"), "nothing");
        assert_eq!(want("x = \"PR|\""), "nothing");
        assert_eq!(want("x = \"PR|"), "nothing");
        assert_eq!(want("x = \"a\"|"), "top");
        assert_eq!(want("/* a | */"), "nothing");
        assert_eq!(want("x = a.|"), "nothing");
        assert_eq!(want("x = a.b|"), "nothing");
        assert_eq!(want("function |"), "nothing");
        assert_eq!(want("function f(a, |"), "nothing");
        assert_eq!(want("function f(a, b|) do\nend"), "nothing");
        assert_eq!(want("function f(a) do\n  |\nend"), "in f");
        assert_eq!(want("import u|"), "nothing");
        assert_eq!(want("import u as |"), "nothing");
        assert_eq!(want("import u as m\nx = m::|"), "module m");
        assert_eq!(want("import u as m\nx = m::re|"), "module m");
        assert_eq!(want("x = q::|"), "nothing");
        assert_eq!(want("function f() do\n  y = ::|\nend"), "globals");
        assert_eq!(want("f(a, |"), "top");
    }

    fn labels(text: &str, module: Option<&str>) -> Vec<String> {
        let at = text.find('|').unwrap();
        let text = text.replace('|', "");
        let o = Outline::new(&text);
        let (want, start) = context(&o, at);
        let source = module.map(str::to_string);
        items(&o, &want, start, false, &|_| source.clone()).into_iter().map(|i| i.label).collect()
    }

    #[test]
    fn candidates_by_scope() {
        let top = labels("a = 1\nfunction f(p) do\n  b = p\nend\nimport_x = 2\nc|", None);
        for name in ["if", "otherwise", "PRINT", "PROGRESS", "f", "a", "import_x", "_PROPS", "_ARGS"] {
            assert!(top.contains(&name.to_string()), "{name}: {top:?}");
        }
        assert!(!top.contains(&"b".to_string()) && !top.contains(&"p".to_string()) && !top.contains(&"c".to_string()));
        let inside = labels("a = 1\nfunction f(p) do\n  b = p\n  |\nend", None);
        for name in ["p", "b", "f", "LEN"] {
            assert!(inside.contains(&name.to_string()), "{name}: {inside:?}");
        }
        assert!(!inside.contains(&"a".to_string()) && !inside.contains(&"_PROPS".to_string()));
        let globals = labels("a = 1\nfunction f(p) do\n  b = ::|\nend", None);
        assert_eq!(globals, ["a", "_PROPS", "_ARGS"]);
        let module = labels("import util.m as m\nm::|", Some("x = 1\nfunction read(path) do\nend\nfunction g() do\nend\n"));
        assert_eq!(module, ["read", "g"]);
    }

    fn help(text: &str, module: Option<&str>) -> Option<(Vec<String>, usize, usize, Vec<String>)> {
        let at = text.find('|').unwrap();
        let text = text.replace('|', "");
        let o = Outline::new(&text);
        let source = module.map(str::to_string);
        let h = signature_help(&o, at, false, &|_| source.clone())?;
        let labels = h.signatures.iter().map(|s| s.label.clone()).collect();
        let active = &h.signatures[h.active_signature];
        let params = active.params.iter().map(|&(a, b)| active.label[a..b].to_string()).collect();
        Some((labels, h.active_signature, h.active_parameter, params))
    }

    #[test]
    fn signatures_of_the_open_call() {
        let (labels, sig, param, params) = help("x = SUBSTRING(s, |", None).unwrap();
        assert_eq!((labels, sig, param, params), (vec!["SUBSTRING(s, start, [length])".to_string()], 0, 1, vec!["s".to_string(), "start".to_string(), "[length]".to_string()]));
        // RANDOM() | RANDOM(min, max): at an argument, the first form that takes one
        assert_eq!(help("RANDOM(|", None).unwrap().0, vec!["RANDOM()".to_string(), "RANDOM(min, max)".to_string()]);
        assert_eq!(help("RANDOM(|", None).unwrap().1, 1);
        assert_eq!(help("RANDOM(1, |", None).unwrap().1, 1);
        assert_eq!(help("RANDOM(1, 2, |", None).unwrap().1, 1);
        // a parameter ending in `...` takes the rest
        assert_eq!(help("PRINT(1, 2, 3, |", None).unwrap().2, 0);
        // nested calls and literals: the innermost open call, its own commas
        assert_eq!(help("PRINT(LEN([1, 2, |", None).unwrap().0, vec!["LEN(s)".to_string()]);
        assert_eq!(help("SUBSTRING(LEN(a, b), |", None).unwrap().2, 1);
        assert_eq!(help("SUBSTRING(x, (1 + |", None).unwrap().2, 1);
        // the document's functions, and a module's
        assert_eq!(help("function add(a, b) do\nend\nadd(1, |", None).unwrap().0, vec!["add(a, b)".to_string()]);
        assert_eq!(help("import u as m\nm::read(|", Some("function read(path, n) do\nend")).unwrap().0, vec!["m::read(path, n)".to_string()]);
        // nothing open, a definition, a statement boundary, an unknown function
        assert_eq!(help("PRINT(1)|", None), None);
        assert_eq!(help("function f(|", None), None);
        assert_eq!(help("PRINT(1\nif x then\n  |", None), None);
        assert_eq!(help("nope(|", None), None);
    }
}
