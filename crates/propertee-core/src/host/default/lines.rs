//! `Files.lines(path, UTF_8)` as `DefaultPlatformProvider.readLines` consumes it
//! (`lines.skip(start - 1).limit(count)`), reproduced including where a decoding error is noticed:
//!
//! - `FileChannelLinesSpliterator` reads the file through positional reads up to its length at
//!   open time (the *fence*), feeding a `StreamDecoder` whose byte buffer holds 8192 bytes;
//! - each `BufferedReader.fill()` decodes one such chunk (plus an incomplete sequence carried
//!   over from the previous one) in a single `CharsetDecoder` pass — a malformed sequence
//!   anywhere in the chunk fails the read, even past the requested lines;
//! - `readLine` ends lines at `\n`, `\r` or `\r\n`, returns a final unterminated line only if
//!   it is non-empty, and the stream stops pulling lines once `limit` is reached.
//!
//! Java reads files of zero reported size (special files) or over 2 GiB through an
//! `InputStream` instead, whose decode windows can span several chunks; this port uses the same
//! 8192-byte windows for those (documented deviation: only *where* a malformed sequence beyond
//! the requested lines is noticed can differ, never the lines returned), read sequentially as
//! the stream does, so FIFOs and pipes work too.
//!
//! Java's arrays cannot grow past [`MAX_ARRAY_SIZE`]: reading a source of unknown size (a FIFO,
//! a pipe, a character device such as `/dev/zero`: all report size 0), or a file that grows
//! while it is read, stops there with [`array_too_large`] where Java throws `OutOfMemoryError`
//! (`readAll` past the limit, `readLines` on a line longer than it).

use super::jstring::{decoder_scan, malformed_input, DecoderStop};
use super::nio;
use std::fs::File;
use std::io::{self, Read};

/// `StreamDecoder.DEFAULT_BYTE_BUFFER_SIZE`.
const BYTE_BUFFER: usize = 8192;

/// Java's array size limit, `ArraysSupport.SOFT_MAX_ARRAY_LENGTH` (`Integer.MAX_VALUE - 8`).
///
/// `Files.readAllBytes`, `BufferedReader.readLine` (its `StringBuilder`) and
/// `ByteArrayOutputStream` grow their arrays up to about this length and then throw
/// `OutOfMemoryError`. Every reader of a source whose size is not known in advance keeps at
/// most this many bytes (of one line, for a line reader) and then fails with
/// [`array_too_large`]: `READ_FILE`, `READ_JSON_FILE` and `READ_LINES` of a FIFO, a pipe or a
/// character device such as `/dev/zero`, an HTTP body, and the CLI's own script, module,
/// console and DAP reads. So an endless source ends the read at about 2 GiB instead of taking
/// all memory.
pub const MAX_ARRAY_SIZE: usize = i32::MAX as usize - 8;

/// The error of a read that passes [`MAX_ARRAY_SIZE`], and of `READ_FILE` of a file over
/// 2 GiB: `ErrorKind::OutOfMemory` with the message of Java's `OutOfMemoryError`,
/// `Required array size too large` (Java does not catch that error: its run dies there).
pub fn array_too_large() -> io::Error {
    io::Error::new(io::ErrorKind::OutOfMemory, "Required array size too large")
}

pub(crate) struct LineReader {
    file: File,
    /// Bytes still to read (`fence - index`); `None` reads to the real end (stream path).
    remaining: Option<u64>,
    index: u64,
    /// Undecoded bytes (an incomplete sequence carried to the next chunk).
    bb: Vec<u8>,
    eof: bool,
    /// The current `BufferedReader` char buffer and the read position in it.
    cb: String,
    pos: usize,
    skip_lf: bool,
    /// The longest line, in bytes ([`MAX_ARRAY_SIZE`]: the `StringBuilder`'s limit).
    max_line: usize,
}

