//! Java `interp/ListDirTest`: `LIST_DIR` / `LIST_DIR_NAMES` (spec v0.27.0, v0.28.0; the options,
//! v0.46.0) — what fixtures 140 and 199 cannot set up: symbolic links, unreadable directories,
//! messages that name the temporary path, and a provider that implements only `list_dir(path)`. (The Java test runs
//! each script through the v1 façade's provider too, which is not ported.) The provider
//! scenarios beyond Java's own were run through the jar's `Engine` with such a provider; their
//! expected text is the jar's.
#![cfg(not(target_arch = "wasm32"))]
#![cfg(unix)]

use propertee_core::host::{DirEntry, FileError, FileStat, HttpRequest, HttpResponse, PlatformProvider};
use propertee_core::value::{Obj, Value};
use propertee_core::Engine;
use std::fs;
use std::io;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const ENTRIES: &str = "loop e in UNWRAP(LIST_DIR(d)) do\n    PRINT(e.name, e.type, e.size)\nend\n";

/// A fresh temporary directory, removed when dropped (the directories it locked are opened
/// again first).
struct Dir {
    path: PathBuf,
    locked: Vec<PathBuf>,
}

impl Dir {
    fn new() -> Dir {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("propertee-list-dir-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Dir { path, locked: Vec::new() }
    }

    fn file(&self, name: &str) -> String {
        self.path.join(name).to_string_lossy().into_owned()
    }

    /// a.txt, sub/, links to both, a link to nothing, and two links pointing at each other.
    fn linked_tree(&self) {
        fs::write(self.path.join("a.txt"), "hello").unwrap();
        fs::create_dir(self.path.join("sub")).unwrap();
        symlink("a.txt", self.path.join("to-a")).unwrap();
        symlink("sub", self.path.join("to-sub")).unwrap();
        symlink("missing/target", self.path.join("broken")).unwrap();
        symlink("loop2", self.path.join("loop1")).unwrap();
        symlink("loop1", self.path.join("loop2")).unwrap();
    }

    /// A directory holding the file x, with `mode`, which must keep its owner from reading x:
    /// `None` where permissions are not enforced (running as root).
    fn locked_dir(&mut self, name: &str, mode: u32) -> Option<PathBuf> {
        let p = self.path.join(name);
        fs::create_dir(&p).unwrap();
        fs::write(p.join("x"), "x").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
        self.locked.push(p.clone());
        if fs::read(p.join("x")).is_ok() {
            return None;
        }
        Some(p)
    }

    fn run(&self, script: &str) -> String {
        run_with(&Engine::new(), script, &self.path.to_string_lossy())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        for p in &self.locked {
            let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o700));
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_with(engine: &Engine, script: &str, d: &str) -> String {
    let mut props = Obj::new();
    props.insert("d", Value::from(d));
    engine.run(script, &props).expect("run")
}

#[test]
fn links_are_followed_and_one_that_cannot_be_is_listed_as_link() {
    let dir = Dir::new();
    dir.linked_tree();
    assert_eq!(
        dir.run(ENTRIES),
        "a.txt file 5\nbroken link 0\nloop1 link 0\nloop2 link 0\nsub dir 0\nto-a file 5\nto-sub dir 0\n"
    );
}

#[test]
fn a_link_to_an_unreadable_target_is_a_link_and_an_unreadable_directory_fails() {
    let mut dir = Dir::new();
    let Some(locked) = dir.locked_dir("locked", 0o000) else {
        return;
    };
    symlink("locked/x", dir.path.join("to-x")).unwrap();
    let script = format!("{ENTRIES}PRINT(LIST_DIR(d + \"/locked\").value)\nPRINT(LIST_DIR_NAMES(d + \"/locked\").value)\n");
    let locked = locked.display();
    assert_eq!(
        dir.run(&script),
        format!("locked dir 0\nto-x link 0\nPermission denied: {locked}\nPermission denied: {locked}\n")
    );
}

#[test]
fn names_give_each_entrys_own_type_and_follow_no_link() {
    let dir = Dir::new();
    dir.linked_tree();
    let script = "loop e in UNWRAP(LIST_DIR_NAMES(d)) do\n    PRINT(e.name, e.type)\nend\nPRINT(UNWRAP(LIST_DIR_NAMES(d, \"to-*\")))\n";
    assert_eq!(
        dir.run(script),
        "a.txt file\nbroken link\nloop1 link\nloop2 link\nsub dir\nto-a link\nto-sub link\n\
         [ { \"name\": 'to-a', \"type\": 'link' }, { \"name\": 'to-sub', \"type\": 'link' } ]\n"
    );
}

#[test]
fn a_directory_whose_entries_cannot_be_examined_fails() {
    let mut dir = Dir::new();
    // names readable, entries not
    let Some(listable) = dir.locked_dir("listable", 0o400) else {
        return;
    };
    let script = "PRINT(LIST_DIR(d + \"/listable\").value)\nPRINT(LIST_DIR_NAMES(d + \"/listable\").value)\n";
    let x = listable.join("x");
    assert_eq!(dir.run(script), format!("Permission denied: {0}\nPermission denied: {0}\n", x.display()));
    // a pattern that keeps no entry examines none
    assert_eq!(dir.run("PRINT(LIST_DIR(d + \"/listable\", \"*.ice\"))\n"), "{ \"status\": 'done', \"ok\": true, \"value\": [] }\n");
}

#[test]
fn failures_name_the_reason() {
    let dir = Dir::new();
    fs::write(dir.path.join("a.txt"), "hello").unwrap();
    let script = "PRINT(LIST_DIR(d + \"/missing\").value)\nPRINT(LIST_DIR(d + \"/a.txt\").value)\nPRINT(LIST_DIR_NAMES(d + \"/missing\", \"*.ice\").value)\n";
    assert_eq!(
        dir.run(script),
        format!(
            "No such file or directory: {0}\nNot a directory: {1}\nNo such file or directory: {0}\n",
            dir.file("missing"),
            dir.file("a.txt")
        )
    );
    // the other file builtins share the message (NIO's own message was the bare path)
    assert_eq!(
        dir.run("PRINT(READ_FILE(d + \"/missing\").value)\n"),
        format!("No such file or directory: {}\n", dir.file("missing"))
    );
}

#[test]
fn a_pattern_must_be_a_string() {
    let dir = Dir::new();
    assert_eq!(
        dir.run("LIST_DIR(d, 5)\n"),
        "Runtime error: Runtime Error at line 1:1: LIST_DIR() requires a string argument\n"
    );
    assert_eq!(
        dir.run("LIST_DIR_NAMES(d, {}, {})\n"),
        "Runtime error: Runtime Error at line 1:1: LIST_DIR_NAMES() requires a string argument\n"
    );
    // the path is looked at first, and a pattern that cannot be used before the directory is
    assert_eq!(dir.run("LIST_DIR(5, 5)\n"), "Runtime error: Runtime Error at line 1:1: LIST_DIR() requires a string argument\n");
    assert_eq!(dir.run("PRINT(LIST_DIR(d + \"/missing\", \"[a-\").value)\n"), "LIST_DIR() invalid pattern [a-: Missing ']\n");
}

/// The names of a listing's entries, or its error.
const NAMES: &str = r#"function names(r) do
    if not r.ok then
        return r.value
    end
    out = []
    loop e in r.value do
        out = PUSH(out, e.name)
    end
    return out
end
"#;

/// Spec v0.46.0 (Java `typesAreTheOnesTheListingGives`): `type` is the entry's type as the listing
/// gives it, so a link `LIST_DIR` follows is what it points to, and to `LIST_DIR_NAMES` every link
/// is a `"link"`.
#[test]
fn types_are_the_ones_the_listing_gives() {
    let dir = Dir::new();
    dir.linked_tree();
    symlink("a.txt", dir.path.join(".to-a")).unwrap();
    let script = r#"loop type in ["file", "dir", "link", "file, link"] do
    PRINT(names(LIST_DIR(d, {"type": type})), names(LIST_DIR_NAMES(d, {"type": type})))
end
PRINT(names(LIST_DIR(d, "*to-a", {"type": "file", "hidden": true})))
PRINT(names(LIST_DIR_NAMES(d, "*to-a", {"type": "link", "hidden": true})))
PRINT(names(LIST_DIR(d + "/missing", {"type": "file"})))
"#;
    let expected = "[ 'a.txt', 'to-a' ] [ 'a.txt' ]\n\
                    [ 'sub', 'to-sub' ] [ 'sub' ]\n\
                    [ 'broken', 'loop1', 'loop2' ] [ 'broken', 'loop1', 'loop2', 'to-a', 'to-sub' ]\n\
                    [ 'a.txt', 'broken', 'loop1', 'loop2', 'to-a' ] [ 'a.txt', 'broken', 'loop1', 'loop2', 'to-a', 'to-sub' ]\n\
                    [ '.to-a', 'to-a' ]\n\
                    [ '.to-a', 'to-a' ]\n";
    assert_eq!(dir.run(&format!("{NAMES}{script}")), format!("{expected}No such file or directory: {}\n", dir.file("missing")));
}

/// A host provider written before spec v0.27.0: it implements only the one-argument
/// `list_dir`. The calls it gets are recorded.
struct OnlyListDir {
    entries: Vec<DirEntry>,
    stat: Option<FileStat>,
    calls: Mutex<Vec<String>>,
}

impl OnlyListDir {
    fn new(entries: &[(&str, &str, u64)]) -> OnlyListDir {
        let entries = entries.iter().map(|&(name, kind, size)| DirEntry { name: name.to_string(), kind: kind.to_string(), size }).collect();
        OnlyListDir { entries, stat: None, calls: Mutex::new(Vec::new()) }
    }
}

fn unsupported<T>() -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported"))
}

impl PlatformProvider for OnlyListDir {
    fn list_dir(&self, path: &str) -> io::Result<Vec<DirEntry>> {
        self.calls.lock().unwrap().push(path.to_string());
        // the errors a provider can give: Java's exceptions, by name
        match path {
            "fail-nosuch" => Err(io::Error::new(io::ErrorKind::NotFound, FileError::new(path))),
            "fail-denied" => Err(io::Error::new(io::ErrorKind::PermissionDenied, FileError::new(path))),
            "fail-notdir" => Err(io::Error::new(io::ErrorKind::NotADirectory, FileError::new(path))),
            "fail-fse" => Err(io::Error::other(FileError::new(path).with_other("other").with_reason("Some reason"))),
            "fail-fse-null" => Err(io::Error::other(FileError::new(path))),
            "fail-io" => Err(io::Error::other("plain message")),
            _ => Ok(self.entries.clone()),
        }
    }
    fn env(&self, _name: &str) -> Option<String> {
        None
    }
    fn file_exists(&self, _path: &str) -> bool {
        false
    }
    fn mkdir(&self, _path: &str) -> io::Result<()> {
        unsupported()
    }
    fn write_file(&self, _path: &str, _content: &str) -> io::Result<()> {
        unsupported()
    }
    fn append_file(&self, _path: &str, _content: &str) -> io::Result<()> {
        unsupported()
    }
    fn read_lines(&self, _path: &str, _start: u64, _count: u64) -> io::Result<Vec<String>> {
        unsupported()
    }
    fn file_info(&self, _path: &str) -> io::Result<FileStat> {
        self.stat.clone().map_or_else(unsupported, Ok)
    }
    fn delete_file(&self, _path: &str) -> io::Result<()> {
        unsupported()
    }
    fn read_at(&self, _path: &str, _offset: u64, _buf: &mut [u8]) -> io::Result<Option<usize>> {
        unsupported()
    }
    fn http_request(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        Err("unsupported".to_string())
    }
}

fn run_on(provider: OnlyListDir, script: &str) -> (String, Vec<String>) {
    let provider = Arc::new(provider);
    let mut engine = Engine::new();
    engine.set_platform(provider.clone());
    let out = run_with(&engine, script, "/virtual");
    let calls = provider.calls.lock().unwrap().clone();
    (out, calls)
}

#[test]
fn a_provider_that_only_lists_still_filters_and_names() {
    let provider = OnlyListDir::new(&[("a.ice", "file", 1), ("b.txt", "file", 2), ("c.ice", "dir", 0)]);
    let script = "PRINT(LEN(UNWRAP(LIST_DIR(d))))\nPRINT(UNWRAP(LIST_DIR(d, \"*.ice\")))\nPRINT(UNWRAP(LIST_DIR_NAMES(d)))\nPRINT(UNWRAP(LIST_DIR_NAMES(d, \"b*\")))\n";
    let (out, calls) = run_on(provider, script);
    assert_eq!(
        out,
        "3\n\
         [ { \"name\": 'a.ice', \"type\": 'file', \"size\": 1 }, { \"name\": 'c.ice', \"type\": 'dir', \"size\": 0 } ]\n\
         [ { \"name\": 'a.ice', \"type\": 'file' }, { \"name\": 'b.txt', \"type\": 'file' }, { \"name\": 'c.ice', \"type\": 'dir' } ]\n\
         [ { \"name\": 'b.txt', \"type\": 'file' } ]\n"
    );
    assert_eq!(calls, ["/virtual"; 4]);
}

/// Spec v0.42.0 (Java `severalPatternsListTheSameThroughBothProviders`): several patterns in
/// one list the same through the default platform, which matches while it reads, and through
/// a provider that only lists the same entries (the trait's default `list_dir_matching`).
#[test]
fn several_patterns_list_the_same_through_both_ways_of_matching() {
    let dir = Dir::new();
    for name in ["a.txt", "b.png", "c.csv", "d,e.txt"] {
        fs::write(dir.path.join(name), name).unwrap();
    }
    fs::create_dir(dir.path.join("sub")).unwrap();
    let script = "PRINT(UNWRAP(LIST_DIR(d, \"*.txt, *.png\")))\n\
                  PRINT(UNWRAP(LIST_DIR_NAMES(d, \"s*;*.csv;d\\\\,e.*\")))\n\
                  PRINT(LIST_DIR_NAMES(d, \"*.txt,\"))\n\
                  PRINT(LIST_DIR(d, \"*.txt;[a-\"))\n";
    let expected = "[ { \"name\": 'a.txt', \"type\": 'file', \"size\": 5 }, { \"name\": 'b.png', \"type\": 'file', \"size\": 5 }, { \"name\": 'd,e.txt', \"type\": 'file', \"size\": 7 } ]\n\
                    [ { \"name\": 'c.csv', \"type\": 'file' }, { \"name\": 'd,e.txt', \"type\": 'file' }, { \"name\": 'sub', \"type\": 'dir' } ]\n\
                    { \"status\": 'error', \"ok\": false, \"value\": 'LIST_DIR_NAMES() pattern holds an empty pattern: *.txt,' }\n\
                    { \"status\": 'error', \"ok\": false, \"value\": 'LIST_DIR() invalid pattern [a-: Missing ']' }\n";
    assert_eq!(dir.run(script), expected);
    let listed = propertee_core::host::DefaultPlatform::new().list_dir(&dir.path.to_string_lossy()).unwrap();
    let entries: Vec<(&str, &str, u64)> = listed.iter().map(|e| (e.name.as_str(), e.kind.as_str(), e.size)).collect();
    let (out, _) = run_on(OnlyListDir::new(&entries), script);
    assert_eq!(out, expected);
}

/// Java `aProviderThatOnlyListsFiltersBySeveralPatterns`.
#[test]
fn a_provider_that_only_lists_filters_by_several_patterns() {
    let provider = OnlyListDir::new(&[("a.ice", "file", 1), ("b.txt", "file", 2), ("c.tee", "file", 3)]);
    let (out, _) = run_on(provider, "PRINT(UNWRAP(LIST_DIR(d, \"*.ice; *.tee\")))\nPRINT(UNWRAP(LIST_DIR_NAMES(d, \"c*,b*\")))\n");
    assert_eq!(
        out,
        "[ { \"name\": 'a.ice', \"type\": 'file', \"size\": 1 }, { \"name\": 'c.tee', \"type\": 'file', \"size\": 3 } ]\n\
         [ { \"name\": 'b.txt', \"type\": 'file' }, { \"name\": 'c.tee', \"type\": 'file' } ]\n"
    );
}

/// Spec v0.46.0 (Java `aProviderThatOnlyListsFollowsTheOptions`): a provider lists every entry;
/// the options are applied to what it lists. A type of its own that the listing does not have is
/// listed only when none is asked for.
#[test]
fn a_provider_that_only_lists_follows_the_options() {
    let entries = [(".git", "dir", 0), (".rc", "file", 1), ("a.ice", "file", 2), ("b.ice", "dir", 0)];
    let script = "PRINT(UNWRAP(LIST_DIR(d)))\nPRINT(UNWRAP(LIST_DIR(d, \"*.ice\", {\"type\": \"dir\"})))\nPRINT(UNWRAP(LIST_DIR_NAMES(d, {\"type\": \"dir\", \"hidden\": true})))\n";
    assert_eq!(
        run_on(OnlyListDir::new(&entries), script).0,
        "[ { \"name\": 'a.ice', \"type\": 'file', \"size\": 2 }, { \"name\": 'b.ice', \"type\": 'dir', \"size\": 0 } ]\n\
         [ { \"name\": 'b.ice', \"type\": 'dir', \"size\": 0 } ]\n\
         [ { \"name\": '.git', \"type\": 'dir' }, { \"name\": 'b.ice', \"type\": 'dir' } ]\n"
    );
    let script = format!("{NAMES}PRINT(names(LIST_DIR(d)), names(LIST_DIR(d, {{\"type\": \"file,dir,link\"}})), names(LIST_DIR(d, {{\"type\": \"socket\"}})))\n");
    let provider = OnlyListDir::new(&[("a", "file", 1), ("s", "socket", 0)]);
    assert_eq!(run_on(provider, &script).0, "[ 'a', 's' ] [ 'a' ] LIST_DIR() unsupported type 'socket' (use file, dir or link)\n");
}

/// What the options may be and where they may stand (spec v0.46.0): an object as the last
/// argument, `null` and a Result among the objects, and what follows a third argument is not
/// looked at. Of several things that cannot be used the first is named: the pattern, then the
/// options in their order. The expected text is the jar's for the same provider.
#[test]
fn the_options_and_what_cannot_be_used_in_them() {
    let script = r#"loop o in [null, {}, {"hidden": false}, {"hidden": true}, {"type": "dir"}, {"type": " link ,dir", "hidden": true}] do
    PRINT(names(LIST_DIR(d, o)), names(LIST_DIR_NAMES(d, "*", o)))
end
PRINT(names(LIST_DIR(d, "*", {"type": "file"}, 5)))
PRINT(names(LIST_DIR(d, OK({"hidden": true}))))
PRINT(names(LIST_DIR(d, "", {"type": "x"})))
PRINT(names(LIST_DIR(d, "a/b", {"hiden": 1})))
PRINT(names(LIST_DIR(d, "*", {"hiden": 1, "type": "x"})))
PRINT(names(LIST_DIR(d, "*", {"type": "file, x, y", "hiden": 1})))
PRINT(names(LIST_DIR_NAMES(d, {"Type": "file"})))
loop t in JSON_PARSE("[\"\", \" \", \"file,\", \"file,,dir\", \"FILE\", \"file dir\", \"file;dir\", \"file\\t\", \"file \\n\", \"file  \\r\\n\", \"file \\u2028\", \" file \\n \", \" \\n\", \"file \\n\\n\"]").value do
    PRINT(JSON_FORMAT(t), JSON_FORMAT(names(LIST_DIR(d, {"type": t}))))
end
"#;
    let provider = OnlyListDir::new(&[(".h", "dir", 0), ("a", "file", 1), ("b", "dir", 0), ("c", "link", 0)]);
    let unsupported = |t: &str| format!("LIST_DIR() unsupported type '{t}' (use file, dir or link)");
    let mut expected = "[ 'a', 'b', 'c' ] [ 'a', 'b', 'c' ]\n".repeat(3);
    expected.push_str("[ '.h', 'a', 'b', 'c' ] [ '.h', 'a', 'b', 'c' ]\n[ 'b' ] [ 'b' ]\n[ '.h', 'b', 'c' ] [ '.h', 'b', 'c' ]\n[ 'a' ]\n");
    expected.push_str("LIST_DIR() unsupported option 'status' (use type or hidden)\nLIST_DIR() pattern must not be empty\n");
    expected.push_str("LIST_DIR() pattern is matched against entry names and cannot contain a slash: a/b\n");
    expected.push_str(&format!("LIST_DIR() unsupported option 'hiden' (use type or hidden)\n{}\n", unsupported("x")));
    expected.push_str("LIST_DIR_NAMES() unsupported option 'Type' (use type or hidden)\n");
    // the spaces around a type are ignored, also those before a line break that ends the text
    for (given, named) in [
        ("", ""),
        (" ", ""),
        ("file,", ""),
        ("file,,dir", ""),
        ("FILE", "FILE"),
        ("file dir", "file dir"),
        ("file;dir", "file;dir"),
        ("file\\t", "file\\t"),
        ("file \\n", "file\\n"),
        ("file  \\r\\n", "file\\r\\n"),
        ("file \u{2028}", "file\u{2028}"),
        (" file \\n ", "file \\n"),
        (" \\n", "\\n"),
        ("file \\n\\n", "file \\n\\n"),
    ] {
        expected.push_str(&format!("\"{given}\" \"{}\"\n", unsupported(named)));
    }
    assert_eq!(run_on(provider, &format!("{NAMES}{script}")).0, expected);
}

/// An argument or an option value of the wrong type is a runtime error, whatever else is wrong
/// with the call, and the provider is not asked. The expected text is the jar's.
#[test]
fn options_of_the_wrong_type_are_runtime_errors() {
    for (call, error) in [
        ("LIST_DIR(d, \"*\", 5)", "LIST_DIR() options must be an object"),
        ("LIST_DIR_NAMES(d, \"*\", [])", "LIST_DIR_NAMES() options must be an object"),
        ("LIST_DIR(d, \"\", \"file\")", "LIST_DIR() options must be an object"),
        ("LIST_DIR(d, {}, {})", "LIST_DIR() requires a string argument"),
        ("LIST_DIR(d, 5, {\"type\": 5})", "LIST_DIR() requires a string argument"),
        ("LIST_DIR(d, [])", "LIST_DIR() requires a string argument"),
        ("LIST_DIR(d, {\"type\": 5, \"hidden\": 5})", "LIST_DIR() option type must be a string"),
        ("LIST_DIR(d, \"[a-\", {\"hiden\": 1, \"type\": null})", "LIST_DIR() option type must be a string"),
        ("LIST_DIR(d, {\"hidden\": 5, \"type\": 5})", "LIST_DIR() option hidden must be a boolean"),
        ("LIST_DIR_NAMES(d, {\"type\": \"x\", \"hidden\": \"true\"})", "LIST_DIR_NAMES() option hidden must be a boolean"),
    ] {
        let (out, calls) = run_on(OnlyListDir::new(&[("a", "file", 1)]), &format!("{call}\n"));
        assert_eq!(out, format!("Runtime error: Runtime Error at line 1:1: {error}\n"), "{call}");
        assert!(calls.is_empty(), "{call}");
    }
}

/// Spec v0.33.0: a file size or time past 32 bits is an integer, so sizes add up from 0 —
/// before, a total over 2 GiB of files under 2 GiB each was "Integer overflow" unless it began
/// at 0.0.
#[test]
fn sizes_and_times_past_32_bits_are_integers() {
    let tb: u64 = 1 << 40;
    let mut provider = OnlyListDir::new(&[("a.img", "file", 1_500_000_000), ("b.img", "file", 1_500_000_000), ("c.img", "file", 3 * tb)]);
    provider.stat = Some(FileStat { kind: "file".to_string(), size: 3 * tb, modified: 1_792_834_328_647 });
    let script = "total = 0\nloop e in UNWRAP(LIST_DIR(d)) do\n    total = total + e.size\nend\ninfo = UNWRAP(FILE_INFO(d + \"/c.img\"))\nPRINT(total, info.size, info.modified, info.modified % 1000)\n";
    assert_eq!(run_on(provider, script).0, "3301534883328 3298534883328 1792834328647 647\n");
}

/// The script of the default-method scenarios: every listing with its entries' names (as JSON
/// strings) and types, or its error.
const SHOW: &str = "function show(label, r) do\n    if r.ok then\n        out = []\n        loop e in r.value do\n            out = PUSH(out, JSON_FORMAT(e.name) + \":\" + e.type)\n        end\n        PRINT(label, \"=>\", JOIN(out, \" \"))\n    else\n        PRINT(label, \"ERR\", r.value)\n    end\nend\n";

/// The default `list_dir_matching` matches each name as the path Java makes of it (`Path.of`:
/// `a/` is `a`, `a//b` is `a/b`), in the provider's order, and `*` goes through the matcher like
/// any pattern; the default `list_dir_names` gives what `list_dir_matching` gives. `.` and `..`,
/// which the default platform never lists, are hidden entries. The expected text is the jar's for
/// the same provider.
#[test]
fn the_default_methods_filter_the_providers_own_listing() {
    let provider = OnlyListDir::new(&[
        ("", "file", 1),
        ("a/", "file", 2),
        ("a//b", "dir", 0),
        ("x/y", "file", 3),
        (".", "dir", 0),
        ("..", "dir", 0),
        ("*", "file", 4),
        ("x", "link", 6),
    ]);
    let script = format!(
        "{SHOW}show(\"shown\", LIST_DIR(d))\nh = {{\"hidden\": true}}\nshow(\"all\", LIST_DIR(d, h))\nshow(\"names\", LIST_DIR_NAMES(d, h))\n\
         loop p in [\"*\", \"**\", \"?\", \"a\", \"{{,}}\", \"x*\", \"x**\", \".\", \"[!a]\", \"\\\\*\"] do\n    \
         show(\"LIST_DIR \" + p, LIST_DIR(d, p, h))\n    show(\"NAMES \" + p, LIST_DIR_NAMES(d, p, h))\nend\n\
         show(\"bad\", LIST_DIR(d, \"[a-\"))\nshow(\"slash\", LIST_DIR(d, \"a/b\"))\nshow(\"empty\", LIST_DIR_NAMES(d, \"\"))\n"
    );
    let (out, calls) = run_on(provider, &script);
    let all = "\"\":file \"a/\":file \"a//b\":dir \"x/y\":file \".\":dir \"..\":dir \"*\":file \"x\":link";
    let shown = "\"\":file \"a/\":file \"a//b\":dir \"x/y\":file \"*\":file \"x\":link";
    let mut expected = format!("shown => {shown}\nall => {all}\nnames => {all}\n");
    for (pattern, names) in [
        ("*", "\"\":file \"a/\":file \".\":dir \"..\":dir \"*\":file \"x\":link"),
        ("**", all),
        ("?", "\"a/\":file \".\":dir \"*\":file \"x\":link"),
        ("a", "\"a/\":file"),
        ("{,}", "\"\":file"),
        ("x*", "\"x\":link"),
        ("x**", "\"x/y\":file \"x\":link"),
        (".", "\".\":dir"),
        ("[!a]", "\".\":dir \"*\":file \"x\":link"),
        ("\\*", "\"*\":file"),
    ] {
        expected.push_str(&format!("LIST_DIR {pattern} => {names}\nNAMES {pattern} => {names}\n"));
    }
    expected.push_str(
        "bad ERR LIST_DIR() invalid pattern [a-: Missing ']\n\
         slash ERR LIST_DIR() pattern is matched against entry names and cannot contain a slash: a/b\n\
         empty ERR LIST_DIR_NAMES() pattern must not be empty\n",
    );
    assert_eq!(out, expected);
    // a pattern that cannot be used never reaches the provider
    assert_eq!(calls, ["/virtual"; 23]);
}

/// The default methods match with the platform's matcher too, `*` included (the default
/// platform lists everything for `*` without matching): on macOS with canonical equivalence,
/// where `x` + U+0301 matches no class. The macOS expectations are the jar's for the same
/// provider.
#[test]
fn the_default_methods_match_as_the_platforms_jdk_does() {
    let provider = OnlyListDir::new(&[("e\u{301}.txt", "file", 1), ("x\u{301}.txt", "file", 1), ("\u{e9}.txt", "file", 1), ("plain.txt", "file", 1)]);
    let script = "function names(r) do\n    out = []\n    loop e in UNWRAP(r) do\n        out = PUSH(out, e.name)\n    end\n    return JOIN(out, \"|\")\nend\n\
                  loop p in [\"*\", \"*.txt\", \"?.txt\", \"\u{e9}*\", \"x*\"] do\n    PRINT(names(LIST_DIR(d, p)))\nend\n";
    let (nfd, x, nfc, plain) = ("e\u{301}.txt", "x\u{301}.txt", "\u{e9}.txt", "plain.txt");
    let expected = if cfg!(target_os = "macos") {
        format!("{nfd}|{nfc}|{plain}\n{nfd}|{nfc}|{plain}\n{nfd}|{nfc}\n{nfd}|{nfc}\n{x}\n")
    } else {
        format!("{nfd}|{x}|{nfc}|{plain}\n{nfd}|{x}|{nfc}|{plain}\n{nfc}\n{nfc}\n{x}\n")
    };
    assert_eq!(run_on(provider, script).0, expected);
}

/// A provider's errors: with the file they name (Java's `FileSystemException`s) the reason
/// comes first, otherwise the text is the error's own; a pattern is checked before the
/// provider is asked. The expected text is the jar's for a provider throwing those exceptions.
#[test]
fn a_providers_errors_name_the_reason_if_they_name_the_file() {
    let script = format!(
        "{SHOW}loop p in [\"fail-nosuch\", \"fail-denied\", \"fail-notdir\", \"fail-fse\", \"fail-fse-null\", \"fail-io\"] do\n    \
         show(p, LIST_DIR(p))\n    show(p + \" *\", LIST_DIR(p, \"*\"))\n    show(p + \" names\", LIST_DIR_NAMES(p))\n    \
         show(p + \" bad\", LIST_DIR(p, \"[a-\"))\nend\n"
    );
    let (out, calls) = run_on(OnlyListDir::new(&[]), &script);
    let mut expected = String::new();
    for (path, message) in [
        ("fail-nosuch", "No such file or directory: fail-nosuch"),
        ("fail-denied", "Permission denied: fail-denied"),
        ("fail-notdir", "Not a directory: fail-notdir"),
        ("fail-fse", "Some reason: fail-fse -> other"),
        ("fail-fse-null", "fail-fse-null"),
        ("fail-io", "plain message"),
    ] {
        expected.push_str(&format!(
            "{path} ERR {message}\n{path} * ERR {message}\n{path} names ERR {message}\n{path} bad ERR LIST_DIR() invalid pattern [a-: Missing ']\n"
        ));
    }
    assert_eq!(out, expected);
    assert_eq!(calls.len(), 18);
}

/// Documented deviation (R-HOST-4): Java makes a path of each name, and a NUL in one is an
/// unchecked `InvalidPathException: Nul character not allowed: …` that ends the jar's run. Here
/// it is that message as the listing's error.
#[test]
fn a_nul_in_a_providers_name_is_an_error_not_a_crash() {
    let (out, _) = run_on(OnlyListDir::new(&[("a\0b", "file", 1)]), "PRINT(LIST_DIR(d, \"*\").value)\nPRINT(LEN(UNWRAP(LIST_DIR(d))))\n");
    assert_eq!(out, "Nul character not allowed: a\0b\n1\n");
}

/// The routing of the three provider calls: `LIST_DIR` without a pattern is `list_dir`; with
/// one, `list_dir_matching`; `LIST_DIR_NAMES` is `list_dir_names`, whose default asks
/// `list_dir_matching` even without a pattern — so a provider that restricts paths there sees
/// every names call (Java's `listDir(path, null)`).
#[test]
fn the_builtins_call_the_provider_as_java_does() {
    struct Recording(OnlyListDir, Mutex<Vec<String>>);
    impl PlatformProvider for Recording {
        fn list_dir(&self, path: &str) -> io::Result<Vec<DirEntry>> {
            self.0.list_dir(path)
        }
        fn list_dir_matching(&self, path: &str, pattern: Option<&str>) -> io::Result<Vec<DirEntry>> {
            self.1.lock().unwrap().push(format!("matching {path} {pattern:?}"));
            Ok(vec![DirEntry { name: "only".to_string(), kind: "dir".to_string(), size: 0 }])
        }
        fn env(&self, name: &str) -> Option<String> {
            self.0.env(name)
        }
        fn file_exists(&self, path: &str) -> bool {
            self.0.file_exists(path)
        }
        fn mkdir(&self, path: &str) -> io::Result<()> {
            self.0.mkdir(path)
        }
        fn write_file(&self, path: &str, content: &str) -> io::Result<()> {
            self.0.write_file(path, content)
        }
        fn append_file(&self, path: &str, content: &str) -> io::Result<()> {
            self.0.append_file(path, content)
        }
        fn read_lines(&self, path: &str, start: u64, count: u64) -> io::Result<Vec<String>> {
            self.0.read_lines(path, start, count)
        }
        fn file_info(&self, path: &str) -> io::Result<FileStat> {
            self.0.file_info(path)
        }
        fn delete_file(&self, path: &str) -> io::Result<()> {
            self.0.delete_file(path)
        }
        fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
            self.0.read_at(path, offset, buf)
        }
        fn http_request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
            self.0.http_request(request)
        }
    }
    let provider = Arc::new(Recording(OnlyListDir::new(&[("a", "file", 1), ("b", "file", 2)]), Mutex::new(Vec::new())));
    let mut engine = Engine::new();
    engine.set_platform(provider.clone());
    let script = "PRINT(LEN(UNWRAP(LIST_DIR(d))), LEN(UNWRAP(LIST_DIR(d, \"a\"))), LEN(UNWRAP(LIST_DIR_NAMES(d))), LEN(UNWRAP(LIST_DIR_NAMES(d, \"b\"))))\n";
    assert_eq!(run_with(&engine, script, "/virtual"), "2 1 1 1\n");
    assert_eq!(*provider.0.calls.lock().unwrap(), ["/virtual"]);
    assert_eq!(*provider.1.lock().unwrap(), ["matching /virtual Some(\"a\")", "matching /virtual None", "matching /virtual Some(\"b\")"]);
    // options (spec v0.46.0) are no pattern: the same calls, and what they list is filtered after
    let script = "o = {\"type\": \"file\"}\nPRINT(LEN(UNWRAP(LIST_DIR(d, o))), LEN(UNWRAP(LIST_DIR(d, \"a\", o))), LEN(UNWRAP(LIST_DIR_NAMES(d, o))), LIST_DIR(d, {\"type\": \"x\"}).ok)\n";
    assert_eq!(run_with(&engine, script, "/virtual"), "2 0 0 false\n");
    assert_eq!(*provider.0.calls.lock().unwrap(), ["/virtual"; 2]);
    assert_eq!(provider.1.lock().unwrap()[3..], ["matching /virtual Some(\"a\")", "matching /virtual None"]);
}

