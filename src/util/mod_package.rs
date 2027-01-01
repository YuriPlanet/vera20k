//! A mod folder or a private view of its ordered ZIP and directory layers.
//!
//! Keep the returned folder alive while using paths resolved within it. The
//! package files stay in place and a failed preparation publishes no files.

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

use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// How the name of a mod's folder starts while it is deleted
/// (`app::mods::delete_folder`).
/// Like every name with a dot in front, no list shows it.
pub const DELETED: &str = ".vera20k-deleted-";

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub use native::import::install_bundled_mod;
#[cfg(any(
    windows,
    target_os = "linux",
    target_os = "macos",
    target_os = "android"
))]
pub use native::import::{ModImport, PreparedModAppend, PreparedModImport, discard_abandoned};

/// Whether `name`, a file in a mod's folder itself, is one of its text files:
/// `strings.ini` or `strings.<tag>.ini` (where `<tag>` is a BCP-47 language
/// tag and not the pseudo-language `qps-ploc`). They change only what one
/// player sees, so players need not share them and packaged mods copy them
/// alongside `mod.ini`.
pub fn is_mod_strings_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == "strings.ini" {
        return true;
    }
    let Some(tag) = lower
        .strip_prefix("strings.")
        .and_then(|rest| rest.strip_suffix(".ini"))
    else {
        return false;
    };
    if tag.is_empty() || tag == "qps-ploc" {
        return false;
    }
    let mut subtags = tag.split('-');
    let Some(primary) = subtags.next() else {
        return false;
    };
    if !(2..=3).contains(&primary.len()) || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    let mut extra = 0usize;
    for subtag in subtags {
        extra += 1;
        if extra > 3
            || !(2..=8).contains(&subtag.len())
            || !subtag.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return false;
        }
    }
    true
}

#[derive(Debug, Clone)]
pub struct ModFolder(Storage);

#[derive(Debug, Clone)]
enum Storage {
    Loose(PathBuf),
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    Prepared(std::sync::Arc<tempfile::TempDir>),
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    Stack(std::sync::Arc<StackFolder>),
}

impl ModFolder {
    pub fn loose(path: PathBuf) -> Self {
        Self(Storage::Loose(path))
    }

    /// Combine a package's immediate parts in a private native directory.
    /// The browser continues to use the files imported into its memory store.
    pub fn open(dir: &Path, stop: Option<&AtomicBool>) -> io::Result<Self> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if let Some(prepared) = native::prepare(dir, stop, None)? {
            return Ok(Self(Storage::Prepared(std::sync::Arc::new(prepared))));
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let _ = stop;
        Ok(Self::loose(dir.to_path_buf()))
    }

    pub fn path(&self) -> &Path {
        match &self.0 {
            Storage::Loose(path) => path,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Storage::Prepared(dir) => dir.path(),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Storage::Stack(stack) => stack.root(),
        }
    }

    pub fn is_prepared(&self) -> bool {
        match &self.0 {
            Storage::Loose(_) => false,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Storage::Prepared(_) | Storage::Stack(_) => true,
        }
    }

    /// The mod that a finished stack folder holds.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn from_stack(stack: StackFolder) -> Self {
        Self(Storage::Stack(std::sync::Arc::new(stack)))
    }

    /// Hardlink a regular file into `destination`, falling back to a streaming
    /// copy across filesystems and rejecting symlinks or special files.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn link_or_copy_file(source: &Path, destination: &Path) -> io::Result<()> {
        native::link_or_copy_file(source, destination)
    }
}

/// The private folder a stack of mods is assembled in, deleted with the last
/// [`ModFolder`] that uses it. It is beside the mods, on their drive, so that
/// their files can be linked instead of copied. Where the drive has no links
/// or the folder cannot be written it is in the system's temporary folder.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug)]
pub struct StackFolder {
    // Closed before the folder goes: Windows deletes no open file.
    _lock: std::fs::File,
    root: PathBuf,
    folder: tempfile::TempDir,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl StackFolder {
    pub fn create(mods_dir: &Path) -> io::Result<Self> {
        native::stack::create(mods_dir)
    }

    /// The stack itself. The mods it is made of open beside it.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// [`ModFolder::open`] for a mod of this stack: what must be unpacked
    /// for it is unpacked where the stack can link it.
    pub fn open_mod(&self, dir: &Path) -> io::Result<ModFolder> {
        let prepared = native::prepare(dir, None, Some(self.folder.path()))?;
        Ok(match prepared {
            Some(prepared) => ModFolder(Storage::Prepared(std::sync::Arc::new(prepared))),
            None => ModFolder::loose(dir.to_path_buf()),
        })
    }

    /// Delete the stacks of the mods in `mods_dir` whose game was closed
    /// without its own cleanup. A running game's stack stays.
    pub fn discard_closed(mods_dir: &Path) {
        native::stack::discard_closed(mods_dir, native::stack::STARTING);
        native::stack::discard_closed(&std::env::temp_dir(), native::stack::STARTING);
    }
}

impl Deref for ModFolder {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        self.path()
    }
}

impl PartialEq for ModFolder {
    fn eq(&self, other: &Self) -> bool {
        self.path() == other.path()
    }
}

impl Eq for ModFolder {}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod native {
    use std::collections::{HashMap, HashSet, hash_map::Entry};
    use std::ffi::OsString;
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, BufReader, Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::util::file_system::{is_link, regular_file};
    use tempfile::TempDir;
    use zip::ZipReadOptions;
    use zip::read::Config;
    use zip::unstable::read::ZipIterable;

    // Bound even overwritten files and empty directories. Loose folders keep
    // their existing limits in the consumers that read them.
    const MAX_PARTS: usize = 32;
    const MAX_ENTRIES: usize = 50_000;
    const MAX_DEPTH: usize = 16;
    const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;

    #[derive(Debug)]
    enum Kind {
        Zip,
        Directory,
    }

    #[derive(Debug)]
    struct Part {
        path: PathBuf,
        name: String,
        kind: Kind,
        /// What an error calls it.
        label: String,
    }

    impl Part {
        fn new(path: PathBuf, name: &str, kind: Kind) -> Self {
            // A caller only identifies a ZIP part after checking its suffix.
            let name = match kind {
                Kind::Zip => name.get(..name.len().saturating_sub(4)).unwrap_or(name),
                Kind::Directory => name,
            };
            Self {
                label: path.display().to_string(),
                path,
                name: name.to_owned(),
                kind,
            }
        }
    }

    fn check_part_count(count: usize) -> io::Result<()> {
        if count > MAX_PARTS {
            return Err(invalid(format!("a mod can have at most {MAX_PARTS} parts")));
        }
        Ok(())
    }

