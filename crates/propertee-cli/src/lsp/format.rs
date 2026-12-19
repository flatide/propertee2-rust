//! `textDocument/formatting`: the document laid out again by changing only the whitespace between
//! its tokens, never a token, a comment or a `;`. The layout is flatcode's (its Format, a port of
//! `language/format.rs`): an editor gets from the server what flatcode gives without one.
//!
//! - Lines are neither joined nor split; a line break can matter (a `return`'s value starts on its
//!   line). At most one blank line in a row, none at the start; the document ends with one line
//!   break when it ended with any. Lines end where their last token does.
//! - A line is indented one step for each block open around it (`then`, `do`, `else` and `monitor`
//!   open one; `end`, `else`, `elseif` and `monitor` close it) and each bracket open around it, and
//!   one step more when the line before ends with an operator or a word the line goes on from
//!   (`=`, `and`, `in`, …). `end`, `else`, `elseif`, `monitor` and a closing bracket at the start of
//!   a line go back to the indentation of the line that opened them.
//! - Within a line: one space between tokens; none after an opening bracket, `.`, `..`, `$`, `::`
//!   or a unary `-`, none before a closing bracket, `,`, `:`, `.` or `..`, none between a name and
//!   its `(` or `::`. A comment after code keeps its column when it can.
//!
//! A document the lexer stops in (a string or a block comment left open, a character no token
//! starts with) is not formatted.

use super::text::line_breaks;
use propertee_core::parser::{pieces, PieceKind};

/// LSP's `FormattingOptions`, the parts that count here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Columns per indentation step.
    pub tab_size: usize,
    /// Indent with spaces; else with a tab per step.
    pub insert_spaces: bool,
    /// End a document that has code with a line break.
    pub insert_final_newline: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { tab_size: 4, insert_spaces: true, insert_final_newline: false }
    }
}

/// Why a document is not formatted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The lexer stops at this byte: a string or a block comment left open, a character no token
    /// starts with.
    Lex { at: usize },
    /// The layout would change the tokens (a fault of the formatter's).
    Changed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Whitespace,
    Semicolon,
    LineComment,
    BlockComment,
    Keyword,
    Identifier,
    Integer,
    String,
    Symbol,
    Invalid,
}

/// A piece of the source, a `;` apart from the whitespace around it.
#[derive(Clone, Copy, Debug)]
struct Bit {
    kind: Kind,
    start: usize,
    end: usize,
}

impl Bit {
    fn text(self, source: &str) -> &str {
        &source[self.start..self.end]
    }
}

/// The pieces of `source`, each `;` one of its own: the runtime skips it as whitespace, the layout
/// keeps it.
fn bits(source: &str) -> Vec<Bit> {
    let mut out = Vec::new();
    for p in pieces(source) {
        let kind = match p.kind {
            PieceKind::Whitespace => {
                let mut start = p.start;
                for (i, _) in source[p.start..p.end].match_indices(';') {
                    let at = p.start + i;
                    if start < at {
                        out.push(Bit { kind: Kind::Whitespace, start, end: at });
                    }
                    out.push(Bit { kind: Kind::Semicolon, start: at, end: at + 1 });
                    start = at + 1;
                }
                if start < p.end {
                    out.push(Bit { kind: Kind::Whitespace, start, end: p.end });
                }
                continue;
            }
            PieceKind::LineComment => Kind::LineComment,
            PieceKind::BlockComment => Kind::BlockComment,
            PieceKind::Keyword => Kind::Keyword,
            PieceKind::Identifier => Kind::Identifier,
            PieceKind::Integer => Kind::Integer,
            PieceKind::String => Kind::String,
            PieceKind::Symbol => Kind::Symbol,
            _ => Kind::Invalid,
        };
        out.push(Bit { kind, start: p.start, end: p.end });
    }
    out
}

fn is_code(bit: &Bit) -> bool {
    !matches!(bit.kind, Kind::Whitespace | Kind::Semicolon | Kind::LineComment | Kind::BlockComment)
}