/// Both listings sort with Java's `String.compareTo` — UTF-16 code units, so a character
/// outside the BMP (its first unit is 0xD83D) comes before U+FF5E — with or without a pattern.
#[test]
fn listings_sort_in_utf16_order() {
    let dir = Dir::new();
    // (names distinct even on case-insensitive file systems)
    for name in ["b", "a", "\u{ff5e}", "\u{1f600}", "C", ".z"] {
        fs::write(dir.path.join(name), "").unwrap();
    }
    let script = "function names(r) do\n    out = []\n    loop e in UNWRAP(r) do\n        out = PUSH(out, e.name)\n    end\n    return JOIN(out, \" \")\nend\n\
                  PRINT(names(LIST_DIR(d, {\"hidden\": true})))\nPRINT(names(LIST_DIR_NAMES(d, {\"hidden\": true})))\nPRINT(names(LIST_DIR(d, \"?\")))\nPRINT(names(LIST_DIR_NAMES(d, \"[!a]\")))\n";
    assert_eq!(
        dir.run(script),
        ".z C a b \u{1f600} \u{ff5e}\n.z C a b \u{1f600} \u{ff5e}\nC a b \u{1f600} \u{ff5e}\nC b \u{1f600} \u{ff5e}\n"
    );
}

/// The pattern is matched as the platform's JDK matches it: on macOS with canonical
/// equivalence — a pattern finds a name whether it is stored composed or decomposed, `?` and
/// `*` take a grapheme cluster by its composed form and do not get past one that has none of
/// one character. Since Java 0.56.0 that holds for `*` alone too (it is matched like any other
/// pattern; before, Java built no matcher for it and listed everything), and each of several
/// patterns is matched so (spec v0.42.0). The macOS expectations are the 0.56.0 jar's for the
/// same directory; elsewhere a name is its code points.
#[test]
fn the_pattern_is_matched_as_the_platforms_jdk_does() {
    let dir = Dir::new();
    // 한글 as jamo (as Finder stores it), é decomposed, x with an acute (no composed form), an
    // emoji with a skin tone
    let names = ["\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}.txt", "e\u{301}.txt", "x\u{301}.txt", "\u{1f44d}\u{1f3fd}.txt", "plain.txt"];
    for name in names {
        fs::write(dir.path.join(name), "").unwrap();
    }
    let script = "function names(r) do\n    out = []\n    loop e in UNWRAP(r) do\n        out = PUSH(out, e.name)\n    end\n    return JOIN(out, \"|\")\nend\n\
                  loop p in [\"*\", \"*.txt\", \"\u{d55c}*\", \"\u{e9}*\", \"?.txt\", \"??.txt\", \"x*\", \"[!a-z]*\", \"*,x*\", \"plain.txt;x*\"] do\n    PRINT(p, names(LIST_DIR_NAMES(d, p)))\nend\n";
    if let Ok(path) = std::env::var("PROPERTEE_LISTDIR_SCRIPT") {
        fs::write(format!("{path}.canon"), script).unwrap(); // for running the same script through the jar
    }
    let [hangul, e, x, thumb, _] = names;
    let expected = if cfg!(target_os = "macos") {
        format!(
            "* {e}|plain.txt|{hangul}\n*.txt {e}|plain.txt|{hangul}\n\u{d55c}* {hangul}\n\u{e9}* {e}\n?.txt {e}\n??.txt {hangul}\nx* {x}\n[!a-z]* {e}|{hangul}\n\
             *,x* {e}|plain.txt|{x}|{hangul}\nplain.txt;x* plain.txt|{x}\n"
        )
    } else {
        format!(
            "* {e}|plain.txt|{x}|{hangul}|{thumb}\n*.txt {e}|plain.txt|{x}|{hangul}|{thumb}\n\u{d55c}* \n\u{e9}* \n?.txt \n??.txt {e}|{x}|{thumb}\nx* {x}\n[!a-z]* {hangul}|{thumb}\n\
             *,x* {e}|plain.txt|{x}|{hangul}|{thumb}\nplain.txt;x* plain.txt|{x}\n"
        )
    };
    assert_eq!(dir.run(script), expected);
}

