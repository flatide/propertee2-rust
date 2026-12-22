//! ENV and file builtins (Java `Builtins.registerEnv` + `registerFileIO`), all `HostGated` and
//! all over the [`PlatformProvider`] (synchronous calls; the interpreter runs them off the baton).
//!
//! Java's `ioResult`: an I/O failure is an error Result whose value is the error's message —
//! [`file_error_message`], Java `FileErrors.message` (spec v0.27.0): the reason, then the path
//! (`No such file or directory: ./x`) — and argument errors stay runtime errors. `FILE_EXISTS` is
//! a boolean, `FILE_LINES` an array (spec v0.26.0: unreadable → runtime error, with the
//! `io::Error`'s own text, Java `getMessage()`), everything else a Result.
//!
//! A string holding an unpaired surrogate (see [`Text`]) is no path and no file content, as in
//! Java: a path is refused as Java's `Path.of` refuses it (Java lets that exception end the run:
//! documented deviation, as for a NUL character), content as `Files.writeString` refuses it.
//!
//! The text file builtins take the file's encoding as their last argument (spec v0.43.0; Java
//! `encoding`/`textResult`/`readBytes`/`writeText`): UTF-8 — named or not — goes through the
//! provider's own text methods, as it always has; another encoding is the runtime's to decode
//! and encode ([`TextEncoding`]), and the provider only moves the bytes (`read_at`,
//! `write_bytes`). Text is encoded before anything is written, so a character the encoding lacks
//! leaves the file as it was. A file that is not valid in its encoding, or text the encoding
//! cannot write, is an error Result naming the call and the path:
//! `READ_FILE() cannot read '/data/old.txt': line 3 is not valid EUC-KR`.
//!
//! The per-run rewrite counters (Java `Builtins.rewrites`) let a `FILE_LINES` array notice that
//! this run rewrote its file even when size and modification time came out the same:
//! `WRITE_FILE`, `WRITE_LINES`, `WRITE_JSON_FILE` and `DELETE_FILE` bump the count of their path
//! (after a successful write), keyed by the absolute, lexically normalized path (Java
//! `Path.toAbsolutePath().normalize()`; on wasm32, where there is no working directory, the path
//! as given).

use super::args::{arg, array, elements, string, text};
use super::json::{json_text, parsed_json};
use super::{Builtins, BuiltinsConfig, Kind};
use crate::error::TeeError;
use crate::host::{file_error_message, DirEntry, Glob, NamePattern, PlatformProvider};
use crate::value::encoding::{Mismatch, TextEncoding};
use crate::value::lines::{window, LazyLines, LinesIo, LinesStat, DEFAULT_LOAD_LIMIT, DEFAULT_MAX_LINE};
use crate::value::text::{fits, TextBuf};
use crate::value::{result, Obj, Text, Value};
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

/// How `FILE_LINES` arrays reach their files through the platform (Java's anonymous
/// `LazyLines.Io` in `registerFileIO`), plus this run's rewrite counters.
pub(crate) struct FileLinesIo {
    platform: Arc<dyn PlatformProvider>,
    rewrites: Mutex<HashMap<String, u64>>,
    load_limit: u64,
    max_line: usize,
}

impl FileLinesIo {
    pub(crate) fn new(platform: Arc<dyn PlatformProvider>, load_limit: u64, max_line: usize) -> FileLinesIo {
        FileLinesIo {
            platform,
            rewrites: Mutex::new(HashMap::new()),
            load_limit: if load_limit > 0 { load_limit } else { DEFAULT_LOAD_LIMIT },
            max_line: if max_line > 0 { max_line } else { DEFAULT_MAX_LINE },
        }
    }

    /// Java `noteRewrite`.
    pub(crate) fn note_rewrite(&self, path: &str) {
        let mut map = self.rewrites.lock().unwrap_or_else(PoisonError::into_inner);
        let count = map.entry(rewrite_key(path)).or_insert(0);
        *count = count.saturating_add(1);
    }
}

