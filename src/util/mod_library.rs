//! The mod library: mods the servers host, which the Get Mods page lists and
//! downloads (docs/en/lobby-protocol.md, "The mod library").
//!
//! [`read_catalog`] reads what the library offers. `prepare` brings one mod's
//! ZIP to disk, checks it and unpacks it for the same install Add Mod does
//! ([`crate::util::mod_package`]). The caller opens the connections. A download
//! that broke off or was cancelled continues where it stopped.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

#[cfg(any(
    windows,
    target_os = "linux",
    target_os = "macos",
    target_os = "android"
))]
pub use download::{Body, PreparedModule, prepare, prepare_module};

/// The largest mod the game installs, packed or not.
const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// The longest text the game keeps of a `mod.ini` line.
const TEXT_LIMIT: usize = 300;

/// Older catalogs only offered ZIP mods. Other file kinds must be explicit.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageKind {
    #[default]
    Mod,
    Bot,
    Copilot,
}

/// A mod ZIP or a single sandboxed WebAssembly module.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct LibraryMod {
    #[serde(default)]
    pub kind: PackageKind,
    pub name: String,
    pub version: String,
    pub author: Option<String>,
    pub about: Option<String>,
    pub terms: Option<String>,
    /// The oldest VERA20k that plays it.
    pub needs: Option<String>,
    /// ZIP mods use the stem as their folder. Modules keep the complete file name.
    pub file_name: String,
    /// The ZIP's SHA-256 in lower-case hex, which is its name on the server.
    pub sha256: String,
    pub byte_length: u64,
    pub installed_length: u64,
}

/// The package name in a Get Mods module file, without its version.
/// Custom names that don't follow the library convention have no such name.
pub fn module_name(file: &str) -> Option<&str> {
    let (title, ext) = file.rsplit_once('.')?;
    let (name, version) = title.rsplit_once(' ')?;
    (ext.eq_ignore_ascii_case("wasm")
        && !name.is_empty()
        && crate::util::version::version_parts(version).is_some())
    .then_some(name)
}

impl LibraryMod {
    /// Its name and version, as the Mods page shows it once it is installed.
    pub fn title(&self) -> String {
        format!("{} {}", self.name, self.version)
    }

    fn valid_file(&self) -> bool {
        if self.kind == PackageKind::Mod {
            return self.file_name.to_ascii_lowercase().ends_with(".zip");
        }
        // One portable file directly under Bots/ or Copilots/. A new
        // version has its own name so updating cannot replace a chosen guest.
        self.file_name.len() <= 64
            && self
                .name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_'))
            && self.name.trim() == self.name
            && self.version.trim() == self.version
            && crate::util::version::version_parts(&self.version).is_some()
            && self.file_name == format!("{}.wasm", self.title())
            && self.byte_length == self.installed_length
            && (8..=8 * 1024 * 1024).contains(&self.byte_length)
    }

    fn is_sound(&self) -> bool {
        let line = |text: &str| {
            !text.trim().is_empty()
                && text.chars().count() <= TEXT_LIMIT
                && !text.chars().any(char::is_control)
        };
        let optional = [&self.author, &self.about, &self.terms, &self.needs];
        line(&self.name)
            && line(&self.version)
            && optional.into_iter().flatten().all(|text| line(text))
            && self.valid_file()
            && self.sha256.len() == 64
            && (self.sha256.bytes()).all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && (1..=MAX_BYTES).contains(&self.byte_length)
            && self.installed_length <= MAX_BYTES
    }
}

/// The mods of the library's catalog that this game can use. An entry of a
/// later kind, or a damaged one, is left out: only an answer that is no
/// catalog at all fails.
pub fn read_catalog(body: &[u8]) -> Result<Vec<LibraryMod>, serde_json::Error> {
    #[derive(serde::Deserialize)]
    struct Catalog {
        mods: Vec<serde_json::Value>,
    }
    let catalog: Catalog = serde_json::from_slice(body)?;
    Ok(catalog
        .mods
        .into_iter()
        .filter_map(|entry| serde_json::from_value::<LibraryMod>(entry).ok())
        .filter(LibraryMod::is_sound)
        .collect())
}

