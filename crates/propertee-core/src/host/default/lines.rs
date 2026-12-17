//! The default platform's text reads: `READ_LINES` as Java's `DefaultPlatformProvider.readLines`
//! does it since 0.57.0 (spec v0.43.0) — `LineReader.window` over `Files.newInputStream(path)`,
//! so the file is read as a stream, to its end (a pipe or a `/proc` file has no size to go by),
//! and only as far as the window needs; the lines before the window are passed over without
//! being decoded, and a line of the window that is not valid UTF-8 is a
//! [`Mismatch`](crate::value::encoding::Mismatch) naming it — and `Files.readAllBytes` for
//! `READ_FILE` and `READ_JSON_FILE`.
//!
//! Java's arrays cannot grow past [`MAX_ARRAY_SIZE`]: a whole-file read of a source of unknown
//! size (a FIFO, a pipe, a character device such as `/dev/zero`: all report size 0), or of a file
//! that grows while it is read, stops there with [`array_too_large`] where Java throws
//! `OutOfMemoryError`; a window keeps a line of at most that many bytes (`line N is longer than
//! 2147483639 bytes`, Java's `LineReader` limit).

use super::nio;
use crate::value::encoding::TextEncoding;
use crate::value::lines::{window_capped, WINDOW_MAX_LINE};
use std::fs::File;
use std::io::{self, Read};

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

/// `readLines(path, start, count)`: the window, read from the file as a stream.
pub(crate) fn read_lines(normalized: &str, start: u64, count: u64) -> io::Result<Vec<String>> {
    read_lines_capped(normalized, start, count, WINDOW_MAX_LINE)
}

fn read_lines_capped(normalized: &str, start: u64, count: u64, max_line: usize) -> io::Result<Vec<String>> {
    let mut file = File::open(nio::sys_path(normalized)).map_err(|e| nio::path_error(&e, normalized))?;
    // `in.read(buf, 0, len)`: the stream ignores the offset; read errors carry the OS's text alone
    let read = |_offset: u64, buf: &mut [u8]| loop {
        match file.read(buf) {
            Ok(0) => return Ok(None),
            Ok(n) => return Ok(Some(n)),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(nio::io_error(&e)),
        }
    };
    window_capped(read, &TextEncoding::UTF_8, start, count, max_line)
}

/// `Files.readAllBytes`: open, then read to the end.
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
        let longer = |n: usize| format!("line {n} is longer than {CAP} bytes");
        // the stream reads sequentially: a FIFO cannot seek
        let (path, writer) = fifo(b"one\r\ntwo\nthree".to_vec());
        let p = path.to_str().unwrap();
        assert_eq!(read_lines_capped(p, 2, 5, CAP).unwrap(), ["two", "three"]);
        done(path, writer);
        // a line of exactly the limit is kept, one byte more is too long (also in a later line);
        // a line passed over is not kept, so it may be longer
        let mut data = b"short\n".to_vec();
        data.extend(vec![b'x'; CAP]);
        data.extend(b"\nend\n");
        let (path, writer) = fifo(data);
        let lines = read_lines_capped(path.to_str().unwrap(), 1, 3, CAP).unwrap();
        assert_eq!((lines[1].len(), lines[2].as_str()), (CAP, "end"));
        done(path, writer);
        let mut data = b"short\n".to_vec();
        data.extend(vec![b'x'; CAP + 1]);
        data.extend(b"\nend\n");
        let (path, writer) = fifo(data.clone());
        assert_eq!(read_lines_capped(path.to_str().unwrap(), 1, 3, CAP).unwrap_err().to_string(), longer(2));
        done(path, writer);
        let (path, writer) = fifo(data);
        assert_eq!(read_lines_capped(path.to_str().unwrap(), 3, 1, CAP).unwrap(), ["end"]);
        done(path, writer);
        assert_eq!(read_lines_capped("/dev/zero", 1, 1, CAP).unwrap_err().to_string(), longer(1));
    }
}
