//! DAP wire format (Java `cli/Dap.readMessage`, `readHeaderLine`, `send`): `Content-Length`
//! framing over byte streams, messages parsed with the engine's own JSON parser and serialized
//! with its JSON formatter (`JsonParser` / `TeeFormat.json`), so numbers keep Java's int/double
//! distinction and the output bytes match.
//!
//! Reading tolerates what Java tolerates: header names in any case, bare-LF line ends, CRs
//! anywhere in a header line, trailing whitespace, unknown headers, the last `Content-Length`
//! winning. A missing or negative length, or end of input before a complete frame, ends the
//! session. Java crashes on a non-numeric length, a body that is not JSON or not an object; here
//! those end the session with an error ([`FrameError::Malformed`]). So does a request whose
//! `seq` or `command` holds a numeral too large to represent: Java dies echoing it (the server
//! checks that before it dispatches, [`crate::dap`]).

use crate::console::lock;
use crate::java;
use propertee_core::value::{format, json, Obj, Value};
use std::io::{self, BufRead, Read, Write};
use std::sync::Mutex;

/// Why reading a frame failed.
#[derive(Debug)]
pub enum FrameError {
    /// The input stream failed (Java `IOException`: `propertee2: --dap: <message>`, exit 1).
    Io(io::Error),
    /// A frame Java cannot handle (an uncaught exception there; exit 1 either way).
    Malformed(String),
}

/// Reads framed DAP messages.
pub struct FrameReader<R: BufRead> {
    input: R,
    /// The longest header line (Java's array limit, as its `StringBuilder` has).
    max_line: usize,
}

impl<R: BufRead> FrameReader<R> {
    /// A reader over the client's stream.
    pub fn new(input: R) -> FrameReader<R> {
        FrameReader { input, max_line: propertee_core::host::default::MAX_ARRAY_SIZE }
    }

    /// The next message; `Ok(None)` at end of input or when the framing ends the session.
    pub fn read_message(&mut self) -> Result<Option<Obj>, FrameError> {
        let mut length: i64 = -1;
        loop {
            match self.read_header_line().map_err(FrameError::Io)? {
                None => return Ok(None), // EOF
                Some(header) if header.is_empty() => break,
                Some(header) => {
                    let name = header.get(..15);
                    if name.is_some_and(|n| n.eq_ignore_ascii_case("Content-Length:")) {
                        let value = java::trim(&header[15..]);
                        length = i64::from(java::parse_int(value).map_err(FrameError::Malformed)?);
                    }
                }
            }
        }
        if length < 0 {
            return Ok(None); // malformed: end the session
        }
        let mut body = Vec::new();
        (&mut self.input).take(length as u64).read_to_end(&mut body).map_err(FrameError::Io)?;
        if (body.len() as u64) < length as u64 {
            return Ok(None);
        }
        // Java `new String(body, UTF_8)`
        let text = java::decode_utf8(&body);
        match json::parse(&text) {
            Ok(Value::Object(ref o)) => Ok(Some(o.snapshot())),
            // `null` is the empty object (spec v0.41.0): Java's cast to `Map` takes it, and a
            // message without a `type` is skipped
            Ok(Value::Null) => Ok(Some(Obj::new())),
            Ok(_) => Err(FrameError::Malformed("DAP message is not a JSON object".to_string())),
            Err(e) => Err(FrameError::Malformed(e.message)),
        }
    }

    /// One header line without its line end (bytes as Latin-1 chars, CRs dropped, trailing
    /// whitespace stripped); `None` at end of input with nothing (but CRs) read. A line longer
    /// than Java's array limit is an `OutOfMemory` error (Java's `OutOfMemoryError`).
    fn read_header_line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        let mut chars = 0usize;
        loop {
            let buf = match self.input.fill_buf() {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if buf.is_empty() {
                // a partial line at EOF still counts (unstripped, as in Java)
                return Ok((!line.is_empty()).then_some(line));
            }
            let mut used = 0;
            let mut done = false;
            for &b in buf {
                used += 1;
                if b == b'\n' {
                    done = true;
                    break;
                }
                if b != b'\r' {
                    chars += 1;
                    if chars > self.max_line {
                        return Err(propertee_core::host::default::array_too_large());
                    }
                    line.push(char::from(b));
                }
            }
            self.input.consume(used);
            if done {
                let kept = line.trim_end_matches(java::is_whitespace).len();
                line.truncate(kept);
                return Ok(Some(line));
            }
        }
    }
}

/// The serialized sending side: one lock around the sequence counter and the stream (Java's
/// `synchronized send`, which assigns `seq` as the message's last key).
pub struct Wire {
    inner: Mutex<WireInner>,
}

struct WireInner {
    out: Box<dyn Write + Send>,
    seq: i32,
    closed: bool,
}

