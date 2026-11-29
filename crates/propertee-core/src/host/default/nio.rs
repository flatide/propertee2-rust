//! The slice of Java NIO (`sun.nio.fs.UnixPath`, `UnixException`) whose behavior the file
//! builtins surface: path string normalization and the exceptions of failed operations.
//!
//! Errors keep the OS `io::ErrorKind` (FILE_LINES maps `NotFound` to "no such file") and are
//! what Java throws:
//! - a failed path operation is a [`FileError`] — Java's `FileSystemException` — whose text is
//!   Java's `getMessage()`: the path alone for `NoSuchFileException` / `AccessDeniedException` /
//!   `FileAlreadyExistsException` (ENOENT, EACCES, EEXIST) and for `NotDirectoryException` /
//!   `DirectoryNotEmptyException`, `<path>: <strerror>` for any other errno. A Result-returning
//!   builtin prints it the other way round, the reason first
//!   ([`file_error_message`](crate::host::file_error_message), spec v0.27.0):
//!   `No such file or directory: <path>`, `<strerror>: <path>`;
//! - a failed read/write on an open file (`IOException` from the native dispatcher) is its
//!   `<strerror>` alone, to both.
//!
//! `strerror` is the C library's text. A musl build prints glibc's instead: the jar on Linux runs
//! on a glibc JDK, and the glibc build of this crate prints those too. The reasons of the five
//! exceptions that have none of their own are fixed texts on every platform.

use crate::host::FileError;
use std::io;
use std::path::Path;

const EPERM: i32 = 1;
const ENOENT: i32 = 2;
const EACCES: i32 = 13;
const EEXIST: i32 = 17;
const ENOTDIR: i32 = 20;
#[cfg(any(target_os = "linux", target_os = "android"))]
const ELOOP: i32 = 40;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const ELOOP: i32 = 62; // macOS and the BSDs
#[cfg(any(target_os = "linux", target_os = "android"))]
const ENOTEMPTY: i32 = 39;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const ENOTEMPTY: i32 = 66;

/// An architecture whose Linux errno numbers are the generic ones (`asm-generic/errno.h`), the
/// numbers [`glibc_text`] is written for (mips, powerpc and sparc have their own).
const GENERIC_ERRNO: bool = cfg!(any(
    target_arch = "x86_64",
    target_arch = "x86",
    target_arch = "aarch64",
    target_arch = "arm",
    target_arch = "riscv64",
    target_arch = "riscv32",
    target_arch = "s390x",
    target_arch = "loongarch64"
));

/// Whether [`strerror`] maps musl's texts to glibc's ([`glibc_text`]): a musl build for Linux on
/// a [`GENERIC_ERRNO`] architecture.
const GLIBC_TEXTS: bool = cfg!(all(target_os = "linux", target_env = "musl")) && GENERIC_ERRNO;

/// The C library's `strerror(code)` (what Java's `UnixException.errorString()` prints): Rust's
/// OS-error display minus its ` (os error N)` suffix; glibc's text in a musl build.
pub(crate) fn strerror(code: i32) -> String {
    if GLIBC_TEXTS {
        if let Some(text) = glibc_text(code) {
            return text.to_string();
        }
    }
    let text = io::Error::from_raw_os_error(code).to_string();
    let suffix = format!(" (os error {code})");
    match text.strip_suffix(&suffix) {
        Some(s) => s.to_string(),
        None => text,
    }
}

