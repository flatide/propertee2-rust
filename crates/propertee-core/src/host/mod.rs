//! Host integration seam for environment, filesystem and HTTP (Java `host/PlatformProvider`).
//!
//! Implementations may block; the interpreter only calls them from builtins it runs through
//! [`crate::coop::CoopHandle::blocking`] (off the baton natively). The builtin layer does the
//! argument validation and the v1 Result wrapping — these methods do the raw work and fail
//! with `io::Error`.
//!
//! What a script reads of such an error is [`file_error_message`] (Java `FileErrors.message`,
//! spec v0.27.0): the error's own text (`to_string()`), unless it carries a [`FileError`] — the
//! file it failed on, as Java's `FileSystemException` does — and then the reason comes first:
//! `No such file or directory: ./x`. The default platform's path errors all carry one.

use std::fmt;
use std::io;

#[cfg(not(target_arch = "wasm32"))]
pub mod default;
pub mod glob;
#[cfg(not(target_arch = "wasm32"))]
pub mod http;
pub mod name_pattern;

#[cfg(not(target_arch = "wasm32"))]
pub use default::DefaultPlatform;
pub use glob::{Glob, GlobError};
pub use name_pattern::NamePattern;

/// `FILE_INFO` data (Java `PlatformProvider.FileStat`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStat {
    /// `"file"` or `"dir"`.
    pub kind: String,
    /// Bytes (0 for directories).
    pub size: u64,
    /// Epoch milliseconds.
    pub modified: i64,
}

/// One `LIST_DIR` or `LIST_DIR_NAMES` entry (Java `PlatformProvider.DirEntry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    /// The entry's file name (no directory part).
    pub name: String,
    /// `"file"`, `"dir"` or `"link"`: from `LIST_DIR` a link that cannot be followed (spec
    /// v0.27.0), from `LIST_DIR_NAMES` any link (spec v0.28.0).
    pub kind: String,
    /// Bytes (0 for a directory or a link; not used by `LIST_DIR_NAMES`).
    pub size: u64,
}

/// A failed file operation that names its file (Java `FileSystemException`): what the
/// `io::Error` of a path that could not be used carries, as its inner error.
///
/// `Display` is Java's `getMessage()` — `<file>`, then ` -> <other>` and `: <reason>` when there
/// are any — and so is the `io::Error`'s `to_string()`: what `FILE_LINES` and the command line
/// print. The file builtins that return a Result print [`file_error_message`] instead.
///
/// A provider whose errors should read like the default platform's builds them the same way:
///
/// ```
/// use propertee_core::host::{file_error_message, FileError};
/// use std::io;
///
/// let missing = io::Error::new(io::ErrorKind::NotFound, FileError::new("/data/in"));
/// assert_eq!(missing.to_string(), "/data/in");
/// assert_eq!(file_error_message(&missing), "No such file or directory: /data/in");
/// let busy = io::Error::other(FileError::new("a.txt").with_reason("Device or resource busy"));
/// assert_eq!(file_error_message(&busy), "Device or resource busy: a.txt");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileError {
    file: String,
    other: Option<String>,
    reason: Option<String>,
}

impl FileError {
    /// A failure on `file` with no reason of its own: the `io::Error`'s kind gives it (see
    /// [`file_error_message`]).
    pub fn new(file: impl Into<String>) -> FileError {
        FileError { file: file.into(), other: None, reason: None }
    }

    /// With the reason, such as the C library's text for the error number.
    pub fn with_reason(mut self, reason: impl Into<String>) -> FileError {
        self.reason = Some(reason.into());
        self
    }

    /// With the second file of an operation on two.
    pub fn with_other(mut self, other: impl Into<String>) -> FileError {
        self.other = Some(other.into());
        self
    }

    /// The file (Java `getFile()`).
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The second file, if any (Java `getOtherFile()`).
    pub fn other(&self) -> Option<&str> {
        self.other.as_deref()
    }

    /// The reason, if the error has one of its own (Java `getReason()`).
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}

/// Java `FileSystemException.getMessage()`.
impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.file)?;
        if let Some(other) = &self.other {
            write!(f, " -> {other}")?;
        }
        if let Some(reason) = &self.reason {
            write!(f, ": {reason}")?;
        }
        Ok(())
    }
}