impl LinesIo for FileLinesIo {
    /// Java `stat`: missing per `fileExists`, or gone between the two calls (`NoSuchFileException`).
    fn stat(&self, path: &str) -> io::Result<LinesStat> {
        if !self.platform.file_exists(path) {
            return Ok(LinesStat::MISSING);
        }
        match self.platform.file_info(path) {
            Ok(s) => Ok(LinesStat { exists: true, directory: s.kind == "dir", size: s.size, modified: s.modified }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(LinesStat::MISSING),
            Err(e) => Err(e),
        }
    }

    fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        self.platform.read_at(path, offset, buf)
    }

    /// Java `rewriteCount`.
    fn rewrites(&self, path: &str) -> u64 {
        let map = self.rewrites.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(&rewrite_key(path)).copied().unwrap_or(0)
    }

    fn load_limit(&self) -> u64 {
        self.load_limit
    }

    fn max_line(&self) -> usize {
        self.max_line
    }
}

/// Java `rewriteKey`: `Path.of(path).toAbsolutePath().normalize()` — `.` dropped, `name/..`
/// collapsed, `..` at the root dropped, symlinks NOT resolved; a path Java cannot represent (NUL)
/// or that cannot be made absolute is its own key.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn rewrite_key(path: &str) -> String {
    use std::path::{Component, PathBuf};
    if path.contains('\0') {
        return path.to_string();
    }
    let abs = if path.is_empty() { std::env::current_dir() } else { std::path::absolute(path) };
    let Ok(abs) = abs else {
        return path.to_string();
    };
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().into_owned()
}

/// On wasm32 there is no working directory to resolve against: the path as given.
#[cfg(target_arch = "wasm32")]
pub(crate) fn rewrite_key(path: &str) -> String {
    path.to_string()
}

/// Java `Path.of(path)` for a path holding an unpaired surrogate, which no file name can:
/// `InvalidPathException: Malformed input or input contains unmappable characters: <path>`. Java
/// lets that unchecked exception escape the builtin and end the run; here it is the operation's
/// error, as for a NUL character ([`crate::host::default`]).
fn unmappable(path: &Text) -> io::Result<()> {
    if path.has_unpaired_surrogate() {
        let why = format!("Malformed input or input contains unmappable characters: {path}");
        return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    }
    Ok(())
}

/// Java `Files.writeString(…, UTF_8, …)` for content holding an unpaired surrogate, which UTF-8
/// cannot encode: `UnmappableCharacterException` (`Input length = 1`), before the file is opened.
fn encodable(content: &Text) -> io::Result<()> {
    if content.has_unpaired_surrogate() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Input length = 1"));
    }
    Ok(())
}

/// Java `ioResult`.
fn io_result(r: io::Result<Value>) -> Value {
    match r {
        Ok(v) => v,
        Err(e) => result::error(&file_error_message(&e)),
    }
}

