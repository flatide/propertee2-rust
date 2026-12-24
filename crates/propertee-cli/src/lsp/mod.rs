//! `propertee2 --lsp`: a Language Server Protocol server on stdio, for editors (flatcode, VS Code,
//! …). This build's own: propertee2-java has none. It offers
//! - diagnostics as a document changes (`textDocument/publishDiagnostics`): what a run would be
//!   refused for, as `--check` finds it (the first syntax error, else the first load-time
//!   violation or import failure), and as warnings the calls of ALL-CAPS functions the runtime
//!   does not have;
//! - semantic tokens (`textDocument/semanticTokens/full`);
//! - completion (`textDocument/completion`) and signature help (`textDocument/signatureHelp`):
//!   the built-in functions with their reference, the keywords, the document's functions, imports
//!   and variables in scope, and after `alias::` the imported module's functions;
//! - hover (`textDocument/hover`): a built-in function's reference, a function's parameters and
//!   the comment above its definition, an import's module file, what a variable is and where it
//!   is bound — as plain text or Markdown, the client's preference;
//! - go to definition (`textDocument/definition`): a function's definition (an imported module's
//!   in the module's file), an alias's import, a variable's first binding in its scope;
//! - formatting (`textDocument/formatting`): the layout flatcode gives, changing only whitespace.
//!
//! Documents are synchronized whole (`TextDocumentSyncKind.Full`; a client's incremental changes
//! are applied too). Positions count UTF-16 units, LSP's default. Imports resolve as a run
//! resolves them: from `--module-root` or `initializationOptions.moduleRoot` when given, else from
//! the document's directory or, for a module that imports others, the one above it where the
//! scripts that use it are ([`imports::resolver_of`]); a module open in the editor is read as it is
//! there. The reference and the hovers are in Korean when the client's locale is, or when it gives
//! none and the environment's (`LC_ALL`, `LC_MESSAGES`, `LANG`) is.

mod complete;
mod diagnose;
mod format;
mod navigate;
mod outline;
mod text;
mod tokens;

use crate::dap_wire::{as_list, as_map, encode_frame, int_or_zero, obj, FrameError, FrameReader};
use crate::file_module_resolver::FileModuleResolver;
use crate::imports;
use navigate::Module;
use outline::{ImportOutline, Outline};
use propertee_core::module::{ModuleRequest, ModuleResolver};
use propertee_core::parser::lint;
use propertee_core::value::{Obj, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, Write};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use text::LineIndex;

/// JSON-RPC and LSP error codes.
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INTERNAL_ERROR: i64 = -32603;
const SERVER_NOT_INITIALIZED: i64 = -32002;

/// The server's options from the command line.
#[derive(Clone, Debug, Default)]
pub struct LspOptions {
    /// `--module-root <dir>`: where imports resolve (else `initializationOptions.moduleRoot`, else
    /// each document's directory).
    pub module_root: Option<String>,
}

/// One open document.
struct Document {
    text: String,
    /// The client's version of it (echoed with its diagnostics).
    version: Option<i64>,
}

/// The server's state: the open documents and what the client said at `initialize`.
pub struct Server<W: Write> {
    out: W,
    initialized: bool,
    shutdown: bool,
    /// The built-ins' reference and the hovers in Korean (the locale starts with `ko`).
    korean: bool,
    /// The client takes a signature's parameters as offsets into its label.
    label_offsets: bool,
    /// The client prefers hovers in Markdown to plain text.
    hover_markdown: bool,
    /// The client takes definitions as `LocationLink`s.
    definition_links: bool,
    module_root: Option<PathBuf>,
    documents: HashMap<String, Document>,
    /// The function names the runtime has.
    known: BTreeSet<String>,
}

impl<W: Write> Server<W> {
    /// A server writing its messages to `out`.
    pub fn new(out: W, options: LspOptions) -> Server<W> {
        Server {
            out,
            initialized: false,
            shutdown: false,
            korean: false,
            label_offsets: false,
            hover_markdown: false,
            definition_links: false,
            module_root: options.module_root.map(PathBuf::from),
            documents: HashMap::new(),
            known: lint::known_names(&[]),
        }
    }

