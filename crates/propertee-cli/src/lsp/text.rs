//! Positions: LSP's (a 0-based line, and a 0-based character counted in UTF-16 code units, lines
//! ending at `\r\n`, `\n` or `\r`) and the runtime's (a 1-based line ending at `\n` only, a column
//! counted in characters — ANTLR's), both meeting at byte offsets into the document.

/// The line starts of a text as LSP counts lines.
pub struct LineIndex<'a> {
    text: &'a str,
    /// Byte offset of each line's first byte.
    starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    pub fn new(text: &'a str) -> LineIndex<'a> {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                    starts.push(i + 2);
                    i += 2;
                    continue;
                }
                b'\r' | b'\n' => starts.push(i + 1),
                _ => {}
            }
            i += 1;
        }
        LineIndex { text, starts }
    }

    /// The LSP position of byte offset `offset` (clamped to the text, moved back to a character
    /// boundary).
    pub fn position(&self, offset: usize) -> (u32, u32) {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.starts.partition_point(|&s| s <= offset) - 1;
        let start = self.starts[line];
        let units: usize = self.text[start..offset].chars().map(char::len_utf16).sum();
        (to_u32(line), to_u32(units))
    }

    /// The byte offset of LSP position `line`/`character`: past the end of a line, its end (before
    /// its line break); past the last line, the end of the text.
    pub fn offset(&self, line: u32, character: u32) -> usize {
        let Some(&start) = self.starts.get(line as usize) else {
            return self.text.len();
        };
        let end = self.line_end(line as usize);
        let mut units = 0;
        for (i, c) in self.text[start..end].char_indices() {
            // at the character, or inside it (between the halves of a surrogate pair): its start
            if units + c.len_utf16() > character as usize {
                return start + i;
            }
            units += c.len_utf16();
        }
        end
    }

    /// The byte offset where line `line`'s content ends (before its line break).
    fn line_end(&self, line: usize) -> usize {
        let next = self.starts.get(line + 1).copied().unwrap_or(self.text.len());
        let content = &self.text[self.starts[line]..next];
        self.starts[line] + content.trim_end_matches(['\r', '\n']).len()
    }

    /// The pieces of `start..end` cut at line breaks, each within one line: `(line, character,
    /// length in UTF-16 units)`, empty pieces left out. For a token that may span lines (a string,
    /// a block comment) where the client wants one token per line.
    pub fn line_parts(&self, start: usize, end: usize) -> Vec<(u32, u32, u32)> {
        let mut parts = Vec::new();
        let (first, _) = self.position(start);
        let (last, _) = self.position(end);
        for line in first..=last {
            let line_start = self.starts[line as usize];
            let from = start.max(line_start);
            let to = end.min(self.line_end(line as usize));
            if from < to {
                let (_, character) = self.position(from);
                let length: usize = self.text[from..to].chars().map(char::len_utf16).sum();
                parts.push((line, character, to_u32(length)));
            }
        }
        parts
    }
}

