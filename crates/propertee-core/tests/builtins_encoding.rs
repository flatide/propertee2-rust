//! File encodings (spec v0.43.0) — what fixture 197 cannot pin: the bytes on disk, `FILE_LINES`'
//! runtime errors (they name the temporary path), and which of a provider's methods a call
//! reaches. Port of Java `FileEncodingTest` (0.57.0), whose expected texts these are; its halves
//! that run the v1 façade's provider (TeeBox's) have no counterpart here (the v1 façade is not
//! ported).
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::host::{DirEntry, FileStat, HttpRequest, HttpResponse, PlatformProvider};
use propertee_core::value::encoding::TextEncoding;
use propertee_core::value::{Obj, Text, Value};
use propertee_core::Engine;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("pt-encoding-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&p).unwrap();
        Dir(fs::canonicalize(p).unwrap())
    }

    fn d(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }

    fn path(&self, name: &str) -> String {
        format!("{}/{name}", self.d())
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }

    /// The script through the default platform, with `d` the directory (Java `cli`).
    fn run(&self, script: &str) -> String {
        let mut props = Obj::new();
        props.insert("d", Value::from(self.d()));
        Engine::new().run(script, &props).expect("run")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn encode(name: &str, text: &str) -> Vec<u8> {
    TextEncoding::of(name).unwrap().encode(&Text::from(text)).unwrap()
}

#[test]
fn the_provider_reads_and_writes_the_bytes() {
    let dir = Dir::new();
    let script = r#"text = "한글 ABC\r\n둘째 줄\n"
PRINT(WRITE_FILE(d + "/k.txt", text, "EUC-KR").ok, UNWRAP(FILE_INFO(d + "/k.txt")).size)
PRINT(UNWRAP(READ_FILE(d + "/k.txt", "euc-kr")) == text)
PRINT(UNWRAP(READ_LINES(d + "/k.txt", "CP949")), UNWRAP(READ_LINES(d + "/k.txt", 2, 1, "CP949")))
PRINT(APPEND_FILE(d + "/k.txt", "똠\n", "CP949").ok, WRITE_LINES(d + "/l.txt", ["가", "나"], "EUC-KR").ok)
loop n, line in FILE_LINES(d + "/k.txt", "MS949") do
    PRINT(n, line)
end
PRINT(LEN(FILE_LINES(d + "/l.txt", "EUC-KR")), FILE_LINES(d + "/l.txt", "EUC-KR"))
PRINT(REPLACE(READ_FILE(d + "/k.txt", "EUC-KR").value, d, ""))
PRINT(REPLACE(READ_LINES(d + "/k.txt", 3, "US-ASCII").value, d, ""))
PRINT(REPLACE(WRITE_FILE(d + "/l.txt", "a😀", "EUC-KR").value, d, ""))
PRINT(REPLACE(APPEND_FILE(d + "/l.txt", "ü", "EUC-KR").value, d, ""))
PRINT(READ_FILE(d + "/k.txt", "UTF-16").value, WRITE_FILE(d + "/n.txt", "x", "nope").value)
PRINT(FILE_EXISTS(d + "/n.txt"))
"#;
    let expected = "true 18
true
[ '한글 ABC', '둘째 줄' ] [ '둘째 줄' ]
true true
1 한글 ABC
2 둘째 줄
3 똠
2 [ '가', '나' ]
READ_FILE() cannot read '/k.txt': line 3 is not valid EUC-KR
READ_LINES() cannot read '/k.txt': line 3 is not valid US-ASCII
WRITE_FILE() cannot write '/l.txt': '😀' (U+1F600) is not in EUC-KR
APPEND_FILE() cannot write '/l.txt': 'ü' (U+00FC) is not in EUC-KR
READ_FILE() unsupported encoding 'UTF-16' WRITE_FILE() unsupported encoding 'nope'
false
";
    assert_eq!(dir.run(script), expected);
    let k = [encode("EUC-KR", "한글 ABC\r\n둘째 줄\n"), encode("CP949", "똠\n")].concat();
    assert_eq!(dir.bytes("k.txt"), k);
    assert_eq!(dir.bytes("l.txt"), encode("EUC-KR", "가\n나\n")); // the failed writes wrote nothing
}

#[test]
fn file_lines_fails_at_the_line_that_is_not_valid() {
    let dir = Dir::new();
    fs::write(dir.0.join("mixed.txt"), [encode("EUC-KR", "하나\n둘\n"), encode("CP949", "똠\n넷\n")].concat()).unwrap();
    let mixed = dir.path("mixed.txt");
    let error = format!("FILE_LINES() cannot read '{mixed}': line 3 is not valid EUC-KR\n");
    let looped = "loop n, line in FILE_LINES(d + \"/mixed.txt\", \"EUC-KR\") do\n    PRINT(n, line)\nend\n";
    assert_eq!(dir.run(looped), format!("1 하나\n2 둘\nRuntime error: Runtime Error at line 1:1: {error}"));
    assert_eq!(dir.run("PRINT(LEN(FILE_LINES(d + \"/mixed.txt\", \"EUC-KR\")))\n"), format!("Runtime error: Runtime Error at line 1:7: {error}"));
    assert_eq!(dir.run("x = FILE_LINES(d + \"/mixed.txt\", \"CP949\")\nPRINT(LEN(x), x.4)\n"), "4 넷\n");
    // a name the runtime cannot use fails at the call, before the file is looked at
    assert_eq!(
        dir.run("x = FILE_LINES(d + \"/missing.txt\", \"UTF-16\")\n"),
        "Runtime error: Runtime Error at line 1:5: FILE_LINES() unsupported encoding 'UTF-16'\n"
    );
    assert_eq!(
        dir.run("x = FILE_LINES(d + \"/missing.txt\", \"EUC-KR\")\n"),
        format!("Runtime error: Runtime Error at line 1:5: FILE_LINES() cannot read '{}': no such file\n", dir.path("missing.txt"))
    );
}

#[test]
fn a_file_that_is_not_there_fails_as_it_does_without_an_encoding() {
    let dir = Dir::new();
    let script = r#"PRINT(READ_FILE(d + "/missing.txt", "EUC-KR").value == READ_FILE(d + "/missing.txt").value)
PRINT(READ_LINES(d + "/missing.txt", "EUC-KR").value == READ_LINES(d + "/missing.txt").value)
PRINT(REPLACE(READ_FILE(d + "/missing.txt", "EUC-KR").value, d, ""))
PRINT(WRITE_FILE(d + "/no/dir.txt", "x", "EUC-KR").ok, APPEND_FILE(d + "/no/dir.txt", "x", "EUC-KR").ok)
PRINT(READ_FILE(d, "EUC-KR").ok, READ_LINES(d, "EUC-KR").ok, WRITE_FILE(d, "x", "EUC-KR").ok)
"#;
    assert_eq!(dir.run(script), "true\ntrue\nNo such file or directory: /missing.txt\nfalse false\nfalse false false\n");
}

/// UTF-8 as the spec has it: READ_FILE returns the content as it is, and a file that is not
/// valid UTF-8 is an error naming the line.
#[test]
fn utf8_is_read_strictly_and_exactly() {
    let dir = Dir::new();
    fs::write(dir.0.join("crlf.txt"), "a\r\nb\r\n").unwrap();
    fs::write(dir.0.join("one.txt"), "v1.2.3\n").unwrap();
    fs::write(dir.0.join("bom.json"), "\u{feff}{\"k\": 7}\r\n").unwrap();
    fs::write(dir.0.join("mixed.txt"), [b"one\ntwo\n".to_vec(), encode("EUC-KR", "셋\n"), b"four\n".to_vec()].concat()).unwrap();
    let script = r#"PRINT(JSON_FORMAT(UNWRAP(READ_FILE(d + "/crlf.txt"))), JSON_FORMAT(UNWRAP(READ_FILE(d + "/one.txt", "UTF-8"))))
PRINT(UNWRAP(READ_LINES(d + "/crlf.txt")), UNWRAP(READ_LINES(d + "/one.txt", "utf8")))
PRINT(UNWRAP(READ_JSON_FILE(d + "/bom.json")).k, LEN(UNWRAP(READ_FILE(d + "/bom.json"))))
PRINT(REPLACE(READ_FILE(d + "/mixed.txt").value, d, ""))
PRINT(REPLACE(READ_LINES(d + "/mixed.txt").value, d, ""))
PRINT(REPLACE(READ_JSON_FILE(d + "/mixed.txt").value, d, ""))
PRINT(UNWRAP(READ_LINES(d + "/mixed.txt", 1, 2)), UNWRAP(READ_LINES(d + "/mixed.txt", 4)))
PRINT(WRITE_FILE(d + "/copy.txt", UNWRAP(READ_FILE(d + "/crlf.txt"))).ok)
"#;
    let expected = r#""a\r\nb\r\n" "v1.2.3\n"
[ 'a', 'b' ] [ 'v1.2.3' ]
7 11
READ_FILE() cannot read '/mixed.txt': line 3 is not valid UTF-8
READ_LINES() cannot read '/mixed.txt': line 3 is not valid UTF-8
READ_JSON_FILE() cannot read '/mixed.txt': line 3 is not valid UTF-8
[ 'one', 'two' ] [ 'four' ]
true
"#;
    assert_eq!(dir.run(script), expected);
    assert_eq!(dir.bytes("copy.txt"), dir.bytes("crlf.txt"));
}

#[test]
fn the_encoding_must_be_a_string() {
    let dir = Dir::new();
    for call in ["READ_FILE(d, 5)", "READ_LINES(d, 1, 2, 3)", "WRITE_FILE(d, \"x\", 5)", "WRITE_LINES(d, [\"x\"], true)", "APPEND_FILE(d, \"x\", [])", "FILE_LINES(d, {})"] {
        let name = &call[..call.find('(').unwrap()];
        assert_eq!(
            dir.run(&format!("x = {call}\n")),
            format!("Runtime error: Runtime Error at line 1:5: {name}() requires a string argument\n"),
            "{call}"
        );
    }
    // in READ_LINES only a string in the last place is the encoding
    assert_eq!(dir.run("PRINT(READ_LINES(d, \"EUC-KR\", 1).value)\n"), "READ_LINES start must be a positive integer\n");
}

/// Files as byte vectors in a map; its text methods only record that they were called.
#[derive(Default)]
struct InMemory {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    text_calls: Mutex<Vec<&'static str>>,
}

impl InMemory {
    fn text_call(&self, name: &'static str) {
        self.text_calls.lock().unwrap().push(name);
    }

    fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(path).cloned()
    }
}