/// Java `textResult`: [`io_result`] for reading or writing text, where a file that is not valid
/// in its encoding, or text the encoding cannot write, is
/// `<fn>() cannot <verb> '<path>': <mismatch>` (the path and the message as the strings they are).
fn text_result(name: &str, verb: &str, path: &Text, r: io::Result<Value>) -> Result<Value, TeeError> {
    let e = match r {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    let Some(m) = Mismatch::of(&e) else {
        return Ok(io_result(Err(e)));
    };
    let mut message = TextBuf::new();
    message.push_str(&format!("{name}() cannot {verb} '"));
    message.push_text(path);
    message.push_str("': ");
    message.push_text(m.message());
    Ok(result::error_value(Value::Str(message.finish()?)))
}

/// Java `encoding(fn, args, i)`: the encoding a text file builtin names in `a[i]` — UTF-8 when
/// the call names none, `None` when it names one this runtime cannot use. A name that is not a
/// string is a runtime error.
fn encoding(name: &str, a: &[Value], i: usize) -> Result<Option<TextEncoding>, TeeError> {
    match a.get(i) {
        None => Ok(Some(TextEncoding::UTF_8)),
        Some(v) => Ok(TextEncoding::of(string(name, v)?)),
    }
}

/// Java `unsupportedEncoding`: `<fn>() unsupported encoding '<name>'`.
fn unsupported(name: &str, encoding: &Value) -> Result<Text, TeeError> {
    let mut message = TextBuf::new();
    message.push_str(&format!("{name}() unsupported encoding '"));
    message.push_text(text(name, encoding)?);
    message.push_str("'");
    message.finish()
}

/// [`unsupported`] as the error Result the Result builtins return.
fn unsupported_result(name: &str, encoding: &Value) -> Result<Value, TeeError> {
    Ok(result::error_value(Value::Str(unsupported(name, encoding)?)))
}

/// Java `readBytes`: a whole file's bytes, through the provider's byte-level read (1 MiB at a
/// time). Java's growing array dies of `OutOfMemoryError` past its limit; here that is an error.
fn read_bytes(platform: &dyn PlatformProvider, path: &str) -> io::Result<Vec<u8>> {
    const MAX: usize = i32::MAX as usize - 8;
    let mut out = Vec::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut offset = 0u64;
    while let Some(n) = platform.read_at(path, offset, &mut buf)?.filter(|&n| n > 0) {
        let n = n.min(buf.len());
        if out.len() + n > MAX {
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, "Required array size too large"));
        }
        out.extend_from_slice(&buf[..n]);
        offset += n as u64;
    }
    Ok(out)
}

/// Java `writeText`: text into a file — as UTF-8 through the provider's own writers, in another
/// encoding as that encoding's bytes, encoded first (a failure writes nothing).
fn write_text(platform: &dyn PlatformProvider, path: &Text, content: &Text, encoding: &TextEncoding, append: bool) -> io::Result<()> {
    if !encoding.is_utf8() {
        let bytes = encoding.encode(content)?;
        unmappable(path)?;
        return platform.write_bytes(path, &bytes, append);
    }
    unmappable(path)?;
    encodable(content)?;
    if append {
        platform.append_file(path, content)
    } else {
        platform.write_file(path, content)
    }
}

/// Java `patternProblem`: why a `LIST_DIR` / `LIST_DIR_NAMES` name pattern cannot be used, or
/// `None` when it can. A pattern is a glob over entry names, so an empty one or one with `/`
/// could never match: an error Result says so rather than an empty listing. It may hold several
/// patterns separated by `,` or `;` (spec v0.42.0, [`NamePattern`]); none of them may be empty,
/// and one that is not well formed is named alone.
fn pattern_problem(name: &str, pattern: &str) -> Option<String> {
    if pattern.is_empty() {
        return Some(format!("{name}() pattern must not be empty"));
    }
    if pattern.contains('/') {
        return Some(format!("{name}() pattern is matched against entry names and cannot contain a slash: {pattern}"));
    }
    for one in NamePattern::split(pattern) {
        if one.is_empty() {
            return Some(format!("{name}() pattern holds an empty pattern: {pattern}"));
        }
        if let Err(e) = Glob::new(&one) {
            return Some(format!("{name}() invalid pattern {one}: {}", e.description()));
        }
    }
    None
}

/// What a `LIST_DIR` / `LIST_DIR_NAMES` call asks for (Java `Builtins.Listing`): `(path,
/// [pattern], [options])`, where the options are an object and always the last argument, so
/// `LIST_DIR(path, {"type": "dir"})` needs no pattern (spec v0.46.0). The provider lists every
/// entry, hidden ones included, and [`Listing::value`] keeps those asked for, so any host's
/// listing follows the options.
struct Listing<'a> {
    path: &'a Text,
    pattern: Option<&'a str>,
    /// The types to list; `None` for every type.
    types: Option<Vec<&'static str>>,
    /// Hidden entries too?
    hidden: bool,
}