/// The byte offset of a runtime position: 1-based `line` counting `\n` only, `col` characters
/// into it (clamped to the text; a line past the last is the end).
pub fn runtime_offset(text: &str, line: i32, col: i32) -> usize {
    let mut start = 0;
    for _ in 1..line.max(1) {
        match text[start..].find('\n') {
            Some(i) => start += i + 1,
            None => return text.len(),
        }
    }
    let mut offset = start;
    for (taken, (i, c)) in text[start..].char_indices().enumerate() {
        if taken >= col.max(0) as usize || c == '\n' {
            return start + i;
        }
        offset = start + i + c.len_utf8();
    }
    offset
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The line breaks in `s` as LSP counts them: `\r\n`, `\n` and `\r` each one.
pub fn line_breaks(s: &str) -> usize {
    let bytes = s.as_bytes();
    (0..bytes.len()).filter(|&i| bytes[i] == b'\n' || (bytes[i] == b'\r' && bytes.get(i + 1) != Some(&b'\n'))).count()
}

/// The `file://` URI of an absolute path: every byte but a letter, a digit, `-`, `.`, `_`, `~` and
/// `/` percent-escaped.
pub fn file_uri(path: &std::path::Path) -> String {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().replace('\\', "/").into_bytes();
    let mut uri = String::from("file://");
    if bytes.first() != Some(&b'/') {
        uri.push('/');
    }
    for b in bytes {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            uri.push(char::from(b));
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// The path of a `file://` URI (percent-escapes decoded); `None` for any other URI.
pub fn uri_path(uri: &str) -> Option<std::path::PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // `file://host/path`: only the local host
    let path = match rest.strip_prefix("localhost") {
        Some(p) if p.starts_with('/') => p,
        _ => rest,
    };
    if !path.starts_with('/') {
        return None;
    }
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(b) = hex {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(std::path::PathBuf::from(std::ffi::OsString::from_vec(out)))
    }
    #[cfg(not(unix))]
    {
        Some(std::path::PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_utf16_units_and_every_line_break() {
        let text = "a😀b\r\nc\rd\né";
        let index = LineIndex::new(text);
        assert_eq!(index.position(0), (0, 0));
        assert_eq!(index.position(5), (0, 3)); // after the emoji: two units
        assert_eq!(index.position(6), (0, 4)); // the '\r' of "\r\n"
        assert_eq!(index.position(8), (1, 0));
        assert_eq!(index.position(10), (2, 0)); // after a lone '\r'
        assert_eq!(index.position(12), (3, 0));
        assert_eq!(index.position(text.len()), (3, 1));
        assert_eq!(index.offset(0, 3), 5);
        assert_eq!(index.offset(0, 2), 1); // inside the emoji: its start
        assert_eq!(index.offset(0, 99), 6); // past the line's end: before its break
        assert_eq!(index.offset(3, 1), text.len());
        assert_eq!(index.offset(9, 0), text.len());
        assert_eq!(index.line_parts(0, text.len()), vec![(0, 0, 4), (1, 0, 1), (2, 0, 1), (3, 0, 1)]);
    }

    #[test]
    fn runtime_positions_count_newlines_and_characters() {
        let text = "x = \"é\r\n😀\"\ny";
        assert_eq!(runtime_offset(text, 1, 0), 0);
        assert_eq!(runtime_offset(text, 1, 5), 5);
        assert_eq!(runtime_offset(text, 1, 6), 7); // 'é' is one character, two bytes
        assert_eq!(runtime_offset(text, 2, 1), 13); // the emoji is one character
        assert_eq!(runtime_offset(text, 3, 0), text.len() - 1);
        assert_eq!(runtime_offset(text, 3, 5), text.len());
        assert_eq!(runtime_offset(text, 9, 0), text.len());
    }

    #[test]
    fn file_uris_decode_to_paths() {
        assert_eq!(uri_path("file:///a/b%20c/%ED%95%9C.tee").unwrap(), std::path::PathBuf::from("/a/b c/한.tee"));
        assert_eq!(uri_path("file://localhost/x.tee").unwrap(), std::path::PathBuf::from("/x.tee"));
        assert_eq!(uri_path("untitled:1"), None);
        // and back: what a URI cannot hold as it is, escaped
        let path = std::path::Path::new("/a/b c/한 #1?.tee");
        assert_eq!(file_uri(path), "file:///a/b%20c/%ED%95%9C%20%231%3F.tee");
        assert_eq!(uri_path(&file_uri(path)).unwrap(), path);
    }

    #[test]
    fn line_breaks_count_crlf_once() {
        assert_eq!(line_breaks("a\r\nb\rc\nd"), 3);
        assert_eq!(line_breaks("  ;\r"), 1);
        assert_eq!(line_breaks("x"), 0);
    }
}
