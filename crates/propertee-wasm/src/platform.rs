//! The web host behind the core's synchronous host traits (ABI.md §Calls): [`WebPlatform`]
//! (Java `PlatformProvider` — ENV and file I/O over the JS host's virtual file system),
//! [`WebResolver`] (`ModuleResolver`) and [`HostClock`] (`Clock`).
//!
//! The traits are synchronous (the interpreter runs host-gated builtins through
//! `CoopHandle::blocking`, inline on wasm), so each method is one synchronous `call` import: a
//! JSON request `{"op": …}`, answered with a status byte (0 ok, 1 error) and a payload — JSON, or
//! raw bytes for `file.readAt`. Text files are read as bytes (`file.readAt`) and decoded here, as
//! Java's default provider decodes them (spec v0.43.0: strictly, a line that is not valid UTF-8
//! is an error naming it), and a file in another encoding is written as bytes
//! (`file.writeBytes`). An error payload is `{"kind","message"[,"reason"]}`. For a file
//! operation the message is the path that failed, and the error becomes what Java's file API
//! throws there (`file_error`), so the builtins print the jar's `<reason>: <path>` (spec
//! v0.27.0) and FILE_LINES its own words (`no such file`, …); for `env` and `module.resolve` it is
//! an `io::Error` of that kind whose `Display` is the message.
//!
//! HTTP is not here: the HTTP builtins are re-registered as async builtins over host requests
//! (`crate::http`), so `http_request` is only reached when a host turned that off.

use crate::abi;
use crate::codec::{self, quoted, Fields};
use propertee_core::coop::Clock;
use propertee_core::host::{DirEntry, FileError, FileStat, HttpRequest, HttpResponse, PlatformProvider};
use propertee_core::module::{ModuleRequest, ModuleResolver, ModuleSource, ResolveError};
use propertee_core::value::encoding::TextEncoding;
use propertee_core::value::lines::window;
use propertee_core::value::Value;
use std::io;

/// Status byte of a successful reply.
pub const REPLY_OK: u8 = 0;
/// Status byte of an error reply (`{"kind","message"}`).
pub const REPLY_ERR: u8 = 1;

const FILE_IO_UNAVAILABLE: &str = "file I/O is not available in this environment";

/// `io::ErrorKind` by its Rust name (ABI.md §Errors); unknown names are `Other`.
pub fn error_kind(name: &str) -> io::ErrorKind {
    use io::ErrorKind as K;
    match name {
        "NotFound" => K::NotFound,
        "PermissionDenied" => K::PermissionDenied,
        "AlreadyExists" => K::AlreadyExists,
        "IsADirectory" => K::IsADirectory,
        "NotADirectory" => K::NotADirectory,
        "DirectoryNotEmpty" => K::DirectoryNotEmpty,
        "InvalidInput" => K::InvalidInput,
        "InvalidData" => K::InvalidData,
        "Unsupported" => K::Unsupported,
        "UnexpectedEof" => K::UnexpectedEof,
        _ => K::Other,
    }
}

/// An error reply: its kind, message and the reason a host may add (`None` where the payload has
/// none).
struct Reply {
    kind: io::ErrorKind,
    message: Option<String>,
    reason: Option<String>,
}

/// An error reply's payload (a malformed payload is still an error, never a panic: its text is the
/// message, the kind `Other`).
fn reply(payload: &[u8]) -> Reply {
    let text = codec::text(payload);
    match codec::parse_object(&text, "error reply") {
        Ok(o) => {
            let f = Fields::new(&o, "error reply");
            Reply {
                kind: f.string("kind").ok().flatten().map_or(io::ErrorKind::Other, error_kind),
                message: f.string("message").ok().flatten().map(str::to_string),
                reason: f.string("reason").ok().flatten().map(str::to_string),
            }
        }
        Err(_) => Reply { kind: io::ErrorKind::Other, message: Some(text), reason: None },
    }
}

/// An error reply of an operation that is not on a file (`env`, `module.resolve`): an `io::Error`
/// of its kind whose `Display` is its message.
fn reply_error(payload: &[u8]) -> io::Error {
    let r = reply(payload);
    io::Error::new(r.kind, r.message.unwrap_or_else(|| "host error".to_string()))
}