/// Each line of `source` to `visit`, with the line breaks before it and its pieces but whitespace.
/// Only whitespace breaks lines: a line break in a string or a block comment is the token's.
fn visit_lines(source: &str, bits: &[Bit], mut visit: impl FnMut(usize, &[Bit])) -> Result<(), Refusal> {
    let mut line = Vec::new();
    let mut preceding_breaks = 0;
    for &bit in bits {
        match bit.kind {
            Kind::Invalid => return Err(Refusal::Lex { at: bit.start }),
            Kind::Whitespace => {
                let n = line_breaks(bit.text(source));
                if n > 0 {
                    visit(preceding_breaks, &line);
                    line.clear();
                    preceding_breaks = n;
                }
            }
            _ => line.push(bit),
        }
    }
    visit(preceding_breaks, &line);
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    Block,
    Bracket,
}

/// The last token of a line the next line goes on from.
fn continues(text: &str) -> bool {
    matches!(text, "=" | "+" | "-" | "*" | "/" | "%")
        || matches!(text, ">" | "<" | "==" | "!=" | ">=" | "<=")
        || matches!(text, "." | ".." | "::" | "$" | ":")
        || matches!(text, "and" | "or" | "not" | "in" | "if" | "elseif" | "limit" | "otherwise")
}

/// The open blocks and brackets, each with the indentation of the line that opened it.
struct Layout {
    frames: Vec<(Frame, usize)>,
    previous_code: Option<Bit>,
    step: usize,
}

impl Layout {
    fn closing_frame(&self, token: &str) -> Option<usize> {
        match token {
            "end" | "else" | "elseif" | "monitor" => self.frames.iter().rposition(|(kind, _)| *kind == Frame::Block),
            ")" | "]" | "}" => self.frames.len().checked_sub(1).filter(|&i| self.frames[i].0 == Frame::Bracket),
            _ => None,
        }
    }

    fn base(&self) -> usize {
        self.frames.last().map_or(0, |&(_, width)| width + self.step)
    }

    fn next(&self, source: &str) -> usize {
        if self.previous_code.is_some_and(|p| continues(p.text(source))) {
            self.base() + self.step
        } else {
            self.base()
        }
    }

    /// The indentation of a line with these pieces; the blocks and brackets it opens and closes.
    fn line(&mut self, source: &str, tokens: &[Bit]) -> usize {
        let mut code = tokens.iter().filter(|b| is_code(b)).peekable();
        let Some(first) = code.peek() else {
            return self.base();
        };
        let matching = self.closing_frame(first.text(source)).map(|i| self.frames[i].1);
        // constructs opened on one line share its indentation
        let structural = matching.unwrap_or_else(|| self.base());
        let width = matching.unwrap_or_else(|| self.next(source));
        for &bit in code {
            let token = bit.text(source);
            if let Some(i) = self.closing_frame(token) {
                self.frames.truncate(i);
            }
            match token {
                "then" | "do" | "else" | "monitor" => self.frames.push((Frame::Block, structural)),
                "(" | "[" | "{" => self.frames.push((Frame::Bracket, width)),
                _ => {}
            }
            self.previous_code = Some(bit);
        }
        width
    }
}

fn ends_operand(bit: Bit, source: &str) -> bool {
    matches!(bit.kind, Kind::Identifier | Kind::Integer | Kind::String) || matches!(bit.text(source), ")" | "]" | "}" | "true" | "false" | "null")
}

fn needs_space(source: &str, previous: Bit, current: Bit, after_unary: bool) -> bool {
    let left = previous.text(source);
    let right = current.text(source);
    if previous.kind == Kind::BlockComment || current.kind == Kind::BlockComment {
        return true;
    }
    if current.kind == Kind::Semicolon {
        return false;
    }
    if previous.kind == Kind::Semicolon
        || (left == "," && matches!(right, ":" | "." | ".."))
        // two tokens that would read as one: `. .` is not `..`, `: ::` is not `:::`
        || (left.ends_with('.') && right.starts_with('.'))
        || (left.ends_with(':') && right.starts_with(':'))
        || (left == "thread" && right == ":")
    {
        return true;
    }
    !(after_unary
        || matches!(left, "(" | "[" | "{" | "." | ".." | "$" | "::")
        || matches!(right, ")" | "]" | "}" | "," | ":" | "." | "..")
        || (previous.kind == Kind::Identifier && matches!(right, "(" | "::")))
}