impl<'a> Listing<'a> {
    /// The call's arguments. One of the wrong type is a runtime error, whatever else is wrong; the
    /// inner `Err` is the error Result for the first thing that cannot be used: the pattern, then
    /// a type or an option there is none of, in the options' order.
    fn of(name: &str, a: &'a [Value]) -> Result<Result<Listing<'a>, Value>, TeeError> {
        let path = text(name, arg(name, a, 0)?)?;
        let (pattern, options) = match a {
            [_, options] if options.is_object() => (None, Some(options)),
            _ => (a.get(1), a.get(2)),
        };
        let pattern = pattern.map(|v| string(name, v)).transpose()?;
        let must_be = |what: &str| TeeError::new(format!("{name}() {what}"));
        let options = match options {
            Some(v) => v.object_view().ok_or_else(|| must_be("options must be an object"))?.entries(),
            None => Vec::new(),
        };
        let mut listing = Listing { path, pattern, types: None, hidden: false };
        let mut problem = pattern.and_then(|pattern| pattern_problem(name, pattern));
        for (option, value) in &options {
            let unsupported = match &**option {
                "type" => {
                    let types = value.as_str().ok_or_else(|| must_be("option type must be a string"))?;
                    types_named(types).map(|types| listing.types = Some(types))
                }
                "hidden" => {
                    listing.hidden = value.as_bool().ok_or_else(|| must_be("option hidden must be a boolean"))?;
                    Ok(())
                }
                other => Err(format!("option '{other}' (use type or hidden)")),
            };
            if let (None, Err(what)) = (&problem, unsupported) {
                problem = Some(format!("{name}() unsupported {what}"));
            }
        }
        Ok(match problem {
            Some(problem) => Err(result::error(&problem)),
            None => Ok(listing),
        })
    }

    /// Whether the call asks for an entry. One whose name starts with a dot is hidden, on every
    /// file system.
    fn lists(&self, e: &DirEntry) -> bool {
        (self.hidden || !e.name.starts_with('.')) && self.types.as_ref().is_none_or(|types| types.contains(&e.kind.as_str()))
    }

    /// The array of the entries asked for: one object an entry, with its size for `LIST_DIR`.
    fn value(&self, entries: Vec<DirEntry>, with_size: bool) -> Value {
        let out = entries
            .into_iter()
            .filter(|e| self.lists(e))
            .map(|e| {
                let mut m = Obj::with_capacity(3);
                m.insert("name", Value::from(e.name));
                m.insert("type", Value::from(e.kind));
                if with_size {
                    m.insert("size", Value::from_u64(e.size));
                }
                Value::object(m)
            })
            .collect();
        result::ok(Value::array(out))
    }
}

/// The types a listing's `type` option names, separated by commas, with the spaces around each
/// ignored; `Err` is what an error Result says of the first one there is none of.
fn types_named(types: &str) -> Result<Vec<&'static str>, String> {
    let named = |one: &str| {
        let one = without_spaces_around(one);
        ["file", "dir", "link"].into_iter().find(|known| *known == one).ok_or_else(|| format!("type '{one}' (use file, dir or link)"))
    };
    types.split(',').map(named).collect()
}

/// Java `one.replaceAll("^ +| +$", "")`. Its `$` also stands before a line break that ends the
/// text, so the spaces before the break go too, and the break stays.
fn without_spaces_around(one: &str) -> String {
    let one = one.trim_start_matches(' ');
    let line = ["\r\n", "\n", "\r", "\u{85}", "\u{2028}", "\u{2029}"].iter().find_map(|end| one.strip_suffix(end)).unwrap_or(one);
    format!("{}{}", line.trim_end_matches(' '), &one[line.len()..])
}

fn done() -> Value {
    result::ok(Value::empty_object())
}

/// Java `isWhole`: a finite number without a fraction.
fn is_whole(v: &Value) -> bool {
    v.as_f64().is_some_and(|d| d == d.floor() && !d.is_infinite())
}