impl std::error::Error for FileError {}

/// The script-facing text of a failed file operation (Java `FileErrors.message`, spec v0.27.0):
/// the reason, then the path.
///
/// For an error that carries a [`FileError`]: `<reason>: <file>` (and ` -> <other>`), where the
/// reason is the error's own or, without one, what its kind says — `NotFound` is `No such file
/// or directory`, `PermissionDenied` `Permission denied`, `NotADirectory` `Not a directory`,
/// `AlreadyExists` `File exists`, `DirectoryNotEmpty` `Directory not empty` (Java's
/// `NoSuchFileException`, `AccessDeniedException`, `NotDirectoryException`,
/// `FileAlreadyExistsException` and `DirectoryNotEmptyException`, whose messages are the bare
/// path). Any other error keeps its own text.
pub fn file_error_message(error: &io::Error) -> String {
    if let Some(file_error) = error.get_ref().and_then(|inner| inner.downcast_ref::<FileError>()) {
        let reason = file_error.reason().or(match error.kind() {
            io::ErrorKind::NotFound => Some("No such file or directory"),
            io::ErrorKind::PermissionDenied => Some("Permission denied"),
            io::ErrorKind::NotADirectory => Some("Not a directory"),
            io::ErrorKind::AlreadyExists => Some("File exists"),
            io::ErrorKind::DirectoryNotEmpty => Some("Directory not empty"),
            _ => None,
        });
        if let Some(reason) = reason {
            return match file_error.other() {
                Some(other) => format!("{reason}: {} -> {other}", file_error.file()),
                None => format!("{reason}: {}", file_error.file()),
            };
        }
    }
    error.to_string()
}

/// A path as Java's `Path.of(path)` holds it and prints it (`UnixPath.normalizeAndCheck`):
/// repeated slashes collapsed and trailing slashes dropped (the root stays `/`). `Err` for a NUL
/// character (`InvalidPathException: Nul character not allowed: <input>`; Java lets that
/// unchecked exception escape the builtin — here it is an ordinary error).
pub(crate) fn path_string(input: &str) -> io::Result<String> {
    if input.contains('\0') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Nul character not allowed: {input}")));
    }
    if !input.contains("//") {
        if input.len() > 1 && input.ends_with('/') {
            return Ok(input[..input.len() - 1].to_string());
        }
        return Ok(input.to_string());
    }
    let trimmed = input.trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok("/".to_string());
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_slash = false;
    for c in trimmed.chars() {
        if c == '/' && prev_slash {
            continue;
        }
        prev_slash = c == '/';
        out.push(c);
    }
    Ok(out)
}

/// An HTTP response (Java `PlatformProvider.HttpResponse`). Headers are listed in the order
/// scripts see them: Java's `getHeaderFields()` `HashMap` iteration order, first value per
/// case-sensitive name. Hosts other than the default platform may use server order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    /// The status code (the default platform, like Java, gives -1 for an unparsable status line).
    pub status: i32,
    /// The body as text (Java `new String(bytes, UTF_8)`; error statuses keep theirs).
    pub body: String,
    /// `(name, value)` pairs, one per name.
    pub headers: Vec<(String, String)>,
}

/// An HTTP request as the builtins build it (Java passes these as separate arguments).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    /// The method as the script gave it (`GET` for `HTTP_GET`, `POST` for `HTTP_POST`).
    pub method: String,
    /// The URL as the script gave it.
    pub url: String,
    /// The script's request headers in order, values as Java's `String.valueOf` shows them.
    pub headers: Vec<(String, String)>,
    /// `None` or empty = no request body.
    pub body: Option<String>,
    /// `<= 0` = the 30 s default.
    pub timeout_ms: i32,
}

/// Host integration for ENV, file I/O and HTTP (Java `host/PlatformProvider`).
pub trait PlatformProvider: Send + Sync {
    /// An environment variable, `None` if unset.
    fn env(&self, name: &str) -> Option<String>;