impl LineReader {
    /// `Files.lines` opening the file: `FileChannel.open(path, READ)`, then `size()` picks the
    /// fenced channel path for `0 < size <= Integer.MAX_VALUE`.
    pub(crate) fn open(normalized: &str, max_line: usize) -> io::Result<LineReader> {
        let file = File::open(nio::sys_path(normalized)).map_err(|e| nio::path_error(&e, normalized))?;
        let size = file.metadata().map_err(|e| nio::io_error(&e))?.len();
        let remaining = if size > 0 && size <= i32::MAX as u64 { Some(size) } else { None };
        Ok(LineReader {
            file,
            remaining,
            index: 0,
            bb: Vec::new(),
            eof: false,
            cb: String::new(),
            pos: 0,
            skip_lf: false,
            max_line,
        })
    }

    /// One read into the byte buffer (`StreamDecoder.readBytes` through the spliterator's
    /// channel): `Ok(false)` at end of input.
    fn read_bytes(&mut self) -> io::Result<bool> {
        let mut want = BYTE_BUFFER.saturating_sub(self.bb.len());
        if let Some(rem) = self.remaining {
            if rem == 0 {
                return Ok(false);
            }
            want = want.min(rem as usize);
        }
        if want == 0 {
            // Cannot happen (the carried tail is at most 3 bytes), but never spin.
            return Ok(false);
        }
        let mut chunk = vec![0u8; want];
        let n = loop {
            let read = match self.remaining {
                Some(_) => read_at(&mut self.file, self.index, &mut chunk),
                // The `InputStream` path reads sequentially (a FIFO or a pipe cannot seek).
                None => self.file.read(&mut chunk),
            };
            match read {
                Ok(n) => break n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(nio::io_error(&e)),
            }
        };
        if n == 0 {
            // The file shrank since it was opened: the channel reports end of stream.
            if let Some(rem) = self.remaining.as_mut() {
                *rem = 0;
            }
            return Ok(false);
        }
        self.index += n as u64;
        if let Some(rem) = self.remaining.as_mut() {
            *rem -= n as u64;
        }
        self.bb.extend_from_slice(&chunk[..n]);
        Ok(true)
    }

    /// `BufferedReader.fill()` → `StreamDecoder.implRead`: decode the next chunk into a fresh
    /// char buffer. Leaves `cb` empty at end of input.
    fn fill(&mut self) -> io::Result<()> {
        self.cb.clear();
        self.pos = 0;
        loop {
            let (valid, stop) = decoder_scan(&self.bb);
            if let DecoderStop::Malformed(n) = stop {
                return Err(malformed_input(n));
            }
            if valid > 0 {
                self.cb.push_str(std::str::from_utf8(&self.bb[..valid]).unwrap_or_default());
                self.bb.drain(..valid);
                // `cb.position() > 0 && !inReady()`: return what this chunk produced.
                return Ok(());
            }
            if self.eof {
                return Ok(());
            }
            if !self.read_bytes()? {
                self.eof = true;
                if self.bb.is_empty() {
                    return Ok(());
                }
                // decode(bb, cb, endOfInput = true) on the incomplete tail.
                return Err(malformed_input(self.bb.len()));
            }
        }
    }

    /// `BufferedReader.readLine()`; a line longer than `max_line` bytes is [`array_too_large`].
    pub(crate) fn read_line(&mut self) -> io::Result<Option<String>> {
        let max_line = self.max_line;
        let mut s: Option<String> = None;
        let mut omit_lf = self.skip_lf;
        loop {
            if self.pos >= self.cb.len() {
                self.fill()?;
            }
            if self.pos >= self.cb.len() {
                return Ok(match s {
                    Some(line) if !line.is_empty() => Some(line),
                    _ => None,
                });
            }
            if omit_lf && self.cb.as_bytes()[self.pos] == b'\n' {
                self.pos += 1;
            }
            self.skip_lf = false;
            omit_lf = false;
            let rest = &self.cb[self.pos..];
            match rest.find(['\n', '\r']) {
                Some(i) => {
                    let eol = rest.as_bytes()[i];
                    let mut line = s.take().unwrap_or_default();
                    push_line(&mut line, &rest[..i], max_line)?;
                    self.pos += i + 1;
                    if eol == b'\r' {
                        self.skip_lf = true;
                    }
                    return Ok(Some(line));
                }
                None => {
                    push_line(s.get_or_insert_with(String::new), rest, max_line)?;
                    self.pos = self.cb.len();
                }
            }
        }
    }
}

