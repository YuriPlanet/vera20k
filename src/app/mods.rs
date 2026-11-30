//! Mods: a folder of a player's own files, read on top of the game folder.
//!
//! VERA-only. gamemd has one folder, and a mod is copied into it. Here each
//! mod is a subfolder of `Mods` in the settings folder (docs/modding.md), and
//! the one in use reads as if its files had been copied on top of the game
//! folder ([`AssetManager::with_mod`], `map::source::set_mod_dir`). With no
//! mod in use the asset manager skips an installed `ares.mix`, so the
//! original game does not depend on whether the installation also has Ares.
//!
//! This module decides which mod a launch uses: the `--mod <folder>` or
//! `--no-mod` switch, else config.toml's `[paths] mod`. A choice that cannot
//! be used never stops the game: the launch plays the original and the main
//! menu says why.
//!
//! The Mods page (`app::shell_mods`) shows what `Mods` holds ([`installed`])
//! and writes that line for the next start ([`Mods::keep_choice`]); the game
//! then starts again (`app::restart`). The pre-match check compares a mod's files
//! (`app::mod_files`), so players start a match only with the same ones.
//!
//! A mod that stops start-up would leave the player no menu to leave it from.
//! So a start with a mod writes the mod's name to `mod-start.txt` in the
//! settings folder and keeps the file locked. It removes the file once the
//! main menu has been at rest a moment, or the game is left in the ordinary
//! way with no error card up. A start that finds the name there with no
//! running copy holding the file plays without that mod, once.
//!
//! [`AssetManager::with_mod`]: crate::assets::asset_manager::AssetManager::with_mod

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::app::PlatformState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::assets::asset_manager::MediaArchiveMode;
use crate::util::ares_launch::AresSetting;
use crate::util::config::PathsConfig;
use crate::util::file_system;
use crate::util::ini_roots::IniRootConfig;
use crate::util::mod_definition::{ModDefinition, ResourceConfig};
use crate::util::mod_package::ModFolder;
use crate::util::time::{Duration, Instant};

const USE_SWITCH: &str = "--mod";
const NO_MOD_SWITCH: &str = "--no-mod";
const README: &str = "README.txt";
const START_RECORD: &str = "mod-start.txt";
/// How long the main menu has been at rest when a start with a mod counts as
/// good: its first frames, with the mod's own menu art and movie, have drawn.
const MENU_SETTLE: Duration = Duration::from_secs(2);

/// A launch switch's choice, which takes the place of config.toml's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSwitch {
    /// `--mod <folder>`.
    Use(String),
    /// A map picture reads the mod files its parent already prepared.
    Picture { folder: String, prepared: PathBuf },
    /// `--no-mod`: the original game.
    NoMod,
}

impl ModSwitch {
    /// The arguments that give a run this program starts the same choice.
    fn args(&self) -> Vec<OsString> {
        match self {
            Self::Use(folder) | Self::Picture { folder, .. } => {
                vec![USE_SWITCH.into(), folder.into()]
            }
            Self::NoMod => vec![NO_MOD_SWITCH.into()],
        }
    }
}

/// Android: the file in a mod's folder that carries its stable id, so a
/// launcher shortcut keeps working when the folder is renamed. The activity
/// and the Android crate read the same name (`VeraActivity`,
/// `android/src/lib.rs`). A dot-file: Check Files and a mod's digest skip it
/// ([`left_by_a_system`]).
#[cfg(any(target_os = "android", test))]
const MOD_ID_FILE: &str = ".vera20k-mod-id";

/// Android: `dir`'s stable id, or `None` when it has none.
#[cfg(any(target_os = "android", test))]
pub(crate) fn mod_id(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(MOD_ID_FILE)).ok()?;
    let id = text.trim();
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit())).then(|| id.to_owned())
}

/// Android: writes a stable id into `dir` when it has none, and returns it.
#[cfg(any(target_os = "android", test))]
pub(crate) fn ensure_mod_id(dir: &Path) -> Option<String> {
    if let Some(id) = mod_id(dir) {
        return Some(id);
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        .hash(&mut hasher);
    std::process::id().hash(&mut hasher);
    dir.hash(&mut hasher);
    let id = format!(
        "{:016x}{:016x}",
        hasher.finish(),
        hasher.finish().rotate_left(17)
    );
    std::fs::write(dir.join(MOD_ID_FILE), &id).ok()?;
    Some(id)
}

/// The entry a platform's launcher handed over: `mod:<folder>` picks that
/// folder for this launch, anything else (including an empty string) picks
/// nothing. Android shortcuts pass it as an intent extra (`docs/android.md`).
pub fn launch_entry_switch(entry: &str) -> Option<ModSwitch> {
    let folder = entry.strip_prefix("mod:")?.trim();
    (!folder.is_empty()).then(|| ModSwitch::Use(folder.to_owned()))
}

/// Take `--mod <folder>` or `--no-mod` out of the process arguments, wherever
/// it stands. The retail switch table matches by substring (`-CD`) and must
/// never see a folder's name, and the other modes' parsers take exact lists.
pub fn take_switch(args: Vec<OsString>) -> Result<(Option<ModSwitch>, Vec<OsString>)> {
    let mut switch = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let found = if arg == USE_SWITCH {
            let folder = args
                .next()
                .context("--mod needs the name of a folder in Mods")?
                .into_string()
                .map_err(|_| anyhow::anyhow!("the --mod folder's name is not Unicode text"))?;
            ModSwitch::Use(folder)
        } else if arg == NO_MOD_SWITCH {
            ModSwitch::NoMod
        } else {
            rest.push(arg);
            continue;
        };
        ensure!(
            switch.replace(found).is_none(),
            "give --mod or --no-mod once"
        );
    }
    Ok((switch, rest))
}

/// The mod a launch reads on top of the game folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActiveMod {
    /// Its folder's name in `Mods`, as the file system spells it.
    pub(crate) folder: String,
    pub(crate) dir: ModFolder,
    /// What the player is shown: `mod.ini`'s `Name=` and `Version=`, else the
    /// folder's name.
    pub(crate) title: String,
    definition: ModDefinition,
}