/// glibc's `strerror` text (`sysdeps/gnu/errlist.h`) for each code of its table whose musl text
/// (`src/errno/__strerror.h`) differs; `None` where the two agree. The codes are Linux's generic
/// errno numbers, which both C libraries use. Codes glibc does not know (41, 58, above 133) are
/// left alone: musl says `No error information`, glibc `Unknown error <code>`, and system calls
/// do not return them.
fn glibc_text(code: i32) -> Option<&'static str> {
    Some(match code {
        0 => "Success",                                            // musl "No error information"
        5 => "Input/output error",                                 // EIO: musl "I/O error"
        10 => "No child processes",                                // ECHILD: musl "No child process"
        12 => "Cannot allocate memory",                            // ENOMEM: musl "Out of memory"
        16 => "Device or resource busy",                           // EBUSY: musl "Resource busy"
        18 => "Invalid cross-device link",                         // EXDEV: musl "Cross-device link"
        24 => "Too many open files",                               // EMFILE: musl "No file descriptors available"
        25 => "Inappropriate ioctl for device",                    // ENOTTY: musl "Not a tty"
        29 => "Illegal seek",                                      // ESPIPE: musl "Invalid seek"
        33 => "Numerical argument out of domain",                  // EDOM: musl "Domain error"
        34 => "Numerical result out of range",                     // ERANGE: musl "Result not representable"
        35 => "Resource deadlock avoided",                         // EDEADLK: musl "Resource deadlock would occur"
        36 => "File name too long",                                // ENAMETOOLONG: musl "Filename too long"
        40 => "Too many levels of symbolic links",                 // ELOOP: musl "Symbolic link loop"
        44 => "Channel number out of range",                       // ECHRNG: musl "No error information"
        45 => "Level 2 not synchronized",                          // EL2NSYNC: musl "No error information"
        46 => "Level 3 halted",                                    // EL3HLT: musl "No error information"
        47 => "Level 3 reset",                                     // EL3RST: musl "No error information"
        48 => "Link number out of range",                          // ELNRNG: musl "No error information"
        49 => "Protocol driver not attached",                      // EUNATCH: musl "No error information"
        50 => "No CSI structure available",                        // ENOCSI: musl "No error information"
        51 => "Level 2 halted",                                    // EL2HLT: musl "No error information"
        52 => "Invalid exchange",                                  // EBADE: musl "No error information"
        53 => "Invalid request descriptor",                        // EBADR: musl "No error information"
        54 => "Exchange full",                                     // EXFULL: musl "No error information"
        55 => "No anode",                                          // ENOANO: musl "No error information"
        56 => "Invalid request code",                              // EBADRQC: musl "No error information"
        57 => "Invalid slot",                                      // EBADSLT: musl "No error information"
        59 => "Bad font file format",                              // EBFONT: musl "No error information"
        62 => "Timer expired",                                     // ETIME: musl "Device timeout"
        64 => "Machine is not on the network",                     // ENONET: musl "No error information"
        65 => "Package not installed",                             // ENOPKG: musl "No error information"
        66 => "Object is remote",                                  // EREMOTE: musl "No error information"
        68 => "Advertise error",                                   // EADV: musl "No error information"
        69 => "Srmount error",                                     // ESRMNT: musl "No error information"
        70 => "Communication error on send",                       // ECOMM: musl "No error information"
        73 => "RFS specific error",                                // EDOTDOT: musl "No error information"
        75 => "Value too large for defined data type",             // EOVERFLOW: musl "Value too large for data type"
        76 => "Name not unique on network",                        // ENOTUNIQ: musl "No error information"
        78 => "Remote address changed",                            // EREMCHG: musl "No error information"
        79 => "Can not access a needed shared library",            // ELIBACC: musl "No error information"
        80 => "Accessing a corrupted shared library",              // ELIBBAD: musl "No error information"
        81 => ".lib section in a.out corrupted",                   // ELIBSCN: musl "No error information"
        82 => "Attempting to link in too many shared libraries",   // ELIBMAX: musl "No error information"
        83 => "Cannot exec a shared library directly",             // ELIBEXEC: musl "No error information"
        84 => "Invalid or incomplete multibyte or wide character", // EILSEQ: musl "Illegal byte sequence"
        85 => "Interrupted system call should be restarted",       // ERESTART: musl "No error information"
        86 => "Streams pipe error",                                // ESTRPIPE: musl "No error information"
        87 => "Too many users",                                    // EUSERS: musl "No error information"
        88 => "Socket operation on non-socket",                    // ENOTSOCK: musl "Not a socket"
        90 => "Message too long",                                  // EMSGSIZE: musl "Message too large"
        95 => "Operation not supported",                           // EOPNOTSUPP: musl "Not supported"
        98 => "Address already in use",                            // EADDRINUSE: musl "Address in use"
        99 => "Cannot assign requested address",                   // EADDRNOTAVAIL: musl "Address not available"
        101 => "Network is unreachable",                           // ENETUNREACH: musl "Network unreachable"
        102 => "Network dropped connection on reset",              // ENETRESET: musl "Connection reset by network"
        103 => "Software caused connection abort",                 // ECONNABORTED: musl "Connection aborted"
        106 => "Transport endpoint is already connected",          // EISCONN: musl "Socket is connected"
        107 => "Transport endpoint is not connected",              // ENOTCONN: musl "Socket not connected"
        108 => "Cannot send after transport endpoint shutdown",    // ESHUTDOWN: musl "Cannot send after socket shutdown"
        109 => "Too many references: cannot splice",               // ETOOMANYREFS: musl "No error information"
        110 => "Connection timed out",                             // ETIMEDOUT: musl "Operation timed out"
        113 => "No route to host",                                 // EHOSTUNREACH: musl "Host is unreachable"
        115 => "Operation now in progress",                        // EINPROGRESS: musl "Operation in progress"
        117 => "Structure needs cleaning",                         // EUCLEAN: musl "No error information"
        118 => "Not a XENIX named type file",                      // ENOTNAM: musl "No error information"
        119 => "No XENIX semaphores available",                    // ENAVAIL: musl "No error information"
        120 => "Is a named type file",                             // EISNAM: musl "No error information"
        122 => "Disk quota exceeded",                              // EDQUOT: musl "Quota exceeded"
        130 => "Owner died",                                       // EOWNERDEAD: musl "Previous owner died"
        132 => "Operation not possible due to RF-kill",            // ERFKILL: musl "No error information"
        133 => "Memory page has hardware error",                   // EHWPOISON: musl "No error information"
        _ => return None,
    })
}