/// `StringBuilder.append` of the line being read, which cannot grow past `max_line` bytes.
fn push_line(line: &mut String, piece: &str, max_line: usize) -> io::Result<()> {
    if line.len() + piece.len() > max_line {
        return Err(array_too_large());
    }
    line.push_str(piece);
    Ok(())
}

#[cfg(unix)]
fn read_at(file: &mut File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.read_at(buf, offset)
}

#[cfg(not(unix))]
fn read_at(file: &mut File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(offset))?;
    file.read(buf)
}

/// `readLines(path, start, count)`: skip `start - 1` lines, then collect up to `count`.
pub(crate) fn read_lines(normalized: &str, start: u64, count: u64) -> io::Result<Vec<String>> {
    read_lines_capped(normalized, start, count, MAX_ARRAY_SIZE)
}

fn read_lines_capped(normalized: &str, start: u64, count: u64, max_line: usize) -> io::Result<Vec<String>> {
    let mut reader = LineReader::open(normalized, max_line)?;
    let mut skip = start.saturating_sub(1);
    let mut out = Vec::new();
    while (out.len() as u64) < count {
        match reader.read_line()? {
            None => break,
            Some(_) if skip > 0 => skip -= 1,
            Some(line) => out.push(line),
        }
    }
    Ok(out)
}

/// `Files.readAllBytes` (as `Files.readString` uses it): open, then read to the end.
pub(crate) fn read_all(normalized: &str) -> io::Result<Vec<u8>> {
    let file = File::open(nio::sys_path(normalized)).map_err(|e| nio::path_error(&e, normalized))?;
    let size = file.metadata().map_err(|e| nio::io_error(&e))?.len();
    read_all_bytes(file, size).map_err(|e| nio::io_error(&e))
}

/// `Files.readAllBytes` after the open: `src`, whose size (`SeekableByteChannel.size()`) is
/// `size`, read to its end.
///
/// A `size` over 2 GiB fails at once with [`array_too_large`], as in Java. Java allocates
/// `size` bytes and grows the array while the source has more, so a source of unknown size
/// (size 0: a FIFO, a pipe, a character device) or a file that grows while it is read fails the
/// same way once it has given more than `max(size, MAX_ARRAY_SIZE)` bytes. Read errors are
/// returned as they are (the caller maps them to Java's messages).
pub fn read_all_bytes(src: impl Read, size: u64) -> io::Result<Vec<u8>> {
    read_capped(src, size, MAX_ARRAY_SIZE)
}