/// How a launch's mod choice came out; the app keeps it for the run.
#[derive(Default)]
pub(crate) struct Mods {
    pub(crate) active: Option<ActiveMod>,
    /// Why the mod asked for is not in use, or did not load: shown once the
    /// main menu is at rest.
    notice: Option<String>,
    /// What a start says of the retired VERARULES.INI
    /// (`persistence::rules_profile`), shown after [`Self::notice`]. Never a
    /// refusal: a launch by another program plays on.
    rules_file_notice: Option<String>,
    /// `mod-start.txt`, held while this run's start with a mod has yet to
    /// pass or fail. Never held by a run the game starts for itself (a map
    /// picture, a capture), which leaves the record to the player's own run.
    record: Option<StartRecord>,
    /// When [`poll`] first saw the main menu at rest, this time it is.
    menu_rest_since: Option<Instant>,
    /// The folder config.toml asks for, as written there, whatever this run
    /// plays: a switch, a missing folder or a start that died can differ.
    kept: Option<String>,
    /// The Mods page's rows while it is open (`App::open_mods_page`): what
    /// `Mods` held when it opened. Its list holds the row picked.
    pub(crate) page: Option<Vec<Listed>>,
    /// The page's Check Files, from its button to its last box.
    pub(crate) files_check: Option<crate::app::mod_files::PageCheck>,
    /// Android: the page's name dialog while it is up (`App::open_name_dialog`).
    #[cfg(target_os = "android")]
    pub(crate) name_dialog: Option<NameDialog>,
}

/// Android: what the Mods page's name dialog names: a new mod, or this folder
/// under a new name.
#[cfg(target_os = "android")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NameDialog {
    New,
    Rename(String),
}

impl Mods {
    /// The folder the game files and the maps are read from first.
    pub(crate) fn dir(&self) -> Option<&Path> {
        self.active.as_ref().map(|active| active.dir.path())
    }

    /// Apply only the mod this launch actually accepted, after crash fallback.
    /// A refused requirement leaves the original available from the menu.
    pub(crate) fn select_resources(
        &mut self,
        base: &IniRootConfig,
        media_mode: MediaArchiveMode,
        setting: AresSetting,
        kratos: crate::util::kratos_launch::KratosSetting,
    ) -> (
        ResourceConfig,
        AresSetting,
        crate::util::kratos_launch::KratosSetting,
    ) {
        match resources_for(self.active.as_ref(), base, media_mode, setting, kratos) {
            Ok(selected) => selected,
            Err(error) => {
                self.notice = Some(format!("{error}\n\nThis start uses the original game."));
                self.active = None;
                if let Some(record) = self.record.take() {
                    record.clear();
                }
                (ResourceConfig::from_ini(base.clone()), setting, kratos)
            }
        }
    }

    /// The mod in use's title, as the player is shown it.
    pub(crate) fn title(&self) -> Option<&str> {
        self.active.as_ref().map(|active| active.title.as_str())
    }

    /// The switch that gives a run this program starts the same mod, or none:
    /// such a run must not choose for itself from config.toml.
    pub(crate) fn child_args(&self) -> Vec<OsString> {
        self.active
            .as_ref()
            .map_or(ModSwitch::NoMod, |active| {
                ModSwitch::Use(active.folder.clone())
            })
            .args()
    }

    /// What the main menu says of the retired VERARULES.INI once it is at
    /// rest, after the mod's own notice (`persistence::rules_profile`).
    pub(crate) fn add_rules_file_notice(&mut self, text: String) {
        self.rules_file_notice = Some(text);
    }

    /// Why the mod this launch asked for is not in use, while the player has
    /// not been told. A launch by another program has no menu to say it in
    /// and ends on it (`App::start_spawn_session`).
    pub(crate) fn refusal(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Whether `row` is what this run plays: its mod, or the original game.
    pub(crate) fn in_use(&self, row: &Listed) -> bool {
        row.folder.as_deref() == self.active.as_ref().map(|active| active.folder.as_str())
    }

    /// Whether `row` is what config.toml asks the next start for.
    fn kept_is(&self, row: &Listed) -> bool {
        match (row.folder.as_deref(), self.kept.as_deref()) {
            (None, None) => true,
            (Some(folder), Some(kept)) => folder.eq_ignore_ascii_case(kept),
            _ => false,
        }
    }

    /// The Mods page's `selected` row, when Use This Mod has something to
    /// do: nothing this version cannot play, and not the row that this run
    /// plays and the next start would pick anyway. The row in use still
    /// counts while config.toml asks for another, so No mod takes back a
    /// choice that could not be loaded.
    pub(crate) fn switch_to(&self, selected: Option<usize>) -> Option<&Listed> {
        let row = self.page.as_ref()?.get(selected?)?;
        let settled = self.in_use(row) && self.kept_is(row);
        (row.needs.is_none() && !settled).then_some(row)
    }

    /// Whether the Mods page's `selected` row is a mod, which has files for
    /// Check Files to read; the original game's row has none.
    pub(crate) fn picked_is_mod(&self, selected: Option<usize>) -> bool {
        self.page
            .as_ref()
            .and_then(|page| page.get(selected?))
            .is_some_and(|row| row.folder.is_some())
    }

    /// That mod: the name its row shows, and its folder while it is still
    /// in `Mods`.
    pub(crate) fn picked_mod(
        &self,
        paths: &PathsConfig,
        selected: Option<usize>,
    ) -> Option<(String, Option<PathBuf>)> {
        let row = self.page.as_ref()?.get(selected?)?;
        let dir = find_folder(&paths.mods_dir(), row.folder.as_deref()?).map(|(_, dir)| dir);
        Some((row.title().into_owned(), dir))
    }
}

/// The mod in `dir` as its `mod.ini` names it: `Name=`, else `folder`, its
/// folder's name in `Mods`, and `Version=`, empty when it has none.
pub(crate) fn name_and_version(dir: &Path, folder: &str) -> (String, String) {
    let info = ModDefinition::read(dir).unwrap_or_default();
    (
        info.name.unwrap_or_else(|| folder.to_owned()),
        info.version.unwrap_or_default(),
    )
}

use crate::util::version::version_serves;

/// The folder in `mods_dir` that `name` names, whatever its case: its own
/// spelling and its path. A name that is not one plain folder name (empty, a
/// path, `..`) names nothing.
fn find_folder(mods_dir: &Path, name: &str) -> Option<(String, PathBuf)> {
    let mut components = Path::new(name).components();
    let plain = matches!(components.next(), Some(std::path::Component::Normal(_)))
        && components.next().is_none()
        && !name.contains(['/', '\\']);
    if !plain {
        return None;
    }
    let dir = crate::util::case_insensitive_path::find(mods_dir, name)
        .filter(|path| file_system::is_dir(path))?;
    let folder = dir.file_name()?.to_str()?.to_owned();
    Some((folder, dir))
}

/// Whether the player has a Mods folder of their own. The browser build has
/// none: its page imports the mod a launch plays (web.rs `import_mod_file`)
/// into the in-memory Mods folder (`PathsConfig::mods_dir`), so there is no
/// README to write, and a start that dies ends the page, so no start record
/// is kept either.
const HAS_FOLDER: bool = !cfg!(all(target_arch = "wasm32", target_os = "unknown"));

/// The mod that `wanted` names in `Mods`, or why it cannot be used, said in
/// the player's language. Prepare the selected sources before reading their
/// `mod.ini`, so a patch can replace it along with other files.
fn resolve(
    paths: &PathsConfig,
    wanted: &str,
    prepared: Option<&Path>,
) -> Result<ActiveMod, String> {
    let mods_dir = paths.mods_dir();
    let Some((folder, dir)) = find_folder(&mods_dir, wanted) else {
        log::warn!("Mod {wanted:?} is not a folder in {}", mods_dir.display());
        return Err(crate::i18n::tr_fill(
            "VERA:ModNotFound",
            &[("mod", &wanted), ("folder", &mods_dir.display())],
        ));
    };
    let dir = match prepared {
        Some(path) if path.is_absolute() && file_system::is_dir(path) => {
            ModFolder::loose(path.to_owned())
        }
        Some(_) => return Err(format!("The prepared files for {folder} are unavailable")),
        None => ModFolder::open(&dir, None).map_err(|error| {
            format!("Could not load mod {folder}: {error}\n\nThis start uses the original game.")
        })?,
    };
    let info = ModDefinition::read(&dir)?;
    let title = info.title(&folder);
    let version = env!("CARGO_PKG_VERSION");
    if let Some(needs) = info
        .needs
        .as_deref()
        .filter(|needs| !version_serves(version, needs))
    {
        log::warn!("Mod {folder} needs VERA20k {needs}; this is {version}");
        return Err(crate::i18n::tr_fill(
            "VERA:ModNeedsNewer",
            &[("mod", &title), ("needs", &needs), ("version", &version)],
        ));
    }
    Ok(ActiveMod {
        folder,
        dir,
        title,
        definition: info,
    })
}

/// The folder a launch asks for: its switch's, else config.toml's where
/// `config_counts`.
fn wanted<'a>(
    paths: &'a PathsConfig,
    switch: Option<&'a ModSwitch>,
    config_counts: bool,
) -> Option<&'a str> {
    match switch {
        Some(ModSwitch::Use(folder) | ModSwitch::Picture { folder, .. }) => Some(folder.as_str()),
        Some(ModSwitch::NoMod) => None,
        None if config_counts => paths.mod_name(),
        None => None,
    }
}