    /// Serve the messages of `input` until `exit` or its end. The exit code: 0 when `shutdown`
    /// came first, else 1 (LSP's rule for `exit`). `Err` when the input failed or held a frame
    /// that is not a JSON object.
    pub fn run(&mut self, input: impl BufRead) -> Result<i32, String> {
        let mut reader = FrameReader::new(input);
        loop {
            match reader.read_message() {
                Ok(Some(message)) => {
                    // a message the server fails on (a bug) does not end it: a request still gets
                    // an answer, and the editor keeps its server
                    let handled = std::panic::catch_unwind(AssertUnwindSafe(|| self.handle(&message)));
                    match handled {
                        Ok(Some(code)) => return Ok(code),
                        Ok(None) => {}
                        Err(panic) => {
                            if let (Some(id), Some(_)) = (message.get("id"), message.get("method")) {
                                let what = panic
                                    .downcast_ref::<&str>()
                                    .map(|s| s.to_string())
                                    .or_else(|| panic.downcast_ref::<String>().cloned())
                                    .unwrap_or_default();
                                self.error(id.clone(), INTERNAL_ERROR, &format!("internal error: {what}"));
                            }
                        }
                    }
                }
                Ok(None) => return Ok(self.exit_code()),
                Err(FrameError::Io(e)) => return Err(e.to_string()),
                Err(FrameError::Malformed(m)) => return Err(m),
            }
        }
    }

    fn exit_code(&self) -> i32 {
        if self.shutdown {
            0
        } else {
            1
        }
    }

    /// One message; `Some(code)` when the server is to exit.
    fn handle(&mut self, message: &Obj) -> Option<i32> {
        let method = message.get("method").and_then(Value::as_str).unwrap_or("").to_string();
        let params = as_map(message.get("params"));
        match message.get("id") {
            // a request
            Some(id) if !method.is_empty() => {
                let id = id.clone();
                self.request(id, &method, &params);
                None
            }
            // a response: the server sends no requests
            Some(_) => None,
            None => self.notification(&method, &params),
        }
    }

    fn request(&mut self, id: Value, method: &str, params: &Obj) {
        if method == "initialize" {
            if self.initialized {
                return self.error(id, INVALID_REQUEST, "the server is already initialized");
            }
            let result = self.initialize(params);
            return self.respond(id, result);
        }
        if !self.initialized {
            return self.error(id, SERVER_NOT_INITIALIZED, "the server is not initialized");
        }
        if self.shutdown {
            return self.error(id, INVALID_REQUEST, "the server is shut down");
        }
        let result = match method {
            "shutdown" => {
                self.shutdown = true;
                Value::Null
            }
            "textDocument/semanticTokens/full" => self.semantic_tokens(params),
            "textDocument/completion" => self.completion(params),
            "textDocument/signatureHelp" => self.signature_help(params),
            "textDocument/hover" => self.hover(params),
            "textDocument/definition" => self.definition(params),
            "textDocument/formatting" => self.formatting(params),
            _ => return self.error(id, METHOD_NOT_FOUND, &format!("unknown method: {method}")),
        };
        self.respond(id, result);
    }

    fn notification(&mut self, method: &str, params: &Obj) -> Option<i32> {
        if method == "exit" {
            return Some(self.exit_code());
        }
        if !self.initialized || self.shutdown {
            return None;
        }
        match method {
            "textDocument/didOpen" => {
                let doc = as_map(params.get("textDocument"));
                let uri = string(doc.get("uri"));
                let text = string(doc.get("text"));
                self.documents.insert(uri.clone(), Document { text, version: integer(doc.get("version")) });
                self.publish(&uri);
            }
            "textDocument/didChange" => {
                let doc = as_map(params.get("textDocument"));
                let uri = string(doc.get("uri"));
                let open = self.documents.get_mut(&uri)?;
                for change in as_list(params.get("contentChanges")) {
                    let change = as_map(Some(&change));
                    let text = string(change.get("text"));
                    match change.get("range") {
                        Some(range) => {
                            let range = as_map(Some(range));
                            let index = LineIndex::new(&open.text);
                            let start = offset(&index, range.get("start"));
                            let end = offset(&index, range.get("end")).max(start);
                            open.text.replace_range(start..end, &text);
                        }
                        None => open.text = text,
                    }
                }
                open.version = integer(doc.get("version"));
                self.publish(&uri);
            }
            "textDocument/didClose" => {
                let uri = string(as_map(params.get("textDocument")).get("uri"));
                if self.documents.remove(&uri).is_some() {
                    self.notify(
                        "textDocument/publishDiagnostics",
                        obj([("uri", uri.into()), ("diagnostics", Value::array(Vec::new()))]),
                    );
                }
            }
            // a saved module may change what its importers are refused for
            "textDocument/didSave" => {
                let mut uris: Vec<String> = self.documents.keys().cloned().collect();
                uris.sort();
                for uri in uris {
                    self.publish(&uri);
                }
            }
            // `initialized`, `$/cancelRequest` (requests are answered at once), `$/setTrace`, …
            _ => {}
        }
        None
    }