/// Java `UnixException.translateToIOException(file, null)`: the exception a failed path
/// operation (open, stat, mkdir, unlink, opendir, realpath, …) throws, as an `io::Error` that
/// carries a [`FileError`]. Its `to_string()` is Java's `getMessage()` (`<path>`, or `<path>:
/// <strerror>`); [`file_error_message`](crate::host::file_error_message) gives the reason first.
pub fn path_error(err: &io::Error, path: &str) -> io::Error {
    let error = FileError::new(path);
    let (kind, error) = match err.raw_os_error() {
        // NoSuchFileException, AccessDeniedException, FileAlreadyExistsException: no reason
        Some(ENOENT) | Some(EACCES) | Some(EEXIST) => (err.kind(), error),
        Some(ELOOP) => {
            (err.kind(), error.with_reason(format!("{} or unable to access attributes of symbolic link", strerror(ELOOP))))
        }
        // not an AccessDeniedException in Java, so not `PermissionDenied` (std's kind for EACCES too)
        Some(EPERM) => (io::ErrorKind::Other, error.with_reason(strerror(EPERM))),
        Some(code) => (err.kind(), error.with_reason(strerror(code))),
        None => (err.kind(), error.with_reason(err.to_string())),
    };
    io::Error::new(kind, error)
}

/// Java `new NoSuchFileException(path)`.
pub(crate) fn no_such_file(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, FileError::new(path))
}

/// Java `new FileAlreadyExistsException(path)`.
pub(crate) fn already_exists(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::AlreadyExists, FileError::new(path))
}

/// Java `new NotDirectoryException(path)`.
pub(crate) fn not_directory(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotADirectory, FileError::new(path))
}

/// Java `new DirectoryNotEmptyException(path)`.
pub(crate) fn directory_not_empty(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::DirectoryNotEmpty, FileError::new(path))
}

/// A failed read/write on an already open file (`IOException(strerror)`, no path), e.g.
/// `Is a directory` when reading a directory.
pub fn io_error(err: &io::Error) -> io::Error {
    let msg = match err.raw_os_error() {
        Some(code) => strerror(code),
        None => err.to_string(),
    };
    io::Error::new(err.kind(), msg)
}