/// Resolve the same selected mod as game startup without claiming its start
/// record. Probes return a bad selection as an error, never a stock report.
pub(crate) fn launch_mod(
    paths: &PathsConfig,
    switch: Option<&ModSwitch>,
) -> Result<Option<ActiveMod>, String> {
    wanted(paths, switch, true)
        .map(|wanted| resolve(paths, wanted, None))
        .transpose()
}

/// One resource decision for startup, the probe and map generation.
pub(crate) fn resources_for(
    active: Option<&ActiveMod>,
    base: &IniRootConfig,
    media_mode: MediaArchiveMode,
    setting: AresSetting,
    kratos: crate::util::kratos_launch::KratosSetting,
) -> Result<
    (
        ResourceConfig,
        AresSetting,
        crate::util::kratos_launch::KratosSetting,
    ),
    String,
> {
    let resources = match active {
        Some(active) => crate::assets::asset_manager::mod_resources_for_media(
            &active.dir,
            &active.definition,
            base,
            media_mode,
        )
        .map_err(|error| format!("{}: {error}", active.title))?,
        None => ResourceConfig::from_ini(base.clone()),
    };
    let setting = resources
        .effective_ares(setting)
        .map_err(|error| match active {
            Some(active) => format!("{}: {error}", active.title),
            None => error,
        })?;
    let kratos = resources
        .effective_kratos(kratos)
        .map_err(|error| match active {
            Some(active) => format!("{}: {error}", active.title),
            None => error,
        })?;
    Ok((resources, setting, kratos))
}

/// One line of the Mods screen: a folder in `Mods`, or the original game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The folder's name in `Mods`; `None` is the original game.
    pub(crate) folder: Option<String>,
    /// `mod.ini`'s `Name=` and `Version=`, else the folder's name. Empty for
    /// the original game: [`Listed::title`] names it in the language in use.
    title: String,
    pub(crate) author: Option<String>,
    about: Option<String>,
    pub(crate) terms: Option<String>,
    /// The VERA20K version the mod needs, when this one is older and so
    /// cannot play it.
    pub(crate) needs: Option<String>,
}

impl Listed {
    /// The name the row shows.
    pub(crate) fn title(&self) -> std::borrow::Cow<'_, str> {
        match self.folder {
            Some(_) => self.title.as_str().into(),
            None => crate::i18n::tr("VERA:NoMod").into(),
        }
    }

    /// What the mod is, in its maker's words, or the game's for the original.
    pub(crate) fn about(&self) -> Option<std::borrow::Cow<'_, str>> {
        match self.folder {
            Some(_) => self.about.as_deref().map(Into::into),
            None => Some(crate::i18n::tr("VERA:NoModAbout").into()),
        }
    }
}

/// What the Mods screen lists: the original game, then every folder in `Mods`
/// by the name it shows. A packaged mod can supply more metadata at launch.
pub(crate) fn installed(paths: &PathsConfig) -> Vec<Listed> {
    let folders = crate::util::case_insensitive_path::native_listing(&paths.mods_dir());
    let mut mods: Vec<Listed> = folders
        .unwrap_or_default()
        .into_iter()
        .filter(|path| file_system::is_dir(path))
        .filter_map(|dir| {
            // A name that is not Unicode text cannot be written to config.toml.
            let folder = dir.file_name()?.to_str()?.to_owned();
            if left_by_a_system(&folder) {
                return None;
            }
            let info = ModDefinition::read(&dir).unwrap_or_default();
            Some(Listed {
                title: info.title(&folder),
                folder: Some(folder),
                author: info.author,
                about: info.about,
                terms: info.terms,
                needs: info
                    .needs
                    .filter(|needs| !version_serves(env!("CARGO_PKG_VERSION"), needs)),
            })
        })
        .collect();
    // Folders of one name keep the listing's order.
    mods.sort_by_cached_key(|listed| listed.title.to_lowercase());
    let original = Listed {
        folder: None,
        title: String::new(),
        author: None,
        about: None,
        terms: None,
        needs: None,
    };
    std::iter::once(original).chain(mods).collect()
}

