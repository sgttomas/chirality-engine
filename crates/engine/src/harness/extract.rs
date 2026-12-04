//! Unpacks a verified `.tar.gz` into an empty staging folder, writing only
//! regular files and folders inside it. Every name is checked one segment at
//! a time by the same rules on every platform (Windows' included), and every
//! destination is built from those segments under the folder, through no
//! link. An entry that breaks a rule, or any other kind of entry (a device, a
//! FIFO), fails the whole unpacking. A link to a file unpacked before it,
//! inside the folder, is written as a copy of that file. What is read and
//! written is bounded: the decompressed stream, each entry's metadata (long
//! names, PAX headers), the bytes written, and the number of entries.

use std::cell::Cell;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use tar::EntryType;

/// How much an unpacking may read and write.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// Bytes written, copies of links included.
    pub bytes: u64,
    pub entries: usize,
    /// What may be read for one entry besides its contents: its headers, long names, PAX records, padding.
    pub metadata: u64,
    /// The whole decompressed stream: every file's contents and the metadata around them.
    pub stream: u64,
}

/// No release unpacks to more than 8 GiB or 100,000 entries.
pub(crate) const RELEASE: Limits = Limits { bytes: 8 << 30, entries: 100_000, metadata: 1 << 20, stream: (8 << 30) + (256 << 20) };
/// Names the engine writes into a staging or release folder itself.
const RESERVED: [&str; 4] = [".owner", ".download", ".verified.json", ".in-use"];

const TOO_LARGE: &str = "The download unpacks to more than a release can be.";
const UNREADABLE: &str = "The download could not be unpacked.";

/// Why an unpacking stopped.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unpack {
    /// Cancelled, or the engine shut down.
    Halted,
    Failed(String),
}

impl From<String> for Unpack {
    fn from(message: String) -> Self {
        Unpack::Failed(message)
    }
}

/// What tripped the stream's bounds or the halt, for the error tar wraps it in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tripped {
    No,
    Halted,
    TooLarge,
}

/// The decompressed stream, read no further than its current window or its
/// total, and not at all once halted.
struct Bounded<'a, R> {
    inner: R,
    window: Rc<Cell<u64>>,
    left: u64,
    tripped: Rc<Cell<Tripped>>,
    halted: &'a dyn Fn() -> bool,
}

impl<R: Read> Read for Bounded<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.halted)() {
            self.tripped.set(Tripped::Halted);
            return Err(std::io::Error::other("halted"));
        }
        let allowed = self.window.get().min(self.left);
        if allowed == 0 {
            self.tripped.set(Tripped::TooLarge);
            return Err(std::io::Error::other("too large"));
        }
        let len = buf.len().min(usize::try_from(allowed).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..len])?;
        self.window.set(self.window.get() - n as u64);
        self.left -= n as u64;
        Ok(n)
    }
}

/// Unpacks `archive` into `root`, which exists and is empty, within
/// `limits`; stops once `halted` is true.
pub(crate) fn unpack(archive: &Path, root: &Path, limits: Limits, halted: &dyn Fn() -> bool) -> Result<(), Unpack> {
    let window = Rc::new(Cell::new(limits.metadata));
    let tripped = Rc::new(Cell::new(Tripped::No));
    let file = File::open(archive).map_err(|_| Unpack::Failed(UNREADABLE.into()))?;
    let stream = Bounded { inner: flate2::read::GzDecoder::new(file), window: window.clone(), left: limits.stream, tripped: tripped.clone(), halted };
    let mut archive = tar::Archive::new(stream);
    let failed = |_| match tripped.get() {
        Tripped::Halted => Unpack::Halted,
        Tripped::TooLarge => Unpack::Failed(TOO_LARGE.into()),
        Tripped::No => Unpack::Failed(UNREADABLE.into()),
    };
    // Each regular file written, by its segments in the archive, with whether it is executable.
    let mut written: HashMap<Vec<String>, bool> = HashMap::new();
    let (mut bytes, mut count) = (0u64, 0usize);
    let mut entries = archive.entries().map_err(failed)?;
    loop {
        // What is read up to the next entry's contents is its metadata, and bounded as such.
        window.set(limits.metadata);
        let Some(entry) = entries.next() else { break };
        let mut entry = entry.map_err(failed)?;
        count += 1;
        if count > limits.entries {
            return Err(Unpack::Failed("The download has too many files.".into()));
        }
        window.set(entry.size());
        let segments = name(&entry.path_bytes())?;
        let kind = entry.header().entry_type();
        if segments.is_empty() {
            if kind.is_dir() {
                continue; // The archive's own root, `./`.
            }
            return Err(refused().into());
        }
        // Case-folding file systems take `.VERIFIED.JSON` for `.verified.json`.
        if RESERVED.iter().any(|r| segments[0].eq_ignore_ascii_case(r)) {
            return Err(refused().into());
        }
        let limit = limits.bytes - bytes;
        match kind {
            EntryType::Directory => {
                directories(root, &segments)?;
            }
            EntryType::Regular | EntryType::Continuous => {
                let executable = entry.header().mode().map_err(failed)? & 0o111 != 0;
                let mut file = create(root, &segments, executable)?;
                let copied = std::io::copy(&mut (&mut entry).take(limit + 1), &mut file).map_err(failed)?;
                if copied > limit {
                    return Err(Unpack::Failed(TOO_LARGE.into()));
                }
                bytes += copied;
                written.insert(segments, executable);
            }
            EntryType::Symlink | EntryType::Link => {
                let target = entry.link_name_bytes().ok_or_else(refused)?;
                // A hard link names a path in the archive; a symbolic one, a path from its own folder.
                let from = if kind == EntryType::Link { &[][..] } else { &segments[..segments.len() - 1] };
                let source = resolve(&target, from)?;
                let Some(&executable) = written.get(&source) else { return Err(refused().into()) };
                let mut file = create(root, &segments, executable)?;
                let mut reading = Halting { inner: File::open(destination(root, &source)?).map_err(|_| Unpack::Failed(UNREADABLE.into()))?, halted };
                let copied = std::io::copy(&mut (&mut reading).take(limit + 1), &mut file);
                let copied = copied.map_err(|_| if halted() { Unpack::Halted } else { Unpack::Failed(UNREADABLE.into()) })?;
                if copied > limit {
                    return Err(Unpack::Failed(TOO_LARGE.into()));
                }
                bytes += copied;
            }
            EntryType::XGlobalHeader => {}
            _ => return Err(refused().into()),
        }
    }
    if halted() { Err(Unpack::Halted) } else { Ok(()) }
}