fn read_capped(src: impl Read, size: u64, cap: usize) -> io::Result<Vec<u8>> {
    if size > i32::MAX as u64 {
        // Java throws OutOfMemoryError("Required array size too large") here.
        return Err(array_too_large());
    }
    let limit = (size as usize).max(cap);
    // Java allocates `size` up front; so does this, fallibly (a size that cannot be allocated is
    // an `OutOfMemory` error, as std's `File::read_to_end` reserves it), and the read grows the
    // buffer only past it.
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size as usize)?;
    src.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(array_too_large());
    }
    Ok(bytes)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    const CAP: usize = 100_000;

    /// A FIFO's writer thread; [`done`] stops it.
    struct Writer {
        thread: std::thread::JoinHandle<()>,
        stop: mpsc::Sender<()>,
    }

    /// A fresh FIFO with a writer thread that sends `data` (then closes it).
    ///
    /// macOS can lose a FIFO's end of file. In a gate run on 2026-10-21 (Darwin 25.5, the
    /// workspace's tests in parallel) the reader of the first FIFO of
    /// `reads_of_unknown_size_stop_at_the_array_limit` had read all its bytes and then stayed
    /// blocked in `read` for six minutes after this writer had closed, with no process holding
    /// the write end, until one more writer opened and closed the FIFO (it did not recur in
    /// 2,150 further runs of these tests). So after its close the writer opens and closes the
    /// FIFO again every 50 ms until [`done`], for reading and writing (which never blocks): an
    /// end of file that is lost is sent again, and the suite cannot hang here.
    fn fifo(data: Vec<u8>) -> (PathBuf, Writer) {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("pt-lines-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fifo");
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        let p = path.clone();
        let (stop, stopped) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut w = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
            let _ = w.write_all(&data); // the reader may stop early
            drop(w);
            while stopped.recv_timeout(Duration::from_millis(50)) == Err(mpsc::RecvTimeoutError::Timeout) {
                let _ = std::fs::OpenOptions::new().read(true).write(true).open(&p);
            }
        });
        (path, Writer { thread, stop })
    }

    fn done(path: PathBuf, writer: Writer) {
        drop(writer.stop);
        writer.thread.join().unwrap();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    fn too_large<T: std::fmt::Debug>(r: io::Result<T>) -> bool {
        matches!(r, Err(e) if e.kind() == io::ErrorKind::OutOfMemory && e.to_string() == "Required array size too large")
    }

    #[test]
    fn reads_of_unknown_size_stop_at_the_array_limit() {
        // /dev/zero never ends; a FIFO reports size 0
        assert!(too_large(read_capped(File::open("/dev/zero").unwrap(), 0, CAP)));
        for (len, ok) in [(CAP, true), (CAP + 1, false)] {
            let (path, writer) = fifo(vec![b'a'; len]);
            let read = read_capped(File::open(&path).unwrap(), 0, CAP);
            if ok {
                assert_eq!(read.unwrap().len(), len);
            } else {
                assert!(too_large(read), "{len} bytes");
            }
            done(path, writer);
        }
        // a file's own size is never cut short; only growth past max(size, limit) is
        let bytes = vec![b'b'; 3 * CAP];
        assert_eq!(read_capped(&bytes[..], bytes.len() as u64, CAP).unwrap().len(), 3 * CAP);
        assert!(too_large(read_capped(&bytes[..], CAP as u64 / 2, CAP)));
        assert!(too_large(read_capped(&bytes[..0], i32::MAX as u64 + 1, CAP)));
    }

    #[test]
    fn read_lines_streams_fifos_and_caps_a_line() {
        // the stream path reads sequentially: a FIFO cannot seek
        let (path, writer) = fifo(b"one\r\ntwo\nthree".to_vec());
        let p = path.to_str().unwrap();
        assert_eq!(read_lines_capped(p, 2, 5, CAP).unwrap(), ["two", "three"]);
        done(path, writer);
        // a line of exactly the limit is kept, one byte more is too large (also in a later line)
        let mut data = b"short\n".to_vec();
        data.extend(vec![b'x'; CAP]);
        data.extend(b"\nend\n");
        let (path, writer) = fifo(data);
        let lines = read_lines_capped(path.to_str().unwrap(), 1, 3, CAP).unwrap();
        assert_eq!((lines[1].len(), lines[2].as_str()), (CAP, "end"));
        done(path, writer);
        let mut data = b"short\n".to_vec();
        data.extend(vec![b'x'; CAP + 1]);
        let (path, writer) = fifo(data);
        assert!(too_large(read_lines_capped(path.to_str().unwrap(), 1, 3, CAP)));
        done(path, writer);
        assert!(too_large(read_lines_capped("/dev/zero", 1, 1, CAP)));
    }
}
