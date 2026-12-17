//! `FILE_LINES` arrays at the value level (Java `LazyLines` + `LineReader`).
//!
//! The first tests are the `LazyLines`-level parts of Java `interp/FileLinesTest` (the
//! script-level ones need the interpreter): the value is the file at the call, content errors
//! surface when their line is reached, the whole-use limit, the host boundary, one value shared
//! by many threads. They run on real files through [`FsIo`] — `PlatformProvider.readAt` /
//! `fileInfo` semantics over `std::fs`, plus a rewrite counter the test bumps where the builtins
//! would (`WRITE_FILE`, …). The rest pin the reader's corners (chunk boundaries, BOM, limits,
//! the growing-file sample cache, `needs_io`) and how display/JSON/equality read the file.
#![cfg(not(target_arch = "wasm32"))]

use propertee_core::value::encoding::TextEncoding;
use propertee_core::value::format::{self, display, json, json_with_unread, values_equal};
use propertee_core::value::lines::{LazyLines, LineReader, LinesIo, LinesStat, CHUNK, DEFAULT_LOAD_LIMIT, DEFAULT_MAX_LINE};
use propertee_core::value::{Obj, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The host side of `FILE_LINES` over `std::fs` (Java `Builtins`' `LazyLines.Io` over
/// `DefaultPlatformProvider`).
struct FsIo {
    rewrites: AtomicU64,
    load_limit: u64,
    max_line: usize,
    reads: AtomicUsize,
}

impl FsIo {
    fn new() -> Arc<FsIo> {
        FsIo::with_limits(DEFAULT_LOAD_LIMIT, DEFAULT_MAX_LINE)
    }

    fn with_limits(load_limit: u64, max_line: usize) -> Arc<FsIo> {
        Arc::new(FsIo { rewrites: AtomicU64::new(0), load_limit, max_line, reads: AtomicUsize::new(0) })
    }

    /// What WRITE_FILE / WRITE_LINES / WRITE_JSON_FILE / DELETE_FILE do after writing.
    fn note_rewrite(&self) {
        self.rewrites.fetch_add(1, Ordering::SeqCst);
    }
}

impl LinesIo for FsIo {
    fn stat(&self, path: &str) -> io::Result<LinesStat> {
        let m = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LinesStat::MISSING),
            Err(e) => return Err(e),
        };
        let modified = m.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        Ok(LinesStat { exists: true, directory: m.is_dir(), size: if m.is_dir() { 0 } else { m.len() }, modified })
    }

    /// `PlatformProvider.readAt`: open, fill as much of `buf` as the file has, close.
    fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let mut f = File::open(path)?;
        f.seek(SeekFrom::Start(offset))?;
        let mut n = 0;
        while n < buf.len() {
            match f.read(&mut buf[n..])? {
                0 => break,
                k => n += k,
            }
        }
        Ok(if n == 0 { None } else { Some(n) })
    }

    fn rewrites(&self, _path: &str) -> u64 {
        self.rewrites.load(Ordering::SeqCst)
    }

    fn load_limit(&self) -> u64 {
        self.load_limit
    }

    fn max_line(&self) -> usize {
        self.max_line
    }
}

/// A temporary directory, removed when dropped (Java `@BeforeEach` / `@AfterEach`).
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("propertee-file-lines-{}-{name}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    /// A file whose modification time is safely in the past, so a later write is a visible change.
    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> String {
        let p = self.0.join(name);
        fs::write(&p, content).unwrap();
        age(&p);
        p.to_string_lossy().into_owned()
    }

    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn age(p: impl AsRef<Path>) {
    let f = OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(5)).unwrap();
}