    /// Whether something exists at `path` (following links); `false` on any error.
    fn file_exists(&self, path: &str) -> bool;
    /// Creates parents; no error if present.
    fn mkdir(&self, path: &str) -> io::Result<()>;
    /// Create or truncate, UTF-8.
    fn write_file(&self, path: &str, content: &str) -> io::Result<()>;
    /// Create or append, UTF-8.
    fn append_file(&self, path: &str, content: &str) -> io::Result<()>;
    /// Write bytes as they are, replacing the file or — with `append` — adding to it (Java
    /// `writeBytes`; `WRITE_FILE`, `WRITE_LINES` and `APPEND_FILE` with an encoding other than
    /// UTF-8, spec v0.43.0: the runtime has already turned the text into that encoding's bytes,
    /// so a character the encoding lacks never gets here). The default writes the file directly,
    /// as `DefaultPlatform` does (on wasm32, where there are no files, it fails as
    /// [`UnavailablePlatform`] does); a provider that virtualizes or restricts files overrides it,
    /// as it does [`read_at`](Self::read_at), which is how a file in another encoding is read.
    fn write_bytes(&self, path: &str, bytes: &[u8], append: bool) -> io::Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            default::write_bytes(path, bytes, append)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (path, bytes, append);
            Err(unavailable("file I/O"))
        }
    }
    /// A window of lines (`READ_LINES` in UTF-8): skip `start - 1` (1-based `start`), then up to
    /// `count` (`u64::MAX` = to the end); `\n`/`\r\n`/`\r` terminators; a trailing terminator
    /// yields no empty last line. Only the lines returned are decoded, strictly: one that is not
    /// valid UTF-8 is an error carrying a [`Mismatch`] that names it (`line 3 is not valid UTF-8`,
    /// spec v0.43.0), which `READ_LINES` reports as the spec words it. [`window`] reads a window
    /// that way from any source of bytes.
    ///
    /// [`Mismatch`]: crate::value::encoding::Mismatch
    /// [`window`]: crate::value::lines::window
    fn read_lines(&self, path: &str, start: u64, count: u64) -> io::Result<Vec<String>>;
    /// The whole file as UTF-8 (READ_FILE / READ_JSON_FILE), content-exact. A file that is not
    /// valid UTF-8 is an error carrying a [`Mismatch`] with the first line that is not
    /// ([`TextEncoding::decode`]). The default composes `read_lines` (the lines joined with `\n`).
    ///
    /// [`Mismatch`]: crate::value::encoding::Mismatch
    /// [`TextEncoding::decode`]: crate::value::encoding::TextEncoding::decode
    fn read_file(&self, path: &str) -> io::Result<String> {
        Ok(self.read_lines(path, 1, u64::MAX)?.join("\n"))
    }
    /// Fails if the path does not exist.
    fn file_info(&self, path: &str) -> io::Result<FileStat>;
    /// Every entry, sorted by name ascending — hidden ones (a name that starts with a dot) and every
    /// type included, as in the two listings below: the builtins leave out what the script's options
    /// do not ask for (spec v0.46.0).
    fn list_dir(&self, path: &str) -> io::Result<Vec<DirEntry>>;
    /// `LIST_DIR` with a name pattern (Java `listDir(path, pattern)`, spec v0.27.0): the entries
    /// whose names match `pattern` — a glob ([`Glob`]), or several separated by `,` or `;` (spec
    /// v0.42.0; [`NamePattern`]) — or all of them for `None`. The default filters
    /// [`list_dir`](Self::list_dir), so a provider that only lists keeps working;
    /// `DefaultPlatform` matches while it reads. `LIST_DIR` without a pattern still calls
    /// `list_dir`; a provider that restricts paths there overrides this and
    /// [`list_dir_names`](Self::list_dir_names) too, as it does [`read_at`](Self::read_at). Such a
    /// provider receives the script's `pattern` string as it is, so one that matches names itself
    /// reads it with [`NamePattern::new`]. The builtins have checked the pattern: one that is not
    /// well formed is an `InvalidInput` error here.
    fn list_dir_matching(&self, path: &str, pattern: Option<&str>) -> io::Result<Vec<DirEntry>> {
        let all = self.list_dir(path)?;
        let Some(pattern) = pattern else {
            return Ok(all);
        };
        let names = NamePattern::new(pattern).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let mut out = Vec::with_capacity(all.len());
        for entry in all {
            // Java matches `Path.of(name)`
            if names.matches(&path_string(&entry.name)?) {
                out.push(entry);
            }
        }
        Ok(out)
    }
    /// `LIST_DIR_NAMES` (Java `listDirNames`, spec v0.28.0): each entry's name and its own type,
    /// sorted by name; `size` is not used. A link is not followed: it is a `"link"` whatever it
    /// points to. The default takes the entries of
    /// [`list_dir_matching`](Self::list_dir_matching), whose links are followed; a provider with
    /// direct file access overrides it so that what links point to is never read, which is what
    /// makes a large directory of links slow to list.
    fn list_dir_names(&self, path: &str, pattern: Option<&str>) -> io::Result<Vec<DirEntry>> {
        self.list_dir_matching(path, pattern)
    }
    /// Fails for a directory or a missing file.
    fn delete_file(&self, path: &str) -> io::Result<()>;
    /// FILE_LINES chunk read: up to `buf.len()` bytes at `offset` (fewer only at the end),
    /// `Ok(None)` when `offset` is at or past the end. Opens and closes the file inside the call.
    /// Reads of a file in an encoding other than UTF-8 (spec v0.43.0) come here too.
    fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>>;
    /// Perform an HTTP request. Any HTTP status is a normal response; `Err(message)` only for a
    /// transport/setup failure — the message is surfaced verbatim (Java:
    /// `HTTP request failed: <detail>`).
    fn http_request(&self, request: &HttpRequest) -> Result<HttpResponse, String>;
}

