//! `textDocument/hover` and `textDocument/definition`: what the name at a point is, read from the
//! document's outline ([`super::outline`]) like highlighting and completion, so they work while it
//! does not parse.
//!
//! - A built-in function: its short reference, for a reader who knows what it is for — each
//!   parameter, what it returns, when it fails, an example ([`docs::Brief`]). No definition.
//! - A function of the document, or of an imported module (`alias::name`): its parameters and the
//!   comment above its definition; its definitions (a module's in the module's file).
//! - An import's alias, or the import itself: the import and the module's file; the alias in the
//!   import, or the module's file.
//! - A variable or a parameter: what its binding makes it, and on which line; its binding, the
//!   first one of its name in the scope it is read from ([`Outline::binding`]).
//! - A built-in property (`_PROPS`, `_ARGS`): what it holds. No definition.

use super::outline::{BindingKind, FunctionOutline, ImportOutline, Outline, Role};
use super::text::{line_breaks, LineIndex};
use propertee_core::builtin::docs::{self, BuiltinDoc};
use propertee_core::parser::PieceKind;
use std::collections::BTreeSet;

/// An imported module as the server reads it: its file's URI and path, and its text (the editor's
/// when the module is open there).
#[derive(Clone, Debug)]
pub struct Module {
    pub uri: String,
    pub path: String,
    pub text: String,
}

/// What the name at a point is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target<'t> {
    Builtin(&'static BuiltinDoc),
    /// A function the document defines.
    Function(&'t str),
    ModuleFunction { alias: &'t str, name: &'t str },
    /// An import's alias where it is used: the import's index.
    Alias(usize),
    /// A name in an import: the import's index.
    Import(usize),
    /// A variable or a parameter: the token index of its binding.
    Variable(usize),
    BuiltInProperty(&'static str),
}

/// The name at byte `at` — the identifier it is in, else the one it ends — and what it is: the
/// identifier's token index and the target. `None` for anything else: a keyword, a literal, a
/// comment; a property; a function nothing defines; a variable with no binding found.
pub fn target<'t>(o: &Outline<'t>, at: usize) -> Option<(usize, Target<'t>)> {
    let toks = &o.toks;
    let n = toks.partition_point(|t| t.end <= at);
    let k = if toks.get(n).is_some_and(|t| t.start <= at && t.kind == PieceKind::Identifier) {
        n
    } else {
        n.checked_sub(1).filter(|&k| toks[k].end == at && toks[k].kind == PieceKind::Identifier)?
    };
    let t = toks[k];
    let declared = o.declarations();
    let target = match o.role(k, &BTreeSet::new(), &declared) {
        Role::Namespace { .. } => match o.imports.iter().position(|i| i.start <= t.start && t.start <= i.end) {
            Some(i) => Target::Import(i),
            None => Target::Alias(o.imports.iter().position(|i| i.alias.as_deref() == Some(t.text))?),
        },
        Role::Function { declaration, .. } => {
            let alias = k.checked_sub(2).filter(|&a| toks[a + 1].text == "::" && toks[a].kind == PieceKind::Identifier);
            match alias {
                Some(a) => Target::ModuleFunction { alias: toks[a].text, name: t.text },
                None if declaration => Target::Function(t.text),
                None => match docs::doc(t.text) {
                    Some(d) => Target::Builtin(d),
                    None if o.functions.iter().any(|f| f.name == t.text) => Target::Function(t.text),
                    None => return None,
                },
            }
        }
        Role::Variable { built_in: true, .. } => Target::BuiltInProperty(builtin_property(t.text)?),
        Role::Variable { .. } | Role::Parameter { .. } => Target::Variable(o.binding(k)?),
        Role::Property { .. } => return None,
    };
    Some((k, target))
}

fn builtin_property(name: &str) -> Option<&'static str> {
    super::outline::BUILT_IN_PROPERTIES.into_iter().find(|p| *p == name)
}

/// A line of a hover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Code: a signature, an import.
    Code(String),
    /// A parameter, and what it is.
    Param(&'static str, &'static str),
    /// A labeled line: what a function returns, when it fails, an example (`CALL → VALUE` or
    /// `CODE  // note`).
    Field { label: &'static str, text: String, example: bool },
    /// Text: a doc comment (its lines kept), what a variable is.
    Text(String),
}