/// A reader that fails once `halted` is true, checked on every read.
pub(crate) struct Halting<'a, R> {
    pub inner: R,
    pub halted: &'a dyn Fn() -> bool,
}

impl<R: Read> Read for Halting<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.halted)() {
            return Err(std::io::Error::other("halted"));
        }
        self.inner.read(buf)
    }
}

pub(crate) fn refused() -> String {
    "The download holds an entry the engine does not unpack.".into()
}

/// One name of the archive as its segments; `.` segments are dropped, a
/// single trailing `/` (a folder) is allowed, and every other segment must be
/// [`segment`]. `..`, a leading `/` and an empty segment are refused.
fn name(bytes: &[u8]) -> Result<Vec<String>, String> {
    let bytes = bytes.strip_suffix(b"/").unwrap_or(bytes);
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut segments = Vec::new();
    for part in bytes.split(|b| *b == b'/') {
        match part {
            b"." => {}
            b".." => return Err(refused()),
            part => segments.push(segment(part)?),
        }
    }
    Ok(segments)
}

/// A link's target taken from the folder `from` (both inside the root), as
/// segments inside the root: `..` may lead up as far as the root, never past it.
fn resolve(target: &[u8], from: &[String]) -> Result<Vec<String>, String> {
    if target.is_empty() || target.starts_with(b"/") {
        return Err(refused());
    }
    let mut segments = from.to_vec();
    for part in target.strip_suffix(b"/").unwrap_or(target).split(|b| *b == b'/') {
        match part {
            b"." => {}
            b".." => {
                segments.pop().ok_or_else(refused)?;
            }
            part => segments.push(segment(part)?),
        }
    }
    Ok(segments)
}

/// One plain file name, valid on every platform the engine supports: UTF-8,
/// not empty, `.` or `..`; no separator (`/`, `\`), drive or stream marker
/// (`:`), control character or other character Windows refuses
/// (`<>"|?*`); not ending in `.` or a space; not a Windows device name
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9` and the
/// superscript `COM¹`–`COM³`, `LPT¹`–`LPT³`, in any case, with any extension).
fn segment(part: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(part).map_err(|_| refused())?;
    let bad_char = |c: char| (c as u32) < 0x20 || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*');
    if text.is_empty() || text == "." || text == ".." || text.chars().any(bad_char) || text.ends_with(['.', ' ']) {
        return Err(refused());
    }
    let stem = text.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let numbered = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || numbered.is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"));
    if device {
        return Err(refused());
    }
    Ok(text.to_string())
}

/// `root` joined with each segment, checked to stay under `root`.
fn destination(root: &Path, segments: &[String]) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    for segment in segments {
        path.push(segment);
    }
    if !path.starts_with(root) || path.components().count() != root.components().count() + segments.len() {
        return Err(refused());
    }
    Ok(path)
}

/// Makes each folder along `segments` under `root` that is missing; an existing
/// one must be a real folder, never a link.
fn directories(root: &Path, segments: &[String]) -> Result<(), String> {
    let mut path = root.to_path_buf();
    for segment in segments {
        path.push(segment);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(refused()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&path).map_err(|_| UNREADABLE.to_string())?,
            Err(_) => return Err(UNREADABLE.into()),
        }
    }
    Ok(())
}

/// A new regular file at `segments` under `root`, private to the user while it
/// is staged (executable or not); its folders are made as [`directories`] does.
fn create(root: &Path, segments: &[String], executable: bool) -> Result<File, String> {
    let (_, folders) = segments.split_last().ok_or_else(refused)?;
    directories(root, folders)?;
    let dest = destination(root, segments)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if executable { 0o700 } else { 0o600 });
    #[cfg(not(unix))]
    let _ = executable;
    options.open(dest).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { "The download lists a file twice.".to_string() } else { UNREADABLE.to_string() })
}

#[cfg(test)]
#[path = "extract_tests.rs"]
mod tests;
