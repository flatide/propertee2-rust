//! The default native platform: the real environment, filesystem (std::fs) and an HTTP/1.1
//! client over `std::net::TcpStream` (`http://` only — no TLS crate is a dependency, see
//! docs/PORTING_PLAN.ko.md D6). Port of Java `host/DefaultPlatformProvider` (+ the default
//! `PlatformProvider.readAt`).
//!
//! Every file operation reproduces the `java.nio.file` call Java makes, including the exception
//! it throws: see `nio` for the errors and their two texts (Java's `getMessage()`, and the
//! reason-first text the Result-returning builtins print). Paths go through `Path.of`
//! normalization first (`a//b/` → `a/b`; `""` is the working directory).
//!
//! Documented deviations: a path containing NUL is an ordinary `InvalidInput` error (Java lets an
//! unchecked `InvalidPathException` escape and crash the run); `FILE_EXISTS` of such a path is
//! `false`. A read past Java's array limit ([`MAX_ARRAY_SIZE`]: a FIFO, a pipe or `/dev/zero`
//! that does not end) is the error [`array_too_large`], where Java dies of `OutOfMemoryError`.

pub mod jstring;
mod lines;
mod listing;
pub(crate) mod nio;

/// Java's `IOException`s for OS errors, for hosts that make their own file system calls (the
/// CLI's module resolver and console).
pub use nio::{io_error, path_error};

/// Java's array limit on reads of sources of unknown size, for hosts that read on their own
/// (the CLI's module resolver, console and DAP reader).
pub use lines::{array_too_large, read_all_bytes, MAX_ARRAY_SIZE};

use super::{DirEntry, FileError, FileStat, HttpRequest, HttpResponse, PlatformProvider};
use crate::value::encoding::TextEncoding;
use nio::Errno;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};

/// Java `DefaultPlatformProvider`.
#[derive(Clone, Debug, Default)]
pub struct DefaultPlatform {
    _private: (),
}

impl DefaultPlatform {
    /// The platform (it holds no state: the process's environment and file system).
    pub fn new() -> DefaultPlatform {
        DefaultPlatform { _private: () }
    }
}

/// `Files.isDirectory(path)`: follows links, `false` on any error.
fn is_directory(normalized: &str) -> bool {
    fs::metadata(nio::sys_path(normalized)).map(|m| m.is_dir()).unwrap_or(false)
}

/// `createAndCheckIsDirectory`: `Err((error, is_file_already_exists))`.
fn create_and_check_is_directory(normalized: &str) -> Result<(), (io::Error, bool)> {
    match fs::create_dir(nio::sys_path(normalized)) {
        Ok(()) => Ok(()),
        Err(e) if nio::errno_is(&e, Errno::Exists) || e.kind() == io::ErrorKind::IsADirectory => {
            // FileAlreadyExistsException(dir) unless it is (now) a directory.
            if is_directory(normalized) {
                Ok(())
            } else {
                Err((nio::already_exists(normalized), true))
            }
        }
        Err(e) => Err((nio::path_error(&e, normalized), false)),
    }
}

/// `Files.createDirectories(Path.of(path))`.
fn create_directories(normalized: &str) -> io::Result<()> {
    match create_and_check_is_directory(normalized) {
        Ok(()) => return Ok(()),
        Err((e, true)) => return Err(e),
        Err((_, false)) => {} // parent may not exist or other reason
    }
    let abs = nio::to_absolute(normalized);
    // Find the nearest existing ancestor (`checkAccess(parent)`; ENOTDIR counts as missing).
    let mut parent = nio::parent(&abs);
    let found = loop {
        let Some(p) = parent else {
            return Err(io::Error::other(FileError::new(abs).with_reason("Unable to determine if root directory exists")));
        };
        match fs::metadata(nio::sys_path(&p)) {
            Ok(_) => break p,
            Err(e) if nio::errno_is(&e, Errno::NotFound) || nio::errno_is(&e, Errno::NotDirectory) => {
                parent = nio::parent(&p);
            }
            Err(e) => return Err(nio::path_error(&e, &p)),
        }
    };
    let mut child = found.clone();
    for name in nio::relativize(&found, &abs) {
        child = nio::resolve(&child, &name);
        create_and_check_is_directory(&child).map_err(|(e, _)| e)?;
    }
    Ok(())
}