/// What a hover shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    pub lines: Vec<Line>,
}

impl Hover {
    /// As plain text, a line each, with no blank line between — a small popup, as flatcode's, has
    /// room for few — the parameters indented, their descriptions in a column. As Markdown: the
    /// code in a `propertee` block, the parameters a list, the labeled lines one paragraph with
    /// their labels in bold, an example's code as code; text escaped.
    pub fn render(&self, markdown: bool) -> String {
        let width = self.lines.iter().map(|l| if let Line::Param(name, _) = l { name.len() } else { 0 }).max().unwrap_or(0);
        if !markdown {
            let lines: Vec<String> = self
                .lines
                .iter()
                .map(|line| match line {
                    Line::Code(code) | Line::Text(code) => code.clone(),
                    Line::Param(name, what) => format!("  {name:width$}  {what}"),
                    Line::Field { label, text, .. } => format!("{label}: {text}"),
                })
                .collect();
            return lines.join("\n");
        }
        // blocks, each lines of one kind
        let mut blocks: Vec<(u8, Vec<String>)> = Vec::new();
        for line in &self.lines {
            let (kind, text) = match line {
                Line::Code(code) => (0, format!("```propertee\n{code}\n```")),
                Line::Param(name, what) => (1, format!("- `{name}` — {}", escape_markdown(what))),
                Line::Field { label, text, example: true } => {
                    let code = |c: &str| format!("`{c}`");
                    let shown = match text.split_once(" → ") {
                        Some((call, value)) => format!("{} → {}", code(call), code(value)),
                        None => code(text),
                    };
                    (2, format!("**{label}:** {shown}"))
                }
                Line::Field { label, text, .. } => (2, format!("**{label}:** {}", escape_markdown(text))),
                // a line break kept as one (two spaces before it)
                Line::Text(text) => (3, text.lines().map(escape_markdown).collect::<Vec<_>>().join("  \n")),
            };
            match blocks.last_mut() {
                Some((last, lines)) if *last == kind && kind != 0 && kind != 3 => lines.push(text),
                _ => blocks.push((kind, vec![text])),
            }
        }
        let join = |(kind, lines): &(u8, Vec<String>)| lines.join(if *kind == 2 { "  \n" } else { "\n" });
        blocks.iter().map(join).collect::<Vec<_>>().join("\n\n")
    }
}

