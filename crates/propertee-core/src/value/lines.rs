//! `FILE_LINES(path)` arrays (spec v0.26.0; Java `value/LazyLines` + `value/LineReader`).
//!
//! To a script the value is an ordinary array (TYPE_OF "array", same display/JSON/equality/
//! loops/copies) but it holds only a recipe — the path and the file's identity at the call
//! (size, mtime, CRC-32C of the first and last 4096 bytes, this run's rewrite count of the path)
//! — and reads the file when used:
//! - a loop streams it ([`LazyLines::reader`]) chunk by chunk (64 KiB), keeping one line;
//! - `LEN` counts the lines without keeping them ([`LazyLines::len`]; once, shared by copies);
//! - anything else loads the lines ([`LazyLines::read_all`]) if the file is not larger than the
//!   host's whole-use limit (`… is too large to use as a whole …`).
//!
//! [`LazyLines`] is the recipe (Java's `Source`, shared by copies). The value itself is an array
//! handle ([`super::ArrRef`]) whose contents remember the recipe and, once loaded, hold the lines
//! — so every alias of one `FILE_LINES` array sees it loaded (and written) at once, while a copy
//! (Java `LazyLines.copy()`: assignment, argument, loop variable, …) shares only the recipe until
//! it is loaded itself, and is a plain array of the same lines once its original was loaded.
//!
//! Only the first `size`-at-the-call bytes are ever read (an append is not part of the value).
//! A file truncated, rewritten or deleted since fails the next read with the Java reason texts:
//! the file is checked before every chunk and after the last one (Java `Source.check`). A file
//! that grew is sampled again only when its (size, mtime) pair changes, so a live log costs one
//! sample per change and a static file none. Lines end at `\n`, `\r\n` or `\r` (a `\r\n` split
//! across two chunks is one terminator); a leading UTF-8 BOM is dropped from line 1; a final
//! unterminated line counts; invalid UTF-8 fails with `line N is not valid UTF-8`; an over-long
//! line with `line N is longer than M bytes`.

use super::Value;
use crate::error::TeeError;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Java `LazyLines.DEFAULT_LOAD_LIMIT` (64 MiB).
pub const DEFAULT_LOAD_LIMIT: u64 = 64 * 1024 * 1024;
/// Java `LazyLines.DEFAULT_MAX_LINE` (16 MiB).
pub const DEFAULT_MAX_LINE: usize = 16 * 1024 * 1024;
/// Java `LineReader.CHUNK`: the most bytes one read asks for.
pub const CHUNK: usize = 64 * 1024;
/// Java `LazyLines.SAMPLE`: bytes checksummed at each end of the file.
const SAMPLE: u64 = 4096;

const REWRITTEN: &str = "it was rewritten after FILE_LINES() was called — call FILE_LINES() again";
const DELETED: &str = "it was deleted after FILE_LINES() was called";
const TRUNCATED: &str = "it was truncated after FILE_LINES() was called — call FILE_LINES() again";
const MODIFIED: &str = "it was modified after FILE_LINES() was called — call FILE_LINES() again";
const TRUNCATED_WHILE_READING: &str = "the file was truncated while it was being read";

/// What a path is right now (Java `LazyLines.Stat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinesStat {
    /// Something is at the path.
    pub exists: bool,
    /// It is a directory.
    pub directory: bool,
    /// Its size in bytes.
    pub size: u64,
    /// Modification time, epoch milliseconds.
    pub modified: i64,
}

impl LinesStat {
    /// Nothing at the path.
    pub const MISSING: LinesStat = LinesStat { exists: false, directory: false, size: 0, modified: 0 };
}

/// How a `FILE_LINES` array reaches its file (Java `LazyLines.Io`, minus the baton gate: reads
/// happen where they are requested; the interpreter decides whether to run them off the baton).
///
/// An `Err` from [`LinesIo::stat`] / [`LinesIo::read_at`] becomes the reason text through its
/// `Display` (Java `IOException.getMessage()`); a [`io::ErrorKind::PermissionDenied`] while
/// [`LazyLines::open`] samples the file is reported as `permission denied` (Java
/// `AccessDeniedException`).
pub trait LinesIo: Send + Sync {
    /// What `path` is now ([`LinesStat::MISSING`] when nothing is there).
    fn stat(&self, path: &str) -> io::Result<LinesStat>;
    /// Up to `buf.len()` bytes at `offset`: `Ok(Some(n))`, or `Ok(None)` at/after the end.
    fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>>;
    /// How often this run has rewritten `path` (WRITE_FILE, WRITE_LINES, WRITE_JSON_FILE, DELETE_FILE).
    fn rewrites(&self, path: &str) -> u64;
    /// The whole-use limit in bytes ([`DEFAULT_LOAD_LIMIT`] unless the host set one).
    fn load_limit(&self) -> u64;
    /// The longest line allowed, in bytes ([`DEFAULT_MAX_LINE`] unless the host set one).
    fn max_line(&self) -> usize;
}