/// What the Mods page says under its one row while `Mods` holds no mod: where
/// a mod goes, or how to import one in the desktop game.
pub(crate) fn none_installed_hint(rows: &[Listed]) -> Option<String> {
    if rows.iter().any(|row| row.folder.is_some()) {
        return None;
    }
    let key = if cfg!(any(windows, target_os = "macos", target_os = "linux")) {
        "VERA:ModsAddHint"
    } else {
        "VERA:ModsNoneYet"
    };
    Some(crate::i18n::tr(key))
}

/// Show the `Mods` folder in the system's file manager, made first if it has
/// gone. Where no file manager could be started, the folder's path, for the
/// player to find it by hand.
pub(crate) fn open_folder(paths: &PathsConfig) -> Result<(), PathBuf> {
    let mods_dir = paths.mods_dir();
    prepare_folder(&mods_dir);
    if crate::app::web_link::open_folder(&mods_dir) {
        Ok(())
    } else {
        Err(mods_dir)
    }
}

/// A name that file managers and tools leave in folders, never a mod's own.
pub(crate) fn left_by_a_system(name: &str) -> bool {
    name.starts_with('.')
        // `__MACOSX`: what a zip made on a Mac leaves when Windows unpacks it.
        || ["Thumbs.db", "desktop.ini", "__MACOSX"]
            .iter()
            .any(|left| name.eq_ignore_ascii_case(left))
}

impl Mods {
    /// Keep the Mods screen's choice for the next start: `folder`, or the
    /// original game, as `[paths] mod` in the config.toml this process reads
    /// ([`write_choice`]).
    pub(crate) fn keep_choice(
        &mut self,
        paths: &PathsConfig,
        folder: Option<&str>,
    ) -> std::io::Result<()> {
        let config = crate::util::config::GameConfig::path()
            .ok_or_else(|| std::io::Error::other("config.toml has no place"))?;
        self.keep_choice_in(&config, paths, folder)
    }

    fn keep_choice_in(
        &mut self,
        config: &Path,
        paths: &PathsConfig,
        folder: Option<&str>,
    ) -> std::io::Result<()> {
        write_choice(config, paths, folder)?;
        self.kept = folder.map(str::to_owned);
        Ok(())
    }
}

/// `folder`, or the original game, as `[paths] mod` in `config`. The rest of
/// the file stays as it is.
fn write_choice(config: &Path, paths: &PathsConfig, folder: Option<&str>) -> std::io::Result<()> {
    use crate::util::config::set_paths_key;
    let text = match file_system::read_to_string(config) {
        Ok(text) => text,
        // A game run from the game folder has no config.toml; a new one must
        // name that folder to be read at all.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let ra2_dir = paths.ra2_dir.to_str().ok_or_else(|| {
                std::io::Error::other("the game folder's path is not Unicode text")
            })?;
            set_paths_key("", "ra2_dir", ra2_dir)
        }
        Err(error) => return Err(error),
    };
    // A blank name is no mod (`PathsConfig::mod_name`).
    file_system::write(
        config,
        set_paths_key(&text, "mod", folder.unwrap_or_default()),
    )
}

/// A run's hold on `mod-start.txt`: the file names the mod being started and
/// stays locked by the copy of the game that wrote it, so a later start can
/// tell a start that died (the name, held by nothing) from a copy that is
/// still starting beside it (the file, locked).
struct StartRecord {
    path: PathBuf,
    locked: std::fs::File,
}

impl StartRecord {
    /// The start has passed. The name goes while the file is still held, so
    /// no copy starting this instant reads it as a start that died.
    fn clear(self) {
        let _ = self.locked.set_len(0);
        drop(self.locked);
        let _ = file_system::remove_file(&self.path);
    }
}

/// What `mod-start.txt` says to a start with the mod in `folder`.
enum Claim {
    /// This run now holds the record.
    Held(StartRecord),
    /// Another running copy holds it: nothing has failed.
    Elsewhere,
    /// It named this mod and nothing held it: the start that wrote it died.
    /// The record is gone, so the next start tries the mod again.
    Died,
}

fn claim(path: &Path, folder: &str) -> std::io::Result<Claim> {
    use std::io::{Read, Seek, Write};
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(Claim::Elsewhere),
        Err(std::fs::TryLockError::Error(error)) => return Err(error),
    }
    // A record is one folder's name; anything longer is not one.
    let mut named = Vec::new();
    (&mut file).take(1024).read_to_end(&mut named)?;
    if String::from_utf8_lossy(&named).trim() == folder {
        drop(file);
        let _ = file_system::remove_file(path);
        return Ok(Claim::Died);
    }
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(folder.as_bytes())?;
    file.flush()?;
    Ok(Claim::Held(StartRecord {
        path: path.to_owned(),
        locked: file,
    }))
}

/// Decide this launch's mod.
///
/// `hidden` is a run with a sealed set-up (a capture, a map picture): it
/// reads no choice from config.toml, as it reads no VERA.INI, and uses a mod
/// only when a switch names one.
pub(crate) fn begin(paths: &PathsConfig, switch: Option<&ModSwitch>, hidden: bool) -> Mods {
    let mut mods = Mods {
        kept: paths.mod_name().map(str::to_owned),
        ..Mods::default()
    };
    if !hidden && HAS_FOLDER {
        prepare_folder(&paths.mods_dir());
    }
    let Some(wanted) = wanted(paths, switch, !hidden) else {
        return mods;
    };
    let prepared = match switch {
        Some(ModSwitch::Picture { prepared, .. }) if hidden => Some(prepared.as_path()),
        _ => None,
    };
    let active = match resolve(paths, wanted, prepared) {
        Ok(active) => active,
        Err(notice) => {
            mods.notice = Some(notice);
            return mods;
        }
    };
    if !hidden && HAS_FOLDER {
        let record = paths.settings_dir().join(START_RECORD);
        match claim(&record, &active.folder) {
            Ok(Claim::Held(held)) => mods.record = Some(held),
            Ok(Claim::Elsewhere) => {}
            Ok(Claim::Died) => {
                log::warn!(
                    "Mod {} did not finish its last start; playing without it once",
                    active.folder
                );
                mods.notice = Some(crate::i18n::tr_fill(
                    "VERA:ModSkipped",
                    &[("mod", &active.title)],
                ));
                return mods;
            }
            // Without the record the mod still plays; only the way out of a
            // mod that stops start-up is missing.
            Err(error) => log::warn!("Could not keep {}: {error}", record.display()),
        }
    }
    log::info!("Mod in use: {} ({})", active.title, active.dir.display());
    mods.active = Some(active);
    mods
}