/// `FileTime.toMillis()` of `UnixFileAttributes.lastModifiedTime()`.
#[cfg(unix)]
fn modified_millis(md: &fs::Metadata) -> i64 {
    use std::os::unix::fs::MetadataExt;
    let (sec, nsec) = (md.mtime(), md.mtime_nsec());
    if nsec == 0 {
        return sec.saturating_mul(1000);
    }
    match sec.checked_mul(1_000_000_000).and_then(|n| n.checked_add(nsec)) {
        Some(nanos) => nanos / 1_000_000,
        None => sec.wrapping_mul(1_000_000).wrapping_add(nsec / 1000) / 1000,
    }
}

#[cfg(not(unix))]
fn modified_millis(md: &fs::Metadata) -> i64 {
    match md.modified() {
        Ok(t) => match t.duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_millis() as i64,
            Err(e) => -(e.duration().as_millis() as i64),
        },
        Err(_) => 0,
    }
}

#[cfg(unix)]
fn pread(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.read_at(buf, offset)
}

#[cfg(not(unix))]
fn pread(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = file;
    f.seek(SeekFrom::Start(offset))?;
    f.read(buf)
}

/// Java `Files.readString(Path.of(path))`: the whole file, strict UTF-8, a file that is not valid
/// failing with the JDK's `MalformedInputException` (`Input length = 1`) — how `propertee2-java`'s
/// command line reads a script, a module, a `:load`ed file and a debugged program. Scripts'
/// `READ_FILE` reads differently since spec v0.43.0 ([`DefaultPlatform::read_file`]: the line
/// that is not valid is named).
pub fn read_string(path: &str) -> io::Result<String> {
    let bytes = lines::read_all(&nio::normalize(path)?)?;
    jstring::decode_strict(&bytes).map_err(jstring::malformed_input)
}

/// `Files.writeString(path, content, UTF_8, options…)`.
fn write_string(path: &str, content: &str, append: bool) -> io::Result<()> {
    write_bytes(path, content.as_bytes(), append)
}

/// `Files.write(path, bytes, CREATE, WRITE, APPEND | TRUNCATE_EXISTING)`: what Java's default
/// `PlatformProvider.writeBytes` does, and so the trait's default here.
pub(crate) fn write_bytes(path: &str, bytes: &[u8], append: bool) -> io::Result<()> {
    let normalized = nio::normalize(path)?;
    let mut options = OpenOptions::new();
    if append {
        options.append(true).create(true);
    } else {
        options.write(true).create(true).truncate(true);
    }
    let mut file = options.open(nio::sys_path(&normalized)).map_err(|e| nio::path_error(&e, &normalized))?;
    file.write_all(bytes).map_err(|e| nio::io_error(&e))
}

