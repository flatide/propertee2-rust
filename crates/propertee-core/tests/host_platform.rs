//! `DefaultPlatform` file/ENV operations (Java `host/DefaultPlatformProvider` +
//! `PlatformProvider.readAt`). An error has two texts, both as observed from the Java reference
//! (`dist/propertee2.jar`) on the same scenarios: its own (`to_string()`, Java NIO's
//! `getMessage()`, which `FILE_LINES` and the command line print) and the one the
//! Result-returning file builtins print since spec v0.27.0 (`file_error_message`, Java
//! `FileErrors.message`: the reason first). `FileIoErrorTest` is ported at the platform level.
#![cfg(not(target_arch = "wasm32"))]
#![cfg(unix)]

use propertee_core::host::{file_error_message, DefaultPlatform, PlatformProvider};
use propertee_core::value::encoding::Mismatch;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A fresh temp directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "propertee-host-{tag}-{}-{}-{nanos}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        // Canonical, so messages compare against the path Java would print.
        TempDir(fs::canonicalize(&dir).expect("canonical temp dir"))
    }

    fn path(&self, rel: &str) -> String {
        format!("{}/{rel}", self.0.display())
    }

    fn root(&self) -> String {
        self.0.display().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn err<T: std::fmt::Debug>(r: std::io::Result<T>) -> (ErrorKind, String) {
    let e = r.expect_err("expected an error");
    (e.kind(), e.to_string())
}

fn msg<T: std::fmt::Debug>(r: std::io::Result<T>) -> String {
    err(r).1
}

/// What a Result-returning file builtin prints for the error (Java `FileErrors.message`).
fn shown<T: std::fmt::Debug>(r: std::io::Result<T>) -> String {
    file_error_message(&r.expect_err("expected an error"))
}

fn platform() -> DefaultPlatform {
    DefaultPlatform::new()
}

#[test]
fn file_io_error_messages_match_java_nio() {
    let p = platform();
    let t = TempDir::new("errors");
    fs::create_dir_all(t.path("sub")).unwrap();
    fs::write(t.path("sub/f.txt"), "hi\n").unwrap();
    fs::write(t.path("bad.bin"), [0xC3u8, 0x28]).unwrap();
    let missing = t.path("missing.txt");
    let sub = t.path("sub");
    let file = t.path("sub/f.txt");

    // NoSuchFileException: the path; to a script, the reason and the path
    assert_eq!(err(p.read_lines(&missing, 1, u64::MAX)), (ErrorKind::NotFound, missing.clone()));
    assert_eq!(err(p.read_file(&missing)), (ErrorKind::NotFound, missing.clone()));
    assert_eq!(err(p.file_info(&missing)), (ErrorKind::NotFound, missing.clone()));
    assert_eq!(msg(p.list_dir(&t.path("missing"))), t.path("missing"));
    assert_eq!(err(p.delete_file(&missing)), (ErrorKind::NotFound, missing.clone()));
    assert_eq!(msg(p.write_file(&t.path("nodir/x.txt"), "a")), t.path("nodir/x.txt"));
    assert_eq!(msg(p.append_file(&t.path("nodir/x.txt"), "a")), t.path("nodir/x.txt"));
    let no_such = |path: &str| format!("No such file or directory: {path}");
    assert_eq!(shown(p.read_lines(&missing, 1, u64::MAX)), no_such(&missing));
    assert_eq!(shown(p.read_file(&missing)), no_such(&missing));
    assert_eq!(shown(p.file_info(&missing)), no_such(&missing));
    assert_eq!(shown(p.list_dir(&t.path("missing"))), no_such(&t.path("missing")));
    assert_eq!(shown(p.list_dir_matching(&t.path("missing"), Some("*.ice"))), no_such(&t.path("missing")));
    assert_eq!(shown(p.list_dir_names(&t.path("missing"), None)), no_such(&t.path("missing")));
    assert_eq!(shown(p.delete_file(&missing)), no_such(&missing));
    assert_eq!(shown(p.write_file(&t.path("nodir/x.txt"), "a")), no_such(&t.path("nodir/x.txt")));
    assert_eq!(shown(p.append_file(&t.path("nodir/x.txt"), "a")), no_such(&t.path("nodir/x.txt")));
    // reading a directory: the read(2) failure, no path
    assert_eq!(msg(p.read_lines(&sub, 1, u64::MAX)), "Is a directory");
    assert_eq!(msg(p.read_file(&sub)), "Is a directory");
    assert_eq!(shown(p.read_file(&sub)), "Is a directory");
    // a file that is not valid UTF-8: a Mismatch naming the line (spec v0.43.0)
    let not_valid = (ErrorKind::InvalidData, "line 1 is not valid UTF-8".to_string());
    assert_eq!(err(p.read_lines(&t.path("bad.bin"), 1, u64::MAX)), not_valid);
    assert_eq!(err(p.read_file(&t.path("bad.bin"))), not_valid);
    assert_eq!(shown(p.read_file(&t.path("bad.bin"))), not_valid.1);
    assert!(Mismatch::of(&p.read_file(&t.path("bad.bin")).unwrap_err()).is_some());
    assert!(Mismatch::of(&p.read_lines(&t.path("bad.bin"), 1, 1).unwrap_err()).is_some());
    assert!(Mismatch::of(&p.read_file(&missing).unwrap_err()).is_none());
    // NotDirectoryException: the path
    assert_eq!(err(p.list_dir(&file)), (ErrorKind::NotADirectory, file.clone()));
    assert_eq!(shown(p.list_dir(&file)), format!("Not a directory: {file}"));
    assert_eq!(shown(p.list_dir_names(&file, Some("*"))), format!("Not a directory: {file}"));
    // deleteFile's own check, with the path as given
    assert_eq!(msg(p.delete_file(&sub)), format!("is a directory: {sub}"));
    assert_eq!(msg(p.delete_file(&format!("{sub}/"))), format!("is a directory: {sub}/"));
    assert_eq!(shown(p.delete_file(&sub)), format!("is a directory: {sub}"));
    // FileSystemException: "<path>: <strerror>"; to a script, "<strerror>: <path>"
    assert_eq!(msg(p.write_file(&sub, "a")), format!("{sub}: Is a directory"));
    assert_eq!(msg(p.append_file(&sub, "a")), format!("{sub}: Is a directory"));
    assert_eq!(msg(p.write_file(&format!("{file}/x"), "a")), format!("{file}/x: Not a directory"));
    assert_eq!(msg(p.read_lines(&format!("{file}/x"), 1, 1)), format!("{file}/x: Not a directory"));
    assert_eq!(msg(p.delete_file(&format!("{file}/x"))), format!("{file}/x: Not a directory"));
    assert_eq!(shown(p.write_file(&sub, "a")), format!("Is a directory: {sub}"));
    assert_eq!(shown(p.append_file(&sub, "a")), format!("Is a directory: {sub}"));
    assert_eq!(shown(p.write_file(&format!("{file}/x"), "a")), format!("Not a directory: {file}/x"));
    assert_eq!(shown(p.read_lines(&format!("{file}/x"), 1, 1)), format!("Not a directory: {file}/x"));
    assert_eq!(shown(p.delete_file(&format!("{file}/x"))), format!("Not a directory: {file}/x"));
    assert_eq!(shown(p.list_dir(&format!("{file}/x"))), format!("Not a directory: {file}/x"));
    // fileInfo: NoSuchFileException(path as given) whenever Files.exists is false
    assert_eq!(err(p.file_info(&format!("{file}/x"))), (ErrorKind::NotFound, format!("{file}/x")));
    assert_eq!(msg(p.file_info(&format!("{}//nope/", t.root()))), format!("{}//nope/", t.root()));
    assert_eq!(shown(p.file_info(&format!("{}//nope/", t.root()))), no_such(&format!("{}//nope/", t.root())));
    // createDirectories: FileAlreadyExistsException(path), or the failing component
    assert_eq!(err(p.mkdir(&file)), (ErrorKind::AlreadyExists, file.clone()));
    assert_eq!(msg(p.mkdir(&format!("{file}/deeper"))), format!("{file}/deeper: Not a directory"));
    assert_eq!(shown(p.mkdir(&file)), format!("File exists: {file}"));
    assert_eq!(shown(p.mkdir(&format!("{file}/deeper"))), format!("Not a directory: {file}/deeper"));
    // Path.of normalization shows in the messages
    assert_eq!(msg(p.read_lines(&format!("{}//missing.txt/", t.root()), 1, 1)), missing);
    assert_eq!(shown(p.read_lines(&format!("{}//missing.txt/", t.root()), 1, 1)), no_such(&missing));
}

#[test]
fn empty_path_is_the_working_directory() {
    let p = platform();
    assert!(p.file_exists(""));
    assert_eq!(p.file_info("").unwrap().kind, "dir");
    assert!(p.mkdir("").is_ok());
    assert_eq!(msg(p.write_file("", "a")), ": Is a directory");
    assert_eq!(shown(p.write_file("", "a")), "Is a directory: ");
    assert_eq!(msg(p.delete_file("")), "is a directory: ");
    assert_eq!(msg(p.read_file("")), "Is a directory");
    assert_eq!(msg(p.read_lines("", 1, 1)), "Is a directory");
    let here: Vec<String> = p.list_dir("").unwrap().into_iter().map(|e| e.name).collect();
    let dot: Vec<String> = p.list_dir(".").unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(here, dot);
}

/// Privileged runs (root) ignore permissions: those checks are skipped then.
fn permissions_enforced(dir: &Path) -> bool {
    fs::read_dir(dir).is_err()
}

#[test]
fn access_denied_is_the_path() {
    use std::os::unix::fs::PermissionsExt;
    let p = platform();
    let t = TempDir::new("perm");
    let ro = t.path("ro");
    fs::create_dir_all(&ro).unwrap();
    fs::write(t.path("ro/x"), "x").unwrap();
    fs::set_permissions(&ro, fs::Permissions::from_mode(0o000)).unwrap();
    if permissions_enforced(Path::new(&ro)) {
        assert_eq!(err(p.list_dir(&ro)), (ErrorKind::PermissionDenied, ro.clone()));
        assert_eq!(msg(p.read_lines(&t.path("ro/x"), 1, 1)), t.path("ro/x"));
        assert_eq!(msg(p.write_file(&t.path("ro/y"), "a")), t.path("ro/y"));
        assert_eq!(msg(p.mkdir(&t.path("ro/newdir"))), t.path("ro/newdir"));
        assert_eq!(msg(p.delete_file(&t.path("ro/x"))), t.path("ro/x"));
        assert!(!p.file_exists(&t.path("ro/x")));
        // to a script: the reason, then the path
        let denied = |path: &str| format!("Permission denied: {path}");
        assert_eq!(shown(p.list_dir(&ro)), denied(&ro));
        assert_eq!(shown(p.list_dir_names(&ro, None)), denied(&ro));
        assert_eq!(shown(p.read_lines(&t.path("ro/x"), 1, 1)), denied(&t.path("ro/x")));
        assert_eq!(shown(p.read_file(&t.path("ro/x"))), denied(&t.path("ro/x")));
        assert_eq!(shown(p.write_file(&t.path("ro/y"), "a")), denied(&t.path("ro/y")));
        assert_eq!(shown(p.mkdir(&t.path("ro/newdir"))), denied(&t.path("ro/newdir")));
        assert_eq!(shown(p.delete_file(&t.path("ro/x"))), denied(&t.path("ro/x")));
    }
    fs::set_permissions(&ro, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn nul_in_a_path_is_an_error_not_a_crash() {
    let p = platform();
    assert!(!p.file_exists("a\0b"));
    assert_eq!(err(p.read_file("a\0b")), (ErrorKind::InvalidInput, "Nul character not allowed: a\0b".to_string()));
    assert!(p.mkdir("a\0b").is_err());
}

/// Java `FileIoErrorTest.readLinesOnMalformedUtf8ReturnsErrorResult`, platform level: the line
/// that is not valid UTF-8 is named, and a window without it reads.
#[test]
fn read_lines_on_malformed_utf8_returns_error_result() {
    let p = platform();
    let t = TempDir::new("utf8");
    // 0xC3 starts a 2-byte UTF-8 sequence but 0x28 is not a valid continuation byte.
    fs::write(t.path("bad.bin"), [b'o', b'k', b'\n', 0xC3u8, 0x28]).unwrap();
    assert_eq!(msg(p.read_lines(&t.path("bad.bin"), 1, u64::MAX)), "line 2 is not valid UTF-8");
    assert_eq!(msg(p.read_file(&t.path("bad.bin"))), "line 2 is not valid UTF-8");
    assert_eq!(p.read_lines(&t.path("bad.bin"), 1, 1).unwrap(), ["ok"]);
}

/// Java `FileIoErrorTest.readJsonFileErrorsAndBomHandling`, platform level: READ_FILE is
/// content-exact (the BOM is READ_JSON_FILE's business) and a missing file's message names it.
#[test]
fn read_json_file_errors_and_bom_handling() {
    let p = platform();
    let t = TempDir::new("json");
    fs::write(t.path("bom.json"), "\u{FEFF}{\"k\": 7}").unwrap();
    assert_eq!(p.read_file(&t.path("bom.json")).unwrap(), "\u{FEFF}{\"k\": 7}");
    assert!(msg(p.read_file(&t.path("nope.json"))).contains("nope.json"));
}

/// Every kind of malformed UTF-8 — a bad continuation, a sequence cut short by the end, an
/// encoded surrogate, a byte that starts nothing — is the line it is on, through `read_file` and
/// `read_lines` alike (checked against the 0.57.0 jar through READ_FILE and READ_LINES).
#[test]
fn utf8_errors_name_their_line() {
    let p = platform();
    let t = TempDir::new("lengths");
    let cases: [&[u8]; 9] = [
        b"a\xe4\xb8\x41",
        b"a\xe4\x41",
        b"a\xe4",
        b"a\xed\xa0\x80",
        b"a\xf0\x9f\x98\x41",
        b"a\xf0\x9f\x98",
        b"a\xff",
        b"a\xf0\x9f\x41",
        b"a\xed\xa0",
    ];
    for (i, bytes) in cases.iter().enumerate() {
        let path = t.path(&format!("m{i}"));
        fs::write(&path, [b"ok\r".as_slice(), bytes].concat()).unwrap();
        assert_eq!(msg(p.read_file(&path)), "line 2 is not valid UTF-8", "read_file case {i}");
        assert_eq!(msg(p.read_lines(&path, 1, u64::MAX)), "line 2 is not valid UTF-8", "read_lines case {i}");
        assert_eq!(p.read_lines(&path, 1, 1).unwrap(), ["ok"], "read_lines case {i}");
    }
}

/// A window decodes only its own lines (Java `LineReader.window`, 0.57.0): the lines before it
/// are passed over undecoded, and the read stops once it has its lines; a character split across
/// two reads is one.
#[test]
fn read_lines_looks_only_at_its_window() {
    let p = platform();
    let t = TempDir::new("chunks");
    let write = |name: &str, bytes: &[u8]| {
        let path = t.path(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let same_chunk = write("m10", b"ok\n\xff\n");
    assert_eq!(p.read_lines(&same_chunk, 1, 1).unwrap(), ["ok"]);
    assert_eq!(msg(p.read_lines(&same_chunk, 1, 2)), "line 2 is not valid UTF-8");
    assert_eq!(p.read_lines(&same_chunk, 3, 1).unwrap(), Vec::<String>::new());

    let mut second = vec![b'x'; 8190];
    second.extend_from_slice(b"\ny\n\xff\n");
    let second = write("m11", &second);
    assert_eq!(p.read_lines(&second, 2, 1).unwrap(), ["y"]);
    assert_eq!(msg(p.read_lines(&second, 3, 1)), "line 3 is not valid UTF-8");

    let mut later = b"line1\n".to_vec();
    later.extend(std::iter::repeat_n(b'z', 70_000)); // more than a chunk
    later.extend_from_slice(b"\xff\nlast\n");
    let later = write("m12", &later);
    assert_eq!(p.read_lines(&later, 1, 1).unwrap(), ["line1"]);
    assert_eq!(msg(p.read_lines(&later, 1, 2)), "line 2 is not valid UTF-8");
    assert_eq!(p.read_lines(&later, 3, 1).unwrap(), ["last"]);

    let mut split = vec![b'x'; 65535];
    split.extend_from_slice("é\n".as_bytes()); // split across the 64 KiB reads
    let split = write("m14", &split);
    assert_eq!(p.read_lines(&split, 1, u64::MAX).unwrap()[0].chars().count(), 65536);

    let tail = write("m15", b"first\n\xe4");
    assert_eq!(p.read_lines(&tail, 1, 1).unwrap(), ["first"]);
    assert_eq!(msg(p.read_lines(&tail, 1, 2)), "line 2 is not valid UTF-8");
}

#[test]
fn read_lines_windows_and_terminators() {
    let p = platform();
    let t = TempDir::new("lines");
    let path = t.path("test.txt");
    p.write_file(&path, "line1\nline2\nline3\n").unwrap();
    assert_eq!(p.read_lines(&path, 1, u64::MAX).unwrap(), vec!["line1", "line2", "line3"]);
    assert_eq!(p.read_lines(&path, 2, 1).unwrap(), vec!["line2"]);
    assert_eq!(p.read_lines(&path, 3, 5).unwrap(), vec!["line3"]);
    assert_eq!(p.read_lines(&path, 4, 1).unwrap(), Vec::<String>::new());
    assert_eq!(p.read_lines(&path, 1, 0).unwrap(), Vec::<String>::new());
    let mixed = t.path("mixed.txt");
    fs::write(&mixed, b"a\r\nb\rc\n\nd\r\r\ne").unwrap();
    assert_eq!(p.read_lines(&mixed, 1, u64::MAX).unwrap(), vec!["a", "b", "c", "", "d", "", "e"]);
    let empty = t.path("empty.txt");
    fs::write(&empty, b"").unwrap();
    assert_eq!(p.read_lines(&empty, 1, u64::MAX).unwrap(), Vec::<String>::new());
    let only_newline = t.path("nl.txt");
    fs::write(&only_newline, b"\n").unwrap();
    assert_eq!(p.read_lines(&only_newline, 1, u64::MAX).unwrap(), vec![""]);
    let bom = t.path("bom.txt");
    fs::write(&bom, "\u{FEFF}x\ny").unwrap();
    assert_eq!(p.read_lines(&bom, 1, u64::MAX).unwrap(), vec!["\u{FEFF}x", "y"]);
    // a long file is streamed; only the window is kept
    let big = t.path("big.txt");
    let text: String = (1..=50_000).map(|i| format!("row {i}\n")).collect();
    fs::write(&big, text).unwrap();
    assert_eq!(p.read_lines(&big, 49_999, 10).unwrap(), vec!["row 49999", "row 50000"]);
}

#[test]
fn read_file_is_content_exact() {
    let p = platform();
    let t = TempDir::new("readfile");
    let path = t.path("note.txt");
    p.write_file(&path, "line1\r\nline2\n").unwrap();
    assert_eq!(p.read_file(&path).unwrap(), "line1\r\nline2\n");
    p.write_file(&path, "").unwrap();
    assert_eq!(p.read_file(&path).unwrap(), "");
}

#[test]
fn read_at_chunks_and_end_of_file() {
    let p = platform();
    let t = TempDir::new("readat");
    let path = t.path("hello.txt");
    fs::write(&path, b"hello").unwrap();
    let mut buf = [0u8; 3];
    assert_eq!(p.read_at(&path, 0, &mut buf).unwrap(), Some(3));
    assert_eq!(&buf, b"hel");
    let mut buf = [0u8; 10];
    assert_eq!(p.read_at(&path, 3, &mut buf).unwrap(), Some(2));
    assert_eq!(&buf[..2], b"lo");
    assert_eq!(p.read_at(&path, 5, &mut buf).unwrap(), None);
    assert_eq!(p.read_at(&path, 100, &mut buf).unwrap(), None);
    assert_eq!(p.read_at(&path, 0, &mut []).unwrap(), None);
    assert_eq!(err(p.read_at(&t.path("nope"), 0, &mut buf)), (ErrorKind::NotFound, t.path("nope")));
    assert_eq!(msg(p.read_at(&t.root(), 0, &mut buf)), "Is a directory");
}

#[test]
fn write_append_info_list_delete() {
    let p = platform();
    let t = TempDir::new("ops");
    let path = t.path("test.txt");
    assert!(!p.file_exists(&path));
    p.append_file(&path, "a").unwrap(); // append creates
    p.append_file(&path, "b\n").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "ab\n");
    p.write_file(&path, "é").unwrap(); // write truncates, UTF-8
    assert_eq!(fs::read(&path).unwrap(), "é".as_bytes());
    assert!(p.file_exists(&path));

    let info = p.file_info(&path).unwrap();
    assert_eq!((info.kind.as_str(), info.size), ("file", 2));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    assert!((now - info.modified).abs() < 60_000, "modified {} vs now {now}", info.modified);
    let dir_info = p.file_info(&t.root()).unwrap();
    assert_eq!((dir_info.kind.as_str(), dir_info.size), ("dir", 0));

    p.mkdir(&t.path("sub1/sub2")).unwrap();
    p.mkdir(&t.path("sub1/sub2")).unwrap(); // no error if present
    assert!(p.file_exists(&t.path("sub1/sub2")));
    p.write_file(&t.path("sub1/b.txt"), "bb").unwrap();
    p.write_file(&t.path("sub1/a.txt"), "a").unwrap();
    let entries = p.list_dir(&t.path("sub1")).unwrap();
    let shown: Vec<(String, String, u64)> = entries.into_iter().map(|e| (e.name, e.kind, e.size)).collect();
    assert_eq!(
        shown,
        vec![
            ("a.txt".to_string(), "file".to_string(), 1),
            ("b.txt".to_string(), "file".to_string(), 2),
            ("sub2".to_string(), "dir".to_string(), 0)
        ]
    );

    p.delete_file(&t.path("sub1/a.txt")).unwrap();
    assert!(!p.file_exists(&t.path("sub1/a.txt")));
    // a dangling symlink is listed as a link (spec v0.27.0; it failed the listing before) and deletable
    std::os::unix::fs::symlink(t.path("gone"), t.path("sub1/link")).unwrap();
    let shown: Vec<(String, String, u64)> = p.list_dir(&t.path("sub1")).unwrap().into_iter().map(|e| (e.name, e.kind, e.size)).collect();
    assert_eq!(
        shown,
        vec![
            ("b.txt".to_string(), "file".to_string(), 2),
            ("link".to_string(), "link".to_string(), 0),
            ("sub2".to_string(), "dir".to_string(), 0)
        ]
    );
    p.delete_file(&t.path("sub1/link")).unwrap();
}

#[test]
fn mkdir_creates_missing_parents_relative_to_the_existing_ancestor() {
    let p = platform();
    let t = TempDir::new("mkdir");
    p.mkdir(&t.path("a/b/c")).unwrap();
    assert!(Path::new(&t.path("a/b/c")).is_dir());
    // like Files.createDirectories: `x/../y` with no x creates only y
    p.mkdir(&t.path("x/../y/z")).unwrap();
    assert!(Path::new(&t.path("y/z")).is_dir());
    assert!(!Path::new(&t.path("x")).exists());
}

/// `LIST_DIR` sorts with Java's `String.compareTo` (UTF-16 code units).
#[test]
fn list_dir_sorts_in_utf16_order() {
    let p = platform();
    let t = TempDir::new("sort");
    // (names distinct even on case-insensitive filesystems)
    for name in ["b", "a", "\u{FF5E}", "\u{1F600}", "C"] {
        fs::write(t.path(name), "").unwrap();
    }
    let names: Vec<String> = p.list_dir(&t.root()).unwrap().into_iter().map(|e| e.name).collect();
    // Rust's str order would put U+FF5E before U+1F600.
    assert_eq!(names, vec!["C", "a", "b", "\u{1F600}", "\u{FF5E}"]);
}

#[test]
fn env_lookup() {
    let p = platform();
    assert!(p.env("PATH").is_some());
    assert_eq!(p.env("PROPERTEE_TEST_NONEXISTENT_VAR_12345"), None);
    assert_eq!(p.env(""), None);
    assert_eq!(p.env("A=B"), None);
    assert_eq!(p.env("A\0B"), None);
}
