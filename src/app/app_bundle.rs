//! Starting VERA20k from its macOS app bundle or its Linux AppImage.
//!
//! Finder starts an app in `/`, and the bundle can be read-only: a mounted disk
//! image, or a downloaded copy that macOS runs from a randomized location (App
//! Translocation). An AppImage runs from a read-only mount, started from
//! wherever the player opened it. A launch from either therefore works in the
//! app's data folder, `~/Library/Application Support/VERA20k` on macOS and
//! `~/.local/share/VERA20k` on Linux, the way the Windows shortcuts start the
//! game in its install folder: config.toml, VERA.INI, logs, saves and replays
//! all live there.
//!
//! Until config.toml names a Yuri's Revenge folder, each launch sets one up
//! ([`ensure_game_folder`]). A game the player copied into the data folder's
//! own game folder ([`own_game_folder`]) is used at once. Otherwise it looks
//! where players keep the game, and offers the folder it finds in one
//! question; only when there is none, or the player wants another, does a
//! folder chooser open. Where nothing can ask, the startup error screen asks
//! the player to copy the game into the own game folder and start again.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The own game folder's name in the data folder; Android's unconfigured
/// game folder has the same name (`util::config::android_unconfigured_asset_root`).
const OWN_GAME_FOLDER: &str = "ra2";

/// When this process runs from the macOS app bundle or the Linux AppImage,
/// make the app's data folder the working directory and return true. Call it
/// before anything opens a file relative to the working directory, the log
/// first.
pub fn enter_data_folder() -> bool {
    let Some(folder) = data_folder() else {
        return false;
    };
    match std::fs::create_dir_all(&folder).and_then(|()| std::env::set_current_dir(&folder)) {
        Ok(()) => true,
        Err(error) => {
            // The logger does not exist yet.
            eprintln!("Cannot use the data folder {}: {error}", folder.display());
            false
        }
    }
}

/// The game folder of the app bundle's and the AppImage's own, `ra2` in the
/// data folder: a game copied there needs no question, and the startup error
/// screen asks the player to copy the game there when nothing could ask for
/// its folder. Only for a launch that entered the data folder
/// ([`enter_data_folder`]); None where this process runs from neither.
pub(crate) fn own_game_folder() -> Option<PathBuf> {
    data_folder().map(|folder| folder.join(OWN_GAME_FOLDER))
}

/// The app's data folder, when this process runs from the app bundle or the
/// AppImage.
fn data_folder() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    if cfg!(target_os = "macos") {
        in_app_bundle(&executable)
            .then(|| crate::util::config::default_settings_dir().ok())
            .flatten()
    } else if cfg!(target_os = "linux") {
        let app_dir = PathBuf::from(std::env::var_os("APPDIR")?);
        in_app_image(&executable, &app_dir)
            .then(|| crate::util::config::default_settings_dir().ok())
            .flatten()
    } else {
        None
    }
}

/// The app bundle (macOS) or AppImage file (Linux) this process runs from:
/// what the updater replaces with a newer release.
pub(crate) fn package_path() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    if cfg!(target_os = "macos") {
        in_app_bundle(&executable)
            .then(|| executable.ancestors().nth(3).map(Path::to_path_buf))
            .flatten()
    } else if cfg!(target_os = "linux") {
        let app_dir = PathBuf::from(std::env::var_os("APPDIR")?);
        let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
        (in_app_image(&executable, &app_dir) && image.is_absolute()).then_some(image)
    } else {
        None
    }
}

/// What starts the AppImage `image` again from a process it is running: the
/// new image's runtime names its own mount, and inherited values would point
/// at this process's. For the updater and the Mods page's restart.
pub(crate) fn app_image_start(image: &Path) -> std::process::Command {
    let mut start = std::process::Command::new(image);
    for variable in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        start.env_remove(variable);
    }
    start
}

/// Whether `executable` is inside `<name>.app/Contents/MacOS/<executable>`.
fn in_app_bundle(executable: &Path) -> bool {
    let mut folders = executable.ancestors().skip(1);
    let (Some(macos), Some(contents), Some(bundle)) =
        (folders.next(), folders.next(), folders.next())
    else {
        return false;
    };
    macos.file_name() == Some(OsStr::new("MacOS"))
        && contents.file_name() == Some(OsStr::new("Contents"))
        && bundle.extension() == Some(OsStr::new("app"))
}

/// Whether `executable` runs from the mounted AppImage at `app_dir`, which the
/// AppImage runtime names in APPDIR. A program started from another AppImage,
/// such as a terminal, inherits that one's APPDIR without being inside it.
fn in_app_image(executable: &Path, app_dir: &Path) -> bool {
    app_dir.is_absolute() && executable.starts_with(app_dir)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use first_launch::ensure_game_folder;

/// Only the macOS app bundle and the Linux AppImage set up a game folder.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn ensure_game_folder() -> bool {
    true
}