pub(super) fn register(b: &mut Builtins, config: &BuiltinsConfig) {
    let platform = Arc::clone(&config.platform);
    let io = Arc::new(FileLinesIo::new(Arc::clone(&platform), config.file_lines_load_limit, config.file_lines_max_line));

    // ENV(name) → value or {}; ENV(name, default) → value or default (83_type_env).
    let p = Arc::clone(&platform);
    b.add_with("ENV", Kind::HostGated, move |a| {
        let name = string("ENV", arg("ENV", a, 0)?)?;
        Ok(match p.env(name) {
            Some(v) => Value::from(v),
            None => a.get(1).cloned().unwrap_or_else(Value::empty_object),
        })
    });

    let p = Arc::clone(&platform);
    b.add_with("FILE_EXISTS", Kind::HostGated, move |a| {
        let path = text("FILE_EXISTS", arg("FILE_EXISTS", a, 0)?)?;
        Ok(Value::Bool(unmappable(path).is_ok() && p.file_exists(path))) // a boolean, not a Result
    });

    let p = Arc::clone(&platform);
    b.add_with("MKDIR", Kind::HostGated, move |a| {
        let path = text("MKDIR", arg("MKDIR", a, 0)?)?;
        Ok(io_result(unmappable(path).and_then(|()| p.mkdir(path)).map(|()| done())))
    });

    // The text file builtins take the file's encoding as their last argument (spec v0.43.0).
    let (p, rw) = (Arc::clone(&platform), Arc::clone(&io));
    b.add_with("WRITE_FILE", Kind::HostGated, move |a| {
        let path = text("WRITE_FILE", arg("WRITE_FILE", a, 0)?)?;
        let content = text("WRITE_FILE", arg("WRITE_FILE", a, 1)?)?;
        let Some(encoding) = encoding("WRITE_FILE", a, 2)? else {
            return unsupported_result("WRITE_FILE", &a[2]);
        };
        let written = write_text(p.as_ref(), path, content, &encoding, false);
        text_result("WRITE_FILE", "write", path, written.map(|()| {
            rw.note_rewrite(path);
            done()
        }))
    });

    let p = Arc::clone(&platform);
    b.add_with("APPEND_FILE", Kind::HostGated, move |a| {
        let path = text("APPEND_FILE", arg("APPEND_FILE", a, 0)?)?;
        let content = text("APPEND_FILE", arg("APPEND_FILE", a, 1)?)?;
        let Some(encoding) = encoding("APPEND_FILE", a, 2)? else {
            return unsupported_result("APPEND_FILE", &a[2]);
        };
        text_result("APPEND_FILE", "write", path, write_text(p.as_ref(), path, content, &encoding, true).map(|()| done()))
    });

    let (p, rw) = (Arc::clone(&platform), Arc::clone(&io));
    b.add_with("WRITE_LINES", Kind::HostGated, move |a| {
        let path = text("WRITE_LINES", arg("WRITE_LINES", a, 0)?)?;
        let lines = elements(array("WRITE_LINES", arg("WRITE_LINES", a, 1)?)?)?;
        // Java builds the text in a `StringBuilder`, which dies of `OutOfMemoryError` at the line
        // that takes it past a string's length: measured first, line by line, nothing made yet
        let mut units = 0;
        for line in &lines {
            units += text("WRITE_LINES", line)?.len_utf16() + 1;
            fits(units)?;
        }
        let Some(encoding) = encoding("WRITE_LINES", a, 2)? else {
            return unsupported_result("WRITE_LINES", &a[2]);
        };
        // each line followed by a newline, which keeps halves of pairs in two lines apart
        let mut content = TextBuf::new();
        for line in &lines {
            content.push_text(text("WRITE_LINES", line)?);
            content.push('\n');
        }
        let content = content.finish()?;
        let written = write_text(p.as_ref(), path, &content, &encoding, false);
        text_result("WRITE_LINES", "write", path, written.map(|()| {
            rw.note_rewrite(path);
            done()
        }))
    });

    // READ_FILE (spec v0.18.0): the whole file, content-exact (no BOM stripping).
    let p = Arc::clone(&platform);
    b.add_with("READ_FILE", Kind::HostGated, move |a| {
        let path = text("READ_FILE", arg("READ_FILE", a, 0)?)?;
        let Some(encoding) = encoding("READ_FILE", a, 1)? else {
            return unsupported_result("READ_FILE", &a[1]);
        };
        let read = unmappable(path).and_then(|()| {
            if encoding.is_utf8() {
                p.read_file(path)
            } else {
                Ok(encoding.decode(&read_bytes(p.as_ref(), path)?)?)
            }
        });
        text_result("READ_FILE", "read", path, read.map(|s| result::ok(Value::from(s))))
    });

    // WRITE_JSON_FILE (spec v0.18.0): JSON_FORMAT's text plus a trailing newline, overwriting. A
    // value JSON cannot hold (spec v0.32.0) is a runtime error before anything is written.
    let (p, rw) = (Arc::clone(&platform), Arc::clone(&io));
    b.add_with("WRITE_JSON_FILE", Kind::HostGated, move |a| {
        let path = text("WRITE_JSON_FILE", arg("WRITE_JSON_FILE", a, 0)?)?;
        let json = json_text("WRITE_JSON_FILE", "value", arg("WRITE_JSON_FILE", a, 1)?)?;
        fits(json.len_utf16() + 1)?; // Java's `json + "\n"`: `OutOfMemoryError` past a string's length
        let written = unmappable(path).and_then(|()| encodable(&json)).and_then(|()| p.write_file(path, &format!("{json}\n")));
        Ok(io_result(written.map(|()| {
            rw.note_rewrite(path);
            done()
        })))
    });

    // READ_JSON_FILE (spec v0.18.0): read + parse; a leading BOM is ignored; a read failure, a
    // parse error or a numeral too large to represent (spec v0.35.0) is the error Result's message.
    let p = Arc::clone(&platform);
    b.add_with("READ_JSON_FILE", Kind::HostGated, move |a| {
        let path = text("READ_JSON_FILE", arg("READ_JSON_FILE", a, 0)?)?;
        let read = unmappable(path).and_then(|()| p.read_file(path)).map(|content| {
            let content = content.strip_prefix('\u{feff}').unwrap_or(&content);
            parsed_json("READ_JSON_FILE", content)
        });
        text_result("READ_JSON_FILE", "read", path, read)
    });

    // READ_LINES(path, [start], [count], [encoding]): a window, 1-based start; invalid bounds
    // are error Results. The encoding is the last argument wherever that is — READ_LINES(path,
    // "EUC-KR") reads every line (spec v0.43.0) — so a string in the last place is not a start
    // or a count.
    let p = Arc::clone(&platform);
    b.add_with("READ_LINES", Kind::HostGated, move |a| {
        let path = text("READ_LINES", arg("READ_LINES", a, 0)?)?;
        let mut given = a.len();
        let mut encoding = TextEncoding::UTF_8;
        if given > 3 || (given > 1 && a[given - 1].as_text().is_some()) {
            given = given.min(4) - 1;
            match self::encoding("READ_LINES", a, given)? {
                Some(e) => encoding = e,
                None => return unsupported_result("READ_LINES", &a[given]),
            }
        }
        let mut start = 1u64;
        if given > 1 {
            let s = &a[1];
            match s.as_f64() {
                Some(d) if is_whole(s) && d >= 1.0 => start = d as i64 as u64, // Java `(long)`
                _ => return Ok(result::error("READ_LINES start must be a positive integer")),
            }
        }
        let mut count = u64::MAX; // to the end of the file
        if given > 2 {
            let c = &a[2];
            match c.as_f64() {
                Some(d) if is_whole(c) && d >= 1.0 => count = d as i64 as u64,
                _ => return Ok(result::error("READ_LINES count must be a positive integer")),
            }
        }
        // The provider streams, skips and limits — a large file is not loaded whole; another
        // encoding is read through `read_at`, the same way.
        let read = unmappable(path).and_then(|()| {
            if encoding.is_utf8() {
                p.read_lines(path, start, count)
            } else {
                window(|offset, buf| p.read_at(path, offset, buf), &encoding, start, count)
            }
        });
        text_result("READ_LINES", "read", path, read.map(|lines| result::ok(Value::array(lines.into_iter().map(Value::from).collect()))))
    });

    let p = Arc::clone(&platform);
    b.add_with("FILE_INFO", Kind::HostGated, move |a| {
        let path = text("FILE_INFO", arg("FILE_INFO", a, 0)?)?;
        Ok(io_result(unmappable(path).and_then(|()| p.file_info(path)).map(|s| {
            let mut info = Obj::with_capacity(3);
            info.insert("type", Value::from(s.kind));
            info.insert("size", Value::from_u64(s.size));
            info.insert("modified", Value::from_long(s.modified)); // epoch millis: an integer (spec v0.33.0)
            result::ok(Value::object(info))
        })))
    });

    // LIST_DIR(path, [pattern], [options]) (spec v0.27.0, v0.46.0): {name, type, size}; a pattern
    // keeps the entries whose names match it, the options those of a type, and hidden ones.
    let p = Arc::clone(&platform);
    b.add_with("LIST_DIR", Kind::HostGated, move |a| {
        let want = match Listing::of("LIST_DIR", a)? {
            Err(problem) => return Ok(problem),
            Ok(want) => want,
        };
        let entries = unmappable(want.path).and_then(|()| match want.pattern {
            // without a pattern, the one-argument call a provider has always implemented
            None => p.list_dir(want.path),
            pattern => p.list_dir_matching(want.path, pattern),
        });
        Ok(io_result(entries.map(|entries| want.value(entries, true))))
    });

    // LIST_DIR_NAMES(path, [pattern], [options]) (spec v0.28.0, v0.46.0): each entry's name and
    // its own type. Links are not followed — a link is a "link" — so a large directory of links
    // lists without touching what they point to.
    let p = Arc::clone(&platform);
    b.add_with("LIST_DIR_NAMES", Kind::HostGated, move |a| {
        let want = match Listing::of("LIST_DIR_NAMES", a)? {
            Err(problem) => return Ok(problem),
            Ok(want) => want,
        };
        let entries = unmappable(want.path).and_then(|()| p.list_dir_names(want.path, want.pattern));
        Ok(io_result(entries.map(|entries| want.value(entries, false))))
    });

    let (p, rw) = (Arc::clone(&platform), Arc::clone(&io));
    b.add_with("DELETE_FILE", Kind::HostGated, move |a| {
        let path = text("DELETE_FILE", arg("DELETE_FILE", a, 0)?)?;
        Ok(io_result(unmappable(path).and_then(|()| p.delete_file(path)).map(|()| {
            rw.note_rewrite(path);
            done()
        })))
    });

    // FILE_LINES (spec v0.26.0): not a Result — a file that cannot be read is a (positionless)
    // runtime error at the call; the call only checks the file, a loop later streams it.
    // FILE_LINES(path, encoding) reads a file that is not UTF-8 (spec v0.43.0); a name this
    // runtime cannot use fails at the call, before the file is looked at.
    let lines_io: Arc<dyn LinesIo> = io;
    b.add_with("FILE_LINES", Kind::HostGated, move |a| {
        let path = text("FILE_LINES", arg("FILE_LINES", a, 0)?)?;
        let Some(encoding) = encoding("FILE_LINES", a, 1)? else {
            return Err(TeeError::new(unsupported("FILE_LINES", &a[1])?.as_str()));
        };
        if let Err(e) = unmappable(path) {
            return Err(TeeError::new(format!("FILE_LINES() cannot read '{path}': {e}")));
        }
        match LazyLines::open_in(path, Arc::clone(&lines_io), encoding) {
            Ok(l) => Ok(Value::file_lines(l)),
            Err(reason) => Err(TeeError::new(format!("FILE_LINES() cannot read '{path}': {reason}"))),
        }
    });
}