    fn check_part_names<'a>(parts: impl IntoIterator<Item = &'a Part>) -> io::Result<()> {
        let mut names = HashSet::new();
        for part in parts {
            if !names.insert(part.name.to_ascii_lowercase()) {
                return Err(invalid(format!(
                    "more than one mod part is named {:?}. Keep one copy of each part",
                    part.name
                )));
            }
        }
        Ok(())
    }

    fn sort_parts(parts: &mut [Part]) {
        parts.sort_by_cached_key(|part| part.name.to_ascii_lowercase());
    }

    fn order_parts(parts: &mut [Part]) -> io::Result<()> {
        check_part_count(parts.len())?;
        check_part_names(parts.iter())?;
        sort_parts(parts);
        Ok(())
    }

    pub(super) fn staging_directory(prefix: &'static str) -> tempfile::Builder<'static, 'static> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(prefix);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        builder
    }

    pub(super) fn link_or_copy_file(source: &Path, destination: &Path) -> io::Result<()> {
        let mut input = regular_file(source)?;
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        if destination.exists() || destination.is_symlink() {
            fs::remove_file(destination)?;
        }
        if fs::hard_link(source, destination).is_err() {
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(destination)?;
            io::copy(&mut input, &mut output)?;
        }
        Ok(())
    }

    pub(super) mod stack {
        use std::fs::{self, File};
        use std::io;
        use std::path::Path;
        use std::time::{Duration, SystemTime};

        use super::super::StackFolder;
        use super::{regular_file, staging_directory};

        /// Like the installer's own folders it starts with a dot, so no list
        /// of mods shows it.
        const PREFIX: &str = ".vera20k-stack-";
        /// Locked while a game uses the folder. The system lets go of it
        /// however the game ends.
        const LOCK: &str = "lock";
        /// A folder this new can belong to a game that has not locked it yet.
        pub const STARTING: Duration = Duration::from_secs(60);

        pub fn create(mods_dir: &Path) -> io::Result<StackFolder> {
            let temporary = std::env::temp_dir();
            match linking(mods_dir) {
                Ok(stack) => Ok(stack),
                Err(error) => {
                    log::info!(
                        "Assembling the mods in {}, not in {}: {error}",
                        temporary.display(),
                        mods_dir.display()
                    );
                    // Without the lock no other game deletes the folder.
                    new_in(&temporary).map(|(stack, _)| stack)
                }
            }
        }

        /// A locked folder in `mods_dir`, if files there can be linked.
        fn linking(mods_dir: &Path) -> io::Result<StackFolder> {
            let (stack, locked) = new_in(mods_dir)?;
            locked?;
            let link = stack.folder.path().join("link");
            fs::hard_link(stack.folder.path().join(LOCK), &link)?;
            fs::remove_file(link)?;
            Ok(stack)
        }

        fn new_in(parent: &Path) -> io::Result<(StackFolder, io::Result<()>)> {
            let folder = staging_directory(PREFIX).tempdir_in(parent)?;
            let lock = File::create_new(folder.path().join(LOCK))?;
            let locked = lock.try_lock().map_err(io::Error::from);
            let root = folder.path().join("mod");
            fs::create_dir(&root)?;
            let stack = StackFolder {
                _lock: lock,
                root,
                folder,
            };
            Ok((stack, locked))
        }

        pub fn discard_closed(parent: &Path, starting: Duration) {
            let Ok(entries) = fs::read_dir(parent) else {
                return;
            };
            for entry in entries.flatten() {
                let ours = entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(PREFIX));
                if !ours || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    continue;
                }
                let folder = entry.path();
                let is_new = fs::symlink_metadata(&folder)
                    .and_then(|facts| facts.modified())
                    .is_ok_and(|changed| {
                        let age = SystemTime::now().duration_since(changed);
                        age.is_ok_and(|age| age < starting)
                    });
                if is_new {
                    continue;
                }
                match regular_file(&folder.join(LOCK)) {
                    Ok(lock) if lock.try_lock().is_ok() => drop(lock),
                    // An earlier try deleted the lock but not everything.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    _ => continue,
                }
                if let Err(error) = fs::remove_dir_all(&folder) {
                    log::warn!("Could not delete {}: {error}", folder.display());
                }
            }
        }
    }

    fn invalid(message: impl Into<String>) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, message.into())
    }

    fn check_stop(stop: Option<&AtomicBool>) -> io::Result<()> {
        if stop.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            Err(io::ErrorKind::Interrupted.into())
        } else {
            Ok(())
        }
    }

    fn ignored(name: &str) -> bool {
        name.starts_with('.')
            || ["__MACOSX", "Thumbs.db", "desktop.ini"]
                .iter()
                .any(|metadata| metadata.eq_ignore_ascii_case(name))
    }

    fn asset_directory(name: &str) -> bool {
        // `hd_art`: an HD art pack (`render::hd_art`), and `widescreen`: wide
        // menu pictures (`render::movie_backdrop`), alone or in a mod.
        [
            "ini",
            "resources",
            "maps",
            "mixfiles",
            "taunts",
            "hd_art",
            "widescreen",
        ]
        .iter()
        .any(|asset| asset.eq_ignore_ascii_case(name))
    }

    fn is_game_root(path: &Path) -> io::Result<bool> {
        if is_link(&fs::symlink_metadata(path)?) {
            return Ok(false);
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let Some(name) = entry.file_name().into_string().ok() else {
                continue;
            };
            let kind = entry.file_type()?;
            if !ignored(&name)
                && (kind.is_dir() && asset_directory(&name)
                    || kind.is_file()
                        && Path::new(&name)
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| {
                                [
                                    "aud", "bag", "bik", "csf", "fnt", "hva", "ini", "map", "mix",
                                    "mpr", "pal", "pcx", "pkt", "png", "shp", "sno", "tem", "urb",
                                    "vpl", "vxl", "wav", "yrm",
                                ]
                                .iter()
                                .any(|asset| asset.eq_ignore_ascii_case(ext))
                            }))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    struct Package {
        parts: Vec<Part>,
        metadata: Vec<(PathBuf, PathBuf)>,
    }

    fn package(dir: &Path, stop: Option<&AtomicBool>) -> io::Result<Option<Package>> {
        let mut metadata = Vec::new();
        let mut parts = Vec::new();
        let mut contains_zip = false;
        for entry in fs::read_dir(dir)? {
            check_stop(stop)?;
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                // Preserve the ordinary loader's policy for its own paths.
                return Ok(None);
            };
            if ignored(&name) {
                continue;
            }
            let path = entry.path();
            let kind = entry.file_type()?;
            let key = name.to_ascii_lowercase();
            let part = if kind.is_dir() {
                // These are standard data folders in an already expanded mod.
                if asset_directory(&name) {
                    return Ok(None);
                }
                Part::new(path, &name, Kind::Directory)
            } else if key.ends_with(".zip") {
                contains_zip = true;
                Part::new(path, &name, Kind::Zip)
            } else if matches!(
                key.as_str(),
                "mod.ini" | "veraui.ini" | "veraprofile.json" | "mod-files.txt"
            ) || super::is_mod_strings_file(&name)
            {
                metadata.push((path, PathBuf::from(name)));
                continue;
            } else if !key.ends_with(".txt") && !key.ends_with(".md") {
                return Ok(None);
            } else {
                continue;
            };
            // Look through the root for ordinary loose inputs, without
            // collecting an arbitrary number of candidate layers.
            if parts.len() <= MAX_PARTS {
                parts.push(part);
            }
        }
        if !contains_zip {
            if parts.len() < 2 {
                return Ok(None);
            }
            let mut wrapped = false;
            for part in &parts {
                check_stop(stop)?;
                if is_game_root(&part.path)? {
                    wrapped = true;
                    break;
                }
            }
            if !wrapped {
                return Ok(None);
            }
        }
        order_parts(&mut parts)?;
        Ok(Some(Package { parts, metadata }))
    }

    impl Package {
        fn expand(&self, merge: &mut Merge<'_>) -> io::Result<()> {
            merge.apply(&self.parts)?;
            merge.in_part.clear();
            for (source, relative) in &self.metadata {
                merge.entry()?;
                merge.loose_file(source, relative)?;
            }
            check_stop(merge.stop)
        }
    }

    /// `within`: the folder to assemble in, else the system's temporary one.
    pub(super) fn prepare(
        dir: &Path,
        stop: Option<&AtomicBool>,
        within: Option<&Path>,
    ) -> io::Result<Option<TempDir>> {
        let Some(package) = package(dir, stop)? else {
            return Ok(None);
        };
        let staging = staging_directory("vera20k-mod-");
        let prepared = match within {
            Some(folder) => staging.tempdir_in(folder)?,
            None => staging.tempdir()?,
        };
        package.expand(&mut Merge::new(prepared.path(), stop))?;
        Ok(Some(prepared))
    }

    struct StagedName {
        name: OsString,
        directory: bool,
    }

    struct Merge<'a> {
        target: &'a Path,
        stop: Option<&'a AtomicBool>,
        paths: HashMap<PathBuf, StagedName>,
        in_part: HashSet<OsString>,
        entries_left: usize,
        bytes_left: u64,
        buffer: Vec<u8>,
    }

    impl<'a> Merge<'a> {
        fn new(target: &'a Path, stop: Option<&'a AtomicBool>) -> Self {
            Self {
                target,
                stop,
                paths: HashMap::new(),
                in_part: HashSet::new(),
                entries_left: MAX_ENTRIES,
                bytes_left: MAX_BYTES,
                buffer: vec![0; 128 * 1024],
            }
        }

        fn apply(&mut self, parts: &[Part]) -> io::Result<()> {
            for part in parts {
                check_stop(self.stop)?;
                self.in_part.clear();
                let result = match part.kind {
                    Kind::Zip => self.zip(&part.path),
                    Kind::Directory => self.directory(&part.path, Path::new(""), 0),
                };
                result.map_err(|error| {
                    io::Error::new(error.kind(), format!("{}: {error}", part.label))
                })?;
            }
            Ok(())
        }

        fn entry(&mut self) -> io::Result<()> {
            check_stop(self.stop)?;
            self.entries_left = self
                .entries_left
                .checked_sub(1)
                .ok_or_else(|| invalid(format!("mod package exceeds {MAX_ENTRIES} entries")))?;
            Ok(())
        }

        fn directory(&mut self, source: &Path, base: &Path, depth: usize) -> io::Result<()> {
            if depth >= MAX_DEPTH {
                return Err(invalid(format!(
                    "mod package paths exceed {MAX_DEPTH} levels"
                )));
            }
            let metadata = fs::symlink_metadata(source)?;
            if !metadata.is_dir() || is_link(&metadata) {
                return Err(invalid(format!(
                    "{} is not a plain directory",
                    source.display()
                )));
            }
            for entry in fs::read_dir(source)? {
                self.entry()?;
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| invalid("mod package filename is not Unicode"))?;
                if ignored(&name) {
                    continue;
                }
                portable_component(&name)?;
                let relative = base.join(&name);
                let path = entry.path();
                let metadata = fs::symlink_metadata(&path)?;
                if is_link(&metadata) {
                    return Err(invalid(format!("mod package contains a link at {name:?}")));
                }
                if metadata.is_dir() {
                    self.destination(&relative, true)?;
                    self.directory(&path, &relative, depth + 1)?;
                } else {
                    self.loose_file(&path, &relative)?;
                }
            }
            Ok(())
        }

        fn loose_file(&mut self, source: &Path, relative: &Path) -> io::Result<()> {
            let file = regular_file(source)?;
            let size = file.metadata()?.len();
            self.write_file(relative, size, file)
        }

        fn zip(&mut self, source: &Path) -> io::Result<()> {
            // Streaming central directory entries retain duplicate names and
            // allow us to set the entry budget before collecting any paths.
            // https://docs.rs/zip/9.8.1/zip/unstable/read/struct.ZipIterable.html
            let mut zip =
                ZipIterable::try_new(BufReader::new(regular_file(source)?), Config::default())?
                    .enforce_header_consistency(true);
            if zip.len() > self.entries_left {
                return Err(invalid(format!(
                    "mod package exceeds {MAX_ENTRIES} entries"
                )));
            }
            let entries = zip.files()?;
            while let Some(entry) = entries.next() {
                self.entry()?;
                let entry = entry?;
                let mut name = entry.name()?;
                let directory = entry.is_dir();
                if directory {
                    name = std::borrow::Cow::Owned(name.trim_end_matches(['/', '\\']).to_owned());
                }
                let file_type = entry.unix_mode().unwrap_or(0) & 0o170000;
                if (directory && !matches!(file_type, 0 | 0o040000))
                    || (!directory && !matches!(file_type, 0 | 0o100000))
                    || entry.is_symlink()
                {
                    return Err(invalid(format!(
                        "mod package contains a link or special file at {name:?}"
                    )));
                }
                let Some(relative) = zip_relative(&name)? else {
                    continue;
                };
                if directory {
                    self.destination(&relative, true)?;
                    continue;
                }
                let size = entry.size();
                let data = entry.with_reader(entries.reader_mut(), ZipReadOptions::new())?;
                self.write_file(&relative, size, data)?;
            }
            Ok(())
        }

        fn write_file(
            &mut self,
            relative: &Path,
            size: u64,
            mut input: impl Read,
        ) -> io::Result<()> {
            if !self
                .in_part
                .insert(relative.as_os_str().to_ascii_lowercase())
            {
                return Err(invalid(format!(
                    "a mod part contains {} twice",
                    relative.display()
                )));
            }
            self.bytes_left = self.bytes_left.checked_sub(size).ok_or_else(|| {
                invalid(format!(
                    "mod package exceeds {} GiB unpacked",
                    MAX_BYTES >> 30
                ))
            })?;
            let (destination, new_file) = self.destination(relative, false)?;
            let mut options = OpenOptions::new();
            options.write(true);
            if new_file {
                // A target filesystem may alias two names our ASCII lookup
                // keeps distinct. Refuse that collision instead of guessing.
                options.create_new(true);
            } else {
                options.truncate(true);
            }
            let mut output = options.open(&destination)?;
            let mut remaining = size;
            loop {
                check_stop(self.stop)?;
                let count = input.read(&mut self.buffer)?;
                if count == 0 {
                    break;
                }
                remaining = remaining.checked_sub(count as u64).ok_or_else(|| {
                    invalid(format!("{} grew while being read", relative.display()))
                })?;
                let bytes = self
                    .buffer
                    .get(..count)
                    .ok_or_else(|| invalid("invalid read size"))?;
                output.write_all(bytes)?;
            }
            if remaining != 0 {
                return Err(invalid(format!("{} ended early", relative.display())));
            }
            Ok(())
        }

        /// Preserve the first spelling independently at every path level.
        /// Some consumers open relative paths from INIs literally on Linux.
        fn destination(
            &mut self,
            relative: &Path,
            leaf_is_directory: bool,
        ) -> io::Result<(PathBuf, bool)> {
            let mut destination = self.target.to_path_buf();
            let mut key = PathBuf::new();
            let mut names = relative.iter().peekable();
            let mut new_leaf = false;
            while let Some(name) = names.next() {
                key.push(name.to_ascii_lowercase());
                let directory = leaf_is_directory || names.peek().is_some();
                match self.paths.entry(key.clone()) {
                    Entry::Occupied(existing) => {
                        let staged = existing.get();
                        if staged.directory != directory {
                            return Err(invalid(format!(
                                "mod package uses {} as both a file and a directory",
                                key.display()
                            )));
                        }
                        destination.push(&staged.name);
                        new_leaf = false;
                    }
                    Entry::Vacant(slot) => {
                        destination.push(name);
                        if directory {
                            // create_dir refuses aliases our ASCII index keeps distinct.
                            fs::create_dir(&destination)?;
                        }
                        slot.insert(StagedName {
                            name: name.to_owned(),
                            directory,
                        });
                        new_leaf = true;
                    }
                }
            }
            Ok((destination, new_leaf))
        }
    }

    fn zip_relative(name: &str) -> io::Result<Option<PathBuf>> {
        let mut result = PathBuf::new();
        let mut skip = false;
        for (depth, component) in name.split(['/', '\\']).enumerate() {
            if depth >= MAX_DEPTH {
                return Err(invalid(format!(
                    "mod package paths exceed {MAX_DEPTH} levels"
                )));
            }
            portable_component(component)?;
            result.push(component);
            skip |= ignored(component);
        }
        Ok((!skip).then_some(result))
    }

    fn portable_component(name: &str) -> io::Result<()> {
        let lower = name.to_ascii_lowercase();
        let stem = lower.split('.').next().unwrap_or_default().trim_end();
        let device = matches!(stem, "aux" | "con" | "conin$" | "conout$" | "nul" | "prn")
            || ["com", "lpt"].iter().any(|prefix| {
                stem.strip_prefix(*prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            });
        if name.is_empty()
            || name.len() > 255
            || name.ends_with(['.', ' '])
            || name.chars().any(|ch| {
                ch.is_control()
                    || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            })
            || device
        {
            return Err(invalid(format!(
                "unsafe mod package path component {name:?}"
            )));
        }
        Ok(())
    }

    #[cfg(any(
        windows,
        target_os = "linux",
        target_os = "macos",
        target_os = "android"
    ))]
    pub(super) mod import {
        use super::*;
        use crate::util::mod_package::DELETED;
        use std::time::{Duration, SystemTime};

        /// How the folders in `Mods` start whose files are not in place yet.
        /// Like every name with a dot in front, no list shows them.
        const STAGING: &str = ".vera20k-import-";

        /// The same ordered parts the Add Mod dialog shows and imports.
        #[derive(Debug)]
        pub struct ModImport {
            parts: Vec<Part>,
            manual_order: bool,
        }

        /// The assembled files wait here until the player accepts their install.
        #[derive(Debug)]
        pub struct PreparedModImport {
            staged: TempDir,
            name: String,
            /// The ZIP to delete once the mod is installed.
            download: Option<PathBuf>,
        }

        /// A replacement tree or a final package layer, prepared under the same
        /// import lock as a new installation. Only the still-open dialog publishes it.
        #[derive(Debug)]
        pub struct PreparedModAppend {
            staged: TempDir,
            target: PathBuf,
            package_layer: Option<OsString>,
            root_modified: std::time::SystemTime,
            files: usize,
            _lock: File,
        }

        fn read_part(path: &Path) -> io::Result<Part> {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| invalid(format!("{} needs a Unicode filename", path.display())))?;
            let metadata = fs::symlink_metadata(path)?;
            let zip = path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
            let kind = if !is_link(&metadata) && metadata.is_dir() {
                Kind::Directory
            } else if !is_link(&metadata) && metadata.is_file() && zip {
                Kind::Zip
            } else {
                return Err(invalid(format!(
                    "choose a ZIP archive or an extracted mod folder: {}",
                    path.display()
                )));
            };
            Ok(Part::new(path.to_owned(), name, kind))
        }

        impl ModImport {
            pub fn plan(sources: &[PathBuf]) -> io::Result<Self> {
                if sources.is_empty() {
                    return Err(invalid("choose a ZIP archive or a mod folder"));
                }
                check_part_count(sources.len())?;
                let mut parts = sources
                    .iter()
                    .map(|path| read_part(path))
                    .collect::<io::Result<Vec<_>>>()?;
                order_parts(&mut parts)?;
                Ok(Self {
                    parts,
                    manual_order: false,
                })
            }

            /// One downloaded ZIP under its publisher's `file_name`, whatever
            /// the file on disk is called.
            pub fn downloaded(archive: &Path, file_name: &str) -> io::Result<Self> {
                let metadata = fs::symlink_metadata(archive)?;
                if is_link(&metadata) || !metadata.is_file() {
                    return Err(invalid("the download is not a file"));
                }
                let mut part = Part::new(archive.to_owned(), file_name, Kind::Zip);
                part.label = file_name.to_owned();
                Ok(Self {
                    parts: vec![part],
                    manual_order: false,
                })
            }

            /// Add a selection as a batch. Once the player rearranges the list,
            /// only the new parts are sorted and they follow the existing parts.
            pub fn add_paths(&mut self, sources: &[PathBuf]) -> io::Result<bool> {
                let mut added = Vec::new();
                for path in sources {
                    if self
                        .parts
                        .iter()
                        .chain(&added)
                        .any(|part| &part.path == path)
                    {
                        continue;
                    }
                    check_part_count(self.parts.len() + added.len() + 1)?;
                    added.push(read_part(path)?);
                }
                if added.is_empty() {
                    return Ok(false);
                }
                check_part_names(self.parts.iter().chain(&added))?;
                let sort_from = if self.manual_order {
                    self.parts.len()
                } else {
                    0
                };
                self.parts.extend(added);
                sort_parts(&mut self.parts[sort_from..]);
                Ok(true)
            }

            /// Move a part to its final index in the order used for installation.
            pub fn move_part(&mut self, from: usize, to: usize) -> bool {
                if from == to || from >= self.parts.len() || to >= self.parts.len() {
                    return false;
                }
                let part = self.parts.remove(from);
                self.parts.insert(to, part);
                self.manual_order = true;
                true
            }

            pub fn parts(&self) -> impl Iterator<Item = &Path> {
                self.parts.iter().map(|part| part.path.as_path())
            }

            pub fn name(&self) -> &str {
                let name = self.parts.first().map_or("", |part| part.name.trim());
                // Keep room for a number if the same name is already installed.
                let name = name.get(..name.floor_char_boundary(245)).unwrap_or(name);
                if ignored(name) || portable_component(name).is_err() {
                    "Imported Mod"
                } else {
                    name
                }
            }

            pub fn prepare(
                self,
                mods_dir: &Path,
                stop: &AtomicBool,
            ) -> io::Result<PreparedModImport> {
                self.stage(mods_dir, stop, true)
            }

            pub fn prepare_append(
                self,
                mods_dir: &Path,
                folder: &str,
                stop: &AtomicBool,
            ) -> io::Result<PreparedModAppend> {
                let mut components = Path::new(folder).components();
                if !matches!(components.next(), Some(std::path::Component::Normal(_)))
                    || components.next().is_some()
                    || folder.contains(['/', '\\'])
                {
                    return Err(invalid("choose an installed mod folder"));
                }
                let incoming = self.stage(mods_dir, stop, false)?;
                let mods = incoming.mods_dir()?;
                let lock = install_lock(mods)?;
                let target = mods.join(folder);
                plain_directory(&target)?;
                let root_modified = fs::symlink_metadata(&target)?.modified()?;
                let stop = Some(stop);
                let (staged, package_layer, files) = if let Some(package) = package(&target, stop)?
                {
                    // Keep the original packaged sources in place. A new ordinary
                    // directory part ordered after all of them is a single rename.
                    check_part_count(package.parts.len() + 1)?;
                    let last = package
                        .parts
                        .last()
                        .ok_or_else(|| invalid("empty package"))?;
                    let name = format!("{} + Parts", last.name);
                    portable_component(&name)?;
                    if crate::util::case_insensitive_path::find(&target, &name).is_some() {
                        return Err(invalid(
                            "no available name for another part; rename the last package part and try again",
                        ));
                    }
                    let validation = staging_directory("vera20k-mod-").tempdir()?;
                    let mut merge = Merge::new(validation.path(), stop);
                    package.expand(&mut merge)?;
                    if merge.paths.contains_key(Path::new("mod.ini")) {
                        preserve_manifest(incoming.staged.path())?;
                    }
                    for (_, relative) in &package.metadata {
                        if let Some(name) = relative.to_str()
                            && crate::util::case_insensitive_path::find(
                                incoming.staged.path(),
                                name,
                            )
                            .is_some()
                        {
                            return Err(invalid(format!(
                                "The package already overrides {name} in its top folder. Move that override into an earlier part before adding these files."
                            )));
                        }
                    }
                    // Prove the new layered package still fits the loader's limits.
                    merge.in_part.clear();
                    merge.directory(incoming.staged.path(), Path::new(""), 0)?;
                    (
                        incoming.staged,
                        Some(OsString::from(name)),
                        merge.in_part.len(),
                    )
                } else {
                    let staged = staging_directory(STAGING).tempdir_in(mods)?;
                    let mut originals = Vec::new();
                    snapshot(&target, staged.path(), 0, stop, &mut originals)?;
                    if crate::util::case_insensitive_path::find(staged.path(), "mod.ini").is_some()
                    {
                        preserve_manifest(incoming.staged.path())?;
                    }
                    let files = overlay(incoming.staged.path(), staged.path(), stop)?;
                    fs::set_permissions(staged.path(), fs::metadata(&target)?.permissions())?;
                    // Editors commonly save by replacing a file. Check the containing
                    // directories on the worker before handing the candidate to the UI.
                    for (path, modified) in originals {
                        check_stop(stop)?;
                        check_original(&path, modified)?;
                    }
                    (staged, None, files)
                };
                check_stop(stop)?;
                Ok(PreparedModAppend {
                    staged,
                    target,
                    package_layer,
                    root_modified,
                    files,
                    _lock: lock,
                })
            }

            fn stage(
                self,
                mods_dir: &Path,
                stop: &AtomicBool,
                standalone: bool,
            ) -> io::Result<PreparedModImport> {
                let stop = Some(stop);
                check_stop(stop)?;
                fs::create_dir_all(mods_dir)?;
                let mods_dir = fs::canonicalize(mods_dir)?;
                for part in &self.parts {
                    check_stop(stop)?;
                    if matches!(part.kind, Kind::Directory)
                        && mods_dir.starts_with(fs::canonicalize(&part.path)?)
                    {
                        return Err(invalid(
                            "choose the mod's folder outside the Mods folder itself",
                        ));
                    }
                }
                // Stage next to the install so publishing is a single rename.
                let staged = staging_directory(STAGING).tempdir_in(mods_dir)?;
                Merge::new(staged.path(), stop).apply(&self.parts)?;
                if standalone && !is_game_root(staged.path())? {
                    return Err(invalid(
                        "No game files found at the top level. Choose the folder that contains the mod's game files",
                    ));
                }
                check_stop(stop)?;
                Ok(PreparedModImport {
                    staged,
                    name: self.name().to_owned(),
                    download: None,
                })
            }
        }

        /// Offer a release mod once, without selecting it. Unlike Add Mod,
        /// never create a numbered copy. Record an existing folder too so
        /// the next startup respects a player's deletion or rename.
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        pub fn install_bundled_mod(mods: &Path, archive: &Path) -> io::Result<()> {
            let plan = ModImport::plan(&[archive.to_owned()])?;
            let folder = plan.name().to_owned();
            let receipt = mods.join(format!(".{folder}.installed"));
            if receipt.try_exists()? {
                return Ok(());
            }
            fs::create_dir_all(mods)?;
            let _lock = install_lock(mods)?;
            if receipt.try_exists()? {
                return Ok(());
            }
            if crate::util::case_insensitive_path::find(mods, &folder).is_none() {
                let incoming = plan.prepare(mods, &AtomicBool::new(false))?;
                publish_directory(&incoming.staged, &mods.join(folder))?;
                let _ = incoming.staged.keep();
            }
            crate::util::file_system::write_new(receipt, b"")
        }

        impl PreparedModImport {
            fn mods_dir(&self) -> io::Result<&Path> {
                self.staged
                    .path()
                    .parent()
                    .ok_or_else(|| invalid("missing Mods folder"))
            }

            /// The mod comes from this download, which an install that fails
            /// keeps for another try.
            pub fn from_download(mut self, archive: PathBuf) -> Self {
                self.download = Some(archive);
                self
            }

            pub fn install(self) -> io::Result<String> {
                let mods_dir = self.mods_dir()?;
                let _lock = install_lock(mods_dir)?;
                for number in 1..=999 {
                    let folder = if number == 1 {
                        self.name.clone()
                    } else {
                        format!("{} {number}", self.name)
                    };
                    if crate::util::case_insensitive_path::find(mods_dir, &folder).is_some() {
                        continue;
                    }
                    // Another program may have claimed the name since our lookup.
                    match move_into_place(&self.staged, &mods_dir.join(&folder)) {
                        Ok(()) => {
                            let _ = self.staged.keep();
                            if let Some(archive) = self.download {
                                // One that stays goes with the next download.
                                let _ = fs::remove_file(archive);
                            }
                            return Ok(folder);
                        }
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                        Err(error) => return Err(error),
                    }
                }
                Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "every mod folder name is taken",
                ))
            }
        }

        /// Publish a complete folder under a new name while holding the import lock.
        fn publish_directory(staged: &TempDir, to: &Path) -> io::Result<()> {
            let result = rename_new(staged.path(), to);
            #[cfg(target_os = "linux")]
            let result = result.or_else(|error| reserve_and_rename(staged, to, error));
            result
        }

        #[cfg(any(target_os = "linux", all(test, tests_util, unix)))]
        fn reserve_and_rename(staged: &TempDir, to: &Path, error: io::Error) -> io::Result<()> {
            use std::os::unix::fs::DirBuilderExt;

            // eCryptfs rejects RENAME_NOREPLACE with EINVAL. Only retry errors
            // indicating the flag or syscall may be unsupported.
            if !matches!(
                error.raw_os_error(),
                Some(libc::EINVAL | libc::EOPNOTSUPP | libc::ENOSYS)
            ) {
                return Err(error);
            }

            // mkdir refuses any existing name, even an empty folder. A plain
            // rename can replace our empty reservation with the whole tree,
            // but cannot overwrite a file, link or nonempty directory.
            fs::DirBuilder::new().mode(0o700).create(to)?;
            fs::rename(staged.path(), to).inspect_err(|_| {
                // Never remove files someone placed in the reservation.
                let _ = fs::remove_dir(to);
            })
        }

        /// Windows moves no folder while a program has one of its files open,
        /// as a virus scanner does with new files for a moment. The game's
        /// window waits too, so a second at most.
        fn move_into_place(staged: &TempDir, to: &Path) -> io::Result<()> {
            const ACCESS_DENIED: i32 = 5;
            const SHARING_VIOLATION: i32 = 32;
            const WAITS: u32 = 10;
            let in_use = |error: &io::Error| {
                let code = error.raw_os_error();
                cfg!(windows) && matches!(code, Some(ACCESS_DENIED | SHARING_VIOLATION))
            };
            for _ in 0..WAITS {
                match publish_directory(staged, to) {
                    Err(error) if in_use(&error) => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    done => return done,
                }
            }
            publish_directory(staged, to)
        }

        /// Delete what an install or a deletion left in `mods_dir` when the
        /// game was closed during it. What changed within `age` stays: another copy of the game
        /// may be at work on it.
        pub fn discard_abandoned(mods_dir: &Path, age: Duration) {
            let now = SystemTime::now();
            let is_old = |path: &Path| {
                let changed = fs::symlink_metadata(path).and_then(|facts| facts.modified());
                changed
                    .is_ok_and(|changed| now.duration_since(changed).is_ok_and(|past| past >= age))
            };
            let listing = crate::util::case_insensitive_path::native_listing(mods_dir);
            for path in listing.unwrap_or_default() {
                let name = path.file_name().and_then(|name| name.to_str());
                let left = |name: &str| name.starts_with(STAGING) || name.starts_with(DELETED);
                if name.is_some_and(left) && is_old(&path) {
                    let _ = fs::remove_dir_all(path);
                }
            }
        }

        fn install_lock(mods_dir: &Path) -> io::Result<File> {
            let lock = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(mods_dir.join(".vera20k-import.lock"))?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "another copy of VERA20K is adding a mod; try again",
                    ));
                }
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
            Ok(lock)
        }

        fn plain_directory(path: &Path) -> io::Result<()> {
            let metadata = fs::symlink_metadata(path)?;
            if is_link(&metadata) || !metadata.is_dir() {
                return Err(invalid(format!(
                    "{} is not a plain mod directory",
                    path.display()
                )));
            }
            Ok(())
        }

        fn preserve_manifest(incoming: &Path) -> io::Result<()> {
            if let Some(path) = crate::util::case_insensitive_path::find(incoming, "mod.ini") {
                // A directory masquerading as the manifest is a conflict.
                fs::remove_file(path)?;
            }
            Ok(())
        }

        /// Snapshot installed files without writing through hard links. Unrelated
        /// files, including the Android shortcut id and the player's hidden files,
        /// stay in the replacement. Filesystems without hard links use copies.
        fn snapshot(
            from: &Path,
            into: &Path,
            depth: usize,
            stop: Option<&AtomicBool>,
            originals: &mut Vec<(PathBuf, std::time::SystemTime)>,
        ) -> io::Result<()> {
            originals.push((from.to_owned(), fs::symlink_metadata(from)?.modified()?));
            if depth >= MAX_DEPTH {
                return Err(invalid(
                    "installed mod exceeds the supported directory depth",
                ));
            }
            for entry in fs::read_dir(from)? {
                check_stop(stop)?;
                let entry = entry?;
                let source = entry.path();
                let target = into.join(entry.file_name());
                let metadata = fs::symlink_metadata(&source)?;
                if is_link(&metadata) || !(metadata.is_dir() || metadata.is_file()) {
                    return Err(invalid(format!(
                        "{} is a link or special file",
                        source.display()
                    )));
                }
                if metadata.is_dir() {
                    fs::create_dir(&target)?;
                    snapshot(&source, &target, depth + 1, stop, originals)?;
                    fs::set_permissions(&target, metadata.permissions())?;
                } else if fs::hard_link(&source, &target).is_err() {
                    // In-place edits follow a hard link, but not a copied file.
                    originals.push((source.clone(), metadata.modified()?));
                    fs::copy(&source, &target)?;
                }
            }
            Ok(())
        }

        /// Install one staged part into a private snapshot, preserving the first
        /// spelling in byte order used by case_insensitive_path::find.
        fn overlay(from: &Path, into: &Path, stop: Option<&AtomicBool>) -> io::Result<usize> {
            let mut names = HashMap::<OsString, OsString>::new();
            for entry in fs::read_dir(into)? {
                let name = entry?.file_name();
                let slot = names
                    .entry(name.to_ascii_lowercase())
                    .or_insert_with(|| name.clone());
                if name < *slot {
                    *slot = name;
                }
            }
            let mut files = 0;
            for entry in fs::read_dir(from)? {
                check_stop(stop)?;
                let entry = entry?;
                let name = entry.file_name();
                let existing = names.get(&name.to_ascii_lowercase());
                let destination = into.join(existing.unwrap_or(&name));
                if entry.file_type()?.is_dir() {
                    if existing.is_none() {
                        fs::create_dir(&destination)?;
                    }
                    files += overlay(&entry.path(), &destination, stop)?;
                } else {
                    if existing.is_some() {
                        fs::remove_file(&destination)?;
                    }
                    rename_new(&entry.path(), &destination)?;
                    files += 1;
                }
            }
            Ok(files)
        }

        fn check_original(path: &Path, modified: std::time::SystemTime) -> io::Result<()> {
            let current = fs::symlink_metadata(path)?;
            if is_link(&current) || current.modified()? != modified {
                return Err(invalid(format!(
                    "{} changed while adding files; try again",
                    path.display()
                )));
            }
            Ok(())
        }

        impl PreparedModAppend {
            pub fn publish(self) -> io::Result<usize> {
                plain_directory(&self.target)?;
                check_original(&self.target, self.root_modified)?;
                if self.files == 0 {
                    return Ok(0);
                }
                if let Some(name) = &self.package_layer {
                    publish_directory(&self.staged, &self.target.join(name))?;
                } else {
                    replace_directory(&self.staged, &self.target)?;
                }
                Ok(self.files)
            }
        }

        #[cfg(unix)]
        fn replace_directory(staged: &TempDir, target: &Path) -> io::Result<()> {
            use std::ffi::CString;
            use std::os::unix::ffi::OsStrExt;
            let from = CString::new(staged.path().as_os_str().as_bytes())?;
            let to = CString::new(target.as_os_str().as_bytes())?;
            // Exchange the live and prepared directories in one filesystem operation.
            // SAFETY: both arguments are NUL-terminated and live for the call.
            #[cfg(target_os = "macos")]
            let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
            // SAFETY: both paths are valid C strings and both dirfds refer to cwd.
            #[cfg(any(target_os = "linux", target_os = "android"))]
            let result = unsafe {
                libc::syscall(
                    libc::SYS_renameat2,
                    libc::AT_FDCWD,
                    from.as_ptr(),
                    libc::AT_FDCWD,
                    to.as_ptr(),
                    libc::RENAME_EXCHANGE,
                )
            };
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }

        #[cfg(windows)]
        fn replace_directory(staged: &TempDir, target: &Path) -> io::Result<()> {
            let mods = target
                .parent()
                .ok_or_else(|| invalid("missing Mods folder"))?;
            let backup = staging_directory(".vera20k-backup-").tempdir_in(mods)?;
            let saved = backup.path().join("original");
            rename_new(target, &saved)?;
            if let Err(error) = rename_new(staged.path(), target) {
                if let Err(restore) = rename_new(&saved, target) {
                    let kept = backup.keep();
                    return Err(io::Error::other(format!(
                        "Install failed: {error}. Restore {} from {}: {restore}",
                        target.display(),
                        kept.join("original").display()
                    )));
                }
                return Err(error);
            }
            Ok(())
        }

        #[cfg(unix)]
        fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
            use std::ffi::CString;
            use std::os::unix::ffi::OsStrExt;

            let from = CString::new(from.as_os_str().as_bytes())?;
            let to = CString::new(to.as_os_str().as_bytes())?;
            // SAFETY: both arguments are NUL-terminated and live for the call.
            #[cfg(target_os = "macos")]
            let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
            // SAFETY: both arguments are NUL-terminated and live for the call.
            #[cfg(target_os = "linux")]
            let result = unsafe {
                libc::renameat2(
                    libc::AT_FDCWD,
                    from.as_ptr(),
                    libc::AT_FDCWD,
                    to.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            };
            // Android: bionic has no exclusive rename. The folder sits in the
            // app's private storage, which no other program writes, and the
            // name was looked up under the import lock.
            // SAFETY: both arguments are NUL-terminated and live for the call.
            #[cfg(target_os = "android")]
            let result = unsafe { libc::rename(from.as_ptr(), to.as_ptr()) };
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }

        #[cfg(windows)]
        fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
            use std::os::windows::ffi::OsStrExt;

            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn MoveFileW(from: *const u16, to: *const u16) -> i32;
            }

            let from: Vec<_> = from.as_os_str().encode_wide().chain([0]).collect();
            let to: Vec<_> = to.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: both paths are NUL-terminated and live for the call.
            if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } != 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }

        #[cfg(all(test, tests_util, unix))]
        mod directory_tests {
            use super::*;

            #[test]
            fn unsupported_exclusive_rename_moves_the_whole_staged_mod() {
                for code in [libc::EINVAL, libc::EOPNOTSUPP, libc::ENOSYS] {
                    let mods = tempfile::tempdir().unwrap();
                    let target = mods.path().join("Example");
                    let staged = staging_directory(STAGING).tempdir_in(mods.path()).unwrap();
                    fs::create_dir(staged.path().join("maps")).unwrap();
                    fs::write(staged.path().join("maps/first.map"), b"map").unwrap();
                    reserve_and_rename(&staged, &target, io::Error::from_raw_os_error(code))
                        .unwrap();
                    assert!(!staged.path().exists());
                    assert_eq!(fs::read(target.join("maps/first.map")).unwrap(), b"map");
                }
            }

            #[test]
            fn reservation_preserves_even_empty_folders_and_dangling_links() {
                let mods = tempfile::tempdir().unwrap();
                let staged = staging_directory(STAGING).tempdir_in(mods.path()).unwrap();
                fs::write(staged.path().join("rules.ini"), b"new").unwrap();
                let empty = mods.path().join("Empty");
                let installed = mods.path().join("Installed");
                let link = mods.path().join("Link");
                let file = mods.path().join("File");
                fs::create_dir(&empty).unwrap();
                fs::create_dir(&installed).unwrap();
                fs::write(installed.join("rules.ini"), b"mine").unwrap();
                std::os::unix::fs::symlink("missing", &link).unwrap();
                fs::write(&file, b"keep").unwrap();
                for target in [&empty, &installed, &link, &file] {
                    let error = io::Error::from_raw_os_error(libc::EINVAL);
                    let refusal = reserve_and_rename(&staged, target, error).unwrap_err();
                    assert_eq!(refusal.kind(), io::ErrorKind::AlreadyExists);
                }
                assert_eq!(fs::read_dir(empty).unwrap().count(), 0);
                assert_eq!(fs::read(installed.join("rules.ini")).unwrap(), b"mine");
                assert_eq!(fs::read_link(link).unwrap(), Path::new("missing"));
                assert_eq!(fs::read(file).unwrap(), b"keep");
                assert_eq!(fs::read(staged.path().join("rules.ini")).unwrap(), b"new");
            }

            #[test]
            fn ordinary_errors_do_not_fall_back_and_failed_moves_drop_the_reservation() {
                let mods = tempfile::tempdir().unwrap();
                let staged = staging_directory(STAGING).tempdir_in(mods.path()).unwrap();
                let target = mods.path().join("Example");
                for code in [libc::EACCES, libc::EEXIST, libc::EIO] {
                    let error = io::Error::from_raw_os_error(code);
                    let refusal = reserve_and_rename(&staged, &target, error).unwrap_err();
                    assert_eq!(refusal.raw_os_error(), Some(code));
                    assert!(!target.exists());
                }

                // A directory cannot be moved inside itself, even on plain rename.
                let nested = staged.path().join("child");
                let error = io::Error::from_raw_os_error(libc::EINVAL);
                assert!(reserve_and_rename(&staged, &nested, error).is_err());
                assert!(!nested.exists());
                assert!(staged.path().is_dir());
            }
        }
    }
}