/// A platform with no host access at all (the core's default on wasm32): ENV is unset, every
/// file operation and HTTP request fails with "… is not available in this environment".
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailablePlatform;

fn unavailable(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, format!("{what} is not available in this environment"))
}

impl PlatformProvider for UnavailablePlatform {
    fn env(&self, _name: &str) -> Option<String> {
        None
    }
    fn file_exists(&self, _path: &str) -> bool {
        false
    }
    fn mkdir(&self, _path: &str) -> io::Result<()> {
        Err(unavailable("file I/O"))
    }
    fn write_file(&self, _path: &str, _content: &str) -> io::Result<()> {
        Err(unavailable("file I/O"))
    }
    fn append_file(&self, _path: &str, _content: &str) -> io::Result<()> {
        Err(unavailable("file I/O"))
    }
    fn write_bytes(&self, _path: &str, _bytes: &[u8], _append: bool) -> io::Result<()> {
        Err(unavailable("file I/O"))
    }
    fn read_lines(&self, _path: &str, _start: u64, _count: u64) -> io::Result<Vec<String>> {
        Err(unavailable("file I/O"))
    }
    fn file_info(&self, _path: &str) -> io::Result<FileStat> {
        Err(unavailable("file I/O"))
    }
    fn list_dir(&self, _path: &str) -> io::Result<Vec<DirEntry>> {
        Err(unavailable("file I/O"))
    }
    fn delete_file(&self, _path: &str) -> io::Result<()> {
        Err(unavailable("file I/O"))
    }
    fn read_at(&self, _path: &str, _offset: u64, _buf: &mut [u8]) -> io::Result<Option<usize>> {
        Err(unavailable("file I/O"))
    }
    fn http_request(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        Err("HTTP request failed: HTTP is not available in this environment".to_string())
    }
}

/// The default platform for this target: [`DefaultPlatform`] natively, [`UnavailablePlatform`]
/// on wasm32 (wasm embedders install their own).
///
// wasm32 has no `DefaultPlatform`: there the link goes to the trait.
#[cfg_attr(target_arch = "wasm32", doc = "[`DefaultPlatform`]: PlatformProvider")]
pub fn default_platform() -> std::sync::Arc<dyn PlatformProvider> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::sync::Arc::new(DefaultPlatform::new())
    }
    #[cfg(target_arch = "wasm32")]
    {
        std::sync::Arc::new(UnavailablePlatform)
    }
}