/// The characters of the last line of `text`.
fn column(text: &str) -> usize {
    text.rsplit(['\r', '\n']).next().unwrap_or_default().chars().count()
}

/// The spaces before a comment after code: to its column in the source when that is two or more
/// past the code, else as many as it had (two at least).
fn comment_padding(source: &str, out: &str, previous: Bit, comment: Bit) -> usize {
    let alignment = column(&source[..comment.start]).saturating_sub(column(out));
    if alignment >= 2 {
        alignment
    } else {
        (comment.start - previous.end).max(2)
    }
}

/// A piece's text as the layout writes it: a line comment without the whitespace it ends with.
fn token_text(bit: Bit, source: &str) -> &str {
    let text = bit.text(source);
    if bit.kind == Kind::LineComment {
        text.trim_end()
    } else {
        text
    }
}

/// What a layout must keep: every piece but whitespace, as written.
fn signature<'s>(source: &'s str, bits: &[Bit]) -> Vec<(Kind, &'s str)> {
    bits.iter().filter(|b| b.kind != Kind::Whitespace).map(|&b| (b.kind, token_text(b, source))).collect()
}

/// The source's line break: its first one, `\n` when it has none.
fn line_ending(source: &str) -> &str {
    source.find(['\r', '\n']).map_or("\n", |i| if source[i..].starts_with("\r\n") { "\r\n" } else { &source[i..i + 1] })
}

fn indent(out: &mut String, width: usize, options: &Options, step: usize) {
    if options.insert_spaces {
        out.push_str(&" ".repeat(width));
    } else {
        out.push_str(&"\t".repeat(width / step));
        out.push_str(&" ".repeat(width % step));
    }
}

/// `source` laid out; `Err` when it is not formatted.
pub fn format(source: &str, options: Options) -> Result<String, Refusal> {
    let step = options.tab_size.max(1);
    let bits = bits(source);
    let newline = line_ending(source);
    let mut out = String::with_capacity(source.len());
    let mut layout = Layout { frames: Vec::new(), previous_code: None, step };
    let mut unclosed_comment = None;
    visit_lines(source, &bits, |breaks, tokens| {
        if !out.is_empty() && breaks > 0 {
            out.push_str(newline);
            if breaks > 1 && !tokens.is_empty() {
                out.push_str(newline);
            }
        }
        if tokens.is_empty() {
            return;
        }
        let mut previous_code = layout.previous_code;
        let width = layout.line(source, tokens);
        indent(&mut out, width, &options, step);
        let mut previous: Option<Bit> = None;
        let mut unary = false;
        for &bit in tokens {
            // `/*` with no `*/`: the lexer reads `/` and `*`
            if bit.kind == Kind::Symbol && source[bit.start..].starts_with("/*") {
                unclosed_comment.get_or_insert(bit.start);
            }
            if let Some(prev) = previous {
                if bit.kind == Kind::LineComment {
                    out.push_str(&" ".repeat(comment_padding(source, &out, prev, bit)));
                } else if needs_space(source, prev, bit, unary) {
                    out.push(' ');
                }
            }
            let text = token_text(bit, source);
            out.push_str(text);
            unary = text == "-" && !previous_code.is_some_and(|p| ends_operand(p, source));
            if is_code(&bit) {
                previous_code = Some(bit);
            }
            previous = Some(bit);
        }
    })?;
    if let Some(at) = unclosed_comment {
        return Err(Refusal::Lex { at });
    }
    if options.insert_final_newline && !out.is_empty() && !out.ends_with(['\r', '\n']) {
        out.push_str(newline);
    }
    if signature(source, &bits) != signature(&out, &self::bits(&out)) {
        return Err(Refusal::Changed);
    }
    Ok(out)
}