fn no_such_file(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, propertee_core::host::FileError::new(path))
}

impl PlatformProvider for InMemory {
    fn env(&self, _name: &str) -> Option<String> {
        None
    }
    fn file_exists(&self, path: &str) -> bool {
        self.files.lock().unwrap().contains_key(path)
    }
    fn mkdir(&self, _path: &str) -> io::Result<()> {
        Ok(())
    }
    fn write_file(&self, _path: &str, _content: &str) -> io::Result<()> {
        self.text_call("write_file");
        Ok(())
    }
    fn append_file(&self, _path: &str, _content: &str) -> io::Result<()> {
        self.text_call("append_file");
        Ok(())
    }
    fn write_bytes(&self, path: &str, bytes: &[u8], append: bool) -> io::Result<()> {
        let mut files = self.files.lock().unwrap();
        let file = files.entry(path.to_string()).or_default();
        if !append {
            file.clear();
        }
        file.extend_from_slice(bytes);
        Ok(())
    }
    fn read_lines(&self, _path: &str, _start: u64, _count: u64) -> io::Result<Vec<String>> {
        self.text_call("read_lines");
        Ok(Vec::new())
    }
    fn read_file(&self, _path: &str) -> io::Result<String> {
        self.text_call("read_file");
        Ok(String::new())
    }
    fn file_info(&self, path: &str) -> io::Result<FileStat> {
        let bytes = self.file(path).ok_or_else(|| no_such_file(path))?;
        Ok(FileStat { kind: "file".into(), size: bytes.len() as u64, modified: 1 })
    }
    fn list_dir(&self, _path: &str) -> io::Result<Vec<DirEntry>> {
        Ok(Vec::new())
    }
    fn delete_file(&self, path: &str) -> io::Result<()> {
        self.files.lock().unwrap().remove(path);
        Ok(())
    }
    fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        let bytes = self.file(path).ok_or_else(|| no_such_file(path))?;
        let Some(rest) = bytes.get(offset as usize..).filter(|r| !r.is_empty()) else {
            return Ok(None);
        };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(Some(n))
    }
    fn http_request(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        Ok(HttpResponse { status: 200, body: String::new(), headers: Vec::new() })
    }
}