/// A file operation's error reply as the error Java's file API throws there, so that the builtins
/// print the jar's texts (spec v0.27.0, ABI.md §Calls). The reply's message is the path that
/// failed — `path`, the request's, when it has none or an empty one —
/// - reading a directory is `Is a directory` alone (Java's `IOException` from the read) and
///   deleting one `is a directory: <path>` (Java `deleteFile`'s own text);
/// - a path's failure — `NotFound`, `PermissionDenied`, `AlreadyExists`, `NotADirectory`,
///   `DirectoryNotEmpty`, `IsADirectory`, or any kind with a `reason` — is a [`FileError`] on the
///   path as Java's `Path` prints it, its reason the reply's or none, which leaves it to the kind
///   (`No such file or directory`, …, [`propertee_core::host::file_error_message`]) except for
///   `IsADirectory` and a `NotADirectory` outside a listing: those are Java's
///   `FileSystemException` with the C library's text (a listing's is `NotDirectoryException`);
/// - any other kind without a reason keeps the host's message as it is.
fn file_error(op: &str, path: &str, payload: &[u8]) -> io::Error {
    use io::ErrorKind as K;
    let Reply { kind, message, reason } = reply(payload);
    let file = message.as_deref().filter(|m| !m.is_empty()).unwrap_or(path);
    if reason.is_none() && kind == K::IsADirectory {
        match op {
            "file.read" | "file.readAt" => return io::Error::new(kind, "Is a directory"),
            "file.delete" => return io::Error::new(kind, format!("is a directory: {file}")),
            _ => {}
        }
    }
    let reason = reason.or_else(|| match kind {
        K::IsADirectory => Some("Is a directory".to_string()),
        K::NotADirectory if op != "file.list" => Some("Not a directory".to_string()),
        _ => None,
    });
    if reason.is_none() && !matches!(kind, K::NotFound | K::PermissionDenied | K::AlreadyExists | K::NotADirectory | K::DirectoryNotEmpty)
    {
        return io::Error::new(kind, message.unwrap_or_else(|| "host error".to_string()));
    }
    // FILE_INFO names a missing path as it was given (Java `fileInfo`), the rest as `Path.of` does
    let file = if op == "file.info" && kind == K::NotFound { file.to_string() } else { java_path(file) };
    let error = FileError::new(file);
    io::Error::new(kind, match reason {
        Some(reason) => error.with_reason(reason),
        None => error,
    })
}

/// A path as Java's `Path.of(path)` prints it: repeated slashes collapsed, trailing ones dropped
/// (the root stays `/`).
fn java_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { String::new() } else { "/".to_string() };
    }
    let mut out = String::with_capacity(trimmed.len());
    for c in trimmed.chars() {
        if c != '/' || !out.ends_with('/') {
            out.push(c);
        }
    }
    out
}

fn malformed(op: &str, why: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("malformed host reply to {op}: {why}"))
}

/// One synchronous host operation: the success payload, or the host's error (`error` makes it of
/// the reply's payload). `None` from the host (no reply at all) is `unavailable`.
fn call(handle: u32, op: &str, request: &str, unavailable: &str, error: impl FnOnce(&[u8]) -> io::Error) -> io::Result<Vec<u8>> {
    let Some(reply) = abi::host_call(handle, request) else {
        return Err(io::Error::new(io::ErrorKind::Unsupported, unavailable.to_string()));
    };
    match reply.split_first() {
        Some((&REPLY_OK, payload)) => Ok(payload.to_vec()),
        Some((&REPLY_ERR, payload)) => Err(error(payload)),
        _ => Err(malformed(op, "missing status byte")),
    }
}

/// A success payload parsed as JSON.
fn json_payload(op: &str, payload: &[u8]) -> io::Result<Value> {
    codec::parse(&codec::text(payload)).map_err(|e| malformed(op, e))
}

/// The `PlatformProvider` of one wasm run.
#[derive(Clone, Debug)]
pub struct WebPlatform {
    handle: u32,
}

impl WebPlatform {
    /// The platform of run `handle` (its requests go to that run's host).
    pub fn new(handle: u32) -> WebPlatform {
        WebPlatform { handle }
    }

    /// A file operation on `path`; its errors read as Java's ([`file_error`]).
    fn file_op(&self, op: &str, path: &str, request: String) -> io::Result<Vec<u8>> {
        call(self.handle, op, &request, FILE_IO_UNAVAILABLE, |payload| file_error(op, path, payload))
    }

    fn path_op(&self, op: &str, path: &str) -> io::Result<Vec<u8>> {
        self.file_op(op, path, format!("{{\"op\":{},\"path\":{}}}", quoted(op), quoted(path)))
    }

    /// A whole file's bytes, read with `file.readAt` 1 MiB at a time to its end (Java
    /// `Files.readAllBytes`; Java's array limit, 2 GiB, is an error here as it is natively).
    fn read_all(&self, path: &str) -> io::Result<Vec<u8>> {
        const MAX: usize = i32::MAX as usize - 8;
        let mut out = Vec::new();
        let mut buf = vec![0u8; 1 << 20];
        while let Some(n) = self.read_at(path, out.len() as u64, &mut buf)? {
            if out.len() + n > MAX {
                return Err(io::Error::new(io::ErrorKind::OutOfMemory, "Required array size too large"));
            }
            out.extend_from_slice(&buf[..n]);
        }
        Ok(out)
    }
}

impl PlatformProvider for WebPlatform {
    /// `{"op":"env","name"}` → a string, or `null` when unset.
    fn env(&self, name: &str) -> Option<String> {
        let request = format!("{{\"op\":\"env\",\"name\":{}}}", quoted(name));
        let payload = call(self.handle, "env", &request, "ENV is not available in this environment", reply_error).ok()?;
        match &json_payload("env", &payload).ok()? {
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        }
    }

    /// `{"op":"file.exists","path"}` → a boolean (any failure is `false`, like `Files.exists`).
    fn file_exists(&self, path: &str) -> bool {
        self.path_op("file.exists", path).ok().and_then(|p| json_payload("file.exists", &p).ok()).is_some_and(|v| v.is_true())
    }