/// `line` read as text in Markdown: the characters that would mark it up escaped.
fn escape_markdown(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let content = line.trim_start();
    let indent = &line[..line.len() - content.len()];
    out.push_str(indent);
    // what would start a list, a heading or a quote at a line's start
    let digits = content.chars().take_while(char::is_ascii_digit).count();
    for (i, c) in content.char_indices() {
        let starts_block = i == 0 && matches!(c, '-' | '+' | '=') || (digits > 0 && i == digits && matches!(c, '.' | ')'));
        if starts_block || matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '~' | '&' | '!') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What the hover of `target` shows. `korean` picks the language; `module` reads an import's module
/// (`None` when it cannot be resolved or read).
pub fn hover(o: &Outline<'_>, target: &Target<'_>, korean: bool, module: &dyn Fn(&ImportOutline) -> Option<Module>) -> Option<Hover> {
    let hover = match *target {
        // for a reader who knows what the function is for: its parameters, what it returns, when
        // it fails, an example — the short reference, not the panel's
        Target::Builtin(d) => {
            let (brief, [returns, fails, example]) = if korean { (d.brief_ko, ["반환", "실패", "예"]) } else { (d.brief, ["Returns", "Fails", "Example"]) };
            let mut lines = vec![Line::Code(d.signature.to_string())];
            lines.extend(brief.params.iter().map(|&(name, what)| Line::Param(name, what)));
            lines.push(Line::Field { label: returns, text: brief.returns.to_string(), example: false });
            lines.push(Line::Field { label: fails, text: brief.fails.to_string(), example: false });
            lines.push(Line::Field { label: example, text: brief.example.to_string(), example: true });
            Hover { lines }
        }
        Target::Function(name) => {
            let f = o.functions.iter().find(|f| f.name == name)?;
            function_hover(o, f, &f.name)
        }
        Target::ModuleFunction { alias, name } => {
            let import = o.aliases().find(|i| i.alias.as_deref() == Some(alias))?;
            let m = module(import)?;
            let mo = Outline::new(&m.text);
            let f = module_functions(&mo).find(|f| f.name == name)?;
            function_hover(&mo, f, &format!("{alias}::{name}"))
        }
        Target::Alias(i) | Target::Import(i) => {
            let import = &o.imports[i];
            let mut code = format!("import {}", import.module_id);
            if let Some(v) = import.version {
                code.push_str(&format!(".{v}"));
            }
            if let Some(alias) = &import.alias {
                code.push_str(&format!(" as {alias}"));
            }
            let mut lines = vec![Line::Code(code)];
            lines.extend(module(import).map(|m| Line::Text(m.path)));
            Hover { lines }
        }
        Target::Variable(b) => {
            let kind = match (o.binding_kind(b), korean) {
                (BindingKind::Global, false) => "Global variable",
                (BindingKind::Local, false) => "Local variable",
                (BindingKind::Parameter, false) => "Parameter",
                (BindingKind::Global, true) => "전역 변수",
                (BindingKind::Local, true) => "지역 변수",
                (BindingKind::Parameter, true) => "매개변수",
            };
            let binding = o.toks[b];
            let line = LineIndex::new(o.text).position(binding.start).0 + 1;
            let text = if korean { format!("{kind} {} · {line}행", binding.text) } else { format!("{kind} {} · line {line}", binding.text) };
            Hover { lines: vec![Line::Text(text)] }
        }
        Target::BuiltInProperty(name) => {
            let text = match (name, korean) {
                ("_PROPS", false) => "Built-in property: every input property of the run, as one object. In a function or a multi setup, read it as ::_PROPS.",
                ("_PROPS", true) => "내장 속성: 실행의 모든 입력 프로퍼티를 담은 객체. 함수나 multi 설정 안에서는 ::_PROPS로 읽음.",
                (_, false) => "Built-in property: the run's positional arguments, an array of strings ([] when there are none). In a function or a multi setup, read it as ::_ARGS.",
                (_, true) => "내장 속성: 실행의 위치 인자, 문자열 배열(없으면 []). 함수나 multi 설정 안에서는 ::_ARGS로 읽음.",
            };
            Hover { lines: vec![Line::Code(name.to_string()), Line::Text(text.to_string())] }
        }
    };
    Some(hover)
}

fn function_hover(o: &Outline<'_>, f: &FunctionOutline, name: &str) -> Hover {
    let mut lines = vec![Line::Code(format!("{name}({})", f.params.join(", ")))];
    lines.extend(doc_comment(o, f.start).map(Line::Text));
    Hover { lines }
}

/// The functions a module registers: those defined directly under its root.
fn module_functions<'o>(o: &'o Outline<'_>) -> impl Iterator<Item = &'o FunctionOutline> {
    o.functions.iter().filter(|f| f.top_level && !f.name.is_empty())
}

/// The comment right above the definition starting at byte `start`: the comments on the lines just
/// before it, each on a line of its own, with no blank line between — their text without `//`,
/// `/*` and `*/`.
pub fn doc_comment(o: &Outline<'_>, start: usize) -> Option<String> {
    let pieces = &o.pieces;
    let breaks = |p: &propertee_core::parser::Piece| line_breaks(p.text(o.text));
    let mut j = pieces.iter().position(|p| p.start == start)?;
    let mut comments = Vec::new();
    // the piece before piece `j`: a line break, then a comment that starts its line
    while j >= 2 && pieces[j - 1].kind == PieceKind::Whitespace && breaks(&pieces[j - 1]) == 1 {
        let c = pieces[j - 2];
        if !matches!(c.kind, PieceKind::LineComment | PieceKind::BlockComment) {
            break;
        }
        let starts_line = j == 2 || (pieces[j - 3].kind == PieceKind::Whitespace && (j == 3 || breaks(&pieces[j - 3]) > 0));
        if !starts_line {
            break;
        }
        comments.push(c.text(o.text));
        j -= 2;
    }
    let mut lines = Vec::new();
    for comment in comments.into_iter().rev() {
        if let Some(line) = comment.strip_prefix("//") {
            let line = line.trim_start_matches('/');
            lines.push(line.strip_prefix(' ').unwrap_or(line).trim_end().to_string());
        } else {
            let inner = comment.trim_start_matches("/*").trim_start_matches('*');
            let inner = inner.strip_suffix("*/").unwrap_or(inner);
            for line in inner.lines() {
                let line = line.trim();
                let line = line.strip_prefix('*').map_or(line, |l| l.strip_prefix(' ').unwrap_or(l));
                lines.push(line.trim_end().to_string());
            }
        }
    }
    while lines.first().is_some_and(String::is_empty) {
        lines.remove(0);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Where a definition is: each place's name and whole definition, as byte ranges in `module`'s text
/// (the document's when `module` is `None`).
#[derive(Clone, Debug)]
pub struct Definitions {
    pub module: Option<Module>,
    pub places: Vec<((usize, usize), (usize, usize))>,
}

/// The definitions of `target`; `None` when it has none (a built-in, a module that is not found).
pub fn definition(o: &Outline<'_>, target: &Target<'_>, module: &dyn Fn(&ImportOutline) -> Option<Module>) -> Option<Definitions> {
    let functions = |o: &Outline<'_>, name: &str, top_level_only: bool| -> Vec<((usize, usize), (usize, usize))> {
        o.functions
            .iter()
            .filter(|f| f.name == name && (f.top_level || !top_level_only))
            .filter_map(|f| f.name_span.map(|span| (span, (f.start, f.end.unwrap_or(f.body_end)))))
            .collect()
    };
    let (module, places) = match *target {
        Target::Builtin(_) | Target::BuiltInProperty(_) => return None,
        Target::Function(name) => (None, functions(o, name, false)),
        Target::ModuleFunction { alias, name } => {
            let import = o.aliases().find(|i| i.alias.as_deref() == Some(alias))?;
            let m = module(import)?;
            let places = functions(&Outline::new(&m.text), name, true);
            (Some(m), places)
        }
        Target::Alias(i) => {
            let import = &o.imports[i];
            (None, import.alias_span.map(|span| (span, (import.start, import.end))).into_iter().collect())
        }
        // the module's file itself
        Target::Import(i) => (Some(module(&o.imports[i])?), vec![((0, 0), (0, 0))]),
        Target::Variable(b) => {
            let t = o.toks[b];
            (None, vec![((t.start, t.end), (t.start, t.end))])
        }
    };
    (!places.is_empty()).then_some(Definitions { module, places })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text at the `|` without it, and the offset of the `|`.
    fn marked(text: &str) -> (String, usize) {
        (text.replacen('|', "", 1), text.find('|').unwrap())
    }

    fn module_of(source: &'static str) -> impl Fn(&ImportOutline) -> Option<Module> {
        move |import: &ImportOutline| {
            Some(Module { uri: format!("file:///lib/{}.tee", import.module_id), path: format!("/lib/{}.tee", import.module_id), text: source.to_string() })
        }
    }

    /// The text of the definition at the `|` (the name's), or `None`.
    fn defined(text: &str) -> Option<String> {
        let (text, at) = marked(text);
        let o = Outline::new(&text);
        let (_, target) = target(&o, at)?;
        let d = definition(&o, &target, &module_of("function inc(a, b) do\nend\n"))?;
        let ((start, end), _) = d.places[0];
        let in_text = d.module.as_ref().map_or(text.as_str(), |m| m.text.as_str());
        let line = LineIndex::new(in_text).position(start).0;
        Some(format!("{}{}@{line}", d.module.as_ref().map_or(String::new(), |m| format!("{}:", m.path)), &in_text[start..end]))
    }

    fn shown(text: &str, korean: bool) -> Option<String> {
        let (text, at) = marked(text);
        let o = Outline::new(&text);
        let (_, target) = target(&o, at)?;
        Some(hover(&o, &target, korean, &module_of("// Adds.\nfunction inc(a, b) do\nend\n"))?.render(false))
    }

    /// flatcode's own cases (its `language/symbols.rs`): the same answers here.
    #[test]
    fn flatcodes_definitions() {
        let text = "x = 0\nfunction f(x) do\n if true then y = x end\n PRINT(x, ::x, y, f(";
        let at = text.find("PRINT(").unwrap() + 6;
        let with_mark = |at: usize| format!("{}|{}", &text[..at], &text[at..]);
        assert_eq!(defined(&with_mark(at)).as_deref(), Some("x@1"));
        assert_eq!(defined(&with_mark(at + 5)).as_deref(), Some("x@0"));
        assert_eq!(defined(&with_mark(at + 8)).as_deref(), Some("y@2"));
        assert_eq!(defined(&with_mark(at + 11)).as_deref(), Some("f@1"));
        assert_eq!(shown(&with_mark(at + 11), false).as_deref(), Some("f(x)"));
        assert_eq!(shown(&with_mark(at), false).as_deref(), Some("Parameter x · line 2"));
        assert_eq!(shown(&with_mark(at), true).as_deref(), Some("매개변수 x · 2행"));
        // the locals of a function and of a setup do not leak; a monitor sees the result variable
        let text = "function f(item) do item = 1 end\nmulti r do item = 2 monitor 1 PRINT(r) end\nPRINT(item)";
        let last = text.rfind("item").unwrap();
        assert_eq!(defined(&format!("{}|{}", &text[..last], &text[last..])), None);
        let r = text.find("(r)").unwrap() + 1;
        assert_eq!(defined(&format!("{}|{}", &text[..r], &text[r..])).as_deref(), Some("r@1"));
        // an imported function: in its module, never the document's function of that name
        assert_eq!(defined("import util.2 as m\nfunction inc(x) do end\nm::i|nc(").as_deref(), Some("/lib/util.tee:inc@0"));
        assert_eq!(defined("import util.2 as m\nfunction inc(x) do end\n|m::inc(").as_deref(), Some("m@0"));
        assert_eq!(shown("import util.2 as m\n|m::inc(", false).as_deref(), Some("import util.2 as m\n/lib/util.tee"));
        assert_eq!(shown("import util.2 as m\nm::inc|(", false).as_deref(), Some("m::inc(a, b)\nAdds."));
    }

    #[test]
    fn scopes_of_the_runtime() {
        // a setup reads the function's locals; a monitor does not; neither reads the globals
        let text = "g = 1\nfunction f(p) do\n  a = p\n  multi r do\n    PRINT(a, p, g)\n  monitor 9\n    PRINT(a, r)\n  end\nend\n";
        let at = |needle: &str, nth: usize| text.match_indices(needle).nth(nth).unwrap().0;
        let mark = |at: usize| format!("{}|{}", &text[..at], &text[at..]);
        assert_eq!(defined(&mark(at("a,", 0))).as_deref(), Some("a@2"));
        assert_eq!(defined(&mark(at("p,", 0))).as_deref(), Some("p@1"));
        assert_eq!(defined(&mark(at("g)", 0))), None);
        assert_eq!(defined(&mark(at("a,", 1))), None);
        assert_eq!(defined(&mark(at("r)", 0))).as_deref(), Some("r@3"));
        // a function's name it does not bind is its caller's: not known
        assert_eq!(defined("function g() do\n  return |y\nend\nfunction f() do\n  y = 1\nend"), None);
        // a binding after the use, in the same scope; `::` anywhere; a loop's; an otherwise's
        assert_eq!(defined("loop i in [1, 2] do\n  PRINT(|x)\n  x = i\nend").as_deref(), Some("x@2"));
        assert_eq!(defined("function f() do\n  ::t = 1\nend\nPRINT(|t)").as_deref(), Some("t@1"));
        assert_eq!(defined("loop k, v in o do\n  PRINT(|v)\nend").as_deref(), Some("v@0"));
        assert_eq!(defined("x = f() otherwise err do\n  PRINT(|err)\nend").as_deref(), Some("err@0"));
        assert_eq!(shown("x = f() otherwise err do\n  PRINT(|err)\nend", false).as_deref(), Some("Global variable err · line 1"));
        assert_eq!(shown("function f() do\n  y = 1\n  return |y\nend", true).as_deref(), Some("지역 변수 y · 2행"));
    }

    #[test]
    fn what_has_no_definition_or_hover() {
        for text in ["|PRINT(1)", "x = a.|b", "// |x", "x = \"|y\"", "|if x then end", "thread |k: f()", "x = |nope(1)", "PRINT(|zz)"] {
            let (source, at) = marked(text);
            let o = Outline::new(&source);
            let found = target(&o, at).and_then(|(_, t)| definition(&o, &t, &module_of("")));
            assert!(found.is_none(), "{text}");
        }
        // the point at a name's end is the name's
        assert_eq!(defined("x = 1\nPRINT(x|)").as_deref(), Some("x@0"));
    }

    /// A built-in: its parameters (their descriptions in a column), what it returns, when it
    /// fails, an example — not what it is for.
    #[test]
    fn a_built_ins_hover_is_its_short_reference() {
        let want = [
            "SUBSTRING(s, start, [length])",
            "  s       a string",
            "  start   position of the first character, from 1",
            "  length  number of characters; omitted: to the end",
            "Returns: a string, shorter past the end",
            "Fails: s not a string; start not an integer ≥ 1; length not an integer ≥ 0",
            "Example: SUBSTRING(\"ProperTee\", 1, 6) → \"Proper\"",
        ];
        assert_eq!(shown("SUB|STRING(s, 1)", false), Some(want.join("\n")));
        let want = [
            "SUBSTRING(s, start, [length])",
            "  s       문자열",
            "  start   첫 글자의 위치, 1부터",
            "  length  글자 수, 생략하면 끝까지",
            "반환: 문자열, 끝을 넘으면 그만큼 짧음",
            "실패: s가 문자열이 아님, start가 1 이상의 정수가 아님, length가 0 이상의 정수가 아님",
            "예: SUBSTRING(\"ProperTee\", 1, 6) → \"Proper\"",
        ];
        assert_eq!(shown("SUB|STRING(s, 1)", true), Some(want.join("\n")));
        // a function with no parameters; an example that shows a use (a Korean note where it is in
        // words)
        assert_eq!(shown("DA|TE()", false).as_deref(), Some("DATE()\nReturns: today, \"YYYY-MM-DD\"\nFails: never\nExample: DATE()  // \"2026-12-19\""));
        assert!(shown("SLE|EP(1)", true).unwrap().ends_with("예: SLEEP(500)  // 0.5초"));
        // Markdown: the signature as code, the parameters a list, the labels in bold, the example's
        // code as code
        let (text, at) = marked("x = TR|IM(s)");
        let o = Outline::new(&text);
        let (_, t) = target(&o, at).unwrap();
        let md = hover(&o, &t, false, &module_of("")).unwrap().render(true);
        assert_eq!(
            md,
            "```propertee\nTRIM(s)\n```\n\n- `s` — a string\n\n**Returns:** s without the ASCII whitespace at its ends  \n**Fails:** s not a string  \n**Example:** `TRIM(\"  hi\\n\")` → `\"hi\"`"
        );
    }

    #[test]
    fn hovers() {
        // a doc comment: the comment lines just above, not a trailing one nor one past a blank line
        let text = "x = 1 // not this\n// Doubles n.\n//   (twice)\nfunction twice(n) do\n  return n * 2\nend\nPRINT(tw|ice(2))";
        assert_eq!(shown(text, false).as_deref(), Some("twice(n)\nDoubles n.\n  (twice)"));
        assert_eq!(shown("/* not this */\n\nfunction f() do\nend\nf|()", false).as_deref(), Some("f()"));
        assert_eq!(shown("/**\n * Block.\n * Two.\n */\nfunction f() do\nend\nf|()", false).as_deref(), Some("f()\nBlock.\nTwo."));
        assert_eq!(shown("PRINT(_AR|GS)", false).unwrap().lines().next(), Some("_ARGS"));
        // Markdown: the code in a block, the text escaped, a doc comment's lines kept
        let (text, at) = marked("// a *b*\n// c_d\nfunction f() do\nend\nf|()");
        let o = Outline::new(&text);
        let (_, t) = target(&o, at).unwrap();
        let h = hover(&o, &t, false, &module_of("")).unwrap();
        assert_eq!(h.render(true), "```propertee\nf()\n```\n\na \\*b\\*  \nc\\_d");
        assert_eq!(escape_markdown("1. - x <y> # [z](w)"), "1\\. - x \\<y\\> \\# \\[z\\](w)");
        assert_eq!(escape_markdown("- a"), "\\- a");
    }
}
