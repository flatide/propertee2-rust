//! Shared helpers for the `builtins_*` tests, included by each with
//! `#[path = "builtins_support.rs"] mod support;` (as its own test target it only checks itself).
//!
//! - [`FsPlatform`]: a `PlatformProvider` over `std::fs` whose errors are Java NIO's
//!   (`NoSuchFileException` on the path, …) — `DefaultPlatform` belongs to another module.
//! - [`FakeClock`]: settable wall time and zone offset.
//! - Value builders ([`int`], [`dec`], [`s`], [`arr`], [`obj`], [`j`]) and [`show`] (a precise,
//!   type-revealing rendering: `1` vs `1.0`, Result brand as `R{…}`).
#![allow(dead_code)]

use propertee_core::builtin::{Builtins, BuiltinsConfig};
use propertee_core::coop::Clock;
use propertee_core::host::{DirEntry, FileError, FileStat, HttpRequest, HttpResponse, PlatformProvider};
use propertee_core::task::{TaskRunner, UnsupportedTaskRunner};
use propertee_core::value::{format, json, Obj, Value};
use propertee_core::TeeError;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

// ---- values -----------------------------------------------------------------------------------------

pub fn int(i: i32) -> Value {
    Value::from(i)
}
pub fn dec(d: f64) -> Value {
    Value::Dec(d)
}
pub fn s(x: &str) -> Value {
    Value::from(x)
}
pub fn arr(items: Vec<Value>) -> Value {
    Value::array(items)
}
pub fn obj(kv: Vec<(&str, Value)>) -> Value {
    let mut o = Obj::new();
    for (k, v) in kv {
        o.insert(k, v);
    }
    Value::object(o)
}
/// A value from JSON text (`1` is an integer, `1.0` a decimal).
pub fn j(text: &str) -> Value {
    json::parse(text).unwrap_or_else(|e| panic!("bad test JSON {text}: {e}"))
}

/// A precise rendering: integers `1`, decimals `d1.0` (Rust `{:?}`), strings JSON-quoted,
/// objects `{"k":v}`, genuine Results `R{…}`, arrays `[…]` (a FILE_LINES array is loaded).
pub fn show(v: &Value) -> String {
    let mut out = String::new();
    show_into(v, &mut out);
    out
}

fn show_into(v: &Value, out: &mut String) {
    match v {
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Dec(d) => out.push_str(&format!("d{d:?}")),
        Value::Str(_) => out.push_str(&format::json(v).expect("json of a string")),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Null => out.push_str("null"),
        Value::Object(o) => {
            out.push_str(if o.is_result() { "R{" } else { "{" });
            for (i, (k, x)) in o.entries().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format::json(&Value::Str(k.clone().into())).expect("json key"));
                out.push(':');
                show_into(x, out);
            }
            out.push('}');
        }
        Value::Array(_) => {
            out.push('[');
            let items = v.as_array().expect("readable array").unwrap_or_default();
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                show_into(x, out);
            }
            out.push(']');
        }
    }
}

/// `TO_STRING`-style display (what `PRINT` shows).
pub fn display(v: &Value) -> String {
    format::display(v).expect("displayable")
}

// ---- a registry -------------------------------------------------------------------------------------

/// The full catalog over the given platform/runner/clock.
pub fn builtins_with(platform: Arc<dyn PlatformProvider>, runner: Arc<dyn TaskRunner>, clock: Arc<dyn Clock>) -> Builtins {
    Builtins::standard(BuiltinsConfig {
        platform,
        task_runner: runner,
        clock,
        run_id: None,
        file_lines_load_limit: 0,
        file_lines_max_line: 0,
        abort: None,
    })
}

/// The full catalog over [`FsPlatform`], [`UnsupportedTaskRunner`] and a [`FakeClock`].
pub fn builtins() -> Builtins {
    builtins_with(Arc::new(FsPlatform::new()), Arc::new(UnsupportedTaskRunner), Arc::new(FakeClock::new(1_760_000_000_000, 540)))
}

pub fn call(b: &Builtins, name: &str, args: Vec<Value>) -> Value {
    b.invoke(name, args).unwrap_or_else(|e| panic!("{name}: unexpected error: {}", e.message))
}