    fn initialize(&mut self, params: &Obj) -> Value {
        let capabilities = as_map(params.get("capabilities"));
        let document = as_map(capabilities.get("textDocument"));
        let parameter_information =
            as_map(as_map(as_map(document.get("signatureHelp")).get("signatureInformation")).get("parameterInformation"));
        self.label_offsets = matches!(parameter_information.get("labelOffsetSupport"), Some(Value::Bool(true)));
        // the first of the formats the client lists that the server writes
        let formats = as_list(as_map(document.get("hover")).get("contentFormat"));
        let format = formats.iter().filter_map(Value::as_str).find(|f| matches!(*f, "markdown" | "plaintext"));
        self.hover_markdown = format == Some("markdown");
        self.definition_links = matches!(as_map(document.get("definition")).get("linkSupport"), Some(Value::Bool(true)));
        let options = as_map(params.get("initializationOptions"));
        let locale = match options.get("locale").or_else(|| params.get("locale")).and_then(Value::as_str) {
            Some(locale) => locale.to_string(),
            // a client that gives none (flatcode): the environment's, as a program's messages are
            None => ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()))
                .unwrap_or_default(),
        };
        self.korean = locale.to_ascii_lowercase().starts_with("ko");
        if self.module_root.is_none() {
            self.module_root = options.get("moduleRoot").and_then(Value::as_str).map(PathBuf::from);
        }
        self.initialized = true;
        let strings = |items: &[&str]| Value::array(items.iter().map(|s| Value::string(*s)).collect());
        let capabilities = obj([
            (
                "textDocumentSync",
                obj([("openClose", true.into()), ("change", 1.into()), ("save", obj([("includeText", false.into())]).into())])
                    .into(),
            ),
            ("completionProvider", obj([("triggerCharacters", strings(&[":"]))]).into()),
            (
                "signatureHelpProvider",
                obj([("triggerCharacters", strings(&["(", ","])), ("retriggerCharacters", strings(&[","]))]).into(),
            ),
            ("hoverProvider", true.into()),
            ("definitionProvider", true.into()),
            ("documentFormattingProvider", true.into()),
            (
                "semanticTokensProvider",
                obj([
                    (
                        "legend",
                        obj([
                            ("tokenTypes", strings(&tokens::TOKEN_TYPES)),
                            ("tokenModifiers", strings(&tokens::TOKEN_MODIFIERS)),
                        ])
                        .into(),
                    ),
                    ("full", true.into()),
                ])
                .into(),
            ),
        ]);
        obj([
            ("capabilities", capabilities.into()),
            ("serverInfo", obj([("name", "propertee2".into()), ("version", crate::args::VERSION.into())]).into()),
        ])
        .into()
    }

    fn semantic_tokens(&self, params: &Obj) -> Value {
        let uri = string(as_map(params.get("textDocument")).get("uri"));
        let data = match self.documents.get(&uri) {
            Some(doc) => tokens::encode(&doc.text, &tokens::classify(&doc.text, &self.known)),
            None => Vec::new(),
        };
        obj([("data", Value::array(data.into_iter().map(|n| Value::Int(i64::from(n))).collect()))]).into()
    }

    fn completion(&self, params: &Obj) -> Value {
        let Some((uri, doc, at)) = self.point(params) else { return Value::Null };
        let o = Outline::new(&doc.text);
        let (want, start) = complete::context(&o, at);
        let module = |import: &ImportOutline| self.module(uri, import).map(|m| m.text);
        let items: Vec<Value> = complete::items(&o, &want, start, self.korean, &module)
            .into_iter()
            .map(|item| {
                let mut entry = obj([("label", item.label.into()), ("kind", item.kind.into())]);
                if let Some(detail) = item.detail {
                    entry.insert("detail", detail.into());
                }
                if let Some(documentation) = item.documentation {
                    entry.insert("documentation", documentation.into());
                }
                entry.into()
            })
            .collect();
        obj([("isIncomplete", false.into()), ("items", Value::array(items))]).into()
    }

    fn signature_help(&self, params: &Obj) -> Value {
        let Some((uri, doc, at)) = self.point(params) else { return Value::Null };
        let o = Outline::new(&doc.text);
        let module = |import: &ImportOutline| self.module(uri, import).map(|m| m.text);
        let Some(help) = complete::signature_help(&o, at, self.korean, &module) else { return Value::Null };
        let signatures: Vec<Value> = help
            .signatures
            .iter()
            .map(|s| {
                let parameters: Vec<Value> = s
                    .params
                    .iter()
                    .map(|&(a, b)| {
                        let label = if self.label_offsets {
                            let units = |to: usize| Value::Int(s.label[..to].encode_utf16().count() as i64);
                            Value::array(vec![units(a), units(b)])
                        } else {
                            Value::string(&s.label[a..b])
                        };
                        obj([("label", label)]).into()
                    })
                    .collect();
                let mut entry = obj([("label", s.label.as_str().into())]);
                if let Some(documentation) = &s.documentation {
                    entry.insert("documentation", documentation.as_str().into());
                }
                entry.insert("parameters", Value::array(parameters));
                entry.into()
            })
            .collect();
        obj([
            ("signatures", Value::array(signatures)),
            ("activeSignature", Value::Int(help.active_signature as i64)),
            ("activeParameter", Value::Int(help.active_parameter as i64)),
        ])
        .into()
    }

    fn hover(&self, params: &Obj) -> Value {
        let Some((uri, doc, at)) = self.point(params) else { return Value::Null };
        let o = Outline::new(&doc.text);
        let Some((k, target)) = navigate::target(&o, at) else { return Value::Null };
        let module = |import: &ImportOutline| self.module(uri, import);
        let Some(hover) = navigate::hover(&o, &target, self.korean, &module) else { return Value::Null };
        let kind = if self.hover_markdown { "markdown" } else { "plaintext" };
        let contents = obj([("kind", kind.into()), ("value", hover.render(self.hover_markdown).into())]);
        let name = o.toks[k];
        obj([("contents", contents.into()), ("range", range(&LineIndex::new(&doc.text), name.start, name.end))]).into()
    }

    fn definition(&self, params: &Obj) -> Value {
        let Some((uri, doc, at)) = self.point(params) else { return Value::Null };
        let o = Outline::new(&doc.text);
        let Some((k, target)) = navigate::target(&o, at) else { return Value::Null };
        let module = |import: &ImportOutline| self.module(uri, import);
        let Some(found) = navigate::definition(&o, &target, &module) else { return Value::Null };
        let (target_uri, target_text) = match &found.module {
            Some(m) => (m.uri.as_str(), m.text.as_str()),
            None => (uri, doc.text.as_str()),
        };
        let index = LineIndex::new(target_text);
        let name = o.toks[k];
        let origin = range(&LineIndex::new(&doc.text), name.start, name.end);
        let places = found
            .places
            .iter()
            .map(|&((start, end), (full_start, full_end))| {
                let place = if self.definition_links {
                    obj([
                        ("originSelectionRange", origin.clone()),
                        ("targetUri", target_uri.into()),
                        ("targetRange", range(&index, full_start, full_end)),
                        ("targetSelectionRange", range(&index, start, end)),
                    ])
                } else {
                    obj([("uri", target_uri.into()), ("range", range(&index, start, end))])
                };
                place.into()
            })
            .collect();
        Value::array(places)
    }

    fn formatting(&self, params: &Obj) -> Value {
        let uri = string(as_map(params.get("textDocument")).get("uri"));
        let Some(doc) = self.documents.get(&uri) else { return Value::Null };
        let given = as_map(params.get("options"));
        let options = format::Options {
            tab_size: match given.get("tabSize") {
                Some(Value::Int(n)) if (1..=32).contains(n) => *n as usize,
                _ => 4,
            },
            insert_spaces: !matches!(given.get("insertSpaces"), Some(Value::Bool(false))),
            insert_final_newline: matches!(given.get("insertFinalNewline"), Some(Value::Bool(true))),
        };
        // a document the lexer stops in is not formatted: no edits to give (`null`)
        let Ok(formatted) = format::format(&doc.text, options) else { return Value::Null };
        let index = LineIndex::new(&doc.text);
        let edits = format::edits(&doc.text, &formatted)
            .into_iter()
            .map(|(start, end, new_text)| obj([("range", range(&index, start, end)), ("newText", new_text.into())]).into())
            .collect();
        Value::array(edits)
    }

    /// A request's document and point: its URI, the open document, the byte offset.
    fn point<'s>(&'s self, params: &Obj) -> Option<(&'s str, &'s Document, usize)> {
        let uri = string(as_map(params.get("textDocument")).get("uri"));
        let (uri, doc) = self.documents.get_key_value(&uri)?;
        let at = offset(&LineIndex::new(&doc.text), params.get("position"));
        Some((uri.as_str(), doc, at))
    }

    /// The resolver of the imports of the document at `path`: the module root, else the directory
    /// they resolve from in a run of the document or of a script that imports it.
    fn resolver(&self, path: Option<&Path>, text: &str) -> Option<Arc<FileModuleResolver>> {
        let found = match &self.module_root {
            Some(root) => FileModuleResolver::new(root).ok(),
            None => {
                let imports: Vec<ModuleRequest> = Outline::new(text).imports.iter().map(request).collect();
                imports::resolver_of(path?, &imports)
            }
        };
        found.map(Arc::new)
    }

    /// The module an import of document `uri` names, as a run resolves it; its text the editor's
    /// when it is open there (what the editor shows, saved or not), else the file's.
    fn module(&self, uri: &str, import: &ImportOutline) -> Option<Module> {
        let resolver = self.resolver(text::uri_path(uri).as_deref(), &self.documents.get(uri)?.text)?;
        let found = resolver.resolve(&request(import)).ok().flatten()?;
        let path = PathBuf::from(&found.source_id);
        let mut open: Vec<(&String, &Document)> = self
            .documents
            .iter()
            .filter(|(u, _)| text::uri_path(u).and_then(|p| std::fs::canonicalize(p).ok()).is_some_and(|p| p == path))
            .collect();
        open.sort_by_key(|(u, _)| u.as_str());
        Some(match open.first() {
            Some((u, doc)) => Module { uri: u.to_string(), path: found.source_id, text: doc.text.clone() },
            None => Module { uri: text::file_uri(&path), path: found.source_id, text: found.source },
        })
    }

    fn publish(&mut self, uri: &str) {
        let Some(doc) = self.documents.get(uri) else { return };
        let path = text::uri_path(uri);
        // the document's path names it as it names a run's script (in a module's errors)
        let source_id = path.as_ref().map_or_else(|| uri.to_string(), |p| p.to_string_lossy().into_owned());
        let resolver = self.resolver(path.as_deref(), &doc.text).map(|r| r as Arc<dyn ModuleResolver>);
        let found = diagnose::diagnose(&doc.text, &source_id, resolver, &self.known);
        let index = LineIndex::new(&doc.text);
        let diagnostics: Vec<Value> = found
            .iter()
            .map(|d| {
                obj([
                    ("range", range(&index, d.start, d.end)),
                    ("severity", d.severity.into()),
                    ("source", "propertee2".into()),
                    ("message", d.message.as_str().into()),
                ])
                .into()
            })
            .collect();
        let mut params = obj([("uri", uri.into())]);
        if let Some(version) = doc.version {
            params.insert("version", Value::Int(version));
        }
        params.insert("diagnostics", Value::array(diagnostics));
        self.notify("textDocument/publishDiagnostics", params);
    }

    fn respond(&mut self, id: Value, result: Value) {
        self.send(obj([("jsonrpc", "2.0".into()), ("id", id), ("result", result)]));
    }

    fn error(&mut self, id: Value, code: i64, message: &str) {
        let error = obj([("code", Value::Int(code)), ("message", message.into())]);
        self.send(obj([("jsonrpc", "2.0".into()), ("id", id), ("error", error.into())]));
    }

    fn notify(&mut self, method: &str, params: Obj) {
        self.send(obj([("jsonrpc", "2.0".into()), ("method", method.into()), ("params", params.into())]));
    }

    fn send(&mut self, message: Obj) {
        let _ = self.out.write_all(&encode_frame(&message));
        let _ = self.out.flush();
    }
}

/// What an import of a document asks for.
fn request(import: &ImportOutline) -> ModuleRequest {
    ModuleRequest { module_id: import.module_id.clone(), version: import.version }
}

fn string(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_string()
}

fn integer(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    }
}

/// The byte offset of an LSP `Position` object.
fn offset(index: &LineIndex<'_>, position: Option<&Value>) -> usize {
    let p = as_map(position);
    let at = |key: &str| u32::try_from(int_or_zero(p.get(key))).unwrap_or(0);
    index.offset(at("line"), at("character"))
}

/// An LSP `Range` object for bytes `start..end`.
fn range(index: &LineIndex<'_>, start: usize, end: usize) -> Value {
    let position = |at: usize| {
        let (line, character) = index.position(at);
        Value::from(obj([("line", Value::Int(i64::from(line))), ("character", Value::Int(i64::from(character)))]))
    };
    obj([("start", position(start)), ("end", position(end))]).into()
}

/// Serve on stdin and stdout; the exit code, or why the input could not be read.
pub fn serve_stdio(options: LspOptions) -> Result<i32, String> {
    let mut server = Server::new(std::io::stdout(), options);
    server.run(std::io::BufReader::new(std::io::stdin()))
}