#[cfg(any(
    windows,
    target_os = "linux",
    target_os = "macos",
    target_os = "android"
))]
mod download {
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Seek, Write};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::Duration;

    use super::{LibraryMod, PackageKind};
    use crate::util::mod_package::{ModImport, PreparedModImport, discard_abandoned};
    use crate::util::sha256::{Sha256, digest_hex};

    /// The download in the Mods folder, named after its SHA-256. Like the
    /// installer's own files it starts with a dot, so no list shows it.
    const PARTIAL: &str = ".vera20k-download-";
    const LOCK: &str = ".vera20k-download.lock";
    /// How often in a row a connection may bring nothing before the download
    /// fails, and the pause before the second try, which then doubles.
    const TRIES: u32 = 4;
    const PAUSE: Duration = Duration::from_secs(1);
    /// How long a new download waits for one that was just cancelled, which
    /// may still be waiting for its connection: up to 45 seconds and a name
    /// lookup (`app::lobby_http`).
    const LOCK_WAIT: Duration = Duration::from_secs(60);
    const STEP: Duration = Duration::from_millis(100);
    /// After this long, no copy of the game is still at work on an install.
    const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

    /// A server's answer: the file from byte `from` on. That is where the
    /// download stopped, or 0 from a server that sends the whole file again.
    pub struct Body {
        pub from: u64,
        pub bytes: Box<dyn Read>,
    }

    /// Kept private until the download dialog accepts the result.
    #[derive(Debug)]
    pub struct PreparedModule {
        staged: tempfile::TempPath,
        target: std::path::PathBuf,
    }

    impl PreparedModule {
        /// Let the engine check the exact file without exposing it to the selectors.
        pub fn bytes(&self) -> io::Result<Vec<u8>> {
            fs::read(&self.staged)
        }

        pub fn install(self) -> io::Result<()> {
            self.staged
                .persist_noclobber(self.target)
                .map_err(|e| e.error)
        }
    }

    pub fn prepare_module(
        offered: &LibraryMod,
        settings: &Path,
        received: &AtomicU64,
        stop: &AtomicBool,
        open: impl FnMut(u64) -> io::Result<Body>,
    ) -> io::Result<PreparedModule> {
        let folder = match offered.kind {
            PackageKind::Bot => "Bots",
            PackageKind::Copilot => "Copilots",
            PackageKind::Mod => return Err(io::ErrorKind::InvalidInput.into()),
        };
        if !offered.is_sound() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let dir = settings.join(folder);
        fs::create_dir_all(&dir)?;
        if crate::util::file_system::is_link(&fs::symlink_metadata(&dir)?) {
            return Err(io::Error::other("The AI folder is a link."));
        }
        let target = dir.join(&offered.file_name);
        let staged = tempfile::NamedTempFile::new_in(&dir)?.into_temp_path();
        download(offered, &staged, received, stop, open, PAUSE)?;
        let mut header = [0; 8];
        File::open(&staged)?.read_exact(&mut header)?;
        if header != *b"\0asm\x01\0\0\0" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Expected a WebAssembly module.",
            ));
        }
        check_stop(stop)?;
        Ok(PreparedModule { staged, target })
    }

    /// Bring the selected ZIP to the mods folder, ready to install.
    /// `open` asks the server for the file from a byte on; its `NotFound` ends
    /// the download, any other error is tried again. `received` counts the
    /// bytes on disk. `stop` ends it with `Interrupted`, and a connection that
    /// stays broken with `ConnectionAborted`. What has arrived stays for the
    /// next call until the mod is installed, unless no call could use it.
    pub fn prepare(
        offered: &LibraryMod,
        mods_dir: &Path,
        received: &AtomicU64,
        stop: &AtomicBool,
        open: impl FnMut(u64) -> io::Result<Body>,
    ) -> io::Result<PreparedModImport> {
        if offered.kind != PackageKind::Mod || !offered.is_sound() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::create_dir_all(mods_dir)?;
        let _lock = lock(mods_dir, stop)?;
        let archive = mods_dir.join(format!("{PARTIAL}{}", offered.sha256));
        discard_others(mods_dir, &archive);
        discard_abandoned(mods_dir, ABANDONED);
        let prepared = download(offered, &archive, received, stop, open, PAUSE).and_then(|()| {
            ModImport::downloaded(&archive, &offered.file_name)?.prepare(mods_dir, stop)
        });
        match prepared {
            Ok(prepared) => Ok(prepared.from_download(archive)),
            Err(error) => {
                if is_useless_after(error.kind()) {
                    // One that stays goes with the next download.
                    let _ = fs::remove_file(&archive);
                }
                Err(error)
            }
        }
    }

    /// Whether another try could not use the file either: it is no mod this
    /// game can install, or the library no longer has it. One that filled the
    /// disk gives its space back.
    fn is_useless_after(error: io::ErrorKind) -> bool {
        use io::ErrorKind::{InvalidData, InvalidInput, NotFound, StorageFull, Unsupported};
        matches!(
            error,
            InvalidData | InvalidInput | Unsupported | NotFound | StorageFull
        )
    }

    /// One download at a time, so none deletes or writes another's file.
    fn lock(mods_dir: &Path, stop: &AtomicBool) -> io::Result<File> {
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(mods_dir.join(LOCK))?;
        let mut waited = Duration::ZERO;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(fs::TryLockError::WouldBlock) if waited < LOCK_WAIT => {
                    wait(STEP, stop)?;
                    waited += STEP;
                }
                Err(fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "Another copy of VERA20K is downloading a mod.",
                    ));
                }
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    }

    /// Only the latest unfinished download is kept.
    fn discard_others(mods_dir: &Path, archive: &Path) {
        let listing = crate::util::case_insensitive_path::native_listing(mods_dir);
        for path in listing.unwrap_or_default() {
            let name = path.file_name().and_then(|name| name.to_str());
            if path != archive && name.is_some_and(|name| name.starts_with(PARTIAL)) {
                let _ = fs::remove_file(path);
            }
        }
    }

    fn check_stop(stop: &AtomicBool) -> io::Result<()> {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }

    /// The file on disk so far, and the digest of what it holds.
    struct Partial<'a> {
        file: File,
        digest: Sha256,
        have: u64,
        length: u64,
        received: &'a AtomicU64,
        stop: &'a AtomicBool,
    }

    fn download(
        offered: &LibraryMod,
        path: &Path,
        received: &AtomicU64,
        stop: &AtomicBool,
        mut open: impl FnMut(u64) -> io::Result<Body>,
        pause: Duration,
    ) -> io::Result<()> {
        let mut partial = Partial::open(path, offered.byte_length, received, stop)?;
        let mut idle = 0;
        while partial.have < partial.length {
            let before = partial.have;
            let broke = match open(before) {
                Ok(body) => partial.take(body)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(error),
                Err(error) => Some(error),
            };
            check_stop(stop)?;
            idle = if partial.have > before { 0 } else { idle + 1 };
            if partial.have == partial.length {
                break;
            }
            let broke = broke.unwrap_or_else(|| io::ErrorKind::UnexpectedEof.into());
            log::info!(
                "{}: the download stopped at {} of {} bytes: {broke}",
                offered.title(),
                partial.have,
                partial.length
            );
            if idle >= TRIES {
                return Err(io::Error::new(io::ErrorKind::ConnectionAborted, broke));
            }
            wait(pause * 2u32.pow(idle.saturating_sub(1)), stop)?;
        }
        let digest = std::mem::replace(&mut partial.digest, Sha256::new()).finalize();
        if digest_hex(digest) != offered.sha256 {
            partial.restart()?;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The downloaded file is not the one the library lists.",
            ));
        }
        partial.file.sync_all()
    }

    /// A pause that Cancel ends at once.
    fn wait(pause: Duration, stop: &AtomicBool) -> io::Result<()> {
        let mut left = pause;
        while !left.is_zero() {
            check_stop(stop)?;
            let step = left.min(STEP);
            std::thread::sleep(step);
            left -= step;
        }
        check_stop(stop)
    }

    impl<'a> Partial<'a> {
        /// What an earlier download left at `path`, or an empty file.
        fn open(
            path: &Path,
            length: u64,
            received: &'a AtomicU64,
            stop: &'a AtomicBool,
        ) -> io::Result<Self> {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)?;
            let mut partial = Self {
                file,
                digest: Sha256::new(),
                have: 0,
                length,
                received,
                stop,
            };
            if partial.file.metadata()?.len() > length {
                partial.restart()?;
            }
            let mut buffer = vec![0; 1 << 16];
            loop {
                check_stop(stop)?;
                match partial.file.read(&mut buffer)? {
                    0 => break,
                    count => partial.count(buffer.get(..count).unwrap_or_default()),
                }
            }
            Ok(partial)
        }

        fn count(&mut self, bytes: &[u8]) {
            self.digest.update(bytes);
            self.have += bytes.len() as u64;
            self.received.store(self.have, Ordering::Relaxed);
        }

        fn restart(&mut self) -> io::Result<()> {
            self.file.set_len(0)?;
            self.file.rewind()?;
            self.digest = Sha256::new();
            self.have = 0;
            self.received.store(0, Ordering::Relaxed);
            Ok(())
        }

        /// Append what `body` brings until it ends or breaks, which is what
        /// this answers. An error is one that another try would not mend.
        fn take(&mut self, mut body: Body) -> io::Result<Option<io::Error>> {
            if body.from != self.have {
                if body.from != 0 {
                    return Ok(Some(io::ErrorKind::InvalidData.into()));
                }
                self.restart()?;
            }
            let mut buffer = vec![0; 1 << 16];
            loop {
                check_stop(self.stop)?;
                let count = match body.bytes.read(&mut buffer) {
                    Ok(0) => return Ok(None),
                    Ok(count) => count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Ok(Some(error)),
                };
                let bytes = buffer.get(..count).unwrap_or_default();
                if self.have + count as u64 > self.length {
                    self.restart()?;
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "The downloaded file is larger than the library says.",
                    ));
                }
                self.file.write_all(bytes)?;
                self.count(bytes);
            }
        }
    }

    #[cfg(all(test, tests_util))]
    mod tests {
        use super::*;
        use crate::util::sha256::sha256_hex;

        fn archive(files: &[(&str, &str)]) -> Vec<u8> {
            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            for (name, text) in files {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            zip.finish().unwrap().into_inner()
        }

        fn offer(bytes: &[u8]) -> LibraryMod {
            LibraryMod {
                kind: PackageKind::Mod,
                name: "Snow Rhino".into(),
                version: "1.2".into(),
                author: None,
                about: None,
                terms: None,
                needs: None,
                file_name: "Snow Rhino 1.2.zip".into(),
                sha256: sha256_hex(bytes),
                byte_length: bytes.len() as u64,
                installed_length: 0,
            }
        }

        /// A connection that breaks after the bytes it was given.
        struct Breaks(io::Cursor<Vec<u8>>);

        impl Read for Breaks {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                match self.0.read(buffer)? {
                    0 => Err(io::ErrorKind::ConnectionReset.into()),
                    count => Ok(count),
                }
            }
        }

        fn breaks_after(bytes: &[u8], from: u64, count: usize) -> Body {
            let rest = &bytes[from as usize..];
            Body {
                from,
                bytes: Box::new(Breaks(io::Cursor::new(
                    rest[..count.min(rest.len())].to_vec(),
                ))),
            }
        }

        #[test]
        fn module_downloads_are_verified_separate_and_never_overwrite_a_choice() {
            let dir = tempfile::tempdir().unwrap();
            let bytes = b"\0asm\x01\0\0\0";
            let mut guest = offer(bytes);
            guest.file_name = format!("{}.wasm", guest.title());
            guest.installed_length = guest.byte_length;
            let received = AtomicU64::new(0);
            let stop = AtomicBool::new(false);
            let fetch = |offer: &LibraryMod| {
                prepare_module(offer, dir.path(), &received, &stop, |from| {
                    Ok(Body {
                        from,
                        bytes: Box::new(io::Cursor::new(bytes)),
                    })
                })
            };
            for (kind, subdir) in [
                (PackageKind::Bot, "Bots"),
                (PackageKind::Copilot, "Copilots"),
            ] {
                guest.kind = kind;
                let target = dir.path().join(subdir).join(&guest.file_name);
                let staged = fetch(&guest).unwrap();
                assert!(!target.exists());
                assert_eq!(staged.bytes().unwrap(), bytes);
                drop(staged);
                assert!(!target.exists(), "cancelling the dialog must not install");
                fetch(&guest).unwrap().install().unwrap();
                assert_eq!(fs::read(&target).unwrap(), bytes);
                fs::write(&target, b"preserve").unwrap();
                assert!(fetch(&guest).unwrap().install().is_err());
                assert_eq!(fs::read(target).unwrap(), b"preserve");
            }
            assert!(!dir.path().join("Mods").exists());
            guest.sha256 = "0".repeat(64);
            assert_eq!(
                fetch(&guest).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
            guest.file_name = "../outside.wasm".into();
            assert_eq!(
                fetch(&guest).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }

        #[test]
        fn a_mod_is_downloaded_checked_and_ready_to_install_under_the_librarys_name() {
            let dir = tempfile::tempdir().unwrap();
            let mods = dir.path().join("Mods");
            let bytes = archive(&[("mod.ini", "[Mod]\nName=Snow Rhino\nVersion=1.2\n")]);
            let received = AtomicU64::new(0);
            let prepared = prepare(
                &offer(&bytes),
                &mods,
                &received,
                &AtomicBool::new(false),
                |from| {
                    Ok(Body {
                        from,
                        bytes: Box::new(io::Cursor::new(bytes[from as usize..].to_vec())),
                    })
                },
            )
            .unwrap();
            assert_eq!(received.load(Ordering::Relaxed), bytes.len() as u64);
            assert_eq!(prepared.install().unwrap(), "Snow Rhino 1.2");
            assert!(mods.join("Snow Rhino 1.2/mod.ini").is_file());
            assert_eq!(downloads_in(&mods), 0);
        }

        fn downloads_in(mods: &Path) -> usize {
            fs::read_dir(mods)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .filter(|name| name.starts_with(PARTIAL))
                .count()
        }

        #[test]
        fn a_download_stays_until_its_mod_is_installed_unless_it_can_never_be() {
            let dir = tempfile::tempdir().unwrap();
            let mods = dir.path();
            let (received, stop) = (AtomicU64::new(0), AtomicBool::new(false));
            let rules = "[General]\nCrateMaximum=9\n".repeat(40);
            let sound = archive(&[
                ("mod.ini", "[Mod]\nName=Snow Rhino\n"),
                ("rules.ini", &rules),
            ]);
            let send = |bytes: &[u8]| {
                let bytes = bytes.to_vec();
                move |from: u64| {
                    Ok(Body {
                        from,
                        bytes: Box::new(io::Cursor::new(bytes[from as usize..].to_vec())),
                    })
                }
            };
            // Another copy of the game is adding a mod as this one finishes.
            let offered = offer(&sound);
            let prepared = prepare(&offered, mods, &received, &stop, send(&sound)).unwrap();
            let busy = File::create(mods.join(".vera20k-import.lock")).unwrap();
            busy.lock().unwrap();
            assert_eq!(
                prepared.install().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            drop(busy);
            let again = prepare(&offered, mods, &received, &stop, |_| {
                panic!("the file is already here")
            });
            assert_eq!(again.unwrap().install().unwrap(), "Snow Rhino 1.2");
            assert_eq!(downloads_in(mods), 0);

            // Exactly the file the library lists, and yet no sound ZIP.
            let mut broken = sound;
            let name = broken.windows(9).position(|name| name == b"rules.ini");
            broken[name.unwrap() + 9 + 4] ^= 0xff;
            let error = prepare(&offer(&broken), mods, &received, &stop, send(&broken));
            let error = error.unwrap_err().to_string();
            assert!(error.starts_with("Snow Rhino 1.2.zip: "), "{error}");
            // And one that the library no longer has.
            let gone = |_| Err(io::ErrorKind::NotFound.into());
            assert!(prepare(&offered, mods, &received, &stop, gone).is_err());
            assert_eq!(downloads_in(mods), 0);
        }

        #[test]
        fn a_broken_download_goes_on_where_it_stopped_even_in_a_later_run() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("partial");
            let bytes: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
            let (stop, received) = (AtomicBool::new(false), AtomicU64::new(0));
            let mut asked = Vec::new();
            // Each connection breaks after 70,000 bytes.
            let mut run = |cancel_at: usize| {
                stop.store(false, Ordering::Relaxed);
                let open = |from| {
                    asked.push(from);
                    stop.store(asked.len() == cancel_at, Ordering::Relaxed);
                    Ok(breaks_after(&bytes, from, 70_000))
                };
                let offered = offer(&bytes);
                download(&offered, &path, &received, &stop, open, Duration::ZERO)
            };
            assert_eq!(run(2).unwrap_err().kind(), io::ErrorKind::Interrupted);
            run(0).unwrap();
            assert_eq!(asked, [0, 70_000, 70_000, 140_000]);
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }

        #[test]
        fn a_server_that_starts_over_replaces_what_was_there() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("partial");
            let bytes = vec![9; 5_000];
            fs::write(&path, &bytes[..2_000]).unwrap();
            let whole = |_: u64| {
                Ok(Body {
                    from: 0,
                    bytes: Box::new(io::Cursor::new(bytes.clone())),
                })
            };
            download(
                &offer(&bytes),
                &path,
                &AtomicU64::new(0),
                &AtomicBool::new(false),
                whole,
                Duration::ZERO,
            )
            .unwrap();
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }

        #[test]
        fn a_file_that_is_not_the_listed_one_is_refused_and_not_kept() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("partial");
            let listed = vec![1; 1_000];
            for sent in [vec![2; 1_000], vec![1; 1_001]] {
                let error = download(
                    &offer(&listed),
                    &path,
                    &AtomicU64::new(0),
                    &AtomicBool::new(false),
                    |_| {
                        Ok(Body {
                            from: 0,
                            bytes: Box::new(io::Cursor::new(sent.clone())),
                        })
                    },
                    Duration::ZERO,
                )
                .unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::InvalidData);
                assert_eq!(fs::metadata(&path).unwrap().len(), 0);
            }
        }

        #[test]
        fn a_dead_connection_gives_up_and_a_mod_no_longer_there_is_not_asked_for_again() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("partial");
            for (kind, tries, end) in [
                (
                    io::ErrorKind::TimedOut,
                    TRIES,
                    io::ErrorKind::ConnectionAborted,
                ),
                (io::ErrorKind::NotFound, 1, io::ErrorKind::NotFound),
            ] {
                let mut asked = 0;
                let error = download(
                    &offer(b"any"),
                    &path,
                    &AtomicU64::new(0),
                    &AtomicBool::new(false),
                    |_| {
                        asked += 1;
                        Err(kind.into())
                    },
                    Duration::ZERO,
                )
                .unwrap_err();
                assert_eq!((error.kind(), asked), (end, tries));
            }
        }

        #[test]
        fn a_new_download_takes_the_place_of_another_mods_unfinished_one() {
            let dir = tempfile::tempdir().unwrap();
            let other = dir.path().join(format!("{PARTIAL}{}", "a".repeat(64)));
            let mine = dir.path().join(format!("{PARTIAL}{}", "b".repeat(64)));
            let unrelated = dir.path().join("Snow Rhino");
            for path in [&other, &mine, &unrelated] {
                fs::write(path, b"x").unwrap();
            }
            discard_others(dir.path(), &mine);
            assert!(!other.exists() && mine.exists() && unrelated.exists());
        }
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn module_names_strip_only_a_versioned_wasm_suffix() {
        assert_eq!(
            module_name("Auto Commander 0.1.0.wasm"),
            Some("Auto Commander")
        );
        assert_eq!(module_name("Helper 2 3.WASM"), Some("Helper 2"));
        for name in [
            "Auto Commander.wasm",
            "Auto Commander preview.wasm",
            "Helper 3.zip",
        ] {
            assert_eq!(module_name(name), None);
        }
    }

    #[test]
    fn module_entries_require_an_explicit_role_and_a_safe_versioned_file() {
        let base = serde_json::json!({
            "name":"Helper", "version":"1.0", "file_name":"Helper 1.0.wasm",
            "sha256": "a".repeat(64), "byte_length": 9, "installed_length": 9
        });
        let mut bot = base.clone();
        bot["kind"] = "bot".into();
        let with = |key: &str, value: serde_json::Value| {
            let mut entry = bot.clone();
            entry[key] = value;
            entry
        };
        let mut too_big = bot.clone();
        too_big["byte_length"] = (8 * 1024 * 1024 + 1).into();
        too_big["installed_length"] = too_big["byte_length"].clone();
        let body = serde_json::json!({"mods": [
            base, bot, with("kind", "copilot".into()), with("kind", "mod".into()),
            with("kind", "other".into()), with("file_name", "Helper 1.0.zip".into()),
            with("file_name", "../Helper 1.0.wasm".into()), with("version", "2".into()),
            with("installed_length", 8.into()), too_big
        ]});
        let entries = read_catalog(body.to_string().as_bytes()).unwrap();
        assert_eq!(
            entries.iter().map(|e| e.kind).collect::<Vec<_>>(),
            [PackageKind::Bot, PackageKind::Copilot]
        );
    }

    #[test]
    fn the_catalog_lists_what_this_game_can_use() {
        let sound = serde_json::json!({
            "id": "snow-rhino", "name": "Snow Rhino", "version": "1.2", "needs": "0.5.4",
            "file_name": "Snow Rhino 1.2.zip", "sha256": "a".repeat(64),
            "byte_length": 358, "installed_length": 420, "updated_at": 1,
        });
        let but = |key: &str, value: serde_json::Value| {
            let mut entry = sound.clone();
            entry[key] = value;
            entry
        };
        let body = serde_json::json!({ "mods": [
            sound,
            // A later kind of entry: a mod another site hosts.
            { "id": "elsewhere", "name": "Elsewhere", "version": "1", "page": "https://example.invalid/" },
            but("sha256", "A".repeat(64).into()),
            but("sha256", "../secret".into()),
            but("byte_length", 0.into()),
            but("byte_length", (MAX_BYTES + 1).into()),
            but("file_name", "Snow Rhino.exe".into()),
            but("name", "  ".into()),
            but("about", "one\ntwo".into()),
            "nonsense",
        ]});
        let mods = read_catalog(body.to_string().as_bytes()).unwrap();
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].title(), "Snow Rhino 1.2");
        assert_eq!(mods[0].needs.as_deref(), Some("0.5.4"));
        assert!(read_catalog(b"<html>").is_err());
    }
}