/// What a point of the run makes of a start with a mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// It passed: the record goes.
    Passed,
    /// It failed: the record stays for the next start to find.
    Failed,
    /// Not known yet.
    Open,
}

/// Loading is over. A start whose mod did not load has failed. One that goes
/// straight into a match (`-SPAWN`, a replay, the developer's quick play) has
/// no menu to wait for and has passed; any other waits for the menu, where
/// the mod's own menu art and movie have yet to draw.
fn after_loading(error_card: bool, rules_loaded: bool, straight_to_match: bool) -> Verdict {
    if error_card || !rules_loaded {
        Verdict::Failed
    } else if straight_to_match {
        Verdict::Passed
    } else {
        Verdict::Open
    }
}

/// The game is left in the ordinary way. A start still on its way to the menu
/// did not fail, the player closed it; one that ended on the error card did,
/// whenever the card came up, and Quit is the card's only way out.
fn on_leaving(error_card: bool) -> Verdict {
    if error_card {
        Verdict::Failed
    } else {
        Verdict::Passed
    }
}

/// Loading is over ([`after_loading`]); `external_launch` is `-SPAWN` or a
/// replay. A mod that did not load stays on record, and the player is told
/// what to do.
pub(crate) fn finish_start(
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    external_launch: bool,
) {
    let mods = &frontend.mods;
    let Some(active) = mods.active.as_ref().filter(|_| mods.record.is_some()) else {
        return;
    };
    let error_card = frontend.main_menu_shell_error.is_some();
    let straight_to_match =
        external_launch || frontend.screen != crate::ui::game_screen::GameScreen::MainMenu;
    let rules_loaded = process_assets.has_native_rules();
    match after_loading(error_card, rules_loaded, straight_to_match) {
        Verdict::Passed => started(frontend),
        Verdict::Open => {}
        Verdict::Failed => {
            log::warn!(
                "Mod {} did not load; the next start is without it",
                active.folder
            );
            // The error card says it for itself (`App::render_shell_error`).
            if !error_card {
                frontend.mods.notice = Some(start_failed_text(&active.title));
            }
            // Let go of the file and leave its name in it.
            frontend.mods.record = None;
        }
    }
}

/// The start with a mod has passed: its record goes.
fn started(frontend: &mut crate::app::frontend::state::FrontendState) {
    if let Some(record) = frontend.mods.record.take() {
        record.clear();
    }
}

/// The game is left in the ordinary way ([`on_leaving`]).
pub(crate) fn left(frontend: &mut crate::app::frontend::state::FrontendState) {
    if on_leaving(frontend.main_menu_shell_error.is_some()) == Verdict::Passed {
        started(frontend);
    }
}

/// What a start that failed with the mod `title` tells the player to do.
pub(crate) fn start_failed_text(title: &str) -> String {
    crate::i18n::tr_fill("VERA:ModStartFailed", &[("mod", &title)])
}

/// Once the main menu has been at rest for [`MENU_SETTLE`]: a start with a
/// mod has passed, and a mod that is not in use, or a VERARULES.INI that is
/// no longer read, is explained. Returns when to
/// look again while that is still to come.
pub(crate) fn poll(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) -> Option<Instant> {
    let mods = &frontend.mods;
    if mods.record.is_none() && mods.notice.is_none() && mods.rules_file_notice.is_none() {
        return None;
    }
    if !crate::app::state::main_menu_at_rest(platform, renderer, frontend, match_state, persistence)
    {
        frontend.mods.menu_rest_since = None;
        return None;
    }
    let now = Instant::now();
    let due = *frontend.mods.menu_rest_since.get_or_insert(now) + MENU_SETTLE;
    if now < due {
        return Some(due);
    }
    started(frontend);
    let mods = &mut frontend.mods;
    let text = match (mods.notice.take(), mods.rules_file_notice.take()) {
        (Some(first), Some(second)) => Some(format!("{first}\n\n{second}")),
        (first, second) => first.or(second),
    };
    if let Some(text) = text {
        crate::app::App::open_shell_notice(
            &platform.window,
            renderer,
            frontend,
            process_assets,
            &persistence.options_profile,
            text,
        );
    }
    None
}

