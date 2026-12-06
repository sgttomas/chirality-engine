use super::*;

/// One archive entry, its name written as given.
enum Item<'a> {
    File(&'a str, &'a [u8]),
    Link(tar::EntryType, &'a str, &'a str),
    /// An entry of `kind` with `size` zero bytes of contents.
    Sized(tar::EntryType, &'a str, usize),
}

fn archive(dir: &Path, items: &[Item]) -> PathBuf {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for item in items {
        let mut header = tar::Header::new_gnu();
        let (name, kind, body): (&str, tar::EntryType, Vec<u8>) = match item {
            Item::File(name, body) => (name, tar::EntryType::Regular, body.to_vec()),
            Item::Link(kind, name, _) => (name, *kind, Vec::new()),
            Item::Sized(kind, name, size) => (name, *kind, vec![0u8; *size]),
        };
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(kind);
        header.set_mode(0o755);
        header.set_size(body.len() as u64);
        if let Item::Link(_, _, target) = item {
            header.as_old_mut().linkname[..target.len()].copy_from_slice(target.as_bytes());
        }
        header.set_cksum();
        builder.append(&header, body.as_slice()).unwrap();
    }
    let path = dir.join("archive.tar.gz");
    std::fs::write(&path, builder.into_inner().unwrap().finish().unwrap()).unwrap();
    path
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("chirality-extract-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("root")).unwrap();
        Dir(dir.canonicalize().unwrap())
    }

    fn root(&self) -> PathBuf {
        self.0.join("root")
    }

    fn unpack(&self, items: &[Item], limits: Limits) -> Result<(), Unpack> {
        let archive = archive(&self.0, items);
        unpack(&archive, &self.root(), limits, &|| false)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn refused_name(name: &str) -> bool {
    let dir = Dir::new();
    let result = dir.unpack(&[Item::File(name, b"x")], RELEASE);
    let nothing = std::fs::read_dir(dir.root()).unwrap().next().is_none();
    assert!(nothing || result.is_ok(), "{name}: written though refused");
    result == Err(Unpack::Failed(refused()))
}

#[test]
fn names_are_plain_segments_valid_everywhere() {
    for name in ["C:foo", "C:\\foo", "c:/foo", "foo:bar", "a/foo:stream", "CON", "nul.txt", "COM1", "lpt9.log", "aux", "..", "../x", "a/../../x", "a/../b", "/etc/passwd", "a//b", "a\\b", "trail.", "trail ", "tab\there", "bad?", "a/<b>", ".owner", ".verified.json", ".in-use/x", ".download", ".VERIFIED.JSON", ".In-Use", ".Owner/x", "COM\u{b9}", "lpt\u{b2}.txt", "COM\u{b3}", "Lpt\u{b9}", "lpt0"] {
        assert!(refused_name(name), "{name} is refused");
    }
    for name in ["./bin/codex", "bin/codex.exe", "COM10", "COM\u{2074}", "console", "codex-resources/voice/a b.wav", ".hidden", "bin/.in-use"] {
        assert!(!refused_name(name), "{name} is unpacked");
    }
}

#[test]
fn links_resolve_inside_the_folder_and_are_written_as_copies() {
    let dir = Dir::new();
    let items = [
        Item::File("bin/rg", b"rg"),
        Item::Link(tar::EntryType::Symlink, "codex-path/rg", "../bin/rg"),
        Item::Link(tar::EntryType::Link, "bin/rg-hard", "bin/rg"),
    ];
    dir.unpack(&items, RELEASE).unwrap();
    for copy in ["codex-path/rg", "bin/rg-hard"] {
        let path = dir.root().join(copy);
        assert!(std::fs::symlink_metadata(&path).unwrap().is_file());
        assert_eq!(std::fs::read(&path).unwrap(), b"rg");
    }
    for target in ["../../escaped", "/etc/passwd", "../x:y", "missing"] {
        let dir = Dir::new();
        let result = dir.unpack(&[Item::File("bin/rg", b"rg"), Item::Link(tar::EntryType::Symlink, "bin/out", target)], RELEASE);
        assert_eq!(result, Err(Unpack::Failed(refused())), "{target}");
    }
}

/// A link already in the folder is never followed to create anything.
#[cfg(unix)]
#[test]
fn an_existing_link_in_the_folder_is_not_followed() {
    let dir = Dir::new();
    std::fs::create_dir_all(dir.0.join("outside")).unwrap();
    std::os::unix::fs::symlink(dir.0.join("outside"), dir.root().join("evil")).unwrap();
    assert_eq!(dir.unpack(&[Item::File("evil/x", b"x")], RELEASE), Err(Unpack::Failed(refused())));
    assert_eq!(dir.unpack(&[Item::Sized(tar::EntryType::Directory, "evil/sub/", 0)], RELEASE), Err(Unpack::Failed(refused())));
    assert!(std::fs::read_dir(dir.0.join("outside")).unwrap().next().is_none(), "nothing written through it");
}

/// Copies of links count toward the bytes written, as files do.
#[test]
fn link_copies_cannot_amplify_past_the_limit() {
    let dir = Dir::new();
    let limits = Limits { bytes: 1000, ..RELEASE };
    let body = vec![7u8; 400];
    let fits = [Item::File("big", &body), Item::Link(tar::EntryType::Link, "c1", "big")];
    assert_eq!(dir.unpack(&fits, limits), Ok(()), "800 bytes fit");
    let dir = Dir::new();
    let amplified = [Item::File("big", &body), Item::Link(tar::EntryType::Link, "c1", "big"), Item::Link(tar::EntryType::Symlink, "c2", "big"), Item::Link(tar::EntryType::Link, "c3", "big")];
    assert_eq!(dir.unpack(&amplified, limits), Err(Unpack::Failed(TOO_LARGE.into())));
    assert!(!dir.root().join("c3").exists(), "stopped at the copy that went past the limit");
}

/// Metadata (a PAX header, an entry's skipped contents) and the stream as a
/// whole are read no further than their bounds, before anything large is kept.
#[test]
fn oversized_metadata_and_streams_fail_before_they_are_read() {
    let limits = Limits { metadata: 64 << 10, stream: 1 << 20, ..RELEASE };
    let dir = Dir::new();
    let pax = dir.unpack(&[Item::Sized(tar::EntryType::XHeader, "pax", 512 << 10), Item::File("a", b"a")], limits);
    assert_eq!(pax, Err(Unpack::Failed(TOO_LARGE.into())));
    let dir = Dir::new();
    let long = dir.unpack(&[Item::Sized(tar::EntryType::GNULongName, "././@LongLink", 512 << 10), Item::File("a", b"a")], limits);
    assert_eq!(long, Err(Unpack::Failed(TOO_LARGE.into())));
    let dir = Dir::new();
    let skipped = dir.unpack(&[Item::Sized(tar::EntryType::Directory, "d/", 512 << 10), Item::File("a", b"a")], limits);
    assert_eq!(skipped, Err(Unpack::Failed(TOO_LARGE.into())));
    let dir = Dir::new();
    let body = vec![1u8; 300 << 10];
    let stream = dir.unpack(&[Item::File("a", &body), Item::File("b", &body), Item::File("c", &body), Item::File("d", &body)], limits);
    assert_eq!(stream, Err(Unpack::Failed(TOO_LARGE.into())));
    let dir = Dir::new();
    let entries = dir.unpack(&[Item::File("a", b"a"), Item::File("b", b"b"), Item::File("c", b"c")], Limits { entries: 2, ..RELEASE });
    assert_eq!(entries, Err(Unpack::Failed("The download has too many files.".into())));
}

#[test]
fn a_halt_stops_the_unpacking() {
    let dir = Dir::new();
    let archive = archive(&dir.0, &[Item::File("a", b"a")]);
    assert_eq!(unpack(&archive, &dir.root(), RELEASE, &|| true), Err(Unpack::Halted));
}