/// Whether `err` carries the given errno (the cases Java maps to a specific exception, e.g.
/// `NotDirectoryException` / `DirectoryNotEmptyException`).
pub(crate) fn errno_is(err: &io::Error, which: Errno) -> bool {
    let code = match which {
        Errno::NotFound => ENOENT,
        Errno::NotDirectory => ENOTDIR,
        Errno::Exists => EEXIST,
        Errno::NotEmpty => ENOTEMPTY,
    };
    err.raw_os_error() == Some(code)
}

/// The errno values the ported NIO code branches on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Errno {
    NotFound,
    NotDirectory,
    Exists,
    NotEmpty,
}

/// A path as Java's `Path.of(path)` holds it: [`path_string`](crate::host::path_string).
pub(crate) fn normalize(input: &str) -> io::Result<String> {
    crate::host::path_string(input)
}

/// The name a system call sees (`UnixPath.getByteArrayForSysCalls`): the empty path is the
/// current directory.
pub(crate) fn sys_path(normalized: &str) -> &Path {
    if normalized.is_empty() {
        Path::new(".")
    } else {
        Path::new(normalized)
    }
}

/// `UnixPath.resolve(base, child)` on normalized path strings.
pub(crate) fn resolve(base: &str, child: &str) -> String {
    if child.is_empty() {
        return base.to_string();
    }
    if base.is_empty() || child.starts_with('/') {
        return child.to_string();
    }
    if base == "/" {
        return format!("/{child}");
    }
    format!("{base}/{child}")
}

/// `UnixPath.toAbsolutePath()`: a relative path resolved against the working directory
/// (`user.dir`); unchanged if the working directory cannot be determined.
pub(crate) fn to_absolute(normalized: &str) -> String {
    if normalized.starts_with('/') {
        return normalized.to_string();
    }
    match std::env::current_dir() {
        Ok(dir) => resolve(&dir.to_string_lossy(), normalized),
        Err(_) => normalized.to_string(),
    }
}

/// The names of an absolute normalized path (`/a/b` → `["a", "b"]`).
fn names(abs: &str) -> Vec<&str> {
    abs.split('/').filter(|s| !s.is_empty()).collect()
}

/// `UnixPath.normalize()` for an absolute path: drop `.`, fold `name/..`, drop `..` at the root.
fn normalize_dots(abs: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names(abs) {
        match n {
            "." => {}
            ".." => {
                // A preceding (non-"..") name is cancelled; at the root ".." is dropped.
                if matches!(out.last(), Some(last) if last != "..") {
                    out.pop();
                }
            }
            _ => out.push(n.to_string()),
        }
    }
    out
}

/// `parent.relativize(child)` as `Files.createDirectories` iterates it: both absolute, `parent`
/// an ancestor found by `getParent()`; normalized first when either has `.`/`..` names.
pub(crate) fn relativize(parent: &str, child: &str) -> Vec<String> {
    let has_dots = |p: &str| names(p).iter().any(|n| *n == "." || *n == "..");
    let (base, kid): (Vec<String>, Vec<String>) = if has_dots(parent) || has_dots(child) {
        (normalize_dots(parent), normalize_dots(child))
    } else {
        (
            names(parent).into_iter().map(str::to_string).collect(),
            names(child).into_iter().map(str::to_string).collect(),
        )
    };
    let mut i = 0;
    while i < base.len() && i < kid.len() && base[i] == kid[i] {
        i += 1;
    }
    let mut out: Vec<String> = (i..base.len()).map(|_| "..".to_string()).collect();
    out.extend(kid[i..].iter().cloned());
    out
}

/// `UnixPath.getParent()` for an absolute normalized path (`/a/b` → `/a`, `/a` → `/`, `/` → none).
pub(crate) fn parent(abs: &str) -> Option<String> {
    if abs == "/" || abs.is_empty() {
        return None;
    }
    match abs.rfind('/') {
        Some(0) => Some("/".to_string()),
        Some(i) => Some(abs[..i].to_string()),
        None => None,
    }
}