impl PlatformProvider for DefaultPlatform {
    /// `System.getenv(name)`; the value is decoded like Java decodes the environment.
    fn env(&self, name: &str) -> Option<String> {
        // Java's environment map can hold no such name (and std's lookup is unspecified).
        if name.is_empty() || name.contains('=') || name.contains('\0') {
            return None;
        }
        let value = std::env::var_os(name)?;
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Some(jstring::decode_lossy(value.as_bytes()))
        }
        #[cfg(not(unix))]
        {
            Some(value.to_string_lossy().into_owned())
        }
    }

    /// `Files.exists(Path.of(path))`: follows links, `false` on any error.
    fn file_exists(&self, path: &str) -> bool {
        match nio::normalize(path) {
            Ok(normalized) => fs::metadata(nio::sys_path(&normalized)).is_ok(),
            Err(_) => false,
        }
    }

    /// `Files.createDirectories(Path.of(path))`.
    fn mkdir(&self, path: &str) -> io::Result<()> {
        create_directories(&nio::normalize(path)?)
    }

    /// `Files.writeString(…, CREATE, TRUNCATE_EXISTING, WRITE)`.
    fn write_file(&self, path: &str, content: &str) -> io::Result<()> {
        write_string(path, content, false)
    }

    /// `Files.writeString(…, CREATE, APPEND)`.
    fn append_file(&self, path: &str, content: &str) -> io::Result<()> {
        write_string(path, content, true)
    }

    /// `LineReader.window` over `Files.newInputStream(Path.of(path))` (see `lines`): read as a
    /// stream, to its end, and only as far as the window needs.
    fn read_lines(&self, path: &str, start: u64, count: u64) -> io::Result<Vec<String>> {
        lines::read_lines(&nio::normalize(path)?, start, count)
    }

    /// `TextEncoding.UTF_8.decode(Files.readAllBytes(Path.of(path)))`.
    fn read_file(&self, path: &str) -> io::Result<String> {
        let bytes = lines::read_all(&nio::normalize(path)?)?;
        Ok(TextEncoding::UTF_8.decode(&bytes)?)
    }

    /// `Files.write(Path.of(path), bytes, CREATE, WRITE, APPEND | TRUNCATE_EXISTING)` (Java's
    /// default `writeBytes`).
    fn write_bytes(&self, path: &str, bytes: &[u8], append: bool) -> io::Result<()> {
        write_bytes(path, bytes, append)
    }

    /// `fileInfo`: `NoSuchFileException(path)` (the path as given) when `Files.exists` is false.
    fn file_info(&self, path: &str) -> io::Result<FileStat> {
        let normalized = nio::normalize(path)?;
        let sys = nio::sys_path(&normalized);
        if fs::metadata(sys).is_err() {
            return Err(nio::no_such_file(path));
        }
        let md = fs::metadata(sys).map_err(|e| nio::path_error(&e, &normalized))?;
        let dir = md.is_dir();
        Ok(FileStat {
            kind: if dir { "dir" } else { "file" }.to_string(),
            size: if dir { 0 } else { md.len() },
            modified: modified_millis(&md),
        })
    }

    /// `DirListing.entries(path, null)`: every entry, links followed (see `listing`).
    fn list_dir(&self, path: &str) -> io::Result<Vec<DirEntry>> {
        listing::entries(&nio::normalize(path)?, None)
    }

    /// `DirListing.entries(path, pattern)`: the directory stream filters the names as it reads.
    fn list_dir_matching(&self, path: &str, pattern: Option<&str>) -> io::Result<Vec<DirEntry>> {
        listing::entries(&nio::normalize(path)?, pattern)
    }

    /// `DirListing.names(path, pattern)`: each entry's own type, no link followed.
    fn list_dir_names(&self, path: &str, pattern: Option<&str>) -> io::Result<Vec<DirEntry>> {
        listing::names(&nio::normalize(path)?, pattern)
    }

    /// `deleteFile`: `IOException("is a directory: " + path)` for a directory (following links),
    /// else `Files.delete` (lstat, then unlink — or rmdir if it became a directory meanwhile).
    fn delete_file(&self, path: &str) -> io::Result<()> {
        let normalized = nio::normalize(path)?;
        let sys = nio::sys_path(&normalized);
        if is_directory(&normalized) {
            return Err(io::Error::new(io::ErrorKind::IsADirectory, format!("is a directory: {path}")));
        }
        let md = fs::symlink_metadata(sys).map_err(|e| nio::path_error(&e, &normalized))?;
        if md.is_dir() {
            fs::remove_dir(sys).map_err(|e| {
                if nio::errno_is(&e, Errno::Exists) || nio::errno_is(&e, Errno::NotEmpty) {
                    nio::directory_not_empty(&normalized)
                } else {
                    nio::path_error(&e, &normalized)
                }
            })
        } else {
            fs::remove_file(sys).map_err(|e| nio::path_error(&e, &normalized))
        }
    }

    /// Java `PlatformProvider.readAt` (default method): positional reads until `buf` is full or
    /// end of file; `None` when nothing could be read (also for an empty `buf`, as in Java).
    fn read_at(&self, path: &str, offset: u64, buf: &mut [u8]) -> io::Result<Option<usize>> {
        let normalized = nio::normalize(path)?;
        let file = File::open(nio::sys_path(&normalized)).map_err(|e| nio::path_error(&e, &normalized))?;
        let mut pos = 0usize;
        while pos < buf.len() {
            let Some(at) = offset.checked_add(pos as u64).filter(|v| *v <= i64::MAX as u64) else {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Negative position"));
            };
            match pread(&file, at, &mut buf[pos..]) {
                Ok(0) => break,
                Ok(n) => pos += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(nio::io_error(&e)),
            }
        }
        Ok(if pos == 0 { None } else { Some(pos) })
    }

    fn http_request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        super::http::request(request)
    }
}