/// The edits that make `source` its layout `formatted` (the same pieces but whitespace): where the
/// whitespace between two pieces differs, the part that differs, as `(start, end, new text)` in
/// `source`, in order. No edit starts or ends between the `\r` and the `\n` of a line break.
pub fn edits(source: &str, formatted: &str) -> Vec<(usize, usize, String)> {
    let kept = |text: &str| -> Vec<Bit> { bits(text).into_iter().filter(|b| b.kind != Kind::Whitespace).collect() };
    let (from, to) = (kept(source), kept(formatted));
    if from.len() != to.len() {
        return vec![(0, source.len(), formatted.to_string())];
    }
    let mut out = Vec::new();
    let mut gap = |a: usize, a_end: usize, b: usize, b_end: usize| {
        let (old, new) = (&source[a..a_end], &formatted[b..b_end]);
        if old == new {
            return;
        }
        let splits_line_break = |at: usize| at > 0 && old.as_bytes()[at - 1] == b'\r' && old.as_bytes().get(at) == Some(&b'\n');
        let mut prefix = common_prefix(old.chars(), new.chars());
        if splits_line_break(prefix) {
            prefix -= 1;
        }
        let mut suffix = common_prefix(old[prefix..].chars().rev(), new[prefix..].chars().rev());
        if splits_line_break(old.len() - suffix) {
            suffix -= 1;
        }
        out.push((a + prefix, a_end - suffix, new[prefix..new.len() - suffix].to_string()));
    };
    let (mut a, mut b) = (0, 0);
    for (x, y) in from.iter().zip(&to) {
        gap(a, x.start, b, y.start);
        a = x.start + token_text(*x, source).len();
        b = y.start + token_text(*y, formatted).len();
    }
    gap(a, source.len(), b, formatted.len());
    out
}