pub fn err(b: &Builtins, name: &str, args: Vec<Value>) -> String {
    match b.invoke(name, args) {
        Ok(v) => panic!("{name}: expected an error, got {}", show(&v)),
        Err(e) => {
            assert_eq!(e.line, -1, "builtin errors are positionless");
            e.message
        }
    }
}

pub fn try_call(b: &Builtins, name: &str, args: Vec<Value>) -> Result<Value, TeeError> {
    b.invoke(name, args)
}

// ---- a clock ------------------------------------------------------------------------------------------

/// Wall time and zone offset under the test's control; monotonic time follows wall time.
pub struct FakeClock {
    pub wall: AtomicI64,
    pub offset_minutes: AtomicI64,
}

impl FakeClock {
    pub fn new(wall_ms: i64, offset_minutes: i32) -> FakeClock {
        FakeClock { wall: AtomicI64::new(wall_ms), offset_minutes: AtomicI64::new(i64::from(offset_minutes)) }
    }
    pub fn set(&self, wall_ms: i64, offset_minutes: i32) {
        self.wall.store(wall_ms, Ordering::SeqCst);
        self.offset_minutes.store(i64::from(offset_minutes), Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn monotonic_ns(&self) -> u64 {
        (self.wall.load(Ordering::SeqCst) as u64).wrapping_mul(1_000_000)
    }
    fn wall_ms(&self) -> i64 {
        self.wall.load(Ordering::SeqCst)
    }
    fn local_offset_minutes(&self, _epoch_ms: i64) -> i32 {
        self.offset_minutes.load(Ordering::SeqCst) as i32
    }
}

// ---- a filesystem platform ------------------------------------------------------------------------

/// A `PlatformProvider` over `std::fs` with Java NIO's errors (enough for the builtins' error
/// Results to look like Java's), a settable environment, and canned HTTP responses.
pub struct FsPlatform {
    pub env: Mutex<HashMap<String, String>>,
    /// URL → response (or transport failure); unknown URLs fail like a refused connection.
    pub http: Mutex<HashMap<String, Result<HttpResponse, String>>>,
    pub requests: Mutex<Vec<HttpRequest>>,
    /// `file_info` calls that pretend the file vanished after `file_exists` said it was there.
    pub vanish_after_exists: AtomicUsize,
    pub read_at_calls: AtomicUsize,
}

impl Default for FsPlatform {
    fn default() -> Self {
        FsPlatform::new()
    }
}

impl FsPlatform {
    pub fn new() -> FsPlatform {
        FsPlatform {
            env: Mutex::new(HashMap::new()),
            http: Mutex::new(HashMap::new()),
            requests: Mutex::new(Vec::new()),
            vanish_after_exists: AtomicUsize::new(0),
            read_at_calls: AtomicUsize::new(0),
        }
    }
}

/// Java's `Path.of("")` is the working directory.
fn p(path: &str) -> PathBuf {
    if path.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(path)
    }
}

/// An `io::Error` as Java NIO throws it: `NoSuchFileException`/`AccessDeniedException`/
/// `FileAlreadyExistsException` on the path (a [`FileError`] without a reason), a
/// `FileSystemException` with the OS reason for a file where a directory is expected; others
/// the OS reason alone.
fn nio(e: io::Error, path: &str) -> io::Error {
    let file = FileError::new(path);
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied | io::ErrorKind::AlreadyExists => io::Error::new(e.kind(), file),
        io::ErrorKind::NotADirectory => io::Error::new(e.kind(), file.with_reason("Not a directory")),
        io::ErrorKind::IsADirectory => io::Error::new(e.kind(), "Is a directory"),
        io::ErrorKind::InvalidData => io::Error::new(e.kind(), "Input length = 1"),
        _ => io::Error::new(e.kind(), e.to_string()),
    }
}