/// The app bundle's and the AppImage's game folder setup. Its questions run in
/// the event loop's first `resumed`, before any window exists: macOS brings
/// forward only the app it launched, once that app is running. A chooser shown
/// earlier by a helper process (`osascript`) stayed hidden behind the app the
/// player was using.
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod first_launch {
    #[cfg(any(target_os = "macos", test))]
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    use anyhow::{Context, Result};
    #[cfg(target_os = "macos")]
    use objc2::MainThreadMarker;

    use crate::assets::asset_manager::holds_master_archives;
    use crate::util::config::{GameConfig, set_paths_key};

    /// A first launch starts config.toml from this, so the file documents
    /// every setting.
    const CONFIG_TEMPLATE: &str = include_str!("../../config.toml.example");
    /// How deep below a Wine prefix's `drive_c` the search looks. Yuri's
    /// Revenge sits five folders down in The First Decade and Steam installs.
    const SEARCH_DEPTH: usize = 6;
    /// Where Steam installs Red Alert 2 and Yuri's Revenge, app 2229850, in a
    /// library: `steamapps/common/` and the app's installdir.
    #[cfg(any(target_os = "linux", test))]
    const STEAM_GAME: &str = "steamapps/common/Command & Conquer Red Alert II";
    /// The most folders the search reads in one prefix, so a large Steam
    /// library cannot stall a first launch.
    const SEARCH_LIMIT: usize = 20_000;
    /// Windows' own folders at the top of a prefix, which never hold the game.
    /// `users` also links to the player's Mac folders.
    const WINDOWS_FOLDERS: [&str; 3] = ["windows", "users", "programdata"];
    /// How deep the search for a copy made by hand looks below the home
    /// folder (~/Documents/Games/YR) and below the folders removable drives
    /// are mounted in, which hold them by user and drive name: three folders
    /// below a drive's own (/media/<user>/<drive>/Games/C&C/YR).
    #[cfg(any(target_os = "linux", test))]
    const HOME_DEPTH: usize = 3;
    #[cfg(any(target_os = "linux", test))]
    const DRIVE_DEPTH: usize = 5;
    /// The most folders that search reads in one place, and the longest it
    /// reads there, so a large home folder or a slow drive cannot stall a
    /// launch: the window opens only after the search.
    #[cfg(any(target_os = "linux", test))]
    const COPY_SEARCH_LIMIT: usize = 5_000;
    #[cfg(any(target_os = "linux", test))]
    const COPY_SEARCH_TIME: std::time::Duration = std::time::Duration::from_secs(2);
    /// Where Linux desktops mount removable drives.
    #[cfg(target_os = "linux")]
    const DRIVE_FOLDERS: [&str; 2] = ["/media", "/run/media"];

    /// What the player said to a game folder the search found.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Offer {
        Use,
        ChooseAnother,
        Quit,
    }

    /// The questions a first launch asks the player.
    pub(super) trait Player {
        /// Offer a folder the search found.
        fn offer(&mut self, folder: &Path) -> Result<Offer>;
        /// Let the player choose a folder, starting in `start`; `retry` after
        /// one without the masters. None means the player cancelled.
        fn choose(&mut self, start: Option<&Path>, retry: bool) -> Result<Option<PathBuf>>;
        /// Whether [`Player::choose`] can show a folder chooser at all.
        fn can_choose(&self) -> bool;
    }

    /// Make sure config.toml in the data folder names a Yuri's Revenge
    /// folder, asking until it does. Returns false when the player quits.
    /// Call it on the main thread from the event loop.
    pub fn ensure_game_folder() -> bool {
        let asked = (|| -> Result<bool> {
            let data_folder = std::env::current_dir()?;
            let executable = std::env::current_exe()?;
            let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
            let mut dialogs = SystemDialogs::new()?;
            #[cfg(target_os = "macos")]
            let find = || find_mac_game_folders(&home, Path::new("/Applications"));
            #[cfg(target_os = "linux")]
            let find = || {
                let image = super::package_path();
                let drives = DRIVE_FOLDERS.map(Path::new);
                linux_game_folders(&home, image.as_deref().and_then(Path::parent), &drives)
            };
            ensure_game_folder_with(&data_folder, &executable, find, &mut dialogs)
        })();
        asked.unwrap_or_else(|error| {
            // The startup error screen still says which game files are missing.
            log::warn!("Could not set up the game folder: {error:#}");
            true
        })
    }

    pub(super) fn ensure_game_folder_with(
        data_folder: &Path,
        executable: &Path,
        find: impl FnOnce() -> Vec<PathBuf>,
        player: &mut impl Player,
    ) -> Result<bool> {
        // A config.toml that does not load is left to the startup error
        // screen, which names its problem.
        let config = match GameConfig::load_from(data_folder, executable) {
            Ok(config) if !holds_master_archives(&config.paths.ra2_dir) => config,
            _ => return Ok(true),
        };
        // The player copied the game into the own game folder, as the
        // startup error screen asks: nothing to ask.
        let own = data_folder.join(super::OWN_GAME_FOLDER);
        if let Some(copy) = own_game_copy(&own) {
            write_game_folder(data_folder, &copy)?;
            return Ok(true);
        }
        // Unasked, a folder found replaces only the own game folder or no
        // folder: one the player named may be on a drive that is away, and a
        // copy found elsewhere may hold a mod's files.
        if !player.can_choose() && names_another_folder(data_folder, &config.paths.ra2_dir, &own)? {
            prepare_own_game_folder(data_folder, &own)?;
            return Ok(true);
        }
        let found = find();
        log::info!("Yuri's Revenge folders found: {found:?}");
        let offered = match found.first() {
            Some(folder) => match player.offer(folder)? {
                Offer::Use => Some(folder.clone()),
                Offer::ChooseAnother => None,
                Offer::Quit => return Ok(false),
            },
            None => None,
        };
        let folder = match offered {
            Some(folder) => folder,
            // Nothing can ask: the startup error screen asks the player to
            // copy the game into the own game folder and start again.
            None if !player.can_choose() => {
                prepare_own_game_folder(data_folder, &own)?;
                return Ok(true);
            }
            None => {
                // Beside the found folder, where any other copies are.
                let start = found.first().and_then(|folder| folder.parent());
                let mut retry = false;
                loop {
                    let Some(folder) = player.choose(start, retry)? else {
                        return Ok(false);
                    };
                    if holds_master_archives(&folder) {
                        break folder;
                    }
                    log::info!("No ra2md.mix and ra2.mix in {}", folder.display());
                    retry = true;
                }
            }
        };

        write_game_folder(data_folder, &folder)?;
        Ok(true)
    }

    /// The game the player copied into the own game folder `own`: the folder
    /// itself, else the first of its subfolders holding the masters, for a
    /// game folder copied in whole.
    fn own_game_copy(own: &Path) -> Option<PathBuf> {
        if holds_master_archives(own) {
            return Some(own.to_path_buf());
        }
        subfolders(own)
            .filter(|folder| holds_master_archives(folder))
            .min()
    }

    /// Whether the data folder's config.toml names `ra2_dir`, a game folder
    /// outside the own game folder `own`: the player's choice.
    fn names_another_folder(data_folder: &Path, ra2_dir: &Path, own: &Path) -> Result<bool> {
        let path = data_folder.join("config.toml");
        match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error).with_context(|| format!("Failed to read {}", path.display())),
            Ok(_) => Ok(!ra2_dir.starts_with(own)),
        }
    }

    /// Name `folder` as the game folder in the data folder's config.toml,
    /// starting the file from the template when there is none.
    fn write_game_folder(data_folder: &Path, folder: &Path) -> Result<()> {
        let ra2_dir = folder
            .to_str()
            .context("The game folder's path is not valid UTF-8")?;
        let path = data_folder.join("config.toml");
        let config = match std::fs::read_to_string(&path) {
            Ok(config) => set_paths_key(&config, "ra2_dir", ra2_dir),
            // VERA.INI goes beside config.toml rather than into the game folder.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => set_paths_key(
                &set_paths_key(CONFIG_TEMPLATE, "ra2_dir", ra2_dir),
                "settings_dir",
                ".",
            ),
            Err(error) => {
                return Err(error).with_context(|| format!("Failed to read {}", path.display()));
            }
        };
        std::fs::write(&path, config)
            .with_context(|| format!("Failed to write {}", path.display()))?;
        log::info!("Game folder {ra2_dir} written to {}", path.display());
        Ok(())
    }

    /// Make the own game folder `own` for the player to copy the game into,
    /// and a first config.toml naming it, so the files the startup error
    /// screen names exist. A config.toml that names another folder keeps it:
    /// that folder may be on a drive that is away.
    fn prepare_own_game_folder(data_folder: &Path, own: &Path) -> Result<()> {
        std::fs::create_dir_all(own)
            .with_context(|| format!("Failed to create {}", own.display()))?;
        log::info!(
            "Nothing can ask for the game folder; the player can copy the game into {}",
            own.display()
        );
        let path = data_folder.join("config.toml");
        match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                write_game_folder(data_folder, own)
            }
            Err(error) => Err(error).with_context(|| format!("Failed to read {}", path.display())),
            Ok(_) => Ok(()),
        }
    }

    /// Yuri's Revenge folders inside the Wine prefixes Mac players use:
    /// wrapper apps from Porting Kit, Wineskin and Kegworks in `applications`
    /// or ~/Applications, CrossOver bottles and ~/.wine. None of these places
    /// makes macOS ask the player for file access, and the search follows no
    /// link out of them. Sorted, so the offer is stable.
    #[cfg(any(target_os = "macos", test))]
    pub(super) fn find_mac_game_folders(home: &Path, applications: &Path) -> Vec<PathBuf> {
        let mut drives = Vec::new();
        let app_folders = [
            Some(applications.to_path_buf()),
            real_folder(home, "Applications"),
        ];
        for folder in app_folders.iter().flatten() {
            for app in subfolders(folder).filter(|app| app.extension() == Some(OsStr::new("app"))) {
                drives.extend(real_folder(&app, "Contents/SharedSupport/prefix/drive_c"));
                // Wineskin wrappers made before version 2.9.
                drives.extend(real_folder(&app, "Contents/Resources/drive_c"));
            }
        }
        if let Some(bottles) = real_folder(home, "Library/Application Support/CrossOver/Bottles") {
            drives
                .extend(subfolders(&bottles).filter_map(|bottle| real_folder(&bottle, "drive_c")));
        }
        drives.extend(real_folder(home, ".wine/drive_c"));

        let mut found = Vec::new();
        for drive in &drives {
            game_folders_below(drive, &mut found);
        }
        found.sort();
        found
    }

    /// Yuri's Revenge folders on Linux: Steam's copy in each library of the
    /// native, Flatpak and Snap Steam clients, which run it with Proton, and
    /// the EA app's inside the Wine prefixes of ~/.wine, Lutris (~/Games),
    /// Bottles, PlayOnLinux and CrossOver. Sorted, so the offer is stable.
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn find_linux_game_folders(home: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for steam in [
            ".local/share/Steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
            "snap/steam/common/.local/share/Steam",
        ] {
            for library in steam_libraries(&home.join(steam)) {
                let game = library.join(STEAM_GAME);
                if holds_master_archives(&game) {
                    found.push(game);
                }
            }
        }
        let mut prefixes = vec![home.join(".wine")];
        for folder in [
            "Games",
            ".local/share/bottles/bottles",
            ".var/app/com.usebottles.bottles/data/bottles/bottles",
            ".PlayOnLinux/wineprefix",
            ".cxoffice",
        ] {
            prefixes.extend(subfolders(&home.join(folder)));
        }
        for drive in prefixes.iter().map(|prefix| prefix.join("drive_c")) {
            if drive.is_dir() {
                game_folders_below(&drive, &mut found);
            }
        }
        found.sort();
        // Steam's own folder is usually also its first listed library.
        found.dedup();
        found
    }

    /// Every Yuri's Revenge folder a first launch on Linux offers, in order:
    /// the folder holding the AppImage (`beside`), the installed copies
    /// ([`find_linux_game_folders`]), then the copies made by hand in the
    /// home folder and on removable drives ([`find_copied_game_folders`]).
    /// Each folder once.
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn linux_game_folders(
        home: &Path,
        beside: Option<&Path>,
        drives: &[&Path],
    ) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = beside
            .filter(|folder| holds_master_archives(folder))
            .map(Path::to_path_buf)
            .into_iter()
            .collect();
        found.extend(find_linux_game_folders(home));
        found.extend(find_copied_game_folders(home, drives));
        let mut seen = std::collections::HashSet::new();
        found.retain(|folder| seen.insert(folder.clone()));
        found
    }

    /// Yuri's Revenge folders the player copied by hand: up to
    /// [`HOME_DEPTH`] folders down in the home folder, such as ~/Downloads/YR
    /// or ~/Games/Red Alert 2, then up to [`DRIVE_DEPTH`] down in each of
    /// `drives`, the folders removable drives are mounted in. Hidden folders
    /// are skipped and links are not followed. Sorted within each place.
    #[cfg(any(target_os = "linux", test))]
    fn find_copied_game_folders(home: &Path, drives: &[&Path]) -> Vec<PathBuf> {
        let places = std::iter::once((home, HOME_DEPTH))
            .chain(drives.iter().map(|&drive| (drive, DRIVE_DEPTH)));
        let mut found = Vec::new();
        for (place, depth) in places {
            let mut here = Vec::new();
            game_folders_near(place, depth, &mut here);
            here.sort();
            found.extend(here);
        }
        found
    }

    /// Add the folders at most `depth` below `place`, `place` included, that
    /// hold both masters to `found`. Breadth first, so one large folder cannot
    /// use up [`COPY_SEARCH_LIMIT`] or [`COPY_SEARCH_TIME`] before the shallow
    /// ones are read, and one listing per folder, which also gives its
    /// subfolders.
    #[cfg(any(target_os = "linux", test))]
    fn game_folders_near(place: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        use crate::assets::asset_manager::MASTER_ARCHIVES;

        let deadline = std::time::Instant::now() + COPY_SEARCH_TIME;
        let mut pending = std::collections::VecDeque::from([(place.to_path_buf(), 0)]);
        let mut read = 0;
        while let Some((folder, level)) = pending.pop_front() {
            if read == COPY_SEARCH_LIMIT || std::time::Instant::now() >= deadline {
                log::warn!(
                    "Stopped looking for the game after {read} folders in {}",
                    place.display()
                );
                return;
            }
            read += 1;
            let Ok(entries) = std::fs::read_dir(&folder) else {
                continue;
            };
            let mut masters = MASTER_ARCHIVES.map(|_| false);
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    if level < depth && !name.starts_with('.') {
                        pending.push_back((entry.path(), level + 1));
                    }
                } else {
                    for (seen, master) in masters.iter_mut().zip(MASTER_ARCHIVES) {
                        *seen |= name.eq_ignore_ascii_case(master);
                    }
                }
            }
            if masters.iter().all(|&seen| seen) {
                found.push(folder);
            }
        }
    }

    /// Steam's own folder, then each library its
    /// `steamapps/libraryfolders.vdf` lists.
    #[cfg(any(target_os = "linux", test))]
    fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
        let mut libraries = vec![steam.to_path_buf()];
        if let Ok(list) = std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")) {
            libraries.extend(list.lines().filter_map(steam_library_path));
        }
        libraries
    }

    /// The folder of a `"path"  "<folder>"` line of libraryfolders.vdf, with
    /// its doubled backslashes undone.
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn steam_library_path(line: &str) -> Option<PathBuf> {
        let value = line.trim().strip_prefix("\"path\"")?.trim_start();
        let value = value.strip_prefix('"')?;
        let end = value.find('"').filter(|&end| end > 0)?;
        Some(PathBuf::from(value[..end].replace("\\\\", "\\")))
    }

    /// `below` inside `folder`, when each folder on the way is a real folder.
    /// A link, such as a ~/.wine moved to an external drive or into Documents,
    /// could lead to a place macOS asks the player about.
    #[cfg(any(target_os = "macos", test))]
    fn real_folder(folder: &Path, below: &str) -> Option<PathBuf> {
        let mut path = folder.to_path_buf();
        for name in below.split('/') {
            path.push(name);
            if !std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
                return None;
            }
        }
        Some(path)
    }

    /// Add the folders below `drive` that hold both masters to `found`.
    fn game_folders_below(drive: &Path, found: &mut Vec<PathBuf>) {
        let mut pending = vec![(drive.to_path_buf(), 0)];
        let mut read = 0;
        while let Some((folder, depth)) = pending.pop() {
            if read == SEARCH_LIMIT {
                log::warn!(
                    "Stopped looking for the game after {read} folders in {}",
                    drive.display()
                );
                return;
            }
            read += 1;
            if holds_master_archives(&folder) {
                found.push(folder.clone());
            }
            if depth < SEARCH_DEPTH {
                let below = subfolders(&folder).filter(|sub| {
                    let name = sub.file_name().unwrap_or_default().to_string_lossy();
                    !name.starts_with('.')
                        && (depth > 0
                            || !WINDOWS_FOLDERS.iter().any(|w| name.eq_ignore_ascii_case(w)))
                });
                pending.extend(below.map(|sub| (sub, depth + 1)));
            }
        }
    }

    /// The real folders in `folder`; links are not followed, so the search
    /// stays inside the prefix.
    fn subfolders(folder: &Path) -> impl Iterator<Item = PathBuf> {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
    }

    /// The dialogs' words from VERA's language files, in the system's
    /// language: before the game folder is known there is no settings folder,
    /// so neither the player's pick nor a dropped-in language file applies.
    struct Text {
        found: String,
        found_at: String,
        use_folder: String,
        choose_another: String,
        quit: String,
        choose: String,
        retry: String,
    }

    impl Text {
        fn new() -> Self {
            use crate::i18n::tr;
            Self {
                found: tr("VERA:GameFolderFound"),
                found_at: tr("VERA:GameFolderFoundAt"),
                use_folder: tr("VERA:UseThisFolder"),
                choose_another: tr("VERA:ChooseAnotherFolder"),
                quit: tr("VERA:Quit"),
                choose: tr("VERA:ChooseGameFolder"),
                retry: tr("VERA:ChooseGameFolderAgain"),
            }
        }
    }

    /// The system's alert and folder chooser, run modally by this process.
    #[cfg(target_os = "macos")]
    struct SystemDialogs {
        mtm: MainThreadMarker,
        text: Text,
    }

    #[cfg(target_os = "macos")]
    impl SystemDialogs {
        fn new() -> Result<Self> {
            let mtm = MainThreadMarker::new()
                .context("The game folder questions need the main thread")?;
            Ok(Self {
                mtm,
                text: Text::new(),
            })
        }
    }

    #[cfg(target_os = "macos")]
    impl Player for SystemDialogs {
        fn offer(&mut self, folder: &Path) -> Result<Offer> {
            use objc2_app_kit::{
                NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle,
            };

            let response = crate::app::system_dialog::alert(
                self.mtm,
                NSAlertStyle::Warning,
                &self.text.found,
                &format!("{}\n{}", self.text.found_at, folder.display()),
                &[
                    self.text.use_folder.as_str(),
                    &self.text.choose_another,
                    &self.text.quit,
                ],
            );
            Ok(if response == NSAlertFirstButtonReturn {
                Offer::Use
            } else if response == NSAlertSecondButtonReturn {
                Offer::ChooseAnother
            } else {
                Offer::Quit
            })
        }

        fn choose(&mut self, start: Option<&Path>, retry: bool) -> Result<Option<PathBuf>> {
            use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
            use objc2_foundation::{NSString, NSURL};

            let panel = NSOpenPanel::openPanel(self.mtm);
            panel.setCanChooseDirectories(true);
            panel.setCanChooseFiles(false);
            panel.setAllowsMultipleSelection(false);
            // Porting Kit and Wineskin keep the game inside their wrapper app.
            panel.setTreatsFilePackagesAsDirectories(true);
            panel.setPrompt(Some(&NSString::from_str(&self.text.use_folder)));
            let message = if retry {
                &self.text.retry
            } else {
                &self.text.choose
            };
            panel.setMessage(Some(&NSString::from_str(message)));
            if let Some(start) = start.and_then(NSURL::from_directory_path) {
                panel.setDirectoryURL(Some(&start));
            }
            if panel.runModal() != NSModalResponseOK {
                return Ok(None);
            }
            panel
                .URL()
                .and_then(|url| url.to_file_path())
                .context("The folder chooser returned no folder")
                .map(Some)
        }

        fn can_choose(&self) -> bool {
            true
        }
    }

    /// The desktop's question and folder chooser, from zenity (GNOME and most
    /// desktops) or kdialog (KDE), run as child processes. Without either,
    /// nothing can ask: the first folder found is used, and without one the
    /// startup error screen asks the player to copy the game into the own
    /// game folder.
    #[cfg(target_os = "linux")]
    struct SystemDialogs {
        tool: Option<DialogTool>,
        text: Text,
    }

    #[cfg(target_os = "linux")]
    use crate::app::system_dialog::DialogTool;

    #[cfg(target_os = "linux")]
    impl SystemDialogs {
        fn new() -> Result<Self> {
            let tool = DialogTool::installed();
            if tool.is_none() {
                log::warn!("Neither zenity nor kdialog is installed to ask for the game folder");
            }
            Ok(Self {
                tool,
                text: Text::new(),
            })
        }
    }

    /// The folder a chooser printed, without its line break.
    #[cfg(target_os = "linux")]
    fn printed_folder(mut stdout: Vec<u8>) -> PathBuf {
        use std::os::unix::ffi::OsStringExt;

        if stdout.last() == Some(&b'\n') {
            stdout.pop();
        }
        PathBuf::from(std::ffi::OsString::from_vec(stdout))
    }

    #[cfg(target_os = "linux")]
    impl Player for SystemDialogs {
        fn offer(&mut self, folder: &Path) -> Result<Offer> {
            use std::process::Command;

            let text = &self.text;
            let question = format!("{}\n\n{}\n{}", text.found, text.found_at, folder.display());
            Ok(match self.tool {
                None => Offer::Use,
                // The extra button prints its label and exits 1, as Quit and
                // closing the window do.
                Some(DialogTool::Zenity) => {
                    let output = Command::new("zenity")
                        .args(["--question", "--no-wrap", "--no-markup", "--title=VERA20k"])
                        .arg(format!("--text={question}"))
                        .arg(format!("--ok-label={}", text.use_folder))
                        .arg(format!("--cancel-label={}", text.quit))
                        .arg(format!("--extra-button={}", text.choose_another))
                        .output()
                        .context("Could not run zenity")?;
                    match output.status.code() {
                        Some(0) => Offer::Use,
                        Some(1) if output.stdout.trim_ascii() == text.choose_another.as_bytes() => {
                            Offer::ChooseAnother
                        }
                        Some(1) => Offer::Quit,
                        _ => anyhow::bail!("zenity failed: {}", output.status),
                    }
                }
                Some(DialogTool::Kdialog) => {
                    let status = Command::new("kdialog")
                        .args(["--title", "VERA20k", "--yes-label", &text.use_folder])
                        .args([
                            "--no-label",
                            &text.choose_another,
                            "--cancel-label",
                            &text.quit,
                        ])
                        .arg("--yesnocancel")
                        .arg(question)
                        .status()
                        .context("Could not run kdialog")?;
                    match status.code() {
                        Some(0) => Offer::Use,
                        Some(1) => Offer::ChooseAnother,
                        Some(2) => Offer::Quit,
                        _ => anyhow::bail!("kdialog failed: {status}"),
                    }
                }
            })
        }

        fn choose(&mut self, start: Option<&Path>, retry: bool) -> Result<Option<PathBuf>> {
            use std::process::Command;

            let message = if retry {
                &self.text.retry
            } else {
                &self.text.choose
            };
            let (program, output) = match self.tool {
                None => anyhow::bail!("There is no folder chooser to ask for the game folder"),
                Some(DialogTool::Zenity) => {
                    let mut command = Command::new("zenity");
                    command
                        .args(["--file-selection", "--directory"])
                        .arg(format!("--title={message}"));
                    if let Some(start) = start {
                        // A trailing slash opens the folder itself.
                        command.arg(format!("--filename={}/", start.display()));
                    }
                    ("zenity", command.output())
                }
                Some(DialogTool::Kdialog) => {
                    let mut command = Command::new("kdialog");
                    command
                        .args(["--title", message, "--getexistingdirectory"])
                        .args(start);
                    ("kdialog", command.output())
                }
            };
            let output = output.with_context(|| format!("Could not run {program}"))?;
            match output.status.code() {
                Some(0) => Ok(Some(printed_folder(output.stdout))),
                Some(1) => Ok(None),
                _ => anyhow::bail!("{program} failed: {}", output.status),
            }
        }

        fn can_choose(&self) -> bool {
            self.tool.is_some()
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn only_an_executable_inside_an_app_bundle_counts() {
        assert!(in_app_bundle(Path::new(
            "/Applications/VERA20k.app/Contents/MacOS/VERA20k"
        )));
        assert!(!in_app_bundle(Path::new(
            "/Users/<you>/vera20k/target/release/vera20k"
        )));
        assert!(!in_app_bundle(Path::new("/Contents/MacOS/vera20k")));
    }

    // Linux paths, which Windows does not take as absolute.
    #[cfg(unix)]
    #[test]
    fn only_an_executable_inside_its_own_app_image_counts() {
        let mount = Path::new("/tmp/.mount_VERA20kXyZ");
        assert!(in_app_image(&mount.join("usr/bin/vera20k"), mount));
        // A terminal AppImage's APPDIR, inherited by a program started from it.
        assert!(!in_app_image(
            Path::new("/home/<you>/vera20k/vera20k"),
            Path::new("/tmp/.mount_TerminalAbC")
        ));
        assert!(!in_app_image(Path::new("usr/bin/vera20k"), Path::new("")));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    mod first_launch {
        use std::path::{Path, PathBuf};

        use anyhow::Result;

        use super::super::first_launch::{
            Offer, Player, ensure_game_folder_with, find_linux_game_folders, find_mac_game_folders,
            linux_game_folders, steam_library_path,
        };
        use crate::util::config::GameConfig;

        struct Fixture {
            root: PathBuf,
            data: PathBuf,
            executable: PathBuf,
            game: PathBuf,
        }

        impl Fixture {
            fn new() -> Self {
                static NEXT: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let root = std::env::temp_dir()
                    .join(format!("vera20k-app-bundle-{}-{id}", std::process::id()));
                let data = root.join("data");
                std::fs::create_dir_all(&data).unwrap();
                let game = root.join("Yuri's Revenge 尤里的复仇");
                write_masters(&game, ["RA2MD.MIX", "ra2.mix"]);
                let executable = root.join("VERA20k.app/Contents/MacOS/VERA20k");
                Self {
                    root,
                    data,
                    executable,
                    game,
                }
            }

            fn ensure(&self, found: &[&Path], player: &mut Script) -> bool {
                let found = found.iter().map(|path| path.to_path_buf()).collect();
                ensure_game_folder_with(&self.data, &self.executable, || found, player).unwrap()
            }

            fn load(&self) -> GameConfig {
                GameConfig::load_from(&self.data, &self.executable).unwrap()
            }
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }

        fn write_masters<const N: usize>(folder: &Path, names: [&str; N]) {
            std::fs::create_dir_all(folder).unwrap();
            for name in names {
                std::fs::write(folder.join(name), b"").unwrap();
            }
        }

        /// A player who answers from a script and records each question.
        #[derive(Default)]
        struct Script {
            offers: Vec<Offer>,
            choices: Vec<Option<PathBuf>>,
            asked: Vec<String>,
            /// Like Linux without zenity or kdialog: no folder chooser.
            no_chooser: bool,
        }

        impl Player for Script {
            fn offer(&mut self, folder: &Path) -> Result<Offer> {
                self.asked.push(format!("offer {}", folder.display()));
                Ok(self.offers.remove(0))
            }

            fn choose(&mut self, start: Option<&Path>, retry: bool) -> Result<Option<PathBuf>> {
                self.asked
                    .push(format!("choose from {start:?}, retry {retry}"));
                Ok(self.choices.remove(0))
            }

            fn can_choose(&self) -> bool {
                !self.no_chooser
            }
        }

        #[test]
        fn a_game_copied_into_the_own_folder_is_used_without_a_question() {
            let fixture = Fixture::new();
            let own = fixture.data.join("ra2");
            write_masters(&own, ["RA2MD.MIX", "RA2.MIX"]);
            let mut player = Script::default();
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            assert!(player.asked.is_empty(), "{:?}", player.asked);
            let config = fixture.load();
            assert_eq!(config.paths.ra2_dir, own);
            assert_eq!(config.paths.settings_dir(), fixture.data);
        }

        #[test]
        fn without_a_chooser_config_toml_names_the_own_folder_to_copy_the_game_into() {
            let fixture = Fixture::new();
            let mut player = Script {
                no_chooser: true,
                ..Script::default()
            };
            assert!(fixture.ensure(&[], &mut player));
            assert!(player.asked.is_empty(), "{:?}", player.asked);
            let own = fixture.data.join("ra2");
            assert!(own.is_dir());
            let config = fixture.load();
            assert_eq!(config.paths.ra2_dir, own);
            assert_eq!(config.paths.settings_dir(), fixture.data);

            // The game copied there plays at the next start.
            write_masters(&own, ["ra2md.mix", "ra2.mix"]);
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            assert!(player.asked.is_empty(), "{:?}", player.asked);
            assert_eq!(fixture.load().paths.ra2_dir, own);
        }

        #[test]
        fn a_game_folder_copied_whole_into_the_own_folder_is_used() {
            let fixture = Fixture::new();
            let own = fixture.data.join("ra2");
            let copied = own.join("Yuri's Revenge");
            write_masters(&copied, ["ra2md.mix", "ra2.mix"]);
            write_masters(&own.join("Notes"), ["readme.txt"]);
            let mut player = Script {
                no_chooser: true,
                ..Script::default()
            };
            assert!(fixture.ensure(&[], &mut player));
            assert!(player.asked.is_empty(), "{:?}", player.asked);
            assert_eq!(fixture.load().paths.ra2_dir, copied);
        }

        #[test]
        fn without_a_chooser_a_config_naming_another_folder_keeps_it() {
            // The folder may be on a drive that is away: a copy found
            // elsewhere does not replace it unasked.
            let fixture = Fixture::new();
            let config = fixture.data.join("config.toml");
            let text = "[paths]\nra2_dir = 'away'\n";
            std::fs::write(&config, text).unwrap();
            let mut player = Script {
                no_chooser: true,
                ..Script::default()
            };
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            assert!(player.asked.is_empty(), "{:?}", player.asked);
            assert!(fixture.data.join("ra2").is_dir());
            assert_eq!(std::fs::read_to_string(&config).unwrap(), text);
        }

        #[test]
        fn without_a_chooser_a_copy_found_elsewhere_replaces_the_own_folder() {
            let fixture = Fixture::new();
            let mut player = Script {
                no_chooser: true,
                ..Script::default()
            };
            assert!(fixture.ensure(&[], &mut player));
            assert_eq!(fixture.load().paths.ra2_dir, fixture.data.join("ra2"));
            // The player copied the game somewhere the next start finds it.
            // Without zenity or kdialog the offer is taken unasked.
            player.offers = vec![Offer::Use];
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            assert_eq!(fixture.load().paths.ra2_dir, fixture.game);
        }

        #[test]
        fn the_linux_search_also_finds_copies_beside_the_app_image_in_home_and_on_drives() {
            let fixture = Fixture::new();
            let home = fixture.root.join("home");
            let media = fixture.root.join("media");
            let beside = home.join("Downloads/YR");
            let games = home.join("Documents/Games/Red Alert 2");
            let steam =
                home.join(".local/share/Steam/steamapps/common/Command & Conquer Red Alert II");
            let drive = media.join("pi/USB 游戏/Games/C&C/YR");
            for folder in [&beside, &games, &steam, &drive] {
                write_masters(folder, ["ra2md.mix", "RA2.MIX"]);
            }
            // Not found: too deep, hidden, or holding one master only.
            write_masters(&home.join("a/b/c/YR"), ["ra2md.mix", "ra2.mix"]);
            write_masters(
                &media.join("pi/USB 游戏/a/b/c/YR"),
                ["ra2md.mix", "ra2.mix"],
            );
            write_masters(&home.join(".hidden/YR"), ["ra2md.mix", "ra2.mix"]);
            write_masters(&home.join("Desktop/RA2"), ["ra2.mix"]);

            // The AppImage's own folder first and once, then the installed
            // copies, then the home folder's and the drives'.
            assert_eq!(
                linux_game_folders(&home, Some(&beside), &[media.as_path()]),
                [beside.clone(), steam.clone(), games.clone(), drive]
            );
            assert_eq!(
                linux_game_folders(&home, Some(&home.join("Desktop")), &[]),
                [steam, games, beside]
            );
        }

        #[test]
        fn another_folder_is_chosen_beside_the_found_one_until_it_holds_the_game() {
            let fixture = Fixture::new();
            let found = fixture.root.join("prefix/drive_c/YuriRevenge");
            write_masters(&found, ["ra2md.mix", "ra2.mix"]);
            let wrong = fixture.root.join("wrong");
            std::fs::create_dir(&wrong).unwrap();
            let mut player = Script {
                offers: vec![Offer::ChooseAnother],
                choices: vec![Some(wrong), Some(fixture.game.clone())],
                ..Script::default()
            };
            assert!(fixture.ensure(&[found.as_path()], &mut player));
            let start = found.parent().unwrap();
            assert_eq!(
                player.asked,
                [
                    format!("offer {}", found.display()),
                    format!("choose from {:?}, retry false", Some(start)),
                    format!("choose from {:?}, retry true", Some(start)),
                ]
            );
            assert_eq!(fixture.load().paths.ra2_dir, fixture.game);
        }

        #[test]
        fn quitting_or_cancelling_writes_nothing() {
            let fixture = Fixture::new();
            let config = fixture.data.join("config.toml");
            let mut quits = Script {
                offers: vec![Offer::Quit],
                ..Script::default()
            };
            assert!(!fixture.ensure(&[fixture.game.as_path()], &mut quits));
            let mut cancels = Script {
                choices: vec![None],
                ..Script::default()
            };
            assert!(!fixture.ensure(&[], &mut cancels));
            assert_eq!(cancels.asked, ["choose from None, retry false"]);
            assert!(!config.exists());
        }

        #[test]
        fn a_moved_game_folder_is_set_up_again_keeping_other_settings() {
            let fixture = Fixture::new();
            std::fs::write(
                fixture.data.join("config.toml"),
                "[paths]\nra2_dir = 'moved away'\nsettings_dir = '.'\n[profile]\nname = '指挥官'\n",
            )
            .unwrap();
            let mut player = Script {
                offers: vec![Offer::Use],
                ..Script::default()
            };
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            let config = fixture.load();
            assert_eq!(config.paths.ra2_dir, fixture.game);
            assert_eq!(config.paths.settings_dir(), fixture.data);
            assert_eq!(config.profile.player_name(), Some("指挥官"));
        }

        #[test]
        fn a_broken_config_is_left_to_the_error_screen() {
            let fixture = Fixture::new();
            let config = fixture.data.join("config.toml");
            std::fs::write(&config, "[broken").unwrap();
            let mut player = Script::default();
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            assert!(player.asked.is_empty());
            assert_eq!(std::fs::read_to_string(&config).unwrap(), "[broken");
        }

        #[test]
        fn the_search_follows_no_link_out_of_a_prefix() {
            use std::os::unix::fs::symlink;

            let fixture = Fixture::new();
            let applications = fixture.root.join("Applications");
            let home = fixture.root.join("home");
            // A real prefix, then links to one elsewhere: a moved ~/.wine, a
            // wrapper's drive_c and the CrossOver bottles folder.
            let wrapper = applications.join("RA2.app/Contents/SharedSupport/prefix");
            write_masters(&wrapper.join("drive_c/RA2"), ["ra2md.mix", "ra2.mix"]);
            let elsewhere = fixture.root.join("Documents/prefix");
            write_masters(&elsewhere.join("drive_c/RA2"), ["ra2md.mix", "ra2.mix"]);
            let linked = applications.join("Linked.app/Contents/SharedSupport/prefix");
            std::fs::create_dir_all(&linked).unwrap();
            symlink(elsewhere.join("drive_c"), linked.join("drive_c")).unwrap();
            std::fs::create_dir_all(home.join("Library/Application Support/CrossOver")).unwrap();
            symlink(
                fixture.root.join("Documents"),
                home.join("Library/Application Support/CrossOver/Bottles"),
            )
            .unwrap();
            symlink(&elsewhere, home.join(".wine")).unwrap();

            assert_eq!(
                find_mac_game_folders(&home, &applications),
                [wrapper.join("drive_c/RA2")]
            );
        }

        #[test]
        fn the_linux_search_finds_steam_libraries_and_wine_prefixes() {
            let fixture = Fixture::new();
            let home = fixture.root.join("home");
            let steam = home.join(".local/share/Steam");
            let library = fixture.root.join("Games drive/Steam Library 游戏");
            let in_library = library.join("steamapps/common/Command & Conquer Red Alert II");
            let flatpak = home.join(
                ".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common/\
                 Command & Conquer Red Alert II",
            );
            let lutris = home.join("Games/ea-app/drive_c/Program Files/EA Games/RA2");
            let bottle = home.join(".local/share/bottles/bottles/EA/drive_c/Games/YR");
            write_masters(&in_library, ["RA2MD.MIX", "ra2.mix"]);
            write_masters(&flatpak, ["ra2md.mix", "ra2.mix"]);
            write_masters(&lutris, ["ra2md.mix", "ra2.mix"]);
            write_masters(&bottle, ["ra2md.mix", "ra2.mix"]);
            // Steam lists its own folder too, so its copy is offered once.
            std::fs::create_dir_all(steam.join("steamapps")).unwrap();
            std::fs::write(
                steam.join("steamapps/libraryfolders.vdf"),
                format!(
                    "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\
                     \t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                    steam.display(),
                    library.display()
                ),
            )
            .unwrap();
            write_masters(
                &steam.join("steamapps/common/Command & Conquer Red Alert II"),
                ["ra2md.mix", "ra2.mix"],
            );
            // Not the game: a Steam folder of another name, and a prefix
            // without drive_c.
            write_masters(
                &steam.join("steamapps/common/RA2"),
                ["ra2md.mix", "ra2.mix"],
            );
            write_masters(&home.join("Games/loose/RA2"), ["ra2md.mix", "ra2.mix"]);

            let mut expected = vec![
                steam.join("steamapps/common/Command & Conquer Red Alert II"),
                in_library,
                flatpak,
                lutris,
                bottle,
            ];
            expected.sort();
            assert_eq!(find_linux_game_folders(&home), expected);
            assert!(find_linux_game_folders(&fixture.root.join("nobody")).is_empty());
        }

        #[test]
        fn steam_library_lines_give_their_folder() {
            assert_eq!(
                steam_library_path("\t\t\"path\"\t\t\"/mnt/games/SteamLibrary\""),
                Some(PathBuf::from("/mnt/games/SteamLibrary"))
            );
            assert_eq!(
                steam_library_path(r#""path" "D:\\Steam Library""#),
                Some(PathBuf::from(r"D:\Steam Library"))
            );
            for other in [
                "\t\t\"label\"\t\t\"\"",
                "\t\t\"path\"\t\t\"\"",
                "\"pathname\" \"/x\"",
                "\"path\"",
            ] {
                assert_eq!(steam_library_path(other), None, "{other}");
            }
        }
    }
}