/// The recipe — the file's identity at the call (Java `LazyLines.Source`). Shared by the value,
/// its copies and every reader; only the caches change.
struct Source {
    path: String,
    io: Arc<dyn LinesIo>,
    size: u64,
    modified: i64,
    /// CRC-32C of the first and last [`SAMPLE`] bytes at the call.
    sample: u32,
    rewrites_at_call: u64,
    load_limit: u64,
    max_line: usize,
    /// Java `lineCount`: counted once, shared.
    line_count: OnceLock<usize>,
    /// The last (size, modified) pair whose head and tail were found intact (Java
    /// `verifiedSize` / `verifiedModified`).
    verified: Mutex<(u64, i64)>,
}

impl Source {
    /// Java `Source.check()`: does the file still hold the bytes of the call? `Err(reason)` if not.
    fn check(&self) -> Result<(), String> {
        if self.io.rewrites(&self.path) != self.rewrites_at_call {
            return Err(REWRITTEN.to_string());
        }
        let now = self.io.stat(&self.path).map_err(|e| e.to_string())?;
        if !now.exists {
            return Err(DELETED.to_string());
        }
        if now.directory {
            return Err(MODIFIED.to_string());
        }
        if now.size < self.size {
            return Err(TRUNCATED.to_string());
        }
        if now.size == self.size {
            if now.modified != self.modified {
                return Err(MODIFIED.to_string());
            }
            return Ok(());
        }
        // Longer: an append leaves the original bytes' head and tail intact; a rewrite does not.
        let verified = *self.verified.lock().unwrap_or_else(PoisonError::into_inner);
        if (now.size, now.modified) != verified {
            if sample(&self.path, self.io.as_ref(), self.size).map_err(|e| e.to_string())? != self.sample {
                return Err(MODIFIED.to_string());
            }
            *self.verified.lock().unwrap_or_else(PoisonError::into_inner) = (now.size, now.modified);
        }
        Ok(())
    }

    /// Java `Source.chunk()`: check, then read (the provider opens and closes the file).
    fn chunk(&self, offset: u64, buf: &mut [u8]) -> Result<Option<usize>, String> {
        self.check()?;
        self.io.read_at(&self.path, offset, buf).map_err(|e| e.to_string())
    }
}

/// Java `LazyLines.sample()`: CRC-32C of the first `min(4096, size)` bytes followed by the last
/// `min(4096, size − head)` bytes.
fn sample(path: &str, io: &dyn LinesIo, size: u64) -> io::Result<u32> {
    let head = SAMPLE.min(size);
    let tail = SAMPLE.min(size - head);
    let mut bytes = vec![0u8; (head + tail) as usize];
    let (first, last) = bytes.split_at_mut(head as usize);
    read_fully(path, io, 0, first)?;
    read_fully(path, io, size - tail, last)?;
    Ok(crc32c(&bytes))
}

fn read_fully(path: &str, io: &dyn LinesIo, offset: u64, into: &mut [u8]) -> io::Result<()> {
    let mut done = 0;
    while done < into.len() {
        match io.read_at(path, offset + done as u64, &mut into[done..])? {
            Some(n) if n > 0 => done += n.min(into.len() - done),
            // Java loops forever on a zero-byte read; end of file is the only sensible meaning
            _ => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, TRUNCATED_WHILE_READING)),
        }
    }
    Ok(())
}