/// `Path.getFileName().toString()` of a directory entry, decoded the way Java decodes path
/// bytes (`sun.jnu.encoding` = UTF-8, malformed bytes replaced).
pub(crate) fn file_name_string(name: &std::ffi::OsStr) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        super::jstring::decode_lossy(name.as_bytes())
    }
    #[cfg(not(unix))]
    {
        name.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_like_unix_path() {
        assert_eq!(normalize("a/b/").unwrap(), "a/b");
        assert_eq!(normalize("a//b//").unwrap(), "a/b");
        assert_eq!(normalize("//").unwrap(), "/");
        assert_eq!(normalize("/").unwrap(), "/");
        assert_eq!(normalize("").unwrap(), "");
        assert_eq!(normalize("./x/../y").unwrap(), "./x/../y");
        assert!(normalize("a\0b").is_err());
    }

    #[test]
    fn relativize_and_parent() {
        assert_eq!(relativize("/a", "/a/b/c"), vec!["b", "c"]);
        assert_eq!(relativize("/w", "/w/x/../y/z"), vec!["y", "z"]);
        assert_eq!(relativize("/w/a/..", "/w/a/../b"), vec!["b"]);
        assert_eq!(parent("/a/b").as_deref(), Some("/a"));
        assert_eq!(parent("/a").as_deref(), Some("/"));
        assert_eq!(parent("/"), None);
        assert_eq!(resolve("", "x"), "x");
        assert_eq!(resolve("/", "x"), "/x");
        assert_eq!(resolve("d", "x"), "d/x");
    }

    #[test]
    fn strerror_strips_the_rust_suffix() {
        assert_eq!(strerror(ENOENT), "No such file or directory");
        assert_eq!(strerror(ENOTDIR), "Not a directory");
    }

    /// The texts a musl build prints in place of musl's (those in the comments): what the jar
    /// on a glibc JDK prints.
    #[test]
    fn musl_builds_print_glibc_texts() {
        assert_eq!(glibc_text(40), Some("Too many levels of symbolic links")); // Symbolic link loop
        assert_eq!(glibc_text(36), Some("File name too long")); // Filename too long
        assert_eq!(glibc_text(5), Some("Input/output error")); // I/O error
        assert_eq!(glibc_text(24), Some("Too many open files")); // No file descriptors available
        assert_eq!(glibc_text(110), Some("Connection timed out")); // Operation timed out
        assert_eq!(glibc_text(113), Some("No route to host")); // Host is unreachable
        assert_eq!(glibc_text(101), Some("Network is unreachable")); // Network unreachable
        assert_eq!(glibc_text(18), Some("Invalid cross-device link")); // Cross-device link
        assert_eq!(glibc_text(16), Some("Device or resource busy")); // Resource busy
        assert_eq!(glibc_text(117), Some("Structure needs cleaning")); // No error information
        // the texts both C libraries share, and codes glibc does not know, are left to the C library
        for code in [1, 2, 13, 17, 20, 21, 22, 28, 32, 39, 104, 111, 116, 125, 131, 41, 58, 134, -1] {
            assert_eq!(glibc_text(code), None, "errno {code}");
        }
        assert_eq!((0..=133).filter(|&c| glibc_text(c).is_some()).count(), 72);
        // the ELOOP message of a path operation
        let e = path_error(&io::Error::from_raw_os_error(ELOOP), "loop");
        assert!(e.to_string().starts_with("loop: "), "{e}");
        assert!(e.to_string().ends_with(" or unable to access attributes of symbolic link"), "{e}");
    }

    /// On a glibc host the table is checked against the C library itself.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn the_table_matches_this_glibc() {
        if !GENERIC_ERRNO {
            return;
        }
        for code in 0..=133 {
            if let Some(text) = glibc_text(code) {
                assert_eq!(strerror(code), text, "errno {code}");
            }
        }
    }
}