/// The default platform's listing: every kind of entry, both ways, and the pattern on the
/// names as the directory is read. The expected listings are the jar's for the same tree.
#[test]
fn every_kind_of_entry_both_ways() {
    let mut dir = Dir::new();
    dir.linked_tree();
    let locked = dir.locked_dir("locked", 0o000);
    symlink("locked/x", dir.path.join("to-locked")).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(dir.path.join("fifo")).status().unwrap().success());
    fs::write(dir.path.join(".hidden"), "").unwrap();
    if locked.is_none() {
        return;
    }
    let script = "function sizes(r) do\n    out = []\n    loop e in UNWRAP(r) do\n        out = PUSH(out, e.name + \":\" + e.type + \":\" + TO_STRING(e.size))\n    end\n    PRINT(JOIN(out, \" \"))\nend\n\
                  function types(r) do\n    out = []\n    loop e in UNWRAP(r) do\n        out = PUSH(out, e.name + \":\" + e.type + \":\" + TO_STRING(LEN(e)))\n    end\n    PRINT(JOIN(out, \" \"))\nend\n\
                  h = {\"hidden\": true}\nsizes(LIST_DIR(d, h))\ntypes(LIST_DIR_NAMES(d, h))\nsizes(LIST_DIR(d, \"*o*\"))\ntypes(LIST_DIR_NAMES(d, \"[!a-k]*\", h))\nsizes(LIST_DIR(d, \"*\", h))\nsizes(LIST_DIR(d + \"/\", \"{sub,to-sub,nope}\"))\n\
                  sizes(LIST_DIR(d))\ntypes(LIST_DIR_NAMES(d))\nsizes(LIST_DIR(d, {\"type\": \"file\"}))\ntypes(LIST_DIR_NAMES(d, {\"type\": \"file\"}))\n";
    if let Ok(path) = std::env::var("PROPERTEE_LISTDIR_SCRIPT") {
        fs::write(path, script).unwrap(); // for running the same script through the jar
    }
    assert_eq!(
        dir.run(script),
        ".hidden:file:0 a.txt:file:5 broken:link:0 fifo:file:0 locked:dir:0 loop1:link:0 loop2:link:0 sub:dir:0 to-a:file:5 to-locked:link:0 to-sub:dir:0\n\
         .hidden:file:2 a.txt:file:2 broken:link:2 fifo:file:2 locked:dir:2 loop1:link:2 loop2:link:2 sub:dir:2 to-a:link:2 to-locked:link:2 to-sub:link:2\n\
         broken:link:0 fifo:file:0 locked:dir:0 loop1:link:0 loop2:link:0 to-a:file:5 to-locked:link:0 to-sub:dir:0\n\
         .hidden:file:2 locked:dir:2 loop1:link:2 loop2:link:2 sub:dir:2 to-a:link:2 to-locked:link:2 to-sub:link:2\n\
         .hidden:file:0 a.txt:file:5 broken:link:0 fifo:file:0 locked:dir:0 loop1:link:0 loop2:link:0 sub:dir:0 to-a:file:5 to-locked:link:0 to-sub:dir:0\n\
         sub:dir:0 to-sub:dir:0\n\
         a.txt:file:5 broken:link:0 fifo:file:0 locked:dir:0 loop1:link:0 loop2:link:0 sub:dir:0 to-a:file:5 to-locked:link:0 to-sub:dir:0\n\
         a.txt:file:2 broken:link:2 fifo:file:2 locked:dir:2 loop1:link:2 loop2:link:2 sub:dir:2 to-a:link:2 to-locked:link:2 to-sub:link:2\n\
         a.txt:file:5 fifo:file:0 to-a:file:5\n\
         a.txt:file:2 fifo:file:2\n"
    );
    // a FIFO is no directory (the jar waits for a writer first: R-HOST-4)
    assert_eq!(
        dir.run("PRINT(LIST_DIR(d + \"/fifo\").value)\n"),
        format!("Not a directory: {}\n", Path::new(&dir.file("fifo")).display())
    );
}