impl Wire {
    /// A wire writing to the client's stream; `seq` starts at 1.
    pub fn new(out: impl Write + Send + 'static) -> Wire {
        Wire { inner: Mutex::new(WireInner { out: Box::new(out), seq: 1, closed: false }) }
    }

    /// Stop sending: the session is over (Java's process is exiting at that point, so a script
    /// thread still running never writes again).
    pub fn close(&self) {
        lock(&self.inner).closed = true;
    }

    /// Frame and write one message; a write failure is ignored (the client is gone — the read
    /// loop will see end of input).
    pub fn send(&self, mut message: Obj) {
        let mut inner = lock(&self.inner);
        if inner.closed {
            return;
        }
        let seq = inner.seq;
        inner.seq = inner.seq.wrapping_add(1);
        message.insert("seq", Value::from(seq));
        let body = format::json(&Value::object(message)).unwrap_or_default();
        let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        frame.extend_from_slice(body.as_bytes());
        let _ = inner.out.write_all(&frame);
        let _ = inner.out.flush();
    }
}

/// Encode one message as a frame (what [`Wire::send`] writes, without the `seq` key).
pub fn encode_frame(message: &Obj) -> Vec<u8> {
    let body = format::json(&Value::object(message.clone())).unwrap_or_default();
    let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    frame.extend_from_slice(body.as_bytes());
    frame
}

/// Java `Dap.map(k1, v1, …)`: an insertion-ordered object.
pub fn obj<const N: usize>(pairs: [(&str, Value); N]) -> Obj {
    let mut o = Obj::with_capacity(N);
    for (k, v) in pairs {
        o.insert(k, v);
    }
    o
}

/// `Map.get(key)` as a value to echo back: an absent key is Java `null`, which
/// `TeeFormat.json` writes as the STRING `"null"` (JSON `null` itself stays `null`).
pub fn echo_field(message: &Obj, key: &str) -> Value {
    message.get(key).cloned().unwrap_or_else(|| Value::string("null"))
}

/// Java `asMap(v)`: the object, or an empty one.
pub fn as_map(v: Option<&Value>) -> Obj {
    match v {
        Some(Value::Object(o)) => o.snapshot(),
        _ => Obj::new(),
    }
}

