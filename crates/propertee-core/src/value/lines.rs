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
//! unterminated line counts; a line that is not valid in the file's encoding (UTF-8, or the one
//! `FILE_LINES(path, encoding)` names: spec v0.43.0, [`TextEncoding`]) fails with
//! `line N is not valid UTF-8`; an over-long line with `line N is longer than M bytes`.
//!
//! The file is split into lines byte by byte and each line decoded on its own: every encoding
//! this runtime takes writes `\n` and `\r` as those bytes and nothing else with them. `READ_LINES`
//! reads its window the same way ([`window`]), to the end of what it is given rather than to a
//! size known beforehand, and passes over the lines before its start without decoding them.

use super::encoding::TextEncoding;
use super::Value;
use crate::error::TeeError;
use std::borrow::Cow;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Java `LazyLines.DEFAULT_LOAD_LIMIT` (64 MiB).
pub const DEFAULT_LOAD_LIMIT: u64 = 64 * 1024 * 1024;
/// Java `LazyLines.DEFAULT_MAX_LINE` (16 MiB).
pub const DEFAULT_MAX_LINE: usize = 16 * 1024 * 1024;
/// Java `LineReader.CHUNK`: the most bytes one read asks for.
pub const CHUNK: usize = 64 * 1024;
/// The longest line a [`window`] keeps, in bytes: Java's array limit (`Integer.MAX_VALUE - 8`),
/// past which a line is `line N is longer than 2147483639 bytes`.
pub const WINDOW_MAX_LINE: usize = i32::MAX as usize - 8;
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
    /// How the file's bytes are read as text (spec v0.43.0).
    encoding: TextEncoding,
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
        LazyLines::open_in(path, io, TextEncoding::UTF_8)
    }

    /// `FILE_LINES(path, encoding)`: the lines of a file that is not UTF-8 (spec v0.43.0).
    pub fn open_in(path: &str, io: Arc<dyn LinesIo>, encoding: TextEncoding) -> Result<LazyLines, String> {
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
            encoding,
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
            lines.push(Value::string(line.as_ref()));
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

/// Java `LineReader`'s splitting: the bytes a [`Chunks`] gives, cut into lines at `\n`, `\r\n` or
/// `\r` one chunk at a time, each line decoded on its own. Memory is one chunk plus the current
/// line.
struct Scanner {
    /// Bytes to read: a `FILE_LINES` file's size at the call, or `u64::MAX` (Java `TO_END`) for
    /// as many as there are.
    limit: u64,
    max_line: usize,
    encoding: TextEncoding,
    /// Drop a UTF-8 BOM from the first line (`FILE_LINES`; a BOM is UTF-8's, so never in another
    /// encoding).
    drop_bom: bool,
    buf: Vec<u8>,
    /// File offset of the next chunk.
    offset: u64,
    /// `buf[pos..lim]` is not consumed yet.
    pos: usize,
    lim: usize,
    eof: bool,
    line: Vec<u8>,
    /// Lines returned or passed over so far.
    line_no: u64,
}

/// Where a [`Scanner`] gets its bytes (Java `LineReader.Chunks` and its `atEnd` check).
trait Chunks {
    /// Up to `buf.len()` bytes at `offset`: `Ok(None)` (or no bytes) at the end.
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>>;
    /// Called once when the bytes run out.
    fn at_end(&mut self) -> io::Result<()>;
}

impl Scanner {
    fn new(limit: u64, max_line: usize, encoding: TextEncoding, drop_bom: bool) -> Scanner {
        // A small file needs no 64 KiB buffer (many workers streaming small files at once).
        let cap = usize::try_from(limit).map_or(CHUNK, |l| l.min(CHUNK)).max(1);
        let drop_bom = drop_bom && encoding.is_utf8();
        Scanner { limit, max_line, encoding, drop_bom, buf: vec![0; cap], offset: 0, pos: 0, lim: 0, eof: false, line: Vec::new(), line_no: 0 }
    }

    /// Java `scan(keep)`: reads up to the next line's end, its bytes kept for [`Scanner::decode`]
    /// with `keep`. `false` at the end.
    fn scan(&mut self, keep: bool, chunks: &mut dyn Chunks) -> io::Result<bool> {
        self.line.clear();
        let mut any = false;
        loop {
            if self.pos == self.lim && !self.refill(chunks)? {
                return Ok(any);
            }
            any = true;
            // Java's scan advances `pos` before appending, so a failed append leaves it there too.
            let start = self.pos;
            let end = match self.buf[start..self.lim].iter().position(|&b| b == b'\n' || b == b'\r') {
                Some(i) => start + i,
                None => {
                    self.pos = self.lim;
                    if keep {
                        self.append(start, self.lim)?;
                    }
                    continue;
                }
            };
            self.pos = end;
            if keep {
                self.append(start, end)?;
            }
            self.pos = end + 1;
            if self.buf[end] == b'\r' {
                // `\r\n` is one terminator, even split across two chunks
                if self.pos == self.lim {
                    self.refill(chunks)?;
                }
                if self.pos < self.lim && self.buf[self.pos] == b'\n' {
                    self.pos += 1;
                }
            }
            return Ok(true);
        }
    }

    /// Java `skip()`: passes over the next line without decoding it — it need not be valid.
    fn skip(&mut self, chunks: &mut dyn Chunks) -> io::Result<bool> {
        if !self.scan(false, chunks)? {
            return Ok(false);
        }
        self.line_no += 1;
        Ok(true)
    }

    /// Java `refill()`: the next chunk, or at the end the final check (once).
    fn refill(&mut self, chunks: &mut dyn Chunks) -> io::Result<bool> {
        if self.eof {
            return Ok(false);
        }
        if self.offset >= self.limit {
            self.eof = true;
            self.pos = 0;
            self.lim = 0;
            chunks.at_end()?;
            return Ok(false);
        }
        let want = usize::try_from(self.limit - self.offset).map_or(self.buf.len(), |r| r.min(self.buf.len()));
        let n = match chunks.read(self.offset, &mut self.buf[..want])? {
            Some(n) if n > 0 => n.min(want),
            _ if self.limit != u64::MAX => return Err(io::Error::other(TRUNCATED_WHILE_READING)),
            _ => {
                self.eof = true;
                self.pos = 0;
                self.lim = 0;
                chunks.at_end()?;
                return Ok(false);
            }
        };
        self.offset += n as u64;
        self.pos = 0;
        self.lim = n;
        Ok(true)
    }

    fn append(&mut self, from: usize, to: usize) -> io::Result<()> {
        let n = to - from;
        if n == 0 {
            return Ok(());
        }
        if self.line.len().saturating_add(n) > self.max_line {
            return Err(io::Error::other(format!("line {} is longer than {} bytes", self.line_no + 1, self.max_line)));
        }
        self.line.extend_from_slice(&self.buf[from..to]);
        Ok(())
    }

    /// Java `decode()`: count the line, drop a BOM from line 1 (UTF-8 only), decode strictly — a
    /// line that is not valid is a [`Mismatch`](super::encoding::Mismatch) naming it.
    fn decode(&mut self) -> io::Result<Cow<'_, str>> {
        self.line_no += 1;
        let from = if self.drop_bom && self.line_no == 1 && self.line.starts_with(&[0xef, 0xbb, 0xbf]) { 3 } else { 0 };
        match self.encoding.decode_line(&self.line[from..]) {
            Some(text) => Ok(text),
            None => Err(self.encoding.not_valid(self.line_no).into()),
        }
    }
}