/// UTF-8 — named or not — goes through the provider's own text methods, as it always has;
/// another encoding goes through its byte-level ones, so a provider that keeps files somewhere
/// else serves both.
#[test]
fn another_encoding_goes_through_the_providers_bytes() {
    let provider = Arc::new(InMemory::default());
    let mut engine = Engine::new();
    engine.set_platform(provider.clone());
    let script = r#"WRITE_FILE("/v/k.txt", "한글\n", "EUC-KR")
APPEND_FILE("/v/k.txt", "둘\n", "EUC-KR")
WRITE_LINES("/v/l.txt", ["가"], "CP949")
PRINT(UNWRAP(READ_FILE("/v/k.txt", "EUC-KR")) == "한글\n둘\n", UNWRAP(READ_LINES("/v/k.txt", 2, "EUC-KR")))
loop line in FILE_LINES("/v/l.txt", "CP949") do
    PRINT(line)
end
PRINT(READ_FILE("/v/none.txt", "EUC-KR").value)
"#;
    assert_eq!(engine.run(script, &Obj::new()).unwrap(), "true [ '둘' ]\n가\nNo such file or directory: /v/none.txt\n");
    assert_eq!(provider.file("/v/k.txt").unwrap(), encode("EUC-KR", "한글\n둘\n"));
    assert_eq!(provider.file("/v/l.txt").unwrap(), encode("EUC-KR", "가\n"));
    assert!(provider.text_calls.lock().unwrap().is_empty());

    let utf8 = r#"WRITE_FILE("/v/u.txt", "한글\n")
WRITE_FILE("/v/u.txt", "한글\n", "UTF-8")
APPEND_FILE("/v/u.txt", "둘\n", "utf8")
WRITE_LINES("/v/u.txt", ["가"], "UTF-8")
PRINT(READ_FILE("/v/u.txt", "UTF-8").ok, READ_FILE("/v/u.txt").ok, READ_LINES("/v/u.txt", "UTF-8").ok)
"#;
    assert_eq!(engine.run(utf8, &Obj::new()).unwrap(), "true true true\n");
    assert_eq!(
        *provider.text_calls.lock().unwrap(),
        ["write_file", "write_file", "append_file", "write_file", "read_file", "read_file", "read_lines"]
    );
    assert!(provider.file("/v/u.txt").is_none()); // the text methods of this provider keep nothing
}