/// Java `asList(v)`: the array's elements, or none.
pub fn as_list(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(items)) => items.to_vec().unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `v instanceof Integer i ? i : 0` (an integer past 32 bits is a `Long` in Java: 0).
pub fn int_or_zero(v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Int(i)) => i32::try_from(*i).unwrap_or(0),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn read_all(bytes: &[u8]) -> (Vec<String>, Option<String>) {
        let mut r = FrameReader::new(BufReader::with_capacity(3, bytes));
        let mut out = Vec::new();
        loop {
            match r.read_message() {
                Ok(Some(m)) => out.push(format::json(&Value::object(m)).unwrap()),
                Ok(None) => return (out, None),
                Err(FrameError::Malformed(m)) => return (out, Some(m)),
                Err(FrameError::Io(e)) => return (out, Some(format!("io: {e}"))),
            }
        }
    }

    #[test]
    fn header_tolerances() {
        let body = r#"{"seq":1,"command":"threads"}"#;
        let n = body.len();
        let headers = [
            format!("content-length: {n}\nX-Other: 1\n\n"),
            format!("CONTENT-LENGTH:   {n}   \r\n\r\n"),
            format!("Content-Length: 999\r\nContent-Length: {n}\r\n\r\n"),
            format!("Content-Length: +{n}\r\n\r\n"),
            format!("Content-Length:{n}\r\n\r\n"),
            format!("Content-Length: {n}\r\r\n\r\n"),
            format!("Content-Length: {n} \t\r\n \r\n"),
        ];
        let input: String = headers.iter().map(|h| format!("{h}{body}")).collect();
        let (msgs, end) = read_all(input.as_bytes());
        assert_eq!(msgs.len(), 7);
        assert!(msgs.iter().all(|m| m == body));
        assert_eq!(end, None);
    }

    #[test]
    fn a_header_line_past_the_array_limit_is_an_io_error() {
        // 17 chars, then 20 (the dropped CRs do not count), then 21
        let input = b"Content-Length: 2\r\n\r\n{}X-Long: aaaaaaaa\r\r\raaaa\r\nContent-Length: 2\r\n\r\n{}X-Long: aaaaaaaaaaaaa\r\n";
        let mut r = FrameReader { input: BufReader::with_capacity(3, &input[..]), max_line: 20 };
        assert!(matches!(r.read_message(), Ok(Some(_))));
        assert!(matches!(r.read_message(), Ok(Some(_))));
        match r.read_message() {
            Err(FrameError::Io(e)) => assert_eq!(e.to_string(), "Required array size too large"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn multibyte_bodies_count_bytes() {
        let body = r#"{"expression":"한글 — é 😀"}"#;
        let input = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let (msgs, end) = read_all(input.as_bytes());
        assert_eq!(msgs, vec![body.to_string()]);
        assert_eq!(end, None);
    }

    #[test]
    fn session_ending_frames() {
        // no Content-Length, a negative one, a truncated body, EOF inside the headers
        for input in [
            "X-Foo: 1\r\n\r\n{\"seq\":1}",
            "Content-Length: -1\r\n\r\n",
            "Content-Length: 50\r\n\r\n{\"seq\":1}",
            "Content-Length: 5\r\n",
            "Content-Le",
            "",
        ] {
            assert_eq!(read_all(input.as_bytes()), (vec![], None), "{input:?}");
        }
    }

    #[test]
    fn malformed_frames() {
        let cases = [
            ("Content-Length: abc\r\n\r\n{}", "For input string: \"abc\""),
            ("Content-Length: 99999999999\r\n\r\n", "For input string: \"99999999999\""),
            ("Content-Length: \r\n\r\n", "For input string: \"\""),
            ("Content-Length: 5\r\n\r\n{bad}", "Invalid JSON: expected object key at position 1"),
            ("Content-Length: 3\r\n\r\n[1]", "DAP message is not a JSON object"),
            ("Content-Length: 3\r\n\r\n\"x\"", "DAP message is not a JSON object"),
        ];
        for (input, why) in cases {
            assert_eq!(read_all(input.as_bytes()), (vec![], Some(why.to_string())), "{input:?}");
        }
    }

    /// `null` is the empty object (spec v0.41.0): Java's cast to `Map` takes it, so it reads as a
    /// message with no fields (which the server skips, having no `type`).
    #[test]
    fn a_null_message_is_an_empty_one() {
        let mut r = FrameReader::new(BufReader::new(&b"Content-Length: 4\r\n\r\nnullContent-Length: 2\r\n\r\n{}"[..]));
        assert!(r.read_message().unwrap().is_some_and(|m| m.is_empty()));
        assert!(r.read_message().unwrap().is_some_and(|m| m.is_empty()));
        assert!(r.read_message().unwrap().is_none());
    }

    #[test]
    fn back_to_back_frames_and_partial_reads() {
        // Feed byte by byte through a 1-byte buffer.
        let input = b"Content-Length: 2\r\n\r\n{}Content-Length: 9\r\n\r\n{\"a\":1.5}";
        let mut r = FrameReader::new(BufReader::with_capacity(1, &input[..]));
        assert_eq!(format::json(&Value::object(r.read_message().unwrap().unwrap())).unwrap(), "{}");
        assert_eq!(format::json(&Value::object(r.read_message().unwrap().unwrap())).unwrap(), r#"{"a":1.5}"#);
        assert!(r.read_message().unwrap().is_none());
    }

    #[derive(Clone, Default)]
    struct Sink(std::sync::Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            lock(&self.0).extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn send_appends_seq_and_frames_bytes() {
        let sink = Sink::default();
        let wire = Wire::new(sink.clone());
        let event = |name: &str, body: Obj| {
            obj([("type", Value::string("event")), ("event", Value::string(name)), ("body", Value::object(body))])
        };
        wire.send(event("initialized", Obj::new()));
        wire.send(event("output", obj([("output", Value::string("한글\n"))])));
        let text = String::from_utf8(lock(&sink.0).clone()).unwrap();
        assert_eq!(
            text,
            "Content-Length: 56\r\n\r\n{\"type\":\"event\",\"event\":\"initialized\",\"body\":{},\"seq\":1}\
             Content-Length: 70\r\n\r\n{\"type\":\"event\",\"event\":\"output\",\"body\":{\"output\":\"한글\\n\"},\"seq\":2}"
        );
    }

    #[test]
    fn java_null_echo_and_shapes() {
        let m = match json::parse(r#"{"seq":null,"arguments":[1],"line":2.0,"id":3}"#).unwrap() {
            Value::Object(ref o) => o.snapshot(),
            _ => unreachable!(),
        };
        assert_eq!(format::json(&echo_field(&m, "seq")).unwrap(), "null");
        assert_eq!(format::json(&echo_field(&m, "command")).unwrap(), "\"null\"");
        assert!(as_map(m.get("arguments")).is_empty());
        assert_eq!(as_list(m.get("arguments")).len(), 1);
        assert_eq!(int_or_zero(m.get("line")), 0); // a double is not an Integer
        assert_eq!(int_or_zero(m.get("id")), 3);
        assert_eq!(encode_frame(&obj([("a", Value::Int(1))])), b"Content-Length: 7\r\n\r\n{\"a\":1}".to_vec());
    }
}