/// A `FILE_LINES` file's bytes: each chunk checked and read through the [`Source`], and the file
/// checked once more at the end.
struct SourceChunks<'a>(&'a Source);

impl Chunks for SourceChunks<'_> {
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        self.0.chunk(offset, buf).map_err(io::Error::other)
    }

    fn at_end(&mut self) -> io::Result<()> {
        self.0.check().map_err(io::Error::other)
    }
}

/// One pass over a `FILE_LINES` file (Java `LineReader`): holds no open file between chunks —
/// each chunk is checked, read and closed through the [`LinesIo`] — so it can be suspended
/// anywhere and dropped at any point. Memory is one chunk plus the current line.
pub struct LineReader {
    source: Arc<Source>,
    scanner: Scanner,
}

impl LineReader {
    fn new(source: Arc<Source>) -> LineReader {
        let scanner = Scanner::new(source.size, source.max_line, source.encoding.clone(), true);
        LineReader { source, scanner }
    }

    /// The next line, or `None` after the last one. `Err(reason)` on a read/consistency failure.
    pub fn next_line(&mut self) -> Result<Option<String>, String> {
        Ok(self.advance()?.map(Cow::into_owned))
    }

    /// True when the next [`LineReader::next_line`] call will touch the file (a chunk refill or
    /// the final consistency check) — lets the interpreter run exactly those calls off the baton.
    pub fn needs_io(&self) -> bool {
        let s = &self.scanner;
        if s.eof {
            return false;
        }
        let rest = &s.buf[s.pos..s.lim];
        match rest.iter().position(|&b| b == b'\n' || b == b'\r') {
            None => true,                                          // the line continues past the buffer
            Some(i) => rest[i] == b'\r' && i + 1 == rest.len(), // `\r` last: is a `\n` next?
        }
    }