/// The CRC-32C (Castagnoli, reflected polynomial 0x82F63B78) lookup table.
const CRC32C_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0x82f6_3b78 } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// Java `java.util.zip.CRC32C` over `data`.
fn crc32c(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc = CRC32C_TABLE[((crc ^ u32::from(b)) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

/// Java `LazyLines.human()`: `N bytes`, `N KB` or `N MB`, rounded down.
fn human(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{} MB", bytes >> 20)
    } else if bytes >= 1 << 10 {
        format!("{} KB", bytes >> 10)
    } else {
        format!("{bytes} bytes")
    }
}

/// The recipe of a `FILE_LINES` array (see the module docs; Java `LazyLines`' `Source`, shared by
/// its copies). Cloning shares it.
#[derive(Clone)]
pub struct LazyLines {
    source: Arc<Source>,
}

impl LazyLines {
    /// `FILE_LINES(path)` at the call: check the file now (a missing/unreadable file fails here)
    /// and capture its identity. `Err(reason)` — e.g. `no such file`, `it is a directory`,
    /// `permission denied` — becomes `FILE_LINES() cannot read '<path>': <reason>`.
    pub fn open(path: &str, io: Arc<dyn LinesIo>) -> Result<LazyLines, String> {
        let stat = io.stat(path).map_err(|e| e.to_string())?;
        if !stat.exists {
            return Err("no such file".to_string());
        }
        if stat.directory {
            return Err("it is a directory".to_string());
        }
        let rewrites_at_call = io.rewrites(path);
        let load_limit = io.load_limit();
        let max_line = io.max_line();
        let sample = sample(path, io.as_ref(), stat.size).map_err(|e| {
            if e.kind() == io::ErrorKind::PermissionDenied {
                "permission denied".to_string()
            } else {
                e.to_string()
            }
        })?;
        let source = Source {
            path: path.to_string(),
            io,
            size: stat.size,
            modified: stat.modified,
            sample,
            rewrites_at_call,
            load_limit,
            max_line,
            line_count: OnceLock::new(),
            verified: Mutex::new((stat.size, stat.modified)),
        };
        Ok(LazyLines { source: Arc::new(source) })
    }

    /// The path given to `FILE_LINES`.
    pub fn path(&self) -> &str {
        &self.source.path
    }

    /// The lines as values (Java `LazyLines.load()`'s read; whole-use limit applies). The caller
    /// keeps them: an array loads once ([`super::Arr::load`]).
    /// Errors are positionless: `FILE_LINES() cannot read '<p>': <reason>` or
    /// `FILE_LINES() '<p>' is too large to use as a whole (<n>, the limit is <m>) — go through it with a loop: loop line in ... do`.
    pub fn read_all(&self) -> Result<Vec<Value>, TeeError> {
        let src = &self.source;
        if src.size > src.load_limit {
            return Err(TeeError::new(format!(
                "FILE_LINES() '{}' is too large to use as a whole ({}, the limit is {}) — go through it with a loop: loop line in ... do",
                src.path,
                human(src.size),
                human(src.load_limit)
            )));
        }
        let mut lines = Vec::new();
        let mut reader = LineReader::new(Arc::clone(src));
        while let Some(line) = reader.advance().map_err(|e| self.cannot_read(&e))? {
            lines.push(Value::string(line));
        }
        let _ = src.line_count.set(lines.len());
        Ok(lines)
    }

    /// The number of lines (counted once without keeping them, shared by copies).
    pub fn len(&self) -> Result<usize, TeeError> {
        if let Some(&n) = self.source.line_count.get() {
            return Ok(n);
        }
        let mut reader = LineReader::new(Arc::clone(&self.source));
        let mut count = 0;
        while reader.advance().map_err(|e| self.cannot_read(&e))?.is_some() {
            count += 1;
        }
        let _ = self.source.line_count.set(count);
        Ok(count)
    }

    /// Java `isEmpty()` (`size() == 0`): counted, not loaded.
    pub fn is_empty(&self) -> Result<bool, TeeError> {
        Ok(self.len()? == 0)
    }

    /// One streaming pass for a loop: the file is checked first (a file changed since the call
    /// fails here, before the first line). `Err(reason)`; the interpreter adds the loop position.
    pub fn reader(&self) -> Result<LineReader, String> {
        self.source.check()?;
        Ok(LineReader::new(Arc::clone(&self.source)))
    }

    fn cannot_read(&self, reason: &str) -> TeeError {
        TeeError::new(format!("FILE_LINES() cannot read '{}': {}", self.source.path, reason))
    }
}

impl fmt::Debug for LazyLines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LazyLines({:?})", self.source.path)
    }
}

/// One pass over a `FILE_LINES` file (Java `LineReader`): holds no open file between chunks —
/// each chunk is checked, read and closed through the [`LinesIo`] — so it can be suspended
/// anywhere and dropped at any point. Memory is one chunk plus the current line.
pub struct LineReader {
    source: Arc<Source>,
    /// Bytes of the file that belong to the value: its size at the call.
    limit: u64,
    buf: Vec<u8>,
    /// File offset of the next chunk.
    offset: u64,
    /// `buf[pos..lim]` is not consumed yet.
    pos: usize,
    lim: usize,
    eof: bool,
    line: Vec<u8>,
    /// Lines returned so far.
    line_no: u64,
}