    /// `{"op":"file.mkdir","path"}` — create with parents; no error if present.
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.path_op("file.mkdir", path).map(drop)
    }

    /// `{"op":"file.write","path","content"}` — create or truncate.
    fn write_file(&self, path: &str, content: &str) -> io::Result<()> {
        let request = format!("{{\"op\":\"file.write\",\"path\":{},\"content\":{}}}", quoted(path), quoted(content));
        self.file_op("file.write", path, request).map(drop)
    }

    /// `{"op":"file.append","path","content"}`.
    fn append_file(&self, path: &str, content: &str) -> io::Result<()> {
        let request = format!("{{\"op\":\"file.append\",\"path\":{},\"content\":{}}}", quoted(path), quoted(content));
        self.file_op("file.append", path, request).map(drop)
    }

    /// `{"op":"file.writeBytes","path","bytes":[…],"append"}` — the bytes as they are, replacing
    /// the file or adding to it (a file in an encoding other than UTF-8, spec v0.43.0).
    fn write_bytes(&self, path: &str, bytes: &[u8], append: bool) -> io::Result<()> {
        let mut request = format!("{{\"op\":\"file.writeBytes\",\"path\":{},\"append\":{append},\"bytes\":[", quoted(path));
        for (i, b) in bytes.iter().enumerate() {
            if i > 0 {
                request.push(',');
            }
            request.push_str(&b.to_string());
        }
        request.push_str("]}");
        self.file_op("file.writeBytes", path, request).map(drop)
    }

    /// The window of Java's `LineReader.window` over the file's bytes (`file.readAt`): only the
    /// lines returned are decoded, and one that is not valid UTF-8 is an error naming it.
    fn read_lines(&self, path: &str, start: u64, count: u64) -> io::Result<Vec<String>> {
        window(|offset, buf| self.read_at(path, offset, buf), &TextEncoding::UTF_8, start, count)
    }

    /// The file's bytes (`file.readAt`, to the end) as UTF-8, strictly (Java's
    /// `TextEncoding.UTF_8.decode(Files.readAllBytes(path))`).
    fn read_file(&self, path: &str) -> io::Result<String> {
        Ok(TextEncoding::UTF_8.decode(&self.read_all(path)?)?)
    }

    /// `{"op":"file.info","path"}` → `{"type":"file"|"dir","size","modified"}`.
    fn file_info(&self, path: &str) -> io::Result<FileStat> {
        let payload = self.path_op("file.info", path)?;
        let v = json_payload("file.info", &payload)?;
        let o = v.as_object().ok_or_else(|| malformed("file.info", "expected an object"))?.snapshot();
        let f = Fields::new(&o, "file.info");
        let kind = match f.string("type").map_err(|e| malformed("file.info", e))? {
            Some("dir") => "dir",
            Some("file") => "file",
            other => return Err(malformed("file.info", format!("unknown type {other:?}"))),
        };
        let size = f.integer("size").map_err(|e| malformed("file.info", e))?.unwrap_or(0);
        let modified = f.integer("modified").map_err(|e| malformed("file.info", e))?.unwrap_or(0);
        Ok(FileStat {
            kind: kind.to_string(),
            size: if kind == "dir" { 0 } else { u64::try_from(size).unwrap_or(0) },
            modified,
        })
    }

    /// `{"op":"file.list","path"}` → `[{"name","type","size"}]`, sorted here by name in Java
    /// `String.compareTo` order (UTF-16 code units), whatever order the host used.
    fn list_dir(&self, path: &str) -> io::Result<Vec<DirEntry>> {
        let payload = self.path_op("file.list", path)?;
        let v = json_payload("file.list", &payload)?;
        let items = match v.as_array() {
            Ok(Some(items)) => items,
            _ => return Err(malformed("file.list", "expected an array")),
        };
        let mut entries = Vec::with_capacity(items.len());
        for item in &items {
            let o = item.as_object().ok_or_else(|| malformed("file.list", "expected objects"))?.snapshot();
            let f = Fields::new(&o, "file.list[]");
            let name = f.string("name").map_err(|e| malformed("file.list", e))?.unwrap_or_default().to_string();
            let dir = f.string("type").map_err(|e| malformed("file.list", e))? == Some("dir");
            let size = f.integer("size").map_err(|e| malformed("file.list", e))?.unwrap_or(0);
            entries.push(DirEntry {
                name,
                kind: if dir { "dir" } else { "file" }.to_string(),
                size: if dir { 0 } else { u64::try_from(size).unwrap_or(0) },
            });
        }
        entries.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
        Ok(entries)
    }

    /// `{"op":"file.delete","path"}` — fails for a directory or a missing file.
    fn delete_file(&self, path: &str) -> io::Result<()> {
        self.path_op("file.delete", path).map(drop)
    }

    /// `{"op":"file.readAt","path","offset","length"}` → raw bytes (fewer only at the end; none
    /// at or past it).
    fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        if buf.is_empty() {
            return Ok(None);
        }
        let request = format!(
            "{{\"op\":\"file.readAt\",\"path\":{},\"offset\":{offset},\"length\":{}}}",
            quoted(path),
            buf.len()
        );
        let bytes = self.file_op("file.readAt", path, request)?;
        let n = bytes.len().min(buf.len());
        buf[..n].copy_from_slice(&bytes[..n]);
        Ok(if n == 0 { None } else { Some(n) })
    }

    /// Only reached when the host disabled the async HTTP builtins (`cfg.http = false`).
    fn http_request(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        Err("HTTP request failed: HTTP is not available in this environment".to_string())
    }
}

