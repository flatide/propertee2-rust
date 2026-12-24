//! `propertee2 --lsp`, this build's own language server (the Java CLI has none, so these tests skip
//! themselves against the reference): the protocol's life cycle, diagnostics as documents change,
//! imports, semantic tokens, completion, signature help, hover, go to definition and formatting,
//! over the built binary's stdio.

mod common;
use common::*;
use propertee_core::builtin::docs;
use propertee_core::value::{format, json, Value};
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// How long the client waits for a message.
const TIMEOUT: Duration = Duration::from_secs(20);

/// A client driving `propertee2 --lsp` over pipes.
struct Lsp {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Option<String>>,
    next_id: i64,
    /// Messages received while waiting for another.
    queue: VecDeque<Value>,
}

impl Lsp {
    /// The server in an environment with no locale: the client's says what language it answers in.
    fn start(cwd: &Path, options: &[&str]) -> Lsp {
        Lsp::start_with(cwd, options, &[])
    }

    fn start_with(cwd: &Path, options: &[&str], env: &[(&str, &str)]) -> Lsp {
        let mut cmd = command();
        cmd.arg("--lsp").args(options).current_dir(cwd);
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            cmd.env_remove(key);
        }
        cmd.envs(env.iter().copied());
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().expect("spawn the command under test");
        let stdin = child.stdin.take();
        let mut out = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || loop {
            let frame = read_frame(&mut out);
            let end = frame.is_none();
            if tx.send(frame).is_err() || end {
                return;
            }
        });
        Lsp { child, stdin, rx, next_id: 0, queue: VecDeque::new() }
    }

    fn send(&mut self, body: &str) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        stdin.write_all(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        match self.rx.recv_timeout(TIMEOUT) {
            Ok(Some(body)) => json::parse(&body).expect("a JSON body"),
            Ok(None) => panic!("the server closed its output"),
            Err(e) => panic!("no message within {TIMEOUT:?}: {e}"),
        }
    }

    /// Send a request and wait for its response (the whole message).
    fn request(&mut self, method: &str, params: &str) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#));
        loop {
            let m = self.recv();
            if matches!(get(&m, "id"), Value::Int(i) if i == id) {
                return m;
            }
            self.queue.push_back(m);
        }
    }

    /// A request's result.
    fn result(&mut self, method: &str, params: &str) -> Value {
        let response = self.request(method, params);
        assert!(matches!(get(&response, "error"), Value::Null), "{method}: {}", text(&response));
        get(&response, "result")
    }

    fn notify(&mut self, method: &str, params: &str) {
        self.send(&format!(r#"{{"jsonrpc":"2.0","method":"{method}","params":{params}}}"#));
    }

    /// The params of the next notification of `method`.
    fn notification(&mut self, method: &str) -> Value {
        let is = |m: &Value| matches!(&get(m, "method"), Value::Str(s) if s.as_str() == method);
        if let Some(i) = self.queue.iter().position(is) {
            return get(&self.queue.remove(i).unwrap(), "params");
        }
        loop {
            let m = self.recv();
            if is(&m) {
                return get(&m, "params");
            }
            self.queue.push_back(m);
        }
    }

    fn initialize(&mut self, params: &str) -> Value {
        let result = self.result("initialize", params);
        self.notify("initialized", "{}");
        result
    }

    fn open(&mut self, uri: &str, version: i64, content: &str) -> Value {
        let content = quote(content);
        self.notify(
            "textDocument/didOpen",
            &format!(r#"{{"textDocument":{{"uri":"{uri}","languageId":"propertee","version":{version},"text":{content}}}}}"#),
        );
        self.diagnostics()
    }

    fn change(&mut self, uri: &str, version: i64, content: &str) -> Value {
        let content = quote(content);
        self.notify(
            "textDocument/didChange",
            &format!(r#"{{"textDocument":{{"uri":"{uri}","version":{version}}},"contentChanges":[{{"text":{content}}}]}}"#),
        );
        self.diagnostics()
    }

    fn diagnostics(&mut self) -> Value {
        self.notification("textDocument/publishDiagnostics")
    }

    /// `shutdown`, `exit`; the exit code.
    fn finish(mut self) -> i32 {
        assert_eq!(text(&self.result("shutdown", "null")), "null");
        self.notify("exit", "null");
        self.wait()
    }

    fn wait(&mut self) -> i32 {
        wait(&mut self.child, TIMEOUT)
    }
}

impl Drop for Lsp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn get(v: &Value, key: &str) -> Value {
    match v {
        Value::Object(o) => o.get(key).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// Element `i` of an array value.
fn item(v: &Value, i: usize) -> Value {
    match v {
        Value::Array(items) => items.to_vec().unwrap()[i].clone(),
        _ => Value::Null,
    }
}

fn text(v: &Value) -> String {
    format::json(v).unwrap()
}

fn quote(s: &str) -> String {
    text(&Value::string(s))
}

fn position(line: u32, character: u32) -> String {
    format!(r#"{{"line":{line},"character":{character}}}"#)
}

fn at(uri: &str, line: u32, character: u32) -> String {
    format!(r#"{{"textDocument":{{"uri":"{uri}"}},"position":{}}}"#, position(line, character))
}

/// A diagnostic as the server writes it.
fn diagnostic(range: (u32, u32, u32, u32), severity: i32, message: &str) -> String {
    let (l1, c1, l2, c2) = range;
    format!(
        r#"{{"range":{{"start":{},"end":{}}},"severity":{severity},"source":"propertee2","message":{}}}"#,
        position(l1, c1),
        position(l2, c2),
        quote(message)
    )
}

fn uri_of(dir: &TempDir, rel: &str) -> String {
    format!("file://{}/{rel}", dir.str())
}

#[test]
fn the_protocol_life_cycle() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-life");
    let mut lsp = Lsp::start(&dir.path, &[]);
    let early = lsp.request("textDocument/completion", "{}");
    assert_eq!(text(&get(&early, "error")), r#"{"code":-32002,"message":"the server is not initialized"}"#);
    let result = lsp.initialize(r#"{"processId":null,"capabilities":{}}"#);
    let want = concat!(
        r#"{"capabilities":{"#,
        r#""textDocumentSync":{"openClose":true,"change":1,"save":{"includeText":false}},"#,
        r#""completionProvider":{"triggerCharacters":[":"]},"#,
        r#""signatureHelpProvider":{"triggerCharacters":["(",","],"retriggerCharacters":[","]},"#,
        r#""hoverProvider":true,"definitionProvider":true,"documentFormattingProvider":true,"#,
        r#""semanticTokensProvider":{"legend":{"tokenTypes":["keyword","string","number","comment","operator","function","parameter","variable","property","namespace"],"#,
        r#""tokenModifiers":["declaration","defaultLibrary","readonly","static"]},"full":true}},"#,
        r#""serverInfo":{"name":"propertee2","version":"VERSION"}}"#,
    );
    assert_eq!(text(&result), want.replace("VERSION", env!("CARGO_PKG_VERSION")));
    let again = lsp.request("initialize", r#"{"capabilities":{}}"#);
    assert_eq!(text(&get(&again, "error")), r#"{"code":-32600,"message":"the server is already initialized"}"#);
    let unknown = lsp.request("textDocument/references", &at("file:///x.tee", 0, 0));
    assert_eq!(text(&unknown), r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32601,"message":"unknown method: textDocument/references"}}"#);
    // a request about a document that is not open
    for method in ["textDocument/completion", "textDocument/hover", "textDocument/definition"] {
        assert_eq!(text(&lsp.result(method, &at("file:///x.tee", 0, 0))), "null", "{method}");
    }
    assert_eq!(text(&lsp.result("textDocument/formatting", r#"{"textDocument":{"uri":"file:///x.tee"},"options":{}}"#)), "null");
    assert_eq!(text(&lsp.result("textDocument/semanticTokens/full", r#"{"textDocument":{"uri":"file:///x.tee"}}"#)), r#"{"data":[]}"#);
    assert_eq!(text(&lsp.result("shutdown", "null")), "null");
    let late = lsp.request("textDocument/completion", "{}");
    assert_eq!(text(&get(&late, "error")), r#"{"code":-32600,"message":"the server is shut down"}"#);
    lsp.notify("exit", "null");
    assert_eq!(lsp.wait(), 0);
}

/// `exit` before `shutdown`, or the end of the input before it: exit code 1 (LSP's rule).
#[test]
fn exit_codes() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-exit");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    lsp.notify("exit", "null");
    assert_eq!(lsp.wait(), 1);
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    lsp.stdin = None;
    assert_eq!(lsp.wait(), 1);
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    lsp.result("shutdown", "null");
    lsp.stdin = None;
    assert_eq!(lsp.wait(), 0);
}

#[test]
fn diagnostics_follow_the_document() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-diagnostics");
    let uri = uri_of(&dir, "main.tee");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    let syntax = "mismatched input ')' expecting {'(', '-', '{', '[', 'not', 'true', 'false', 'null', '::', ID, INTEGER, STRING}";
    assert_eq!(
        text(&lsp.open(&uri, 1, "x = 1\ny = )\n")),
        format!(r#"{{"uri":"{uri}","version":1,"diagnostics":[{}]}}"#, diagnostic((1, 4, 1, 5), 1, syntax))
    );
    assert_eq!(text(&lsp.change(&uri, 2, "x = 1\ny = 2\n")), format!(r#"{{"uri":"{uri}","version":2,"diagnostics":[]}}"#));
    // a load-time refusal, and calls of functions the runtime does not have
    assert_eq!(
        text(&lsp.change(&uri, 3, "PRNT(1)\nloop i in [1] do\nend\nbreak\nx = LENN(\"a\")\n")),
        format!(
            r#"{{"uri":"{uri}","version":3,"diagnostics":[{},{},{}]}}"#,
            diagnostic((0, 0, 0, 4), 2, "unknown function 'PRNT' (did you mean 'PRINT'?)"),
            diagnostic((3, 0, 3, 5), 1, "'break' must be inside a loop"),
            diagnostic((4, 4, 4, 8), 2, "unknown function 'LENN' (did you mean 'LEN'?)"),
        )
    );
    // positions count UTF-16 units: the emoji is two; a string left open is marked to its line's end
    let got = lsp.change(&uri, 4, "s = \"😀\" )\n");
    assert_eq!(text(&get(&get(&item(&get(&got, "diagnostics"), 0), "range"), "start")), r#"{"line":0,"character":9}"#);
    let got = lsp.change(&uri, 5, "x = 1\ns = \"한글\nmore\n");
    assert_eq!(
        text(&get(&got, "diagnostics")),
        format!("[{}]", diagnostic((1, 4, 1, 7), 1, r#"token recognition error at: '"한글\nmore\n'"#))
    );
    // closed: its diagnostics cleared, with no version
    lsp.notify("textDocument/didClose", &format!(r#"{{"textDocument":{{"uri":"{uri}"}}}}"#));
    assert_eq!(text(&lsp.diagnostics()), format!(r#"{{"uri":"{uri}","diagnostics":[]}}"#));
    assert_eq!(lsp.finish(), 0);
}

/// A client's incremental changes are applied too (the server asks for whole documents).
#[test]
fn incremental_changes() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-incremental");
    let uri = uri_of(&dir, "main.tee");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    lsp.open(&uri, 1, "x = \"😀\"\nPRINT(x)\n");
    let range = format!(r#"{{"start":{},"end":{}}}"#, position(1, 0), position(1, 5));
    lsp.notify(
        "textDocument/didChange",
        &format!(r#"{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[{{"range":{range},"text":"PRNT"}}]}}"#),
    );
    assert_eq!(
        text(&get(&lsp.diagnostics(), "diagnostics")),
        format!("[{}]", diagnostic((1, 0, 1, 4), 2, "unknown function 'PRNT' (did you mean 'PRINT'?)"))
    );
    // a range in UTF-16 units: after the emoji's two
    let range = format!(r#"{{"start":{},"end":{}}}"#, position(0, 8), position(0, 8));
    lsp.notify(
        "textDocument/didChange",
        &format!(r#"{{"textDocument":{{"uri":"{uri}","version":3}},"contentChanges":[{{"range":{range},"text":" + 1"}},{{"range":{{"start":{},"end":{}}},"text":"PRINT"}}]}}"#, position(1, 0), position(1, 4)),
    );
    assert_eq!(text(&get(&lsp.diagnostics(), "diagnostics")), "[]");
    let tokens = lsp.result("textDocument/semanticTokens/full", &format!(r#"{{"textDocument":{{"uri":"{uri}"}}}}"#));
    // x = "😀" + 1 / PRINT(x)
    assert_eq!(text(&tokens), r#"{"data":[0,0,1,7,9,0,2,1,4,0,0,2,4,1,0,0,5,1,4,0,0,2,1,2,0,1,0,5,5,2,0,6,1,7,8]}"#);
    assert_eq!(lsp.finish(), 0);
}

#[test]
fn imports_resolve_from_the_documents_directory_or_the_module_root() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-imports");
    dir.write("util/m.tee", "function read(path, n) do\n  return path\nend\nfunction helper() do\nend\n");
    dir.write("lib/util/m.tee", "function other() do\nend\n");
    let uri = uri_of(&dir, "main.tee");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    let source = "import util.m as m\nPRINT(m::read(\"a\", 1))\n";
    assert_eq!(text(&get(&lsp.open(&uri, 1, source), "diagnostics")), "[]");
    // the module's functions after `m::`, with their parameters
    let items = get(&lsp.result("textDocument/completion", &at(&uri, 1, 9)), "items");
    assert_eq!(
        text(&items),
        r#"[{"label":"read","kind":3,"detail":"m::read(path, n)"},{"label":"helper","kind":3,"detail":"m::helper()"}]"#
    );
    let help = lsp.result("textDocument/signatureHelp", &at(&uri, 1, 19));
    assert_eq!(
        text(&help),
        r#"{"signatures":[{"label":"m::read(path, n)","parameters":[{"label":"path"},{"label":"n"}]}],"activeSignature":0,"activeParameter":1}"#
    );
    // a module that is not there: the run's refusal, on the imports
    let missing = lsp.change(&uri, 2, "import util.nope as m\nm::f()\n");
    let message = "Module 'util.nope' was not found";
    assert_eq!(text(&get(&missing, "diagnostics")), format!("[{}]", diagnostic((0, 0, 0, 21), 1, message)));
    // an error in a module: on the import of that module, the position in the message
    dir.write("util/bad.tee", "function read(path do\nend\n");
    let bad = lsp.change(&uri, 3, "import util.m as m\nimport util.bad as b\n");
    let message = format!(
        "Runtime Error at {}/util/bad.tee line 1:20: Invalid module 'util.bad': syntax error at 1:20 - missing ')' at 'do'",
        dir.str()
    );
    assert_eq!(text(&get(&bad, "diagnostics")), format!("[{}]", diagnostic((1, 0, 1, 20), 1, &message)));
    assert_eq!(lsp.finish(), 0);
    // --module-root: the imports resolve there instead
    let mut lsp = Lsp::start(&dir.path, &["--module-root", &dir.file("lib")]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    lsp.open(&uri, 1, "import util.m as m\nm::");
    let items = get(&lsp.result("textDocument/completion", &at(&uri, 1, 3)), "items");
    assert_eq!(text(&items), r#"[{"label":"other","kind":3,"detail":"m::other()"}]"#);
    assert_eq!(lsp.finish(), 0);
    // initializationOptions.moduleRoot, when the command line gives none
    let mut lsp = Lsp::start(&dir.path, &[]);
    let root = quote(&dir.file("lib"));
    lsp.initialize(&format!(r#"{{"capabilities":{{}},"initializationOptions":{{"moduleRoot":{root}}}}}"#));
    lsp.open(&uri, 1, "import util.m as m\nm::");
    let items = get(&lsp.result("textDocument/completion", &at(&uri, 1, 3)), "items");
    assert_eq!(text(&items), r#"[{"label":"other","kind":3,"detail":"m::other()"}]"#);
    assert_eq!(lsp.finish(), 0);
}

/// A module can import others (spec v0.47.0). Its own document's imports resolve from the directory
/// above it that they resolve from in a run, and an error reached through another module goes on the
/// import that leads there.
#[test]
fn a_module_that_imports_others() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-nested-imports");
    dir.write("shop/text.tee", "// Writes it.\nfunction label(name) do\n  return name\nend\n");
    dir.write("shop/invoice.tee", "import shop.text as text\nimport shop.settings as config\nfunction total() do\nend\n");
    dir.write("shop/settings.tee", "function currency() do\nend\n");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    let (main, invoice) = (uri_of(&dir, "main.tee"), uri_of(&dir, "shop/invoice.tee"));
    assert_eq!(text(&get(&lsp.open(&main, 1, "import shop.invoice as i\ni::total()\n"), "diagnostics")), "[]");
    // the module's document: `shop.text` is `shop/text.tee` below the directory of main.tee
    let source = "import shop.text as text\nimport shop.settings as config\nfunction total() do\n  return text::label(config::currency())\nend\n";
    assert_eq!(text(&get(&lsp.open(&invoice, 1, source), "diagnostics")), "[]");
    assert_eq!(hover_text(&mut lsp, &invoice, 3, 16), "text::label(name)\nWrites it.");
    assert_eq!(
        text(&lsp.result("textDocument/definition", &at(&invoice, 3, 32))),
        format!(r#"[{{"uri":"{}","range":{}}}]"#, uri_of(&dir, "shop/settings.tee"), span((0, 9), (0, 17)))
    );
    // one that is not there, among those that are
    let missing = lsp.change(&invoice, 2, "import shop.text as text\nimport shop.nope as n\n");
    assert_eq!(
        text(&get(&missing, "diagnostics")),
        format!("[{}]", diagnostic((1, 0, 1, 21), 1, "Module 'shop.nope' was not found"))
    );
    // an error further down: on the import that leads there
    dir.write("shop/settings.tee", "import shop.invoice as i\n");
    let source = "import shop.text as t\nimport shop.invoice as i\n";
    let message = format!(
        "Runtime Error at {}/shop/settings.tee line 1:1: Circular import: shop.invoice -> shop.settings -> shop.invoice",
        dir.str()
    );
    assert_eq!(
        text(&get(&lsp.change(&main, 2, source), "diagnostics")),
        format!("[{}]", diagnostic((1, 0, 1, 24), 1, &message))
    );
    // --module-root keeps its word
    assert_eq!(lsp.finish(), 0);
    let mut lsp = Lsp::start(&dir.path, &["--module-root", &dir.file("shop")]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    assert_eq!(
        text(&get(&lsp.open(&invoice, 1, "import shop.text as text\n"), "diagnostics")),
        format!("[{}]", diagnostic((0, 0, 0, 24), 1, "Module 'shop.text' was not found"))
    );
    assert_eq!(lsp.finish(), 0);
}

#[test]
fn semantic_tokens() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-tokens");
    let uri = uri_of(&dir, "main.tee");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    lsp.open(&uri, 1, "// c\nfunction f(a) do\n  return LEN(a)\nend\nx = f(\"s\")\n");
    let data = lsp.result("textDocument/semanticTokens/full", &format!(r#"{{"textDocument":{{"uri":"{uri}"}}}}"#));
    let want = [
        [0, 0, 4, 3, 0],  // comment
        [1, 0, 8, 0, 0],  // function
        [0, 9, 1, 5, 1],  // f: function, declaration
        [0, 2, 1, 6, 1],  // a: parameter, declaration
        [0, 3, 2, 0, 0],  // do
        [1, 2, 6, 0, 0],  // return
        [0, 7, 3, 5, 2],  // LEN: function, defaultLibrary
        [0, 4, 1, 6, 0],  // a: parameter
        [1, 0, 3, 0, 0],  // end
        [1, 0, 1, 7, 9],  // x: variable, declaration static
        [0, 2, 1, 4, 0],  // =
        [0, 2, 1, 5, 0],  // f: function
        [0, 2, 3, 1, 0],  // "s"
    ];
    let want: Vec<String> = want.iter().flatten().map(|n| n.to_string()).collect();
    assert_eq!(text(&data), format!(r#"{{"data":[{}]}}"#, want.join(",")));
    assert_eq!(lsp.finish(), 0);
}

#[test]
fn completion_and_signature_help() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-complete");
    let uri = uri_of(&dir, "main.tee");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    lsp.open(&uri, 1, "total = 0\nfunction add(a, b) do\n  return a + b\nend\nx = SUBSTRING(\"abc\", \n// PR");
    let completion = lsp.result("textDocument/completion", &at(&uri, 4, 4));
    assert_eq!(text(&get(&completion, "isIncomplete")), "false");
    let items = get(&completion, "items");
    let Value::Array(list) = &items else { panic!("items: {}", text(&items)) };
    let items: Vec<String> = list.to_vec().unwrap().iter().map(text).collect();
    let d = docs::doc("SUBSTRING").unwrap();
    let substring = format!(
        r#"{{"label":"SUBSTRING","kind":3,"detail":"SUBSTRING(s, start, [length])","documentation":{}}}"#,
        quote(&format!("{}\n\nReturns: {}\nOn failure: {}", d.description, d.returns, d.failure))
    );
    for want in [
        substring.as_str(),
        r#"{"label":"otherwise","kind":14}"#,
        r#"{"label":"add","kind":3,"detail":"add(a, b)"}"#,
        r#"{"label":"total","kind":6,"detail":"global variable"}"#,
        r#"{"label":"_PROPS","kind":6,"detail":"built-in property"}"#,
    ] {
        assert!(items.iter().any(|i| i == want), "{want} not among {items:#?}");
    }
    assert!(!items.iter().any(|i| i.contains(r#""label":"a""#)), "a parameter outside its function");
    // in a function: its parameters, not the globals
    let inside = text(&lsp.result("textDocument/completion", &at(&uri, 2, 2)));
    assert!(inside.contains(r#"{"label":"a","kind":6,"detail":"parameter"}"#) && !inside.contains(r#""total""#), "{inside}");
    // in a comment: nothing
    assert_eq!(text(&lsp.result("textDocument/completion", &at(&uri, 5, 5))), r#"{"isIncomplete":false,"items":[]}"#);
    // the open call's signature, its parameters as strings
    let help = lsp.result("textDocument/signatureHelp", &at(&uri, 4, 21));
    assert_eq!(
        text(&help),
        format!(
            r#"{{"signatures":[{{"label":"SUBSTRING(s, start, [length])","documentation":{},"parameters":[{{"label":"s"}},{{"label":"start"}},{{"label":"[length]"}}]}}],"activeSignature":0,"activeParameter":1}}"#,
            quote(d.description)
        )
    );
    // not in a call
    assert_eq!(text(&lsp.result("textDocument/signatureHelp", &at(&uri, 0, 3))), "null");
    assert_eq!(lsp.finish(), 0);
}

/// A Korean locale gets the reference in Korean; a client that takes offsets gets them.
#[test]
fn korean_and_label_offsets() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-korean");
    let uri = uri_of(&dir, "main.tee");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(
        r#"{"capabilities":{"textDocument":{"signatureHelp":{"signatureInformation":{"parameterInformation":{"labelOffsetSupport":true}}}}},"locale":"ko-KR"}"#,
    );
    lsp.open(&uri, 1, "x = SUBSTRING(\"abc\", ");
    let d = docs::doc("SUBSTRING").unwrap();
    let completion = text(&lsp.result("textDocument/completion", &at(&uri, 0, 4)));
    let reference = quote(&format!("{}\n\n반환값: {}\n실패 시: {}", d.description_ko, d.returns_ko, d.failure_ko));
    assert!(completion.contains(&reference), "{completion}");
    let help = lsp.result("textDocument/signatureHelp", &at(&uri, 0, 21));
    assert_eq!(
        text(&help),
        format!(
            r#"{{"signatures":[{{"label":"SUBSTRING(s, start, [length])","documentation":{},"parameters":[{{"label":[10,11]}},{{"label":[13,18]}},{{"label":[20,28]}}]}}],"activeSignature":0,"activeParameter":1}}"#,
            quote(d.description_ko)
        )
    );
    assert_eq!(lsp.finish(), 0);
}

/// A range object from `(line, character)` to `(line, character)`.
fn span(from: (u32, u32), to: (u32, u32)) -> String {
    format!(r#"{{"start":{},"end":{}}}"#, position(from.0, from.1), position(to.0, to.1))
}

/// A hover's text.
fn hover_text(lsp: &mut Lsp, uri: &str, line: u32, character: u32) -> String {
    let hover = lsp.result("textDocument/hover", &at(uri, line, character));
    match &get(&get(&hover, "contents"), "value") {
        Value::Str(s) => s.to_string(),
        other => panic!("no hover text: {}", text(other)),
    }
}

/// Hover: a built-in's reference, a function's parameters and the comment above it, where a
/// variable is bound; as plain text, or Markdown for a client that prefers it. Go to definition: a
/// function, a variable's binding, an imported module's function in the module's file (the
/// editor's text when the module is open there), as Locations or LocationLinks.
#[test]
fn hover_and_definition() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-navigate");
    dir.write("util/m.tee", "// Reads it.\nfunction read(path, n) do\n  return path\nend\n");
    let uri = uri_of(&dir, "main.tee");
    let module = uri_of(&dir, "util/m.tee");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    let source = "import util.m as m\ntotal = 0\n// Adds.\nfunction add(a, b) do\n  return a + b\nend\nPRINT(add(total, 1), m::read(\"x\"))\n";
    lsp.open(&uri, 1, source);
    // a built-in: its short reference — the parameters, what it returns, when it fails, an
    // example — as plain text (the client asks for no format)
    let b = docs::doc("PRINT").unwrap().brief;
    let reference = format!("PRINT(args...)\n  args...  {}\nReturns: {}\nFails: {}\nExample: {}", b.params[0].1, b.returns, b.fails, b.example);
    assert_eq!(
        text(&lsp.result("textDocument/hover", &at(&uri, 6, 2))),
        format!(r#"{{"contents":{{"kind":"plaintext","value":{}}},"range":{}}}"#, quote(&reference), span((6, 0), (6, 5)))
    );
    assert_eq!(hover_text(&mut lsp, &uri, 6, 7), "add(a, b)\nAdds.");
    assert_eq!(hover_text(&mut lsp, &uri, 6, 11), "Global variable total · line 2");
    assert_eq!(hover_text(&mut lsp, &uri, 6, 24), "m::read(path, n)\nReads it.");
    assert_eq!(hover_text(&mut lsp, &uri, 6, 21), format!("import util.m as m\n{}/util/m.tee", dir.str()));
    let location = |uri: &str, range: String| format!(r#"[{{"uri":"{uri}","range":{range}}}]"#);
    assert_eq!(text(&lsp.result("textDocument/definition", &at(&uri, 6, 7))), location(&uri, span((3, 9), (3, 12))));
    assert_eq!(text(&lsp.result("textDocument/definition", &at(&uri, 6, 11))), location(&uri, span((1, 0), (1, 5))));
    assert_eq!(text(&lsp.result("textDocument/definition", &at(&uri, 6, 21))), location(&uri, span((0, 17), (0, 18))));
    assert_eq!(text(&lsp.result("textDocument/definition", &at(&uri, 6, 24))), location(&module, span((1, 9), (1, 13))));
    // a name of the import: the module's file
    assert_eq!(text(&lsp.result("textDocument/definition", &at(&uri, 0, 8))), location(&module, span((0, 0), (0, 0))));
    // nothing to show: a keyword; no definition: a built-in
    assert_eq!(text(&lsp.result("textDocument/hover", &at(&uri, 3, 1))), "null");
    assert_eq!(text(&lsp.result("textDocument/definition", &at(&uri, 6, 2))), "null");
    // the module open in the editor, changed and not saved: its text there
    lsp.open(&module, 1, "\n\nfunction read(path) do\nend\n");
    assert_eq!(text(&lsp.result("textDocument/definition", &at(&uri, 6, 24))), location(&module, span((2, 9), (2, 13))));
    assert_eq!(hover_text(&mut lsp, &uri, 6, 24), "m::read(path)");
    assert_eq!(lsp.finish(), 0);
    // a client that prefers Markdown and takes LocationLinks
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(
        r#"{"capabilities":{"textDocument":{"hover":{"contentFormat":["markdown","plaintext"]},"definition":{"linkSupport":true}}}}"#,
    );
    lsp.open(&uri, 1, source);
    let hover = lsp.result("textDocument/hover", &at(&uri, 6, 7));
    assert_eq!(text(&get(&hover, "contents")), format!(r#"{{"kind":"markdown","value":{}}}"#, quote("```propertee\nadd(a, b)\n```\n\nAdds.")));
    assert_eq!(
        text(&lsp.result("textDocument/definition", &at(&uri, 6, 7))),
        format!(
            r#"[{{"originSelectionRange":{},"targetUri":"{uri}","targetRange":{},"targetSelectionRange":{}}}]"#,
            span((6, 6), (6, 9)),
            span((3, 0), (5, 3)),
            span((3, 9), (3, 12))
        )
    );
    assert_eq!(lsp.finish(), 0);
}

/// Formatting: the edits of the layout, in whitespace only; none for a document laid out already;
/// `null` for one the lexer stops in. The client's tab size, tabs and final line break count.
#[test]
fn formatting() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-format");
    let uri = uri_of(&dir, "main.tee");
    let mut lsp = Lsp::start(&dir.path, &[]);
    lsp.initialize(r#"{"capabilities":{}}"#);
    let format = |lsp: &mut Lsp, options: &str| text(&lsp.result("textDocument/formatting", &format!(r#"{{"textDocument":{{"uri":"{uri}"}},"options":{options}}}"#)));
    let edit = |range: String, new_text: &str| format!(r#"{{"range":{range},"newText":{}}}"#, quote(new_text));
    lsp.open(&uri, 1, "x=1\nif x then\nPRINT(x)  // show\nend\n");
    let spaces = r#"{"tabSize":4,"insertSpaces":true}"#;
    assert_eq!(
        format(&mut lsp, spaces),
        format!("[{},{},{}]", edit(span((0, 1), (0, 1)), " "), edit(span((0, 2), (0, 2)), " "), edit(span((2, 0), (2, 0)), "    "))
    );
    lsp.change(&uri, 2, "x = 1\nif x then\n    PRINT(x)  // show\nend\n");
    assert_eq!(format(&mut lsp, spaces), "[]");
    // tabs, and a final line break asked for
    lsp.change(&uri, 3, "if x then\nPRINT(x)\nend");
    assert_eq!(
        format(&mut lsp, r#"{"tabSize":2,"insertSpaces":false,"insertFinalNewline":true}"#),
        format!("[{},{}]", edit(span((1, 0), (1, 0)), "\t"), edit(span((2, 3), (2, 3)), "\n"))
    );
    assert_eq!(format(&mut lsp, r#"{"tabSize":2,"insertSpaces":true}"#), format!("[{}]", edit(span((1, 0), (1, 0)), "  ")));
    // the lexer stops: a string left open
    lsp.change(&uri, 4, "x=1\nPRINT(\"open");
    assert_eq!(format(&mut lsp, spaces), "null");
    assert_eq!(lsp.finish(), 0);
}

/// A client that gives no locale gets the environment's language (`LC_ALL`, then `LC_MESSAGES`,
/// then `LANG`); one that gives a locale, its own.
#[test]
fn korean_from_the_environment() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-locale");
    let uri = uri_of(&dir, "main.tee");
    let d = docs::doc("LEN").unwrap();
    let brief = |b: docs::Brief, [returns, fails, example]: [&str; 3]| {
        format!("LEN(s)\n  s  {}\n{returns}: {}\n{fails}: {}\n{example}: {}", b.params[0].1, b.returns, b.fails, b.example)
    };
    let korean = brief(d.brief_ko, ["반환", "실패", "예"]);
    let english = brief(d.brief, ["Returns", "Fails", "Example"]);
    /// The environment, the initialize params, and whether the answers are in Korean.
    type Case<'a> = (&'a [(&'a str, &'a str)], &'a str, bool);
    let cases: [Case<'_>; 4] = [
        (&[("LANG", "ko_KR.UTF-8")], r#"{"capabilities":{}}"#, true),
        (&[("LANG", "ko_KR.UTF-8")], r#"{"capabilities":{},"locale":"en"}"#, false),
        (&[("LANG", "ko_KR.UTF-8"), ("LC_ALL", "C")], r#"{"capabilities":{}}"#, false),
        (&[("LANG", "C"), ("LC_MESSAGES", "ko_KR")], r#"{"capabilities":{}}"#, true),
    ];
    for (env, params, in_korean) in cases {
        let mut lsp = Lsp::start_with(&dir.path, &[], env);
        lsp.initialize(params);
        lsp.open(&uri, 1, "n = LEN(\"abc\")\n");
        assert_eq!(hover_text(&mut lsp, &uri, 0, 5), if in_korean { &korean } else { &english }.as_str(), "{env:?} {params}");
        assert_eq!(hover_text(&mut lsp, &uri, 0, 0), if in_korean { "전역 변수 n · 1행" } else { "Global variable n · line 1" });
        assert_eq!(lsp.finish(), 0);
    }
}

/// `--lsp` takes no script and no option but `--module-root`: bad usage, exit 2.
#[test]
fn lsp_usage() {
    if is_reference() {
        return;
    }
    let dir = TempDir::new("lsp-usage");
    let r = run(&dir.path, &["--lsp".to_string(), "x.tee".to_string()], b"");
    let want = format!(
        "propertee2: --lsp takes no script and no other option but --module-root\n{}\n",
        propertee_cli::args::USAGE
    );
    assert_eq!(r, Run { code: 2, stdout: String::new(), stderr: want });
}