#[cfg(all(
    test,
    tests_util,
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::io::Write;

    fn write_files(root: &Path, entries: &[(&str, &[u8])]) {
        for (name, bytes) in entries {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])], method: zip::CompressionMethod) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default().compression_method(method);
        for (name, bytes) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn bundled_mod_installs_once_and_respects_player_deletion() {
        let temp = tempfile::tempdir().unwrap();
        let mods = temp.path().join("Mods");
        let package = temp.path().join("Example.zip");
        let file = mods.join("Example/mod.ini");
        write_zip(
            &package,
            &[("mod.ini", b"original")],
            zip::CompressionMethod::Deflated,
        );
        install_bundled_mod(&mods, &package).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"original");
        fs::write(&file, b"custom").unwrap();
        install_bundled_mod(&mods, &package).unwrap();
        assert_eq!(fs::read(file).unwrap(), b"custom");
        fs::remove_dir_all(mods.join("Example")).unwrap();
        install_bundled_mod(&mods, &package).unwrap();
        assert!(!mods.join("Example").exists());
        assert!(!mods.join("Example 2").exists());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn bundled_mod_leaves_existing_folders_alone_in_any_case() {
        let temp = tempfile::tempdir().unwrap();
        let mods = temp.path().join("Mods");
        let package = temp.path().join("Example.zip");
        write_zip(
            &package,
            &[("mod.ini", b"bundled")],
            zip::CompressionMethod::Stored,
        );
        write_files(&mods.join("eXample"), &[("mod.ini", b"personal")]);
        install_bundled_mod(&mods, &package).unwrap();
        assert_eq!(fs::read(mods.join("eXample/mod.ini")).unwrap(), b"personal");
        assert!(!mods.join("Example 2").exists());
        fs::remove_dir_all(mods.join("eXample")).unwrap();
        install_bundled_mod(&mods, &package).unwrap();
        assert!(!mods.join("Example").exists());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn broken_bundled_mod_can_be_retried_without_partial_files() {
        let temp = tempfile::tempdir().unwrap();
        let mods = temp.path().join("Mods");
        let package = temp.path().join("Example.zip");
        write_zip(
            &package,
            &[("mod.ini", b"first"), ("../bad", b"bad")],
            zip::CompressionMethod::Stored,
        );
        assert!(install_bundled_mod(&mods, &package).is_err());
        assert!(!mods.join("Example").exists());
        assert!(!mods.join(".Example.installed").exists());
        write_zip(
            &package,
            &[("mod.ini", b"good")],
            zip::CompressionMethod::Stored,
        );
        install_bundled_mod(&mods, &package).unwrap();
        assert_eq!(fs::read(mods.join("Example/mod.ini")).unwrap(), b"good");
    }

    /// A mod of wide menu pictures alone is one expanded mod, not parts to
    /// assemble, even beside another folder of its own.
    #[test]
    fn a_mod_of_wide_pictures_alone_is_read_where_it_is() {
        let root = tempfile::tempdir().unwrap();
        write_files(
            root.path(),
            &[
                ("mod.ini", b"[Mod]\nName=Wide"),
                ("Widescreen/MenuBackground.png", b"picture"),
                ("Extras/notes.png", b"picture"),
            ],
        );
        let folder = ModFolder::open(root.path(), None).unwrap();
        assert!(!folder.is_prepared());
        assert_eq!(folder.path(), root.path());
    }

    /// Add Mod takes a download of wide menu pictures alone.
    #[cfg(any(
        windows,
        target_os = "linux",
        target_os = "macos",
        target_os = "android"
    ))]
    #[test]
    fn add_mod_imports_wide_pictures_alone() {
        let root = tempfile::tempdir().unwrap();
        let (mods, download) = (root.path().join("Mods"), root.path().join("Wide.zip"));
        let picture = ("widescreen/MenuBackground.png", b"picture".as_slice());
        write_zip(&download, &[picture], zip::CompressionMethod::Stored);
        let plan = ModImport::plan(&[download]).unwrap();
        let import = plan.prepare(&mods, &AtomicBool::new(false)).unwrap();
        let folder = ModFolder::open(&mods.join(import.install().unwrap()), None).unwrap();
        assert!(!folder.is_prepared());
        assert_eq!(fs::read(folder.join(picture.0)).unwrap(), picture.1);
    }

    #[test]
    fn packaged_mod_keeps_top_level_mod_strings_files() {
        let root = tempfile::tempdir().unwrap();
        write_zip(
            &root.path().join("base.zip"),
            &[("rulesmd.ini", b"[General]\n")],
            zip::CompressionMethod::Stored,
        );
        write_files(
            root.path(),
            &[
                ("mod.ini", b"[Mod]\nName=Packaged"),
                ("veraprofile.json", b"{\"version\":1}\n"),
                ("strings.ini", b"[Strings]\nGUI:Ok=Fine\n"),
                ("strings.th.ini", b"[Strings]\nGUI:Ok=OK\n"),
            ],
        );
        let folder = ModFolder::open(root.path(), None).unwrap();
        assert!(folder.is_prepared());
        assert_eq!(fs::read(folder.join("rulesmd.ini")).unwrap(), b"[General]\n");
        assert_eq!(
            fs::read(folder.join("veraprofile.json")).unwrap(),
            b"{\"version\":1}\n"
        );
        assert_eq!(
            fs::read(folder.join("strings.ini")).unwrap(),
            b"[Strings]\nGUI:Ok=Fine\n"
        );
        assert_eq!(
            fs::read(folder.join("strings.th.ini")).unwrap(),
            b"[Strings]\nGUI:Ok=OK\n"
        );
    }

    #[test]
    fn unsafe_archive_path_refuses_the_whole_package() {
        let package = tempfile::tempdir().unwrap();
        write_zip(
            &package.path().join("base.zip"),
            &[("rules.ini", b"valid"), ("../outside.ini", b"outside")],
            zip::CompressionMethod::Stored,
        );
        let error = ModFolder::open(package.path(), None).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("unsafe mod package path"));
        assert_eq!(fs::read_dir(package.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_stack_links_its_mods_beside_them_and_goes_with_its_game() {
        let mods = tempfile::tempdir().unwrap();
        write_files(&mods.path().join("Snow"), &[("snow.mix", b"snow")]);
        fs::create_dir(mods.path().join("Pack")).unwrap();
        write_zip(
            &mods.path().join("Pack/part.zip"),
            &[("rules.ini", b"rules")],
            zip::CompressionMethod::Stored,
        );
        let stack = StackFolder::create(mods.path()).unwrap();
        let folder = stack.root().parent().unwrap().to_owned();
        assert_eq!(folder.parent(), Some(mods.path()));
        let packed = stack.open_mod(&mods.path().join("Pack")).unwrap();
        assert_eq!(packed.parent(), Some(&*folder));
        for (source, name) in [
            (mods.path().join("Snow/snow.mix"), "snow.mix"),
            (packed.join("rules.ini"), "rules.ini"),
        ] {
            ModFolder::link_or_copy_file(&source, &stack.root().join(name)).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let links = fs::metadata(stack.root().join("snow.mix")).unwrap().nlink();
            assert_eq!(links, 2);
        }
        drop(packed);
        let active = ModFolder::from_stack(stack);
        assert!(active.is_prepared());
        assert_eq!(fs::read(active.join("rules.ini")).unwrap(), b"rules");

        // Another start leaves a running game's stack alone, and one that is
        // being made.
        native::stack::discard_closed(mods.path(), std::time::Duration::ZERO);
        assert!(active.join("snow.mix").is_file());
        let crashed = mods.path().join(".vera20k-stack-crashed");
        write_files(&crashed, &[("lock", b""), ("mod/snow.mix", b"copy")]);
        StackFolder::discard_closed(mods.path());
        assert!(crashed.is_dir());
        native::stack::discard_closed(mods.path(), std::time::Duration::ZERO);
        assert!(!crashed.exists());

        drop(active);
        assert!(!folder.exists());
        assert_eq!(fs::read(mods.path().join("Snow/snow.mix")).unwrap(), b"snow");
        // Without a Mods folder to write to, the system's temporary one.
        let elsewhere = StackFolder::create(&mods.path().join("none")).unwrap();
        assert!(elsewhere.root().is_dir());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn what_a_closed_game_left_of_an_install_goes_once_it_is_old() {
        use std::time::Duration;

        let downloads = tempfile::tempdir().unwrap();
        let mods = tempfile::tempdir().unwrap();
        let package = downloads.path().join("Snow Rhino.zip");
        write_zip(
            &package,
            &[("rules.ini", b"rules")],
            zip::CompressionMethod::Stored,
        );
        let prepared = ModImport::plan(&[package])
            .unwrap()
            .prepare(mods.path(), &AtomicBool::new(false))
            .unwrap();
        // Closing the game runs no cleanup.
        std::mem::forget(prepared);
        write_files(&mods.path().join("Snow Rhino"), &[("rules.ini", b"mine")]);
        fs::write(mods.path().join(".vera20k-import.lock"), b"").unwrap();
        let deleted = mods.path().join(format!("{DELETED}Old"));
        write_files(&deleted, &[("rules.ini", b"gone")]);
        let in_mods = || fs::read_dir(mods.path()).unwrap().count();
        assert_eq!(in_mods(), 4);
        discard_abandoned(mods.path(), Duration::from_secs(3600));
        assert_eq!(in_mods(), 4);
        discard_abandoned(mods.path(), Duration::ZERO);
        assert_eq!(in_mods(), 2);
        assert!(mods.path().join("Snow Rhino/rules.ini").is_file());
        assert!(mods.path().join(".vera20k-import.lock").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn an_install_waits_for_a_program_that_still_reads_the_new_files() {
        use std::time::Duration;

        let downloads = tempfile::tempdir().unwrap();
        let package = downloads.path().join("Snow Rhino.zip");
        write_zip(
            &package,
            &[("rules.ini", b"rules")],
            zip::CompressionMethod::Stored,
        );
        for lets_go in [true, false] {
            let mods = tempfile::tempdir().unwrap();
            let prepared = ModImport::plan(std::slice::from_ref(&package))
                .unwrap()
                .prepare(mods.path(), &AtomicBool::new(false))
                .unwrap();
            let new_file = fs::read_dir(mods.path())
                .unwrap()
                .map(|entry| entry.unwrap().path().join("rules.ini"))
                .find(|path| path.is_file())
                .unwrap();
            let reading = File::open(new_file).unwrap();
            let installed = std::thread::scope(|scope| {
                let kept = if lets_go {
                    scope.spawn(move || {
                        std::thread::sleep(Duration::from_millis(300));
                        drop(reading);
                    });
                    None
                } else {
                    Some(reading)
                };
                let installed = prepared.install();
                drop(kept);
                installed
            });
            assert_eq!(installed.is_ok(), lets_go, "{installed:?}");
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn add_mod_applies_the_preview_order_for_zips_and_extracted_folders() {
        let downloads = tempfile::tempdir().unwrap();
        let mods = tempfile::tempdir().unwrap();
        let base = [("Rules.INI", b"base".as_slice()), ("Art.INI", b"art")];
        let patch = [("rules.ini", b"patched".as_slice())];
        for (part, files) in [("a Base", base.as_slice()), ("Z Patch", patch.as_slice())] {
            write_files(&downloads.path().join(part), files);
            write_zip(
                &downloads.path().join(format!("{part}.zip")),
                files,
                zip::CompressionMethod::Deflated,
            );
        }

        for (extension, installed) in [(".zip", "a Base"), ("", "a Base 2")] {
            let base_path = downloads.path().join(format!("a Base{extension}"));
            let patch_path = downloads.path().join(format!("Z Patch{extension}"));
            let plan = ModImport::plan(&[patch_path.clone(), base_path.clone()]).unwrap();
            assert_eq!(plan.parts().collect::<Vec<_>>(), [&base_path, &patch_path]);
            let folder = plan
                .prepare(mods.path(), &AtomicBool::new(false))
                .unwrap()
                .install()
                .unwrap();
            assert_eq!(folder, installed);
            let active = ModFolder::open(&mods.path().join(folder), None).unwrap();
            assert!(!active.is_prepared());
            assert_eq!(fs::read(active.join("Rules.INI")).unwrap(), b"patched");
            assert_eq!(fs::read(active.join("Art.INI")).unwrap(), b"art");
            assert!(base_path.exists() && patch_path.exists());
        }
        assert_eq!(
            fs::read(downloads.path().join("a Base/Rules.INI")).unwrap(),
            b"base"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
    #[test]
    fn append_refuses_a_link_in_the_installed_mod() {
        let root = tempfile::tempdir().unwrap();
        let mods = root.path().join("Mods");
        let target = mods.join("Selected");
        let outside = root.path().join("outside");
        let incoming = root.path().join("New");
        write_files(&target, &[("base.mix", b"base")]);
        write_files(&outside, &[("first.map", b"original")]);
        std::os::unix::fs::symlink(&outside, target.join("maps")).unwrap();
        write_files(&incoming, &[("maps/first.map", b"incoming")]);
        let result = ModImport::plan(&[incoming]).unwrap().prepare_append(
            &mods,
            "Selected",
            &AtomicBool::new(false),
        );
        assert!(result.is_err());
        assert_eq!(fs::read(outside.join("first.map")).unwrap(), b"original");
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn add_mod_discards_staged_files_when_a_later_part_cannot_be_read() {
        let downloads = tempfile::tempdir().unwrap();
        let mods = tempfile::tempdir().unwrap();
        let base = downloads.path().join("Base");
        let patch = downloads.path().join("Patch.zip");
        write_files(&base, &[("rules.ini", b"base")]);
        fs::write(&patch, b"not a zip").unwrap();

        let plan = ModImport::plan(&[base.clone(), patch]).unwrap();
        assert!(plan.prepare(mods.path(), &AtomicBool::new(false)).is_err());
        assert_eq!(fs::read_dir(mods.path()).unwrap().count(), 0);
        assert_eq!(fs::read(base.join("rules.ini")).unwrap(), b"base");
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn cancelling_add_mod_discards_a_finished_import_before_it_is_published() {
        let downloads = tempfile::tempdir().unwrap();
        let mods = tempfile::tempdir().unwrap();
        let source = downloads.path().join("Example");
        write_files(&source, &[("rules.ini", b"new")]);
        write_files(&mods.path().join("Example"), &[("rules.ini", b"installed")]);
        let plan = ModImport::plan(&[source]).unwrap();
        let staged = plan.prepare(mods.path(), &AtomicBool::new(false)).unwrap();
        drop(staged);
        assert_eq!(fs::read_dir(mods.path()).unwrap().count(), 1);
        assert_eq!(
            fs::read(mods.path().join("Example/rules.ini")).unwrap(),
            b"installed"
        );
    }
}