impl LineReader {
    fn new(source: Arc<Source>) -> LineReader {
        let limit = source.size;
        // A small file needs no 64 KiB buffer (many workers streaming small files at once).
        let cap = usize::try_from(limit).map_or(CHUNK, |l| l.min(CHUNK)).max(1);
        LineReader { source, limit, buf: vec![0; cap], offset: 0, pos: 0, lim: 0, eof: false, line: Vec::new(), line_no: 0 }
    }

    /// The next line, or `None` after the last one. `Err(reason)` on a read/consistency failure.
    pub fn next_line(&mut self) -> Result<Option<String>, String> {
        Ok(self.advance()?.map(str::to_owned))
    }

    /// True when the next [`LineReader::next_line`] call will touch the file (a chunk refill or
    /// the final consistency check) — lets the interpreter run exactly those calls off the baton.
    pub fn needs_io(&self) -> bool {
        if self.eof {
            return false;
        }
        let rest = &self.buf[self.pos..self.lim];
        match rest.iter().position(|&b| b == b'\n' || b == b'\r') {
            None => true,                                          // the line continues past the buffer
            Some(i) => rest[i] == b'\r' && i + 1 == rest.len(), // `\r` last: is a `\n` next?
        }
    }

    /// Java `LineReader.next()`: the next line, validated and without its terminator (and without
    /// the BOM on line 1), borrowed from the reader.
    fn advance(&mut self) -> Result<Option<&str>, String> {
        self.line.clear();
        let mut any = false;
        loop {
            if self.pos == self.lim && !self.refill()? {
                return if any { self.decode().map(Some) } else { Ok(None) };
            }
            any = true;
            // Java's scan advances `pos` before appending, so a failed append leaves it there too.
            let start = self.pos;
            let end = match self.buf[start..self.lim].iter().position(|&b| b == b'\n' || b == b'\r') {
                Some(i) => start + i,
                None => {
                    self.pos = self.lim;
                    self.append(start, self.lim)?;
                    continue;
                }
            };
            self.pos = end;
            self.append(start, end)?;
            self.pos = end + 1;
            if self.buf[end] == b'\r' {
                // `\r\n` is one terminator, even split across two chunks
                if self.pos == self.lim {
                    self.refill()?;
                }
                if self.pos < self.lim && self.buf[self.pos] == b'\n' {
                    self.pos += 1;
                }
            }
            return self.decode().map(Some);
        }
    }

    /// Java `refill()`: the next chunk, or at the end the final consistency check (once).
    fn refill(&mut self) -> Result<bool, String> {
        if self.eof {
            return Ok(false);
        }
        if self.offset >= self.limit {
            self.eof = true;
            self.pos = 0;
            self.lim = 0;
            self.source.check()?;
            return Ok(false);
        }
        let want = usize::try_from(self.limit - self.offset).map_or(self.buf.len(), |r| r.min(self.buf.len()));
        let n = match self.source.chunk(self.offset, &mut self.buf[..want])? {
            Some(n) if n > 0 => n.min(want),
            _ => return Err(TRUNCATED_WHILE_READING.to_string()),
        };
        self.offset += n as u64;
        self.pos = 0;
        self.lim = n;
        Ok(true)
    }

    fn append(&mut self, from: usize, to: usize) -> Result<(), String> {
        let n = to - from;
        if n == 0 {
            return Ok(());
        }
        let max = self.source.max_line;
        if self.line.len().saturating_add(n) > max {
            return Err(format!("line {} is longer than {} bytes", self.line_no + 1, max));
        }
        self.line.extend_from_slice(&self.buf[from..to]);
        Ok(())
    }

    /// Java `decode()`: count the line, drop a BOM from line 1, decode strictly (REPORT).
    fn decode(&mut self) -> Result<&str, String> {
        self.line_no += 1;
        let from = if self.line_no == 1 && self.line.starts_with(&[0xef, 0xbb, 0xbf]) { 3 } else { 0 };
        std::str::from_utf8(&self.line[from..]).map_err(|_| format!("line {} is not valid UTF-8", self.line_no))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32c_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
        assert_eq!(crc32c(b""), 0);
    }

    #[test]
    fn human_sizes_round_down() {
        assert_eq!(human(1), "1 bytes");
        assert_eq!(human(1023), "1023 bytes");
        assert_eq!(human(1024), "1 KB");
        assert_eq!(human(1024 * 1024 - 1), "1023 KB");
        assert_eq!(human(64 * 1024 * 1024), "64 MB");
        assert_eq!(human(494 * 1024 * 1024 + 5), "494 MB");
    }

    #[test]
    fn readers_and_values_cross_threads() {
        fn check<T: Send + 'static>() {}
        fn shared<T: Send + Sync>() {}
        check::<LineReader>();
        shared::<LazyLines>();
    }
}