/// Make `Mods` and its README. The folder is the player's: nothing else in
/// it is touched, and a failure only goes to the log.
pub(crate) fn prepare_folder(mods_dir: &Path) {
    let mut text = crate::i18n::tr("VERA:ModsFolderReadme");
    if cfg!(windows) {
        // Notepad before Windows 10 1809 needs both to show the text.
        text = format!("\u{feff}{}", text.replace('\n', "\r\n"));
    }
    let readme = mods_dir.join(README);
    let made = file_system::create_dir_all(mods_dir).and_then(|()| {
        if file_system::read(&readme).is_ok_and(|kept| kept == text.as_bytes()) {
            Ok(())
        } else {
            file_system::write(&readme, &text)
        }
    });
    if let Err(error) = made {
        log::warn!("Could not prepare {}: {error}", mods_dir.display());
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn a_mod_id_is_made_once_and_survives_a_rename() {
        let root = std::env::temp_dir().join(format!("vera20k-mod-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("Old Name");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(mod_id(&dir), None);
        let id = ensure_mod_id(&dir).expect("an id");
        assert_eq!(ensure_mod_id(&dir).as_deref(), Some(id.as_str()));
        let renamed = root.join("New Name");
        std::fs::rename(&dir, &renamed).unwrap();
        assert_eq!(mod_id(&renamed).as_deref(), Some(id.as_str()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_launcher_entry_picks_a_mod_folder_and_nothing_else() {
        assert_eq!(
            launch_entry_switch("mod:Winter War"),
            Some(ModSwitch::Use("Winter War".into()))
        );
        assert_eq!(
            launch_entry_switch("mod:  spaced  "),
            Some(ModSwitch::Use("spaced".into()))
        );
        assert_eq!(launch_entry_switch("mod:"), None);
        assert_eq!(launch_entry_switch(""), None);
        assert_eq!(launch_entry_switch("profile:work"), None);
        assert_eq!(launch_entry_switch("Winter War"), None);
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// A settings folder with `Mods/Winter War` in it.
    fn settings(label: &str) -> (PathBuf, PathsConfig) {
        let root = std::env::temp_dir().join(format!("vera-mods-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Mods").join("Winter War")).unwrap();
        let config = format!(
            "[paths]\nra2_dir = '{}'\nsettings_dir = '{}'\nmod = 'winter war'\n",
            root.join("game").display(),
            root.display()
        );
        let path = root.join("config.toml");
        std::fs::write(&path, config).unwrap();
        let paths = crate::util::config::GameConfig::load_from(&root, &root.join("vera20k"))
            .unwrap()
            .paths;
        (root, paths)
    }

    #[test]
    fn the_switch_leaves_the_other_arguments_and_keeps_its_value_from_them() {
        let (switch, rest) = take_switch(os(&["-WIN", "--mod", "my-cd-mod", "-SPAWN"])).unwrap();
        assert_eq!(switch, Some(ModSwitch::Use("my-cd-mod".into())));
        assert_eq!(rest, os(&["-WIN", "-SPAWN"]));
        assert_eq!(
            take_switch(os(&["--no-mod"])).unwrap(),
            (Some(ModSwitch::NoMod), Vec::new())
        );
        assert!(take_switch(os(&["--mod"])).is_err());
        assert!(take_switch(os(&["--mod", "a", "--no-mod"])).is_err());
    }

    #[test]
    fn a_mod_whose_last_start_died_is_skipped_once() {
        let (root, paths) = settings("record");
        let record = root.join(START_RECORD);

        let first = begin(&paths, None, false);
        assert_eq!(first.active.as_ref().unwrap().folder, "Winter War");
        assert_eq!(
            first.dir(),
            Some(root.join("Mods").join("Winter War").as_path())
        );
        assert!(first.record.is_some() && root.join("Mods").join(README).is_file());

        // A second copy started beside it has no failed start to go by, and
        // a start without a mod leaves the record to the copy that holds it.
        let beside = begin(&paths, None, false);
        assert!(beside.active.is_some() && beside.record.is_none() && beside.notice.is_none());
        assert!(
            begin(&paths, Some(&ModSwitch::NoMod), false)
                .active
                .is_none()
        );

        // The first copy dies before the menu: the next start is without the
        // mod, once.
        drop((first, beside));
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "Winter War");
        let second = begin(&paths, None, false);
        assert!(second.active.is_none() && second.notice.is_some());
        assert!(!record.exists());
        let third = begin(&paths, None, false);
        assert!(third.active.is_some());

        // A run the game starts for itself takes no choice from config.toml
        // and never holds the record.
        assert!(begin(&paths, None, true).active.is_none());
        let told = begin(&paths, Some(&ModSwitch::Use("WINTER WAR".into())), true);
        assert_eq!(told.child_args(), os(&["--mod", "Winter War"]));
        assert!(told.record.is_none());

        // A start that passed leaves nothing behind.
        third.record.unwrap().clear();
        assert!(!record.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_start_that_ends_on_the_error_card_stays_on_record() {
        // Loaded, then the card at the first menu frame, then Quit.
        assert_eq!(after_loading(false, true, false), Verdict::Open);
        assert_eq!(on_leaving(true), Verdict::Failed);
        // Closed on the way to a menu that showed no card.
        assert_eq!(on_leaving(false), Verdict::Passed);
        // A launch straight into a match passes once it has loaded, unless
        // loading failed.
        assert_eq!(after_loading(false, true, true), Verdict::Passed);
        assert_eq!(after_loading(true, true, true), Verdict::Failed);
        assert_eq!(after_loading(false, false, false), Verdict::Failed);
    }

    #[test]
    fn a_missing_folder_or_a_newer_need_plays_the_original_and_says_so() {
        let (root, paths) = settings("refused");
        for name in ["Summer", "..", "Winter War/sub", ""] {
            let refused = begin(&paths, Some(&ModSwitch::Use(name.into())), false);
            assert!(
                refused.active.is_none() && refused.refusal().is_some(),
                "{name:?}"
            );
        }
        // No line end after the last line, and a name outside Latin-1.
        let ini = root.join("Mods").join("Winter War").join("MOD.INI");
        std::fs::write(&ini, "[mod]\nName=冬季战争\nVersion = 1.2\nNeeds=999999.0").unwrap();
        let newer = begin(&paths, None, false);
        assert!(newer.active.is_none() && newer.refusal().is_some());
        assert!(!root.join(START_RECORD).exists());

        std::fs::write(
            &ini,
            "[Mod]\nName=冬季战争\nVersion = 1.2\nNeeds=0.1 ; any\n",
        )
        .unwrap();
        let told = ModSwitch::Use("Winter War".into());
        assert_eq!(
            begin(&paths, Some(&told), true).active.unwrap().title,
            "冬季战争 1.2"
        );
        // A name saved in another encoding is not shown as boxes.
        std::fs::write(&ini, b"[Mod]\nName=\xb6\xac\xbc\xbe\nVersion=1.2\n").unwrap();
        assert_eq!(
            begin(&paths, Some(&told), true).active.unwrap().title,
            "Winter War 1.2"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_mods_screen_lists_the_original_game_then_each_folder_by_its_shown_name() {
        let (root, paths) = settings("listed");
        let mods = root.join("Mods");
        std::fs::write(
            mods.join("Winter War").join("mod.ini"),
            "[Mod]\nName=Zebra\nVersion=2\nAuthor=Frostbyte\nAbout=Snow units.\nTerms=Ask first.\n",
        )
        .unwrap();
        // No mod.ini: listed by its folder's name. One that needs a later
        // version is listed too, with what it needs.
        std::fs::create_dir_all(mods.join("alpha")).unwrap();
        std::fs::create_dir_all(mods.join("Later")).unwrap();
        std::fs::write(mods.join("Later").join("mod.ini"), "[Mod]\nNeeds=999999\n").unwrap();
        // Not mods: a file, and what a system leaves behind.
        std::fs::write(mods.join("notes.txt"), "x").unwrap();
        std::fs::create_dir_all(mods.join(".git")).unwrap();

        let listed = installed(&paths);
        let shown: Vec<_> = listed
            .iter()
            .map(|row| (row.folder.as_deref(), row.title()))
            .collect();
        assert_eq!(shown[0].0, None);
        assert_eq!(
            shown[1..],
            [
                (Some("alpha"), "alpha".into()),
                (Some("Later"), "Later".into()),
                (Some("Winter War"), "Zebra 2".into())
            ]
        );
        assert_eq!(listed[2].needs.as_deref(), Some("999999"));
        let zebra = &listed[3];
        assert_eq!(
            (
                zebra.author.as_deref(),
                zebra.about().as_deref(),
                zebra.terms.as_deref()
            ),
            (Some("Frostbyte"), Some("Snow units."), Some("Ask first."))
        );

        // Use This Mod changes to the picked row, unless this version cannot
        // play it, or this run plays it and config.toml asks for it too.
        let told = ModSwitch::Use("WINTER WAR".into());
        let mut run = begin(&paths, Some(&told), true);
        run.page = Some(listed.clone());
        assert!(run.in_use(&listed[3]) && run.switch_to(Some(3)).is_none());
        assert!(run.switch_to(Some(2)).is_none(), "needs a later version");
        assert!(run.switch_to(None).is_none());
        assert_eq!(
            run.switch_to(Some(0)).map(|row| row.folder.as_deref()),
            Some(None)
        );
        assert_eq!(
            run.switch_to(Some(1)).map(|row| row.title()),
            Some("alpha".into())
        );

        // config.toml asks for Winter War and this run plays the original
        // (a switch, a missing folder, a start that died): No mod, though in
        // use, still takes the kept choice back.
        let mut original = begin(&paths, Some(&ModSwitch::NoMod), true);
        original.page = Some(listed.clone());
        assert!(original.in_use(&listed[0]));
        assert_eq!(
            original.switch_to(Some(0)).map(|row| row.folder.as_deref()),
            Some(None)
        );
        // Kept, there is nothing left for the button to do.
        original
            .keep_choice_in(&root.join("config.toml"), &paths, None)
            .unwrap();
        assert!(original.switch_to(Some(0)).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A Mods folder with only its README and what a system leaves there
    /// shows how to add a mod, until the player has one.
    #[test]
    fn an_empty_mods_folder_says_how_to_add_one() {
        let (root, paths) = settings("empty");
        let mods = root.join("Mods");
        std::fs::remove_dir_all(mods.join("Winter War")).unwrap();
        prepare_folder(&mods);
        std::fs::create_dir_all(mods.join("__MACOSX")).unwrap();
        let hint = none_installed_hint(&installed(&paths)).expect("an empty Mods folder");
        assert!(hint.starts_with("No mods yet."), "{hint}");
        assert_eq!(
            hint.contains("Add Mod"),
            cfg!(any(windows, target_os = "macos", target_os = "linux")),
            "{hint}"
        );
        std::fs::create_dir_all(mods.join("Winter War")).unwrap();
        assert_eq!(none_installed_hint(&installed(&paths)), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_menus_choice_is_kept_where_the_next_start_reads_it() {
        let (root, paths) = settings("choice");
        let config = root.join("config.toml");
        let load = || {
            crate::util::config::GameConfig::load_from(&root, &root.join("vera20k"))
                .unwrap()
                .paths
        };
        write_choice(&config, &paths, Some("Summer \"1\"")).unwrap();
        assert_eq!(load().mod_name(), Some("Summer \"1\""));
        // The original game is a blank name; the rest of the file stays.
        write_choice(&config, &paths, None).unwrap();
        assert_eq!(load().mod_name(), None);
        assert_eq!(load().ra2_dir, paths.ra2_dir);
        assert_eq!(
            std::fs::read_to_string(&config)
                .unwrap()
                .matches("mod =")
                .count(),
            1
        );

        // A game run from its game folder has no config.toml: the new one
        // names that folder, so the next start still finds the game.
        std::fs::remove_file(&config).unwrap();
        write_choice(&config, &paths, Some("Winter War")).unwrap();
        let loaded = load();
        assert_eq!(loaded.mod_name(), Some("Winter War"));
        assert_eq!(loaded.ra2_dir, paths.ra2_dir);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_needed_version_compares_by_number_and_an_unreadable_one_refuses() {
        assert!(version_serves("0.2.10", "0.2.10"));
        assert!(version_serves("0.2.10", "0.2.9"));
        assert!(version_serves("0.3.0", "0.3"));
        assert!(!version_serves("0.2.10", "0.2.11"));
        assert!(!version_serves("0.2.10", "0.3"));
        for unreadable in ["", "0.2.x", "1.2.3.4", "0..1", "v1"] {
            assert!(!version_serves("0.2.10", unreadable), "{unreadable:?}");
        }
        assert!(version_serves("0.3.0-dev", "9.0"));
    }

    #[test]
    fn selected_manifest_reaches_the_loader_and_frozen_recovery() {
        use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};
        let (root, paths) = settings("manifest-loader");
        let retail = audio_test_install("manifest-loader");
        let dir = paths.mods_dir().join("Winter War");
        for (name, text) in [
            ("storm-rules.ini", "[General]\nBuildSpeed=.7\n"),
            ("storm-art.ini", "[TEST]\nVoxel=yes\n"),
            ("storm-ai.ini", "[Marker]\nValue=Storm\n"),
            (
                "mod.ini",
                "[Mod]\nName=Storm\n[Files]\nRules=storm-rules.ini\nArt=storm-art.ini\nAI=storm-ai.ini\nModes=storm-modes.ini\nMapCatalog=storm-maps.pkt\n[Archives]\nExpansionPrefix=storm\n[Extensions]\nAres=yes\n",
            ),
        ] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut config =
            crate::util::config::GameConfig::load_from(&root, &root.join("vera20k")).unwrap();
        config.paths.ra2_dir = retail.path().to_owned();
        let mut startup = begin(&config.paths, None, false);
        let (selected, ares, _) = startup.select_resources(
            &config.ini,
            MediaArchiveMode::STOCK_DIGITAL,
            AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
        );
        assert_eq!(ares, AresSetting::On);
        let (mut process, _, _) = crate::app::spawn_probe::load_process_sources(
            &config,
            Default::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            launch_mod(&config.paths, None).unwrap(),
            AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            false,
        )
        .unwrap();
        let assets = process.manager().unwrap();
        assert_eq!(assets.ini_roots().rules(), "storm-rules.ini");
        assert_eq!(assets.ini_roots().modes(), "storm-modes.ini");
        assert_eq!(assets.ini_roots().map_catalog(), "storm-maps.pkt");
        assert_eq!(assets.archive_names(), &selected.archives);
        assert_eq!(assets.ares_setting(), ares);
        assert!(
            process
                .native_rules()
                .unwrap()
                .fixed_art()
                .section_or_empty("TEST")
                .read_bool("Voxel", false)
        );
        // A changed manifest cannot change a running game's recovery choices.
        std::fs::write(
            dir.join("mod.ini"),
            "[Files]\nRules=missing.ini\n[Archives]\nExpansionPrefix=later\n",
        )
        .unwrap();
        drop(process.lease_for_loading().unwrap());
        process.note_lease_ended_without_return();
        let recovered = process.reconstruct_manager(retail.path()).unwrap();
        assert_eq!(recovered.ini_roots().rules(), "storm-rules.ini");
        assert_eq!(recovered.archive_names(), &selected.archives);
        assert_eq!(recovered.ares_setting(), AresSetting::On);
        drop(startup);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn layered_mod_recovery_keeps_the_files_selected_at_launch() {
        use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};

        let (root, paths) = settings("layered-launch");
        let retail = audio_test_install("layered-launch");
        let folder = paths.mods_dir().join("Winter War");
        let base = folder.join("01 Base");
        let patch = folder.join("02 Patch");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::create_dir_all(&patch).unwrap();
        for (name, content) in [
            ("rulesmd.ini", "[General]\nBuildSpeed=.7\n"),
            ("artmd.ini", "[UNIT]\nVoxel=no\n"),
            ("aimd.ini", "[AI]\nValue=1\n"),
        ] {
            std::fs::write(base.join(name), content).unwrap();
        }
        let patch_art = patch.join("ARTMD.INI");
        let patched = b"[UNIT]\nVoxel=yes\n";
        std::fs::write(&patch_art, patched).unwrap();
        let mut config =
            crate::util::config::GameConfig::load_from(&root, &root.join("vera20k")).unwrap();
        config.paths.ra2_dir = retail.path().to_owned();
        let (mut process, _, _) = crate::app::spawn_probe::load_process_sources(
            &config,
            Default::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            launch_mod(&config.paths, None).unwrap(),
            AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            false,
        )
        .unwrap();
        assert_eq!(
            process.manager().unwrap().get("artmd.ini").as_deref(),
            Some(patched.as_slice())
        );

        std::fs::remove_file(patch_art).unwrap();
        drop(process.lease_for_loading().unwrap());
        process.note_lease_ended_without_return();
        let recovered = process.reconstruct_manager(retail.path()).unwrap();
        assert_eq!(
            recovered.get("artmd.ini").as_deref(),
            Some(patched.as_slice())
        );
        assert!(!folder.join("artmd.ini").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refused_or_unselected_manifests_leave_the_base_resources() {
        let (root, paths) = settings("manifest-refusal");
        let manifest = paths.mods_dir().join("Winter War").join("mod.ini");
        let base = IniRootConfig {
            sound: Some("host-sound.ini".into()),
            ..Default::default()
        };
        std::fs::write(
            &manifest,
            "[Files]\nRules=storm.ini\n[Archives]\nExpansionPrefix=storm\n[Extensions]\nAres=yes\n",
        )
        .unwrap();
        let mut selected = begin(&paths, None, false);
        let (resources, setting, _) = selected.select_resources(
            &base,
            MediaArchiveMode::STOCK_DIGITAL,
            AresSetting::Off,
            crate::util::kratos_launch::KratosSetting::Auto,
        );
        assert!(selected.active.is_none());
        assert!(
            selected
                .notice
                .as_deref()
                .unwrap()
                .contains("requires Ares")
        );
        assert!(!root.join(START_RECORD).exists());
        assert_eq!(resources, ResourceConfig::from_ini(base.clone()));
        assert_eq!(setting, AresSetting::Off);
        let selected = launch_mod(&paths, None).unwrap();
        let (resources, setting, _) = resources_for(
            selected.as_ref(),
            &base,
            MediaArchiveMode::STOCK_DIGITAL,
            AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
        )
        .unwrap();
        assert_eq!(setting, AresSetting::On);
        assert_eq!(
            resources.ini.sound, None,
            "a declared Files section starts from stock"
        );
        let mut original = begin(&paths, Some(&ModSwitch::NoMod), true);
        assert_eq!(
            original.select_resources(
                &base,
                MediaArchiveMode::STOCK_DIGITAL,
                AresSetting::Auto,
                crate::util::kratos_launch::KratosSetting::Auto
            ),
            (
                ResourceConfig::from_ini(base.clone()),
                AresSetting::Auto,
                crate::util::kratos_launch::KratosSetting::Auto
            )
        );
        std::fs::write(&manifest, "[Mod]\nName=Metadata only\n").unwrap();
        let selected = launch_mod(&paths, None).unwrap();
        assert_eq!(
            resources_for(
                selected.as_ref(),
                &base,
                MediaArchiveMode::STOCK_DIGITAL,
                AresSetting::Auto,
                crate::util::kratos_launch::KratosSetting::Auto
            )
            .unwrap()
            .0
            .ini,
            base
        );
        std::fs::write(&manifest, "[Files]\nRules=../outside.ini\n").unwrap();
        assert!(launch_mod(&paths, None).unwrap_err().contains("rules"));
        let refused = begin(&paths, None, false);
        assert!(refused.active.is_none() && refused.notice.is_some());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn loading_declarations_change_agreement_but_display_metadata_does_not() {
        use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};
        let (root, paths) = settings("manifest-agreement");
        let retail = audio_test_install("manifest-agreement");
        let dir = paths.mods_dir().join("Winter War");
        for (name, text) in [
            ("one-rules.ini", "[General]\nBuildSpeed=.7\n"),
            ("two-rules.ini", "[General]\nBuildSpeed=.7\n"),
            ("artmd.ini", "[TEST]\nVoxel=yes\n"),
            ("aimd.ini", "[Marker]\nValue=Storm\n"),
        ] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut config =
            crate::util::config::GameConfig::load_from(&root, &root.join("vera20k")).unwrap();
        config.paths.ra2_dir = retail.path().to_owned();
        let start = |title, rules| {
            std::fs::write(
                dir.join("mod.ini"),
                format!("[Mod]\nName={title}\n[Files]\nRules={rules}\n"),
            )
            .unwrap();
            crate::app::spawn_probe::load_process_sources(
                &config,
                Default::default(),
                MediaArchiveMode::STOCK_DIGITAL,
                launch_mod(&config.paths, None).unwrap(),
                AresSetting::Auto,
                crate::util::kratos_launch::KratosSetting::Auto,
                false,
            )
            .unwrap()
            .0
        };
        let first = start("First title", "one-rules.ini");
        let digest = first.multiplayer_rules_digest("").unwrap();
        let metadata_only = start("New title", "one-rules.ini");
        assert_eq!(digest, metadata_only.multiplayer_rules_digest("").unwrap());
        let other_selection = start("New title", "two-rules.ini");
        assert_ne!(
            digest,
            other_selection.multiplayer_rules_digest("").unwrap()
        );
        assert_eq!(
            digest,
            first.multiplayer_rules_digest("").unwrap(),
            "a running game retains its loading declaration"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