/// The trait's default `write_bytes` writes the file directly, as Java's default `writeBytes`
/// does, with the default platform's errors.
#[test]
fn the_default_write_bytes_writes_the_file() {
    struct OnlyText;
    impl PlatformProvider for OnlyText {
        fn env(&self, _name: &str) -> Option<String> {
            None
        }
        fn file_exists(&self, _path: &str) -> bool {
            false
        }
        fn mkdir(&self, _path: &str) -> io::Result<()> {
            Ok(())
        }
        fn write_file(&self, _path: &str, _content: &str) -> io::Result<()> {
            Ok(())
        }
        fn append_file(&self, _path: &str, _content: &str) -> io::Result<()> {
            Ok(())
        }
        fn read_lines(&self, _path: &str, _start: u64, _count: u64) -> io::Result<Vec<String>> {
            Ok(Vec::new())
        }
        fn file_info(&self, path: &str) -> io::Result<FileStat> {
            Err(no_such_file(path))
        }
        fn list_dir(&self, _path: &str) -> io::Result<Vec<DirEntry>> {
            Ok(Vec::new())
        }
        fn delete_file(&self, _path: &str) -> io::Result<()> {
            Ok(())
        }
        fn read_at(&self, _path: &str, _offset: u64, _buf: &mut [u8]) -> io::Result<Option<usize>> {
            Ok(None)
        }
        fn http_request(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
            Err("no".into())
        }
    }
    let dir = Dir::new();
    OnlyText.write_bytes(&dir.path("b.txt"), b"\xc7\xd1", false).unwrap();
    OnlyText.write_bytes(&dir.path("b.txt"), b"\n", true).unwrap();
    assert_eq!(dir.bytes("b.txt"), b"\xc7\xd1\n");
    let e = OnlyText.write_bytes(&dir.path("no/b.txt"), b"x", false).unwrap_err();
    assert_eq!(propertee_core::host::file_error_message(&e), format!("No such file or directory: {}", dir.path("no/b.txt")));
}