/// The bytes of the characters two sequences start with alike.
fn common_prefix(a: impl Iterator<Item = char>, b: impl Iterator<Item = char>) -> usize {
    a.zip(b).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laid_out(source: &str) -> Result<String, Refusal> {
        format(source, Options::default())
    }

    /// The edits applied to `source`.
    fn applied(source: &str, edits: &[(usize, usize, String)]) -> String {
        let mut out = source.to_string();
        for (start, end, text) in edits.iter().rev() {
            out.replace_range(*start..*end, text);
        }
        out
    }

    /// flatcode's own cases (its `src/tests.rs`): the same layout here.
    #[test]
    fn flatcodes_layout() {
        let cases = [
            ("if true then\r\nPRINT(\"가  나\",2)\r\nend", "if true then\r\n    PRINT(\"가  나\", 2)\r\nend"),
            (
                "x=\n MAP(\n a,- n\n)\nliteral= \"한\r\n   \\\"끝\"\n/* raw\n  z */\nz=1        // hi\t\n",
                "x =\n    MAP(\n        a, -n\n    )\nliteral = \"한\r\n   \\\"끝\"\n/* raw\n  z */\nz = 1      // hi\n",
            ),
            (
                "  multi do\r\n  a=[\r\n - 1,[2..4]\r\n  ]\r\n monitor 10\r\n  ::x=f ( a.$k )\r\nend\r\n",
                "multi do\r\n    a = [\r\n        -1, [2..4]\r\n    ]\r\nmonitor 10\r\n    ::x = f(a.$k)\r\nend\r\n",
            ),
            (
                "onerror error do\nPRINT(error.message)\nend\nfunction on() do\nonstop stop do\nreturn stop.message\nend\nend\non ()",
                "onerror error do\n    PRINT(error.message)\nend\nfunction on() do\n    onstop stop do\n        return stop.message\n    end\nend\non()",
            ),
            ("[1,2,[3]]\r\n", "[1, 2, [3]]\r\n"),
            ("PROGRESS(1+2)\nx=42\nreturn x", "PROGRESS(1 + 2)\nx = 42\nreturn x"),
        ];
        for (source, want) in cases {
            assert_eq!(laid_out(source).as_deref(), Ok(want), "{source:?}");
            // a layout is its own layout
            assert_eq!(laid_out(want).as_deref(), Ok(want), "{want:?}");
        }
    }

    #[test]
    fn blocks_brackets_and_spaces() {
        let source = "\n\n// top\nfunction f(a,b) do\nif a>b then\nreturn a\nelseif a==b then\nreturn {\"k\":[1,2]}\nelse\nloop i in [1..3] do\nPRINT(i,-a,a-1,not a)\nend\nend\nend\n\n\n\nmulti r limit 2 do\nthread k: f(1,2)\nthread : f(3, 4)\nthread $(\"x\"):f(5,6)\nend\ny = x.1.2 + 1.5;z=::y\n\n\n";
        let want = "// top\nfunction f(a, b) do\n    if a > b then\n        return a\n    elseif a == b then\n        return {\"k\": [1, 2]}\n    else\n        loop i in [1..3] do\n            PRINT(i, -a, a - 1, not a)\n        end\n    end\nend\n\nmulti r limit 2 do\n    thread k: f(1, 2)\n    thread : f(3, 4)\n    thread $(\"x\"): f(5, 6)\nend\ny = x.1.2 + 1.5; z = ::y\n";
        assert_eq!(laid_out(source).as_deref(), Ok(want));
        // the same with tabs, and a final line break asked for
        let tabs = Options { tab_size: 4, insert_spaces: false, insert_final_newline: true };
        assert_eq!(format("if a then\nb = 1\nend", tabs).as_deref(), Ok("if a then\n\tb = 1\nend\n"));
        assert_eq!(format("", tabs).as_deref(), Ok(""));
        let two = Options { tab_size: 2, ..Options::default() };
        assert_eq!(format("if a then\nb = 1\nend", two).as_deref(), Ok("if a then\n  b = 1\nend"));
    }

    /// Semicolons stay, as flatcode keeps them; a line of its own keeps its `;`.
    #[test]
    fn semicolons_stay() {
        assert_eq!(laid_out("x=1 ;y=2;;\n;\nz=3").as_deref(), Ok("x = 1; y = 2;;\n;\nz = 3"));
    }

    #[test]
    fn what_is_not_formatted() {
        assert_eq!(laid_out("PRINT(\"unfinished"), Err(Refusal::Lex { at: 6 }));
        assert_eq!(laid_out("x=1\r\n  /* still editing"), Err(Refusal::Lex { at: 7 }));
        assert_eq!(laid_out("x = 1 @ 2"), Err(Refusal::Lex { at: 6 }));
        // a document that does not parse but lexes is laid out
        assert_eq!(laid_out("if x then\ny=(").as_deref(), Ok("if x then\n    y = ("));
    }

    #[test]
    fn edits_touch_only_whitespace_that_changes() {
        let source = "x=1\r\nif x then\r\n  PRINT(x)   // c  \r\nend\r\n\r\n\r\n";
        let formatted = laid_out(source).unwrap();
        assert_eq!(formatted, "x = 1\r\nif x then\r\n    PRINT(x)   // c\r\nend\r\n");
        let edits = edits(source, &formatted);
        assert_eq!(
            edits,
            vec![
                (1, 1, " ".to_string()),
                (2, 2, " ".to_string()),
                (18, 18, "  ".to_string()),
                (33, 35, String::new()),
                (42, 46, String::new()),
            ]
        );
        assert_eq!(applied(source, &edits), formatted);
        assert_eq!(super::edits(&formatted, &formatted), vec![]);
        // a document of whitespace only: emptied
        assert_eq!(laid_out(" \n\n").as_deref(), Ok(""));
        assert_eq!(super::edits(" \n\n", ""), vec![(0, 3, String::new())]);
    }

    /// A `\r\n` the layout makes `\r` or `\n` (the document's first line break is) is replaced
    /// whole: no edit ends between its two characters.
    #[test]
    fn edits_keep_crlf_whole() {
        for (source, want) in [("a\rb\r\nc", "a\rb\rc"), ("a\nb\r\nc", "a\nb\nc"), ("a\r\nb\r\n\r\n\r\nc", "a\r\nb\r\n\r\nc")] {
            let formatted = laid_out(source).unwrap();
            assert_eq!(formatted, want);
            let edits = edits(source, &formatted);
            for &(start, end, _) in &edits {
                for at in [start, end] {
                    assert!(!(source[..at].ends_with('\r') && source[at..].starts_with('\n')), "{source:?} {edits:?}");
                }
            }
            assert_eq!(applied(source, &edits), formatted, "{source:?}");
        }
    }
}