/// The `ModuleResolver` of one wasm run: `{"op":"module.resolve","moduleId","version"}` →
/// `null` (not found) or `{"moduleId","version","sourceId","source"}`; an error reply of kind
/// `"Resolution"` is the resolver's own message (Java `ModuleResolutionException`), any other
/// error becomes `Cannot resolve module '<request>': <message>`.
#[derive(Clone, Debug)]
pub struct WebResolver {
    handle: u32,
}

impl WebResolver {
    /// The resolver of run `handle` (its requests go to that run's host).
    pub fn new(handle: u32) -> WebResolver {
        WebResolver { handle }
    }
}

impl ModuleResolver for WebResolver {
    fn resolve(&self, request: &ModuleRequest) -> Result<Option<ModuleSource>, ResolveError> {
        let version = request.version.map_or_else(|| "null".to_string(), |v| v.to_string());
        let json = format!("{{\"op\":\"module.resolve\",\"moduleId\":{},\"version\":{version}}}", quoted(&request.module_id));
        let Some(reply) = abi::host_call(self.handle, &json) else {
            return Err(ResolveError::Other("this host does not resolve modules".to_string()));
        };
        let payload = match reply.split_first() {
            Some((&REPLY_OK, payload)) => payload,
            Some((&REPLY_ERR, payload)) => {
                let text = codec::text(payload);
                let (kind, message) = match codec::parse_object(&text, "error reply") {
                    Ok(o) => {
                        let f = Fields::new(&o, "error reply");
                        (
                            f.string("kind").ok().flatten().unwrap_or("Other").to_string(),
                            f.string("message").ok().flatten().unwrap_or("host error").to_string(),
                        )
                    }
                    Err(_) => ("Other".to_string(), text),
                };
                return Err(if kind == "Resolution" { ResolveError::Resolution(message) } else { ResolveError::Other(message) });
            }
            _ => return Err(ResolveError::Other("malformed host reply to module.resolve".to_string())),
        };
        let bad = |why: String| ResolveError::Other(format!("malformed host reply to module.resolve: {why}"));
        let v = codec::parse(&codec::text(payload)).map_err(bad)?;
        let o = match &v {
            Value::Null => return Ok(None),
            Value::Object(o) => o.snapshot(),
            other => return Err(bad(format!("expected null or an object, got {}", codec::kind(other)))),
        };
        let f = Fields::new(&o, "module");
        let source = f.string("source").map_err(bad)?.ok_or_else(|| bad("missing source".to_string()))?.to_string();
        let module_id = f.string("moduleId").map_err(bad)?.unwrap_or(&request.module_id).to_string();
        let version = match f.integer("version").map_err(bad)? {
            None => None,
            Some(n) => Some(i32::try_from(n).map_err(|_| bad(format!("version {n} out of range")))?),
        };
        let source_id = match f.string("sourceId").map_err(bad)? {
            Some(id) => id.to_string(),
            None => match version {
                Some(v) => format!("{module_id}.{v}"),
                None => module_id.clone(),
            },
        };
        Ok(Some(ModuleSource { module_id, version, source_id, source }))
    }
}

/// The host's clocks (`performance.now`, `Date.now`, `Date#getTimezoneOffset`). SLEEP waits in
/// real time: the JS driver sleeps for the `Step::Sleep` the run reports.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostClock;

impl Clock for HostClock {
    fn monotonic_ns(&self) -> u64 {
        let ms = abi::host_now_ms();
        if ms.is_finite() && ms > 0.0 {
            (ms * 1_000_000.0) as u64
        } else {
            0
        }
    }

    fn wall_ms(&self) -> i64 {
        let ms = abi::host_wall_ms();
        if ms.is_finite() {
            ms.floor() as i64
        } else {
            0
        }
    }