    /// Java `LineReader.next()`: the next line, validated and without its terminator (and without
    /// the BOM on line 1).
    fn advance(&mut self) -> Result<Option<Cow<'_, str>>, String> {
        let mut chunks = SourceChunks(&self.source);
        if !self.scanner.scan(true, &mut chunks).map_err(|e| e.to_string())? {
            return Ok(None);
        }
        self.scanner.decode().map(Some).map_err(|e| e.to_string())
    }
}

/// A sequence of reads as [`Chunks`] (Java's lambdas over `readAt` or a stream).
struct ReadChunks<F>(F);

impl<F: FnMut(u64, &mut [u8]) -> io::Result<Option<usize>>> Chunks for ReadChunks<F> {
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        (self.0)(offset, buf)
    }

    fn at_end(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A window of lines (`READ_LINES`; Java `LineReader.window`): the lines before `start` (1-based)
/// are passed over without being decoded, then up to `count` (`u64::MAX` for all) are decoded in
/// `encoding` — only the lines returned have to be valid. Reads to the end of what `read` gives
/// (`read(offset, buf)`: up to `buf.len()` bytes at `offset`, `Ok(None)` or none at the end; a
/// sequential source may ignore the offset) and no further than the window needs. A line that
/// is not valid is an error carrying a [`Mismatch`](super::encoding::Mismatch) (`line 3 is not
/// valid UTF-8`); a UTF-8 BOM is kept (it is the first line's), and a line longer than
/// [`WINDOW_MAX_LINE`] bytes is an error.
///
/// ```
/// use propertee_core::value::encoding::{Mismatch, TextEncoding};
/// use propertee_core::value::lines::window;
///
/// let file = b"one\r\n\xff\nthree\n";
/// let read = |offset: u64, buf: &mut [u8]| {
///     let rest = file.get(offset as usize..).unwrap_or_default();
///     let n = rest.len().min(buf.len());
///     buf[..n].copy_from_slice(&rest[..n]);
///     Ok(Some(n))
/// };
/// assert_eq!(window(read, &TextEncoding::UTF_8, 3, 5).unwrap(), ["three"]);
/// let error = window(read, &TextEncoding::UTF_8, 1, 5).unwrap_err();
/// assert_eq!(Mismatch::of(&error).unwrap().to_string(), "line 2 is not valid UTF-8");
/// assert_eq!(window(read, &TextEncoding::of("ISO-8859-1").unwrap(), 2, 1).unwrap(), ["ÿ"]);
/// ```
pub fn window(
    read: impl FnMut(u64, &mut [u8]) -> io::Result<Option<usize>>,
    encoding: &TextEncoding,
    start: u64,
    count: u64,
) -> io::Result<Vec<String>> {
    window_capped(read, encoding, start, count, WINDOW_MAX_LINE)
}

pub(crate) fn window_capped(
    read: impl FnMut(u64, &mut [u8]) -> io::Result<Option<usize>>,
    encoding: &TextEncoding,
    start: u64,
    count: u64,
    max_line: usize,
) -> io::Result<Vec<String>> {
    let mut chunks = ReadChunks(read);
    let mut scanner = Scanner::new(u64::MAX, max_line, encoding.clone(), false);
    let mut lines = Vec::new();
    for _ in 1..start {
        if !scanner.skip(&mut chunks)? {
            return Ok(lines);
        }
    }
    while (lines.len() as u64) < count && scanner.scan(true, &mut chunks)? {
        lines.push(scanner.decode()?.into_owned());
    }
    Ok(lines)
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
