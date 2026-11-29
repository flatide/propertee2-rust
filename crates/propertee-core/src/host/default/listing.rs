//! `LIST_DIR` / `LIST_DIR_NAMES` over the real file system (Java `host/DirListing`, spec
//! v0.27.0, v0.28.0): `Files.newDirectoryStream(dir[, glob])` and one `Files.readAttributes`
//! per entry.
//!
//! - The stream's filter matches each entry's name ([`Glob`]) before anything of the entry is
//!   read. The pattern `*` is no filter at all (`Files.newDirectoryStream` returns every entry
//!   without building a matcher), which is not the same as matching `*` where the matcher
//!   works on canonical equivalence (macOS).
//! - Java opens the directory with `open(O_RDONLY)` and `fdopendir`: a file where a directory
//!   is expected is `NotDirectoryException`, unless it cannot even be opened for reading — then
//!   that failure is the error. `std::fs::read_dir` asks the system for a directory, and Linux
//!   then says `ENOTDIR` before it looks at permissions, so a plain open decides
//!   ([`not_a_directory`]).
//! - Sorted by name with Java's `String.compareTo` (UTF-16 code units; stable).
//!
//! Documented deviation: for a FIFO, Java's open waits for a writer (or fails for lack of
//! permission to read it) before `fdopendir` fails; here a FIFO is `Not a directory` at once.

use super::nio::{self, Errno};
use crate::host::{DirEntry, Glob};
use std::fs;
use std::io;
use std::path::Path;

/// Whether an open for reading would wait for another process.
fn is_fifo(md: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        md.file_type().is_fifo()
    }
    #[cfg(not(unix))]
    {
        let _ = md;
        false
    }
}

/// The error of listing what `opendir` found to be no directory: what Java's `open(O_RDONLY)`
/// says of the path, else `NotDirectoryException` (its `fdopendir`).
fn not_a_directory(normalized: &str) -> io::Error {
    let sys = nio::sys_path(normalized);
    let opened = match fs::metadata(sys) {
        Ok(md) if is_fifo(&md) => Ok(()),
        Ok(_) => fs::File::open(sys).map(drop),
        Err(e) => Err(e),
    };
    match opened {
        // a file on the way is ENOTDIR for the open too: NotDirectoryException as well
        Err(e) if !nio::errno_is(&e, Errno::NotDirectory) => nio::path_error(&e, normalized),
        _ => nio::not_directory(normalized),
    }
}

/// Java `DirListing.open` and the walk over its stream: `examine` gets each entry that the
/// filter keeps — its name, its path for the system and its path as Java prints it — as it is
/// read.
fn each_entry(
    normalized: &str,
    pattern: Option<&str>,
    mut examine: impl FnMut(String, &Path, &str) -> io::Result<()>,
) -> io::Result<()> {
    // Files.newDirectoryStream(dir, glob): no matcher if all entries are required
    let glob = match pattern {
        None | Some("*") => None,
        Some(pattern) => Some(Glob::new(pattern).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?),
    };
    let read = fs::read_dir(nio::sys_path(normalized)).map_err(|e| {
        if nio::errno_is(&e, Errno::NotDirectory) {
            not_a_directory(normalized)
        } else {
            nio::path_error(&e, normalized)
        }
    })?;
    for entry in read {
        let entry = entry.map_err(|e| nio::path_error(&e, normalized))?;
        let name = nio::file_name_string(&entry.file_name());
        if glob.as_ref().is_some_and(|glob| !glob.matches(&name)) {
            continue;
        }
        let shown = nio::resolve(normalized, &name);
        examine(name, &entry.path(), &shown)?;
    }
    Ok(())
}

/// Java `Comparator.comparing(DirEntry::name)` under `List.sort`.
fn sorted(mut entries: Vec<DirEntry>) -> Vec<DirEntry> {
    entries.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
    entries
}

fn dir_entry(name: String, kind: &str, size: u64) -> DirEntry {
    DirEntry { name, kind: kind.to_string(), size }
}

/// Java `DirListing.entries`: the entries of `normalized` whose names match the glob `pattern`
/// (all for `None`), sorted by name. Each entry is examined once, following a symbolic link: a
/// link to a file is a `"file"` with that file's size, a link to a directory a `"dir"`. A link
/// that cannot be followed (its target is missing or inaccessible, or links loop) is a `"link"`
/// of size 0 instead of failing the listing, and an entry removed while the directory is read
/// is left out.
pub(super) fn entries(normalized: &str, pattern: Option<&str>) -> io::Result<Vec<DirEntry>> {
    let mut out = Vec::new();
    each_entry(normalized, pattern, |name, path, shown| {
        match fs::metadata(path) {
            Ok(target) if target.is_dir() => out.push(dir_entry(name, "dir", 0)),
            Ok(target) => out.push(dir_entry(name, "file", target.len())),
            // the entry's own attributes tell a link that cannot be followed from a real failure
            Err(e) => match fs::symlink_metadata(path) {
                Err(gone) if nio::errno_is(&gone, Errno::NotFound) => {}
                Err(own) => return Err(nio::path_error(&own, shown)),
                Ok(own) if own.file_type().is_symlink() => out.push(dir_entry(name, "link", 0)),
                Ok(_) => return Err(nio::path_error(&e, shown)),
            },
        }
        Ok(())
    })?;
    Ok(sorted(out))
}

/// Java `DirListing.names`: each entry's name and its own type, sorted by name. An entry is
/// examined without following it — a symbolic link is a `"link"` whatever it points to, even
/// nothing — so what the links point to is never read. Sizes are not read (0); an entry removed
/// while the directory is read is left out.
pub(super) fn names(normalized: &str, pattern: Option<&str>) -> io::Result<Vec<DirEntry>> {
    let mut out = Vec::new();
    each_entry(normalized, pattern, |name, path, shown| {
        let own = match fs::symlink_metadata(path) {
            Ok(own) => own,
            Err(gone) if nio::errno_is(&gone, Errno::NotFound) => return Ok(()),
            Err(e) => return Err(nio::path_error(&e, shown)),
        };
        let kind = if own.file_type().is_symlink() {
            "link"
        } else if own.is_dir() {
            "dir"
        } else {
            "file"
        };
        out.push(dir_entry(name, kind, 0));
        Ok(())
    })?;
    Ok(sorted(out))
}