    fn local_offset_minutes(&self, epoch_ms: i64) -> i32 {
        abi::host_tz_offset_min(epoch_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::lock;
    use crate::bridge::tests::test_handle;
    use crate::native_host::{self, NativeHost};
    use std::sync::{Arc, Mutex};

    type AnswerFn = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

    /// A scripted host: answers `call`s from a closure and records the requests.
    struct Scripted {
        calls: Mutex<Vec<String>>,
        answer: AnswerFn,
    }

    impl NativeHost for Scripted {
        fn call(&self, request: &str) -> Option<Vec<u8>> {
            lock(&self.calls).push(request.to_string());
            (self.answer)(request)
        }
    }

    fn ok(payload: &str) -> Option<Vec<u8>> {
        let mut v = vec![REPLY_OK];
        v.extend_from_slice(payload.as_bytes());
        Some(v)
    }

    fn err(kind: &str, message: &str) -> Option<Vec<u8>> {
        let mut v = vec![REPLY_ERR];
        v.extend_from_slice(format!("{{\"kind\":{},\"message\":{}}}", quoted(kind), quoted(message)).as_bytes());
        Some(v)
    }

    fn with_host(answer: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static) -> (u32, Arc<Scripted>) {
        let h = test_handle();
        let host = Arc::new(Scripted { calls: Mutex::new(Vec::new()), answer: Box::new(answer) });
        native_host::install(h, host.clone());
        (h, host)
    }

    #[test]
    fn requests_are_json_ops() {
        // file.readAt reads nothing: the end of the file
        let (h, host) = with_host(|req| if req.contains("file.readAt") { ok("") } else { ok("null") });
        let p = WebPlatform::new(h);
        let _ = p.env("PATH");
        let _ = p.file_exists("/a b/\"q\"");
        let _ = p.mkdir("/d");
        let _ = p.write_file("/f", "x\ny");
        let _ = p.append_file("/f", "z");
        let _ = p.write_bytes("/f", b"\xc7", true);
        let _ = p.read_file("/f");
        let _ = p.read_lines("/f", 2, 1);
        let _ = p.file_info("/f");
        let _ = p.list_dir("/");
        let _ = p.delete_file("/f");
        let mut buf = [0u8; 5];
        let _ = p.read_at("/f", 7, &mut buf);
        let calls = lock(&host.calls).clone();
        assert_eq!(
            calls,
            vec![
                r#"{"op":"env","name":"PATH"}"#,
                r#"{"op":"file.exists","path":"/a b/\"q\""}"#,
                r#"{"op":"file.mkdir","path":"/d"}"#,
                r#"{"op":"file.write","path":"/f","content":"x\ny"}"#,
                r#"{"op":"file.append","path":"/f","content":"z"}"#,
                r#"{"op":"file.writeBytes","path":"/f","append":true,"bytes":[199]}"#,
                r#"{"op":"file.readAt","path":"/f","offset":0,"length":1048576}"#,
                r#"{"op":"file.readAt","path":"/f","offset":0,"length":65536}"#,
                r#"{"op":"file.info","path":"/f"}"#,
                r#"{"op":"file.list","path":"/"}"#,
                r#"{"op":"file.delete","path":"/f"}"#,
                r#"{"op":"file.readAt","path":"/f","offset":7,"length":5}"#,
            ]
        );
        native_host::remove(h);
    }

    #[test]
    fn replies_decode_to_the_trait_types() {
        let file = b"one\r\ntwo\rthree\n\nfour";
        let (h, _) = with_host(move |req| {
            let v = codec::parse(req).unwrap();
            let op = v.as_object().unwrap().get("op").unwrap().as_str().unwrap().to_string();
            let at = |key: &str| v.as_object().unwrap().get(key).and_then(|n| n.as_f64()).unwrap_or(0.0) as usize;
            match op.as_str() {
                "env" => ok("\"/usr/bin\""),
                "file.exists" => ok("true"),
                "file.info" => ok("{\"type\":\"file\",\"size\":12,\"modified\":1700000000123}"),
                "file.list" => ok(r#"[{"name":"b","type":"file","size":3},{"name":"a","type":"dir","size":99},{"name":"é","type":"file","size":1},{"name":"😀","type":"file","size":1},{"name":"","type":"file","size":1}]"#),
                "file.readAt" => {
                    let from = at("offset").min(file.len());
                    Some([&[REPLY_OK][..], &file[from..(from + at("length")).min(file.len())]].concat())
                }
                _ => ok("null"),
            }
        });
        let p = WebPlatform::new(h);
        assert_eq!(p.env("PATH").as_deref(), Some("/usr/bin"));
        assert!(p.file_exists("/x"));
        assert_eq!(p.read_file("/x").unwrap(), "one\r\ntwo\rthree\n\nfour");
        assert_eq!(p.read_lines("/x", 1, u64::MAX).unwrap(), vec!["one", "two", "three", "", "four"]);
        assert_eq!(p.read_lines("/x", 2, 2).unwrap(), vec!["two", "three"]);
        assert_eq!(p.read_lines("/x", 9, 1).unwrap(), Vec::<String>::new());
        assert_eq!(p.file_info("/x").unwrap(), FileStat { kind: "file".into(), size: 12, modified: 1_700_000_000_123 });
        let names: Vec<String> = p.list_dir("/").unwrap().into_iter().map(|e| format!("{}:{}:{}", e.name, e.kind, e.size)).collect();
        // Java String.compareTo: UTF-16 units, so U+1F600 (a surrogate pair) sorts before U+E000
        assert_eq!(names, vec!["a:dir:0", "b:file:3", "é:file:1", "😀:file:1", "\u{e000}:file:1"]);
        let mut buf = [0u8; 8];
        assert_eq!(p.read_at("/x", 0, &mut buf).unwrap(), Some(8));
        assert_eq!(&buf, b"one\r\ntwo");
        assert_eq!(p.read_at("/x", 18, &mut buf).unwrap(), Some(2));
        assert_eq!(p.read_at("/x", 20, &mut buf).unwrap(), None);
        assert_eq!(p.read_at("/x", 0, &mut []).unwrap(), None, "an empty buffer reads nothing");
        assert!(p.mkdir("/d").is_ok());
        assert!(p.delete_file("/d").is_ok());
        native_host::remove(h);
    }

    #[test]
    fn errors_keep_kind_and_message() {
        let (h, _) = with_host(|req| {
            if req.contains("file.readAt") && !req.contains("/missing") {
                ok("")
            } else if req.contains("\"env\"") {
                ok("null")
            } else {
                err("NotFound", "/missing")
            }
        });
        let p = WebPlatform::new(h);
        let e = p.read_file("/missing").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert_eq!(e.to_string(), "/missing");
        assert_eq!(p.file_info("/missing").unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(!p.file_exists("/missing"));
        assert_eq!(p.env("NOPE"), None);
        let mut buf = [0u8; 4];
        assert_eq!(p.read_at("/x", 100, &mut buf).unwrap(), None, "end of file");
        native_host::remove(h);
    }

    // What Java's file API throws for each failure (the default platform's errors, host/default):
    // the script's text (file_error_message, spec v0.27.0) and Java's getMessage() (to_string).
    #[test]
    fn file_errors_read_as_javas() {
        type Op = fn(&WebPlatform, &str) -> io::Error;
        // (operation, path, reply kind, reply message, reply reason, script's text, getMessage)
        type Case = (Op, &'static str, &'static str, &'static str, Option<&'static str>, &'static str, &'static str);
        let read: Op = |p, path| p.read_file(path).unwrap_err();
        let read_at: Op = |p, path| p.read_at(path, 0, &mut [0u8; 4]).unwrap_err();
        let write: Op = |p, path| p.write_file(path, "x").unwrap_err();
        let delete: Op = |p, path| p.delete_file(path).unwrap_err();
        let mkdir: Op = |p, path| p.mkdir(path).unwrap_err();
        let list: Op = |p, path| p.list_dir(path).unwrap_err();
        let info: Op = |p, path| p.file_info(path).unwrap_err();
        let write_bytes: Op = |p, path| p.write_bytes(path, b"x", false).unwrap_err();
        let lines: Op = |p, path| p.read_lines(path, 1, 1).unwrap_err();
        let cases: &[Case] = &[
            (read, "nofile.txt", "NotFound", "nofile.txt", None, "No such file or directory: nofile.txt", "nofile.txt"),
            (lines, "nofile.txt", "NotFound", "nofile.txt", None, "No such file or directory: nofile.txt", "nofile.txt"),
            (write_bytes, "nodir/x.txt", "NotFound", "nodir/x.txt", None, "No such file or directory: nodir/x.txt", "nodir/x.txt"),
            (write_bytes, "sub//", "IsADirectory", "sub//", None, "Is a directory: sub", "sub: Is a directory"),
            (lines, "sub", "IsADirectory", "sub", None, "Is a directory", "Is a directory"),
            (read, "missing//x", "NotFound", "missing//x", None, "No such file or directory: missing/x", "missing/x"),
            (info, "missing//x", "NotFound", "missing//x", None, "No such file or directory: missing//x", "missing//x"),
            (read, "/asked", "NotFound", "", None, "No such file or directory: /asked", "/asked"),
            (read, "locked.txt", "PermissionDenied", "locked.txt", None, "Permission denied: locked.txt", "locked.txt"),
            (mkdir, "file.txt", "AlreadyExists", "file.txt", None, "File exists: file.txt", "file.txt"),
            (read, "file.txt/x", "NotADirectory", "file.txt/x", None, "Not a directory: file.txt/x", "file.txt/x: Not a directory"),
            (list, "file.txt//", "NotADirectory", "file.txt//", None, "Not a directory: file.txt", "file.txt"),
            (read, "sub", "IsADirectory", "sub", None, "Is a directory", "Is a directory"),
            (read_at, "sub", "IsADirectory", "sub", None, "Is a directory", "Is a directory"),
            (write, "sub//", "IsADirectory", "sub//", None, "Is a directory: sub", "sub: Is a directory"),
            (delete, "sub//", "IsADirectory", "sub//", None, "is a directory: sub//", "is a directory: sub//"),
            (delete, "full", "DirectoryNotEmpty", "full", None, "Directory not empty: full", "full"),
            (write, "frozen.txt", "Other", "frozen.txt", Some("Operation not permitted"), "Operation not permitted: frozen.txt", "frozen.txt: Operation not permitted"),
            (read, "x", "Other", "the disk is on fire", None, "the disk is on fire", "the disk is on fire"),
            (read, "x", "Unsupported", "file I/O is not available", None, "file I/O is not available", "file I/O is not available"),
        ];
        for &(op, path, kind, message, reason, text, java) in cases {
            let reply = match reason {
                Some(r) => format!("{{\"kind\":{},\"message\":{},\"reason\":{}}}", quoted(kind), quoted(message), quoted(r)),
                None => format!("{{\"kind\":{},\"message\":{}}}", quoted(kind), quoted(message)),
            };
            let (h, _) = with_host(move |_| Some([&[REPLY_ERR][..], reply.as_bytes()].concat()));
            let e = op(&WebPlatform::new(h), path);
            native_host::remove(h);
            assert_eq!((e.kind(), propertee_core::host::file_error_message(&e), e.to_string()), (error_kind(kind), text.to_string(), java.to_string()), "{path} {kind}");
        }
        // a reply without a message names the request's path
        let (h, _) = with_host(|_| Some([&[REPLY_ERR][..], br#"{"kind":"NotFound"}"#].concat()));
        let e = WebPlatform::new(h).read_file("/asked").unwrap_err();
        native_host::remove(h);
        assert_eq!(propertee_core::host::file_error_message(&e), "No such file or directory: /asked");
        // env and module.resolve keep the host's text
        let (h, _) = with_host(|_| err("NotFound", "gone"));
        let e = call(h, "env", "{}", "-", reply_error).unwrap_err();
        native_host::remove(h);
        assert_eq!((e.kind(), propertee_core::host::file_error_message(&e)), (io::ErrorKind::NotFound, "gone".to_string()));
    }

    #[test]
    fn java_paths() {
        for (path, java) in [("a", "a"), ("missing//x", "missing/x"), ("sub//", "sub"), ("/", "/"), ("//", "/"), ("", ""), ("./a", "./a"), ("a///b//", "a/b")] {
            assert_eq!(java_path(path), java, "{path}");
        }
    }

    #[test]
    fn error_kinds_by_name() {
        for (name, kind) in [
            ("NotFound", io::ErrorKind::NotFound),
            ("PermissionDenied", io::ErrorKind::PermissionDenied),
            ("AlreadyExists", io::ErrorKind::AlreadyExists),
            ("IsADirectory", io::ErrorKind::IsADirectory),
            ("NotADirectory", io::ErrorKind::NotADirectory),
            ("DirectoryNotEmpty", io::ErrorKind::DirectoryNotEmpty),
            ("InvalidInput", io::ErrorKind::InvalidInput),
            ("InvalidData", io::ErrorKind::InvalidData),
            ("Unsupported", io::ErrorKind::Unsupported),
            ("UnexpectedEof", io::ErrorKind::UnexpectedEof),
            ("whatever", io::ErrorKind::Other),
        ] {
            assert_eq!(error_kind(name), kind, "{name}");
        }
    }

    #[test]
    fn broken_hosts_never_panic() {
        let (h, _) = with_host(|req| {
            if req.contains("file.info") {
                ok("{\"type\":\"socket\"}")
            } else if req.contains("file.list") {
                ok("{}")
            } else if req.contains("file.readAt") {
                // one byte that starts no UTF-8 character, then the end
                if req.contains("\"offset\":0,") {
                    Some(vec![REPLY_OK, 0xff])
                } else {
                    ok("")
                }
            } else if req.contains("file.write") {
                Some(vec![9, 9])
            } else if req.contains("file.append") {
                Some(vec![])
            } else if req.contains("file.delete") {
                Some(vec![REPLY_ERR, b'x'])
            } else {
                ok("not json")
            }
        });
        let p = WebPlatform::new(h);
        assert_eq!(p.file_info("/x").unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(p.list_dir("/x").unwrap_err().kind(), io::ErrorKind::InvalidData);
        let e = p.read_file("/x").unwrap_err();
        assert_eq!((e.kind(), e.to_string()), (io::ErrorKind::InvalidData, "line 1 is not valid UTF-8".to_string()));
        assert_eq!(p.read_lines("/x", 1, 1).unwrap_err().to_string(), "line 1 is not valid UTF-8");
        assert_eq!(p.write_bytes("/x", b"", true).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(p.write_file("/x", "").unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(p.append_file("/x", "").unwrap_err().kind(), io::ErrorKind::InvalidData);
        let e = p.delete_file("/x").unwrap_err();
        assert_eq!((e.kind(), e.to_string()), (io::ErrorKind::Other, "x".to_string()));
        assert!(!p.file_exists("/x"));
        assert_eq!(p.env("X"), None);
        native_host::remove(h);
    }

    #[test]
    fn no_host_means_unavailable() {
        let p = WebPlatform::new(test_handle());
        let e = p.read_file("/x").unwrap_err();
        assert_eq!((e.kind(), e.to_string()), (io::ErrorKind::Unsupported, FILE_IO_UNAVAILABLE.to_string()));
        assert!(!p.file_exists("/x"));
        assert_eq!(p.env("PATH"), None);
        let r = HttpRequest { method: "GET".into(), url: "http://x".into(), headers: vec![], body: None, timeout_ms: 0 };
        assert_eq!(p.http_request(&r).unwrap_err(), "HTTP request failed: HTTP is not available in this environment");
    }

    /// A host that serves `bytes` for `file.readAt` (by offset and length) and records every
    /// request.
    fn serving(bytes: Vec<u8>) -> (u32, Arc<Scripted>) {
        with_host(move |req| {
            let v = codec::parse(req).unwrap();
            let o = v.as_object().unwrap().snapshot();
            let f = Fields::new(&o, "test");
            let offset = usize::try_from(f.integer("offset").unwrap().unwrap()).unwrap().min(bytes.len());
            let length = usize::try_from(f.integer("length").unwrap().unwrap()).unwrap();
            Some([&[REPLY_OK][..], &bytes[offset..(offset + length).min(bytes.len())]].concat())
        })
    }

    /// The same windows and whole-file reads as the native platform, file for file — both read
    /// a file's bytes and decode them (Java `LineReader.window`, `TextEncoding.decode`).
    #[test]
    fn read_lines_and_read_file_match_the_default_platform() {
        use propertee_core::host::DefaultPlatform;
        let dir = std::env::temp_dir().join(format!("propertee-wasm-lines-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut long = vec![b'x'; (1 << 20) + 3];
        long.extend_from_slice("é\nlast".as_bytes());
        let texts: [&[u8]; 10] = [
            b"",
            b"a",
            b"a\n",
            b"\n\n",
            b"x\r\ny\rz\n\nw",
            b"l1\nl2\nl3\nl4\n",
            "é😀\r\n\u{feff}b".as_bytes(),
            b"ok\n\xff\nthird\n",
            b"ok\r\xe4\xb8",
            &long,
        ];
        for (i, text) in texts.iter().enumerate() {
            let path = dir.join(format!("f{i}.txt"));
            std::fs::write(&path, text).unwrap();
            let path = path.to_string_lossy().to_string();
            let (h, _) = serving(text.to_vec());
            let web = WebPlatform::new(h);
            let native = DefaultPlatform::new();
            let shown = |r: io::Result<Vec<String>>| r.map_err(|e| e.to_string());
            for (start, count) in [(1, u64::MAX), (1, 1), (2, 2), (3, u64::MAX), (10, 1)] {
                assert_eq!(
                    shown(web.read_lines(&path, start, count)),
                    shown(native.read_lines(&path, start, count)),
                    "{i} start {start} count {count}"
                );
            }
            let file = |r: io::Result<String>| r.map_err(|e| e.to_string());
            assert_eq!(file(web.read_file(&path)), file(native.read_file(&path)), "{i}");
            native_host::remove(h);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_bytes_sends_the_bytes() {
        let (h, host) = with_host(|_| ok("null"));
        let p = WebPlatform::new(h);
        p.write_bytes("/a b.txt", &[0xc7, 0xd1, 0x0a], true).unwrap();
        p.write_bytes("/e.txt", &[], false).unwrap();
        native_host::remove(h);
        assert_eq!(
            *lock(&host.calls),
            [
                r#"{"op":"file.writeBytes","path":"/a b.txt","append":true,"bytes":[199,209,10]}"#,
                r#"{"op":"file.writeBytes","path":"/e.txt","append":false,"bytes":[]}"#
            ]
        );
    }

    #[test]
    fn module_resolution() {
        let (h, host) = with_host(|req| {
            if req.contains("\"missing\"") {
                ok("null")
            } else if req.contains("\"denied\"") {
                err("Resolution", "Module 'denied' is not allowed")
            } else if req.contains("\"broken\"") {
                err("Other", "disk on fire")
            } else if req.contains("\"bare\"") {
                ok(r#"{"source":"function f() do end","version":null}"#)
            } else {
                ok(r#"{"moduleId":"util.file","version":2,"sourceId":"fixture:util/file.2.tee","source":"function f() do end"}"#)
            }
        });
        let r = WebResolver::new(h);
        let got = r.resolve(&ModuleRequest { module_id: "util.file".into(), version: None }).unwrap().unwrap();
        assert_eq!(
            got,
            ModuleSource {
                module_id: "util.file".into(),
                version: Some(2),
                source_id: "fixture:util/file.2.tee".into(),
                source: "function f() do end".into()
            }
        );
        let bare = r.resolve(&ModuleRequest { module_id: "bare".into(), version: Some(3) }).unwrap().unwrap();
        assert_eq!((bare.module_id.as_str(), bare.version, bare.source_id.as_str()), ("bare", None, "bare"));
        assert_eq!(r.resolve(&ModuleRequest { module_id: "missing".into(), version: Some(1) }).unwrap(), None);
        assert_eq!(
            r.resolve(&ModuleRequest { module_id: "denied".into(), version: None }).unwrap_err(),
            ResolveError::Resolution("Module 'denied' is not allowed".into())
        );
        assert_eq!(
            r.resolve(&ModuleRequest { module_id: "broken".into(), version: None }).unwrap_err(),
            ResolveError::Other("disk on fire".into())
        );
        let calls = lock(&host.calls).clone();
        assert_eq!(calls[0], r#"{"op":"module.resolve","moduleId":"util.file","version":null}"#);
        assert_eq!(calls[2], r#"{"op":"module.resolve","moduleId":"missing","version":1}"#);
        native_host::remove(h);
        assert!(WebResolver::new(test_handle()).resolve(&ModuleRequest { module_id: "x".into(), version: None }).is_err());
    }

    #[test]
    fn host_clock_reads_the_imports() {
        let c = HostClock;
        let a = c.monotonic_ns();
        let b = c.monotonic_ns();
        assert!(b >= a);
        assert!(c.wall_ms() > 1_600_000_000_000);
        assert_eq!(c.local_offset_minutes(0), 0);
        assert!(!c.advance_idle(u64::MAX), "a real clock never jumps");
    }
}