fn utf8(bytes: Vec<u8>) -> io::Result<String> {
    String::from_utf8(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Input length = 1"))
}

/// `Files.lines` splitting: `\n`, `\r\n`, `\r`; no empty last line after a final terminator.
fn split_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => out.push(std::mem::take(&mut cur)),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn millis(m: &std::fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

impl PlatformProvider for FsPlatform {
    fn env(&self, name: &str) -> Option<String> {
        self.env.lock().unwrap().get(name).cloned()
    }

    fn file_exists(&self, path: &str) -> bool {
        p(path).exists()
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        let target = p(path);
        if target.is_dir() {
            return Ok(());
        }
        std::fs::create_dir_all(&target).map_err(|e| nio(e, path))
    }

    fn write_file(&self, path: &str, content: &str) -> io::Result<()> {
        std::fs::write(p(path), content).map_err(|e| nio(e, path))
    }

    fn append_file(&self, path: &str, content: &str) -> io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p(path)).map_err(|e| nio(e, path))?;
        f.write_all(content.as_bytes()).map_err(|e| nio(e, path))
    }

    fn read_lines(&self, path: &str, start: u64, count: u64) -> io::Result<Vec<String>> {
        let text = self.read_file(path)?;
        let skip = usize::try_from(start.saturating_sub(1)).unwrap_or(usize::MAX);
        let take = usize::try_from(count).unwrap_or(usize::MAX);
        Ok(split_lines(&text).into_iter().skip(skip).take(take).collect())
    }

    fn read_file(&self, path: &str) -> io::Result<String> {
        utf8(std::fs::read(p(path)).map_err(|e| nio(e, path))?)
    }

    fn file_info(&self, path: &str) -> io::Result<FileStat> {
        if self.vanish_after_exists.load(Ordering::SeqCst) > 0 {
            self.vanish_after_exists.fetch_sub(1, Ordering::SeqCst);
            return Err(io::Error::new(io::ErrorKind::NotFound, FileError::new(path)));
        }
        let m = std::fs::metadata(p(path)).map_err(|e| nio(e, path))?;
        let dir = m.is_dir();
        Ok(FileStat { kind: if dir { "dir" } else { "file" }.to_string(), size: if dir { 0 } else { m.len() }, modified: millis(&m) })
    }

    fn list_dir(&self, path: &str) -> io::Result<Vec<DirEntry>> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(p(path)).map_err(|e| nio(e, path))? {
            let e = e?;
            let m = e.metadata()?;
            let dir = m.is_dir();
            out.push(DirEntry {
                name: e.file_name().to_string_lossy().into_owned(),
                kind: if dir { "dir" } else { "file" }.to_string(),
                size: if dir { 0 } else { m.len() },
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    fn delete_file(&self, path: &str) -> io::Result<()> {
        if p(path).is_dir() {
            return Err(io::Error::other(format!("is a directory: {path}")));
        }
        std::fs::remove_file(p(path)).map_err(|e| nio(e, path))
    }

    fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        use std::io::{Read, Seek, SeekFrom};
        self.read_at_calls.fetch_add(1, Ordering::SeqCst);
        let mut f = std::fs::File::open(p(path)).map_err(|e| nio(e, path))?;
        f.seek(SeekFrom::Start(offset))?;
        let mut done = 0;
        while done < buf.len() {
            let n = f.read(&mut buf[done..])?;
            if n == 0 {
                break;
            }
            done += n;
        }
        Ok(if done == 0 { None } else { Some(done) })
    }

    fn http_request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.requests.lock().unwrap().push(request.clone());
        match self.http.lock().unwrap().get(&request.url) {
            Some(r) => r.clone(),
            None => Err("HTTP request failed: Connection refused".to_string()),
        }
    }
}

// ---- temp dirs ------------------------------------------------------------------------------------

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// A fresh temporary directory, removed when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("propertee-builtins-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
    pub fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
    pub fn root(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn support_helpers_render_precisely() {
    assert_eq!(show(&j(r#"{"a":[1,1.0,"x",null,true]}"#)), r#"{"a":[1,d1.0,"x",null,true]}"#);
    assert_eq!(split_lines("a\r\nb\rc\n\nd"), vec!["a", "b", "c", "", "d"]);
    assert_eq!(split_lines("a\n"), vec!["a"]);
}