fn append(path: &str, text: &str) {
    OpenOptions::new().append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

fn open(path: &str, io: &Arc<FsIo>) -> LazyLines {
    LazyLines::open(path, io.clone()).unwrap()
}

fn lines_value(path: &str, io: &Arc<FsIo>) -> Value {
    Value::file_lines(open(path, io))
}

fn cannot_read(path: &str, reason: &str) -> String {
    format!("FILE_LINES() cannot read '{path}': {reason}")
}

/// Every line of one streaming pass, or the reason it stopped.
fn stream(x: &LazyLines) -> Result<Vec<String>, String> {
    let mut r = x.reader()?;
    let mut out = Vec::new();
    while let Some(line) = r.next_line()? {
        out.push(line);
    }
    Ok(out)
}

/// The lines streamed before a failure, and the failure.
fn stream_until_error(x: &LazyLines) -> (Vec<String>, String) {
    let mut r = x.reader().unwrap();
    let mut out = Vec::new();
    loop {
        match r.next_line() {
            Ok(Some(line)) => out.push(line),
            Ok(None) => panic!("no error after {out:?}"),
            Err(e) => return (out, e),
        }
    }
}

fn texts(v: &[Value]) -> Vec<&str> {
    v.iter().map(|x| x.as_str().unwrap()).collect()
}

const REWRITTEN: &str = "it was rewritten after FILE_LINES() was called — call FILE_LINES() again";
const TRUNCATED: &str = "it was truncated after FILE_LINES() was called — call FILE_LINES() again";
const DELETED: &str = "it was deleted after FILE_LINES() was called";
const MODIFIED: &str = "it was modified after FILE_LINES() was called — call FILE_LINES() again";

// ---- FileLinesTest ----------------------------------------------------------------------------

#[test]
fn the_value_is_the_file_at_the_call() {
    let dir = TempDir::new("at-call");
    let io = FsIo::new();

    // an append is not part of the old array — a new call sees it (three lines by then);
    // appending inside the loop does not prolong the loop
    let f = dir.file("a.txt", "one\ntwo\n");
    let x = open(&f, &io);
    append(&f, "three\n");
    assert_eq!(x.len().unwrap(), 2);
    assert_eq!(texts(&x.read_all().unwrap()).join(","), "one,two");
    assert_eq!(open(&f, &io).len().unwrap(), 3);
    let fresh = open(&f, &io);
    let mut r = fresh.reader().unwrap();
    let mut n = 0;
    while let Some(l) = r.next_line().unwrap() {
        append(&f, &format!("{l}+\n"));
        n += 1;
    }
    assert_eq!(n, 3);

    // the script's own rewrite — same size, so only the per-path counter can tell
    let f = dir.file("b.txt", "one\ntwo\n");
    let x = open(&f, &io);
    fs::write(&f, "ONE\nTWO\n").unwrap();
    io.note_rewrite();
    assert_eq!(stream(&x).unwrap_err(), REWRITTEN);

    // changes by someone else: a truncation, a deletion, a rewrite in place that keeps the size,
    // one that grows the file — and a plain append, which is fine
    let io = FsIo::new();
    let change = |path: &str, how: &str| match how {
        "truncate" => fs::write(path, "o\n").unwrap(),
        "delete" => fs::remove_file(path).unwrap(),
        "same" => fs::write(path, "ONE\nTWO\n").unwrap(),
        "grow" => fs::write(path, "ONE\nTWO\nTHREE\n").unwrap(),
        "append" => fs::write(path, "one\ntwo\nthree\n").unwrap(),
        _ => unreachable!(),
    };
    for (how, reason) in [("truncate", TRUNCATED), ("delete", DELETED), ("same", MODIFIED), ("grow", MODIFIED)] {
        // through the loop (the interpreter adds the loop's position) and through LEN
        let g = dir.file("c.txt", "one\ntwo\n");
        let x = open(&g, &io);
        change(&g, how);
        assert_eq!(stream(&x).unwrap_err(), reason, "{how}");
        let g = dir.file("c.txt", "one\ntwo\n");
        let x = open(&g, &io);
        change(&g, how);
        let e = x.len().unwrap_err();
        assert_eq!(e.message, cannot_read(&g, reason), "{how}");
        assert_eq!(e.line, -1, "positionless, like every builtin error");
    }
    let g = dir.file("c.txt", "one\ntwo\n");
    let x = open(&g, &io);
    change(&g, "append");
    assert_eq!(stream(&x).unwrap(), ["one", "two"]);
    assert_eq!(x.len().unwrap(), 2);
}

#[test]
fn content_errors_fail_when_the_line_is_reached() {
    let dir = TempDir::new("content");
    let io = FsIo::new();
    let bad = dir.file("bad.txt", b"ok\n\xff\nnever\n"); // 0xFF is not UTF-8
    let x = open(&bad, &io);
    assert_eq!(stream_until_error(&x), (vec!["ok".to_string()], "line 2 is not valid UTF-8".to_string()));
    assert_eq!(x.len().unwrap_err().message, cannot_read(&bad, "line 2 is not valid UTF-8"));

    let lng = dir.file("long.txt", format!("short\n{}\nafter\n", "x".repeat(9)));
    let x = open(&lng, &FsIo::with_limits(DEFAULT_LOAD_LIMIT, 8));
    assert_eq!(stream_until_error(&x), (vec!["short".to_string()], "line 2 is longer than 8 bytes".to_string()));

    // a directory, and a BOM (dropped — READ_LINES keeps it)
    assert_eq!(LazyLines::open(&dir.path(), io.clone()).unwrap_err(), "it is a directory");
    let bom = dir.file("bom.txt", "\u{feff}a\nb");
    let x = open(&bom, &io);
    assert_eq!(texts(&x.read_all().unwrap()), ["a", "b"]);
    assert_eq!(x.len().unwrap(), 2);
}

#[test]
fn a_file_above_the_whole_use_limit_can_only_be_looped() {
    let dir = TempDir::new("limit");
    let f = dir.file("big.txt", format!("{}\n{}\n", "x".repeat(50), "y".repeat(50))); // 102 bytes
    let io = FsIo::with_limits(100, DEFAULT_MAX_LINE);
    let x = open(&f, &io);
    assert_eq!(stream(&x).unwrap().iter().map(String::len).collect::<Vec<_>>(), [50, 50]);
    assert_eq!(x.len().unwrap(), 2);
    let too_large = format!(
        "FILE_LINES() '{f}' is too large to use as a whole (102 bytes, the limit is 100 bytes) — go through it with a loop: loop line in ... do"
    );
    assert_eq!(x.read_all().unwrap_err().message, too_large);
    let v = Value::file_lines(x);
    assert_eq!(v.as_array().unwrap_err().message, too_large); // an element (`x.1`)
    assert_eq!(display(&v).unwrap_err().message, too_large); // PRINT
    assert_eq!(v.materialize().unwrap_err().message, too_large); // the host boundary (`return`)
    // holding, aliasing and copying it is fine (Java `LazyLines.copy()` shares the recipe)
    let alias = v.clone();
    let copy = v.deep_copy().unwrap();
    for held in [&alias, &copy] {
        assert!(held.array_ref().is_some_and(|a| a.is_file_lines() && !a.is_loaded()));
    }
    assert!(alias.same(&v) && !copy.same(&v));
}

#[test]
fn host_boundaries_receive_plain_arrays() {
    let dir = TempDir::new("host");
    let f = dir.file("h.txt", "a\nb\n");
    let io = FsIo::new();
    let v = lines_value(&f, &io);
    let plain = v.materialize().unwrap();
    assert_eq!(texts(&plain.as_array().unwrap().unwrap()), ["a", "b"]);
    assert!(!plain.array_ref().unwrap().is_file_lines());
    let mut o = Obj::new();
    o.insert("result", v.clone());
    let nested = Value::object(o).materialize().unwrap();
    assert!(matches!(nested.as_object().unwrap().get("result").as_ref(), Some(Value::Array(_))));
    assert!(v.contains_lines());
    assert!(!plain.contains_lines());
    assert_eq!(v.type_name(), "array");
}

#[test]
fn one_value_shared_by_many_threads() {
    let dir = TempDir::new("threads");
    let rows: String = (1..=3000).map(|i| format!("row {i}\n")).collect();
    let f = dir.file("rows.txt", rows);
    let io = FsIo::new();
    let shared = lines_value(&f, &io);
    let recipe = shared.array_ref().unwrap().unread_lines().unwrap();
    let workers: Vec<_> = (0..20)
        .map(|_| {
            // a multi snapshot: every worker holds the same array (and its recipe)
            let (mine, l) = (shared.clone(), recipe.clone());
            std::thread::spawn(move || {
                let mut n = 0;
                let mut r = l.reader().unwrap();
                while r.next_line().unwrap().is_some() {
                    n += 1;
                }
                let tail = mine.as_array().unwrap().unwrap().split_off(2998); // loaded once, by one of them
                n + l.len().unwrap() + tail.len()
            })
        })
        .collect();
    for w in workers {
        assert_eq!(w.join().unwrap(), 6002);
    }
}

#[test]
fn many_lines_stream_like_any_array() {
    let dir = TempDir::new("many");
    let f = dir.file("many.txt", (1..=1001).map(|i| format!("{i}\n")).collect::<String>());
    let x = open(&f, &FsIo::new());
    let all = stream(&x).unwrap();
    assert_eq!(all.len(), 1001);
    assert_eq!(all[1000], "1001");
}

// ---- the reader's corners ---------------------------------------------------------------------

#[test]
fn a_missing_file_fails_at_the_call() {
    let dir = TempDir::new("missing");
    let p = dir.0.join("nope.txt").to_string_lossy().into_owned();
    assert_eq!(LazyLines::open(&p, FsIo::new()).unwrap_err(), "no such file");
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_fails_at_the_call() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("perm");
    let f = dir.file("secret.txt", "x\n");
    fs::set_permissions(&f, fs::Permissions::from_mode(0o000)).unwrap();
    if File::open(&f).is_ok() {
        return; // running as root: permissions are not enforced
    }
    assert_eq!(LazyLines::open(&f, FsIo::new()).unwrap_err(), "permission denied");
}

#[test]
fn line_endings_bom_and_the_last_line() {
    let dir = TempDir::new("endings");
    let io = FsIo::new();
    let lines = |content: &[u8]| -> Vec<String> { stream(&open(&dir.file("e.txt", content), &io)).unwrap() };
    assert_eq!(lines(b"one\r\ntwo\r\n\r\nfour\rfive"), ["one", "two", "", "four", "five"]); // 138_file_lines
    assert_eq!(lines(b""), Vec::<String>::new()); // an empty file has no lines
    assert_eq!(lines(b"\n"), [""]);
    assert_eq!(lines(b"a\n\n"), ["a", ""]); // a trailing terminator adds no line
    assert_eq!(lines(b"a\r\r\nb"), ["a", "", "b"]);
    assert_eq!(lines(b"\xef\xbb\xbf"), [""]); // just a BOM: one empty line
    assert_eq!(lines(b"\xef\xbb\xbf\xef\xbb\xbfx"), ["\u{feff}x"]); // only the first BOM goes
    assert_eq!(lines("a\n\u{feff}b".as_bytes()), ["a", "\u{feff}b"]); // only on line 1
    assert_eq!(lines("é中😀\n".as_bytes()), ["é中😀"]);
    // UTF-8 is decoded strictly: overlong forms, surrogates and truncated sequences fail
    for bad in [&b"\xc0\xaf\n"[..], b"\xed\xa0\x80\n", b"\xf4\x90\x80\x80\n", b"ok\xe2\x82\n"] {
        let x = open(&dir.file("bad.txt", bad), &io);
        assert_eq!(stream_until_error(&x), (vec![], "line 1 is not valid UTF-8".to_string()), "{bad:?}");
    }
    let v = Value::file_lines(open(&dir.file("ok.txt", "a\nb\n"), &io));
    let x = v.array_ref().unwrap();
    assert_eq!(x.len().unwrap(), 2);
    assert!(!x.is_loaded(), "LEN keeps nothing");
    assert_eq!(texts(&x.to_vec().unwrap()), ["a", "b"]);
    assert!(x.is_loaded());
}

/// `FILE_LINES(path, encoding)` (spec v0.43.0; Java `TextEncodingTest`'s FILE_LINES half): each
/// line decoded in the file's encoding, the line that is not valid named with the encoding as
/// the script wrote it, a BOM dropped only in UTF-8.
#[test]
fn lines_in_another_encoding() {
    let dir = TempDir::new("encodings");
    let io = FsIo::new();
    let lines_in = |name: &str, content: &[u8]| -> Result<Vec<String>, String> {
        let encoding = TextEncoding::of(name).unwrap();
        stream(&LazyLines::open_in(&dir.file("k.txt", content), io.clone(), encoding).unwrap())
    };
    // 한글, 둘 in EUC-KR; 똠 as CP949 has it
    assert_eq!(lines_in("EUC-KR", b"\xc7\xd1\xb1\xdb\r\n\xb5\xd1\n").unwrap(), ["한글", "둘"]);
    assert_eq!(lines_in("cp949", b"\xc7\xd1\r\x8c\x63").unwrap(), ["한", "똠"]);
    assert_eq!(lines_in("euc-kr", b"\xc7\xd1\n\xb5\xd1\n\x8c\x63\n").unwrap_err(), "line 3 is not valid euc-kr");
    // a BOM is UTF-8's: in another encoding its bytes are characters of the first line
    assert_eq!(lines_in("ISO-8859-1", b"\xef\xbb\xbfhi\n").unwrap(), ["ï»¿hi"]);
    assert_eq!(lines_in("UTF-8", b"\xef\xbb\xbfhi\n").unwrap(), ["hi"]);
    assert_eq!(lines_in("utf8", b"ok\n\xff").unwrap_err(), "line 2 is not valid utf8");
    // a file that is shorter than at the call is a truncation, whatever the encoding
    let x = LazyLines::open_in(&dir.file("t.txt", b"a\nb\n"), io.clone(), TextEncoding::of("latin1").unwrap()).unwrap();
    fs::write(dir.0.join("t.txt"), b"a\n").unwrap();
    assert_eq!(stream(&x).unwrap_err(), TRUNCATED);
}

#[test]
fn terminators_split_across_chunks() {
    let dir = TempDir::new("chunks");
    let io = FsIo::new();
    let a = "a".repeat(CHUNK - 1);
    let lines = |content: String| stream(&open(&dir.file("c.txt", content), &io)).unwrap();
    // `\r` is the last byte of the first chunk, `\n` the first of the second: one terminator
    assert_eq!(lines(format!("{a}\r\nb")), [a.clone(), "b".to_string()]);
    assert_eq!(lines(format!("{a}\rb")), [a.clone(), "b".to_string()]);
    assert_eq!(lines(format!("{a}\r\n\nb")), [a.clone(), String::new(), "b".to_string()]);
    assert_eq!(lines(format!("{a}\r")), std::slice::from_ref(&a)); // `\r` as the very last byte
    // a line longer than a chunk, and one that is exactly the line limit
    let long = "z".repeat(CHUNK * 2 + 17);
    assert_eq!(lines(format!("{long}\nend")), [long.clone(), "end".to_string()]);
    let x = open(&dir.file("max.txt", format!("{}\n{}\n", "m".repeat(10), "n".repeat(11))), &FsIo::with_limits(DEFAULT_LOAD_LIMIT, 10));
    assert_eq!(stream_until_error(&x), (vec!["m".repeat(10)], "line 2 is longer than 10 bytes".to_string()));
    // a multi-byte character split across the chunk boundary still decodes
    let split = format!("{}é\n", "a".repeat(CHUNK - 1));
    assert_eq!(lines(split.clone()), [split.trim_end().to_string()]);
}

#[test]
fn only_the_bytes_of_the_call_are_read() {
    let dir = TempDir::new("prefix");
    let io = FsIo::new();
    let f = dir.file("p.txt", "one\ntwo");
    let x = open(&f, &io);
    append(&f, "three\n"); // completes the unterminated last line — but not for this value
    assert_eq!(stream(&x).unwrap(), ["one", "two"]);
    assert_eq!(texts(&x.read_all().unwrap()), ["one", "two"]);
    assert_eq!(stream(&open(&f, &io)).unwrap(), ["one", "twothree"]);
}

/// Java `Source.check`: a file that grew is sampled (head and tail of the original bytes) once
/// per new (size, mtime) pair; a static file is never sampled again.
#[test]
fn a_growing_file_is_sampled_once_per_change() {
    let dir = TempDir::new("grow");
    let io = FsIo::new();
    let f = dir.file("log.txt", "x".repeat(200_000) + "\n");
    let x = open(&f, &io);
    let after_open = io.reads.swap(0, Ordering::SeqCst);
    assert_eq!(after_open, 2, "open samples the head and the tail");
    assert_eq!(stream(&x).unwrap().len(), 1);
    assert_eq!(io.reads.swap(0, Ordering::SeqCst), 4, "a static file: just the 4 chunks");
    append(&f, "more\n");
    age(&f);
    assert_eq!(stream(&x).unwrap().len(), 1);
    assert_eq!(io.reads.swap(0, Ordering::SeqCst), 2 + 4, "one sample for the new size, then the chunks");
    assert_eq!(stream(&x).unwrap().len(), 1);
    assert_eq!(io.reads.swap(0, Ordering::SeqCst), 4, "the verified pair is remembered");
    // a rewrite that grows the file but keeps the first and last 4096 original bytes is invisible
    // to the sample, as in Java; one that changes them is caught
    let mut bytes = fs::read(&f).unwrap();
    bytes[0] = b'y';
    fs::write(&f, &bytes).unwrap();
    assert_eq!(stream(&x).unwrap_err(), MODIFIED);
}

/// `needs_io` is true exactly when the next `next_line` refills the buffer or runs the final check.
#[test]
fn needs_io_predicts_file_access() {
    let dir = TempDir::new("needs-io");
    let io = FsIo::new();
    let x = open(&dir.file("n.txt", "a\nb\r\nc\rd"), &io);
    let mut r: LineReader = x.reader().unwrap();
    let mut seen = Vec::new();
    loop {
        let predicted = r.needs_io();
        let before = io.reads.load(Ordering::SeqCst);
        let line = r.next_line().unwrap();
        let touched = io.reads.load(Ordering::SeqCst) != before;
        // the final check reads nothing (stat only) — count it as file access via `predicted`
        if touched {
            assert!(predicted, "{line:?} read without needs_io");
        }
        seen.push((line.clone(), predicted));
        if line.is_none() {
            break;
        }
    }
    let lines: Vec<_> = seen.iter().map(|(l, p)| (l.as_deref(), *p)).collect();
    assert_eq!(lines, [(Some("a"), true), (Some("b"), false), (Some("c"), false), (Some("d"), true), (None, false)]);

    // a `\r` at the end of the buffer needs a look at the next byte
    let x = open(&dir.file("r.txt", "a\r"), &io);
    let mut r = x.reader().unwrap();
    assert!(r.needs_io());
    assert_eq!(r.next_line().unwrap().as_deref(), Some("a"));
    assert!(!r.needs_io());
    assert_eq!(r.next_line().unwrap(), None);
}

/// A reader holds no open file and can move between threads (the interpreter runs its file
/// work off the baton).
#[test]
fn a_reader_moves_between_threads() {
    let dir = TempDir::new("move");
    let io = FsIo::new();
    let x = open(&dir.file("m.txt", "1\n2\n3\n"), &io);
    let mut r = x.reader().unwrap();
    assert_eq!(r.next_line().unwrap().as_deref(), Some("1"));
    let (r, second) = std::thread::spawn(move || {
        let line = r.next_line().unwrap();
        (r, line)
    })
    .join()
    .unwrap();
    assert_eq!(second.as_deref(), Some("2"));
    let mut r = r;
    assert_eq!(r.next_line().unwrap().as_deref(), Some("3"));
    assert_eq!(r.next_line().unwrap(), None);
}

// ---- how the value model reads it -------------------------------------------------------------

/// Java reads a `FILE_LINES` array exactly where its `List` methods are called: display asks
/// `isEmpty()` (a count) and then iterates (a load); JSON iterates; equality compares `size()`
/// and only then elements.
#[test]
fn display_json_and_equality_read_like_java() {
    let dir = TempDir::new("model");
    let io = FsIo::new();
    let f = dir.file("users.csv", "name,age\nAlice,30\n");
    let v = lines_value(&f, &io);
    assert_eq!(display(&v).unwrap(), "[ 'name,age', 'Alice,30' ]");
    assert_eq!(json(&v).unwrap(), "[\"name,age\",\"Alice,30\"]");
    assert!(values_equal(&v, &Value::array(vec![Value::string("name,age"), Value::string("Alice,30")])).unwrap());
    assert!(values_equal(&v, &v).unwrap());
    let e = dir.file("empty.txt", "");
    let empty = lines_value(&e, &io);
    assert_eq!(display(&empty).unwrap(), "[]");
    assert_eq!(json(&empty).unwrap(), "[]");
    assert!(values_equal(&empty, &Value::array(vec![])).unwrap());

    // over the whole-use limit: a different size is decided by counting, without loading
    let small = FsIo::with_limits(4, DEFAULT_MAX_LINE);
    let big = lines_value(&f, &small); // 18 bytes > 4
    assert!(!values_equal(&big, &Value::array(vec![])).unwrap());
    assert!(!values_equal(&Value::array(vec![Value::Int(1)]), &big).unwrap());
    let two = Value::array(vec![Value::string("name,age"), Value::string("Alice,30")]);
    assert!(values_equal(&big, &two).unwrap_err().message.contains("is too large to use as a whole"));
    assert!(json(&big).unwrap_err().message.contains("is too large to use as a whole"));
    // display counts first, so a bad line wins over the size limit (Java `isEmpty()` → `size()`)
    let bad = dir.file("bad.txt", b"ab\n\xff\n");
    let v = lines_value(&bad, &small);
    assert_eq!(display(&v).unwrap_err().message, cannot_read(&bad, "line 2 is not valid UTF-8"));
    assert!(json(&v).unwrap_err().message.contains("is too large to use as a whole"));
    // a file changed since the call fails the count
    let g = dir.file("g.txt", "one\ntwo\n");
    let changed = lines_value(&g, &io);
    fs::write(&g, "o\n").unwrap();
    assert_eq!(display(&changed).unwrap_err().message, cannot_read(&g, TRUNCATED));
}

/// `json_with_unread` (the wasm debugger's snapshot) reads no file: a `FILE_LINES` array not read
/// yet — at any depth, also one too large to use as a whole or whose file changed since — is what
/// the callback writes for its path, and stays unread; a loaded one is written as JSON writes it.
#[test]
fn json_with_unread_reads_no_file() {
    let dir = TempDir::new("unread");
    let io = FsIo::new();
    let f = dir.file("users.csv", "name,age\nAlice,30\n");
    let v = lines_value(&f, &io);
    let unread = |v: &Value| {
        let mut out = String::new();
        json_with_unread(v, &mut out, |d, out| out.push_str(&format::number(d)), |path, out| out.push_str(&format!("<{path}>")))
            .map(|()| out)
    };
    let mut o = Obj::new();
    o.insert("rows", v.clone());
    o.insert("n", Value::Dec(1.5));
    let nested = Value::array(vec![v.clone(), Value::object(o), Value::Null]);
    let reads = io.reads.load(Ordering::SeqCst);
    assert_eq!(unread(&v).unwrap(), format!("<{f}>"));
    assert_eq!(unread(&nested).unwrap(), format!("[<{f}>,{{\"rows\":<{f}>,\"n\":1.5}},null]"));
    let small = FsIo::with_limits(4, DEFAULT_MAX_LINE);
    assert_eq!(unread(&lines_value(&f, &small)).unwrap(), format!("<{f}>"), "over the whole-use limit");
    fs::write(&f, "x\n").unwrap();
    assert_eq!(unread(&v).unwrap(), format!("<{f}>"), "changed since the call");
    assert_eq!(io.reads.load(Ordering::SeqCst), reads, "no read");
    assert!(v.array_ref().is_some_and(|a| a.is_file_lines() && !a.is_loaded()), "still unread");
    let g = dir.file("g.txt", "a\nb\n");
    let loaded = lines_value(&g, &io);
    assert_eq!(json(&loaded).unwrap(), "[\"a\",\"b\"]"); // reads it in place
    assert_eq!(unread(&Value::array(vec![loaded])).unwrap(), "[[\"a\",\"b\"]]", "a loaded array is JSON's");
}

/// 138_file_lines "value semantics": writing an element of a copy loads that copy and changes
/// it only; the original keeps the file's lines, unread.
#[test]
fn a_copy_is_independent() {
    let dir = TempDir::new("copy");
    let io = FsIo::new();
    let f = dir.file("users.csv", "name,age\nAlice,30\nBob,25\n");
    let rows = lines_value(&f, &io);
    let copy = rows.deep_copy().unwrap(); // `copy = rows`
    copy.array_ref().unwrap().set(1, Value::string("Zed,99")).unwrap(); // `copy.2 = "Zed,99"`
    assert_eq!(display(&copy).unwrap(), "[ 'name,age', 'Zed,99', 'Bob,25' ]");
    assert!(rows.array_ref().is_some_and(|a| a.is_file_lines() && !a.is_loaded()));
    assert_eq!(rows.as_array().unwrap().unwrap()[1].as_str(), Some("Alice,30"));
}

/// Java `LazyLines.copy()`: a copy made before the first load shares the recipe and reads (and
/// checks) the file itself when it is used; an alias is the same array, loaded once for all;
/// a copy of a loaded array is a plain array of its lines.
#[test]
fn copies_read_the_file_themselves_aliases_share_it() {
    let dir = TempDir::new("share");
    let io = FsIo::new();
    let f = dir.file("s.txt", "a\nb\n");
    let x = lines_value(&f, &io);
    let alias = x.clone();
    let copy = x.deep_copy().unwrap();
    assert_eq!(x.array_len().unwrap(), Some(2));
    x.as_array().unwrap();
    fs::write(&f, "changed\n").unwrap();
    assert_eq!(texts(&alias.as_array().unwrap().unwrap()), ["a", "b"]);
    assert!(alias.array_ref().unwrap().is_loaded());
    assert_eq!(copy.array_len().unwrap(), Some(2), "the count is shared by the copies");
    assert_eq!(copy.as_array().unwrap_err().message, cannot_read(&f, MODIFIED), "the copy reads the file itself");
    let recipe = copy.array_ref().unwrap().unread_lines().unwrap();
    assert_eq!(stream(&recipe).unwrap_err(), MODIFIED, "a loop over the file checks it");
    let later = x.deep_copy().unwrap();
    assert!(!later.array_ref().unwrap().is_file_lines());
    assert_eq!(texts(&later.as_array().unwrap().unwrap()), ["a", "b"]);
}
