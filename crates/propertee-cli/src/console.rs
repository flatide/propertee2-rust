//! Console streams: Java's `BufferedReader(InputStreamReader(System.in, UTF_8))` line reader and
//! the `PrintStream`s over `System.out` / `System.err`, as the REPL, its debugger console and
//! script mode use them.

use crate::java;
use propertee_core::interp::Sink;
use std::io::{self, IsTerminal, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};

/// Lock a mutex, ignoring poisoning (a panicked holder must not take the console down too).
pub(crate) fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Java `BufferedReader.readLine` over a byte stream decoded as UTF-8 (malformed input becomes
/// U+FFFD the way `InputStreamReader` replaces it, see [`java::decode_utf8`]).
///
/// A line ends at `\n`, `\r` or `\r\n` (an `\n` right after a line-ending `\r` is skipped, even
/// when it arrives with the next read, or after an end of input in between: `BufferedReader`
/// keeps its `skipLF` when `readLine` returns null). End of input is not sticky: every call reads
/// again, so Ctrl-D on a terminal ends only the prompt that is reading, like Java. A line longer
/// than Java's array limit ([`MAX_ARRAY_SIZE`] bytes) is the error [`array_too_large`].
///
/// [`MAX_ARRAY_SIZE`]: propertee_core::host::default::MAX_ARRAY_SIZE
/// [`array_too_large`]: propertee_core::host::default::array_too_large
pub struct LineReader {
    src: Box<dyn Read + Send>,
    buf: Box<[u8]>,
    start: usize,
    end: usize,
    skip_lf: bool,
    max_line: usize,
}

impl LineReader {
    /// A reader over `src` (an 8 KiB buffer, like `BufferedReader`'s).
    pub fn new(src: impl Read + Send + 'static) -> LineReader {
        LineReader {
            src: Box::new(src),
            buf: vec![0u8; 8192].into_boxed_slice(),
            start: 0,
            end: 0,
            skip_lf: false,
            max_line: propertee_core::host::default::MAX_ARRAY_SIZE,
        }
    }

    /// The next line without its terminator; `None` at end of input.
    pub fn read_line(&mut self) -> io::Result<Option<String>> {
        let mut line: Vec<u8> = Vec::new();
        let mut any = false;
        loop {
            if self.start == self.end {
                let n = loop {
                    match self.src.read(&mut self.buf) {
                        Ok(n) => break n,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(e),
                    }
                };
                if n == 0 {
                    // End of input; a pending CR stays pending (Java's skipLF survives it).
                    return Ok(any.then(|| java::decode_utf8(&line)));
                }
                self.start = 0;
                self.end = n;
            }
            if self.skip_lf {
                self.skip_lf = false;
                if self.buf[self.start] == b'\n' {
                    self.start += 1;
                    continue;
                }
            }
            let chunk = &self.buf[self.start..self.end];
            match chunk.iter().position(|&b| b == b'\n' || b == b'\r') {
                Some(i) => {
                    push_line(&mut line, &chunk[..i], self.max_line)?;
                    self.skip_lf = chunk[i] == b'\r';
                    self.start += i + 1;
                    return Ok(Some(java::decode_utf8(&line)));
                }
                None => {
                    push_line(&mut line, chunk, self.max_line)?;
                    any = true;
                    self.start = self.end;
                }
            }
        }
    }
}

/// `StringBuilder.append` of the line being read, which cannot grow past `max_line` bytes.
fn push_line(line: &mut Vec<u8>, bytes: &[u8], max_line: usize) -> io::Result<()> {
    if line.len() + bytes.len() > max_line {
        return Err(propertee_core::host::default::array_too_large());
    }
    line.extend_from_slice(bytes);
    Ok(())
}

/// The line reader shared by the REPL prompt and the debugger prompt (one stdin).
pub type SharedInput = Arc<Mutex<LineReader>>;

/// Wrap a reader for sharing.
pub fn shared_input(src: impl Read + Send + 'static) -> SharedInput {
    Arc::new(Mutex::new(LineReader::new(src)))
}

/// Read one line from a shared reader.
pub fn read_line(input: &SharedInput) -> io::Result<Option<String>> {
    lock(input).read_line()
}

/// A `PrintStream`: whole lines written and flushed at once; write errors are swallowed (Java's
/// `PrintStream` only sets its error flag — a closed pipe never kills the run).
#[derive(Clone)]
pub struct Output {
    w: Arc<Mutex<Box<dyn Write + Send>>>,
}

impl Output {
    /// A stream over `w`.
    pub fn new(w: impl Write + Send + 'static) -> Output {
        Output { w: Arc::new(Mutex::new(Box::new(w))) }
    }

    /// `System.out`.
    pub fn stdout() -> Output {
        Output::new(io::stdout())
    }

    /// `System.err`.
    pub fn stderr() -> Output {
        Output::new(io::stderr())
    }

    /// `println(s)`.
    pub fn println(&self, s: &str) {
        let mut line = String::with_capacity(s.len() + 1);
        line.push_str(s);
        line.push('\n');
        self.print(&line);
    }

    /// `print(s)` + `flush()` (prompts).
    pub fn print(&self, s: &str) {
        let mut w = lock(&self.w);
        let _ = w.write_all(s.as_bytes());
        let _ = w.flush();
    }

    /// A line sink for the engine (`out::println`).
    pub fn sink(&self) -> Sink {
        let out = self.clone();
        Box::new(move |line: &str| out.println(line))
    }
}

/// `PrintStream.write(buf, off, len)` + `flush()`: the bytes go out at once under the stream's lock
/// (so a batch of lines from `--show-shell` never mixes with a line `println` writes), and a write
/// error is swallowed as `PrintStream` swallows it.
impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut w = lock(&self.w);
        let _ = w.write_all(buf);
        let _ = w.flush();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An in-memory `Write` target whose bytes can be read back (tests, buffered capture).
#[derive(Clone, Default)]
pub struct Capture(Arc<Mutex<Vec<u8>>>);

impl Capture {
    /// An empty capture.
    pub fn new() -> Capture {
        Capture::default()
    }

    /// Everything written so far, as (lossy) UTF-8.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&lock(&self.0)).into_owned()
    }

    /// An [`Output`] writing into this capture.
    pub fn output(&self) -> Output {
        Output::new(self.clone())
    }
}

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        lock(&self.0).extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Java `System.console() != null` on JDK 25: both stdin and stdout are terminals. Prompts and
/// the banner appear only then, so piped input produces clean output.
pub fn is_interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// The message of an `IOException` as Java prints it (`strerror` text, no Rust suffix).
pub fn io_message(e: &io::Error) -> String {
    propertee_core::host::default::io_error(e).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader handing out fixed chunks (simulates pipe reads of arbitrary sizes).
    struct Chunks(Vec<Vec<u8>>);

    impl Read for Chunks {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let chunk = self.0.remove(0);
            let n = chunk.len().min(buf.len());
            buf[..n].copy_from_slice(&chunk[..n]);
            if n < chunk.len() {
                self.0.insert(0, chunk[n..].to_vec());
            }
            Ok(n)
        }
    }

    fn lines(chunks: &[&[u8]]) -> Vec<Option<String>> {
        let mut r = LineReader::new(Chunks(chunks.iter().map(|c| c.to_vec()).collect()));
        let mut out = Vec::new();
        loop {
            let l = r.read_line().unwrap();
            let end = l.is_none();
            out.push(l);
            if end {
                return out;
            }
        }
    }

    fn s(x: &str) -> Option<String> {
        Some(x.to_string())
    }

    #[test]
    fn terminators_are_javas() {
        assert_eq!(lines(&[b"a\nb\r\nc\rd"]), vec![s("a"), s("b"), s("c"), s("d"), None]);
        assert_eq!(lines(&[b"a\r", b"\nb\n"]), vec![s("a"), s("b"), None]); // CRLF split across reads
        assert_eq!(lines(&[b"\r\r\n\n"]), vec![s(""), s(""), s(""), None]);
        assert_eq!(lines(&[b""]), vec![None]);
        assert_eq!(lines(&[b"x\r"]), vec![s("x"), None]);
    }

    #[test]
    fn utf8_split_across_reads_and_malformed_bytes() {
        let k = "한글".as_bytes();
        assert_eq!(lines(&[&k[..2], &k[2..], b"\n"]), vec![s("한글"), None]);
        assert_eq!(lines(&[b"a\xc3(\n"]), vec![s("a\u{fffd}("), None]);
        // a UTF-8-encoded surrogate is one malformed unit for Java's decoder
        assert_eq!(
            lines(&[b"\xed\xa0", b"\x80\xed\xa0\r\xed\xa0\xed\n"]),
            vec![s("\u{fffd}\u{fffd}"), s("\u{fffd}\u{fffd}"), None]
        );
    }

    #[test]
    fn end_of_input_is_not_sticky() {
        // A terminal delivers EOF (Ctrl-D) once; the next read blocks for more input.
        struct Tty(Vec<Option<&'static [u8]>>);
        impl Read for Tty {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                match self.0.first().copied() {
                    None => Ok(0),
                    Some(next) => {
                        self.0.remove(0);
                        let b = next.unwrap_or(b"");
                        buf[..b.len()].copy_from_slice(b);
                        Ok(b.len())
                    }
                }
            }
        }
        let mut r = LineReader::new(Tty(vec![Some(b"a\n"), None, Some(b"b\n")]));
        assert_eq!(r.read_line().unwrap(), s("a"));
        assert_eq!(r.read_line().unwrap(), None);
        assert_eq!(r.read_line().unwrap(), s("b"));
        // JDK 25 BufferedReader over the same reads: its skipLF outlives an end of input.
        type Reads = &'static [Option<&'static [u8]>];
        let cases: [(Reads, &[Option<&str>]); 6] = [
            (&[Some(b"x\r"), None, Some(b"\ny\n")], &[Some("x"), None, Some("y"), None]),
            (&[Some(b"x\r"), None, Some(b"\r\ny\n")], &[Some("x"), None, Some(""), Some("y"), None]),
            (&[Some(b"ab"), None, Some(b"cd\n")], &[Some("ab"), Some("cd"), None]),
            (&[Some(b"x\r"), Some(b"\n"), None, Some(b"z\n")], &[Some("x"), None, Some("z"), None]),
            (&[Some(b"x\r"), None, None, Some(b"\nq\n")], &[Some("x"), None, None, Some("q"), None]),
            (&[Some(b"x\n"), None, Some(b"\ny\n")], &[Some("x"), None, Some(""), Some("y"), None]),
        ];
        for (reads, want) in cases {
            let mut r = LineReader::new(Tty(reads.to_vec()));
            let got: Vec<Option<String>> = want.iter().map(|_| r.read_line().unwrap()).collect();
            let want: Vec<Option<String>> = want.iter().map(|w| w.map(str::to_string)).collect();
            assert_eq!(got, want, "{reads:?}");
        }
    }

    #[test]
    fn output_lines_and_capture() {
        let cap = Capture::new();
        let out = cap.output();
        out.println("one");
        out.print("pt> ");
        let mut sink = out.sink();
        sink("two");
        assert_eq!(cap.text(), "one\npt> two\n");
    }

    #[test]
    fn a_line_past_the_array_limit_is_an_error() {
        let chunks = Chunks(vec![b"abc\n".to_vec(), vec![b'x'; 6], vec![b'y'; 3], b"\n".to_vec(), vec![b'z'; 10]]);
        let mut r = LineReader { max_line: 9, ..LineReader::new(chunks) };
        assert_eq!(r.read_line().unwrap(), s("abc"));
        assert_eq!(r.read_line().unwrap(), s("xxxxxxyyy")); // exactly the limit
        let e = r.read_line().unwrap_err();
        assert_eq!((e.kind(), e.to_string()), (io::ErrorKind::OutOfMemory, "Required array size too large".to_string()));
    }

    #[test]
    fn io_messages_drop_the_rust_suffix() {
        let e = io::Error::from_raw_os_error(21);
        assert_eq!(io_message(&e), "Is a directory");
    }
}
