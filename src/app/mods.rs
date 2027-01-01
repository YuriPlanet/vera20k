//! Mods: a folder of a player's own files, read on top of the game folder.
//!
//! VERA-only. gamemd has one folder, and a mod is copied into it. Here each
//! mod is a subfolder of `Mods` in the settings folder (docs/en/modding.md), and
//! the one in use reads as if its files had been copied on top of the game
//! folder ([`AssetManager::with_mod`], `map::source::set_mod_dir`). With no
//! mod in use the asset manager skips an installed `ares.mix`, so the
//! original game does not depend on whether the installation also has Ares.
//!
//! This module decides which mod a launch uses: the `--mod <folder>` or
//! `--no-mod` switch, else VERA.INI's `[Paths] Mod`. A choice that cannot
//! be used never stops the game: the launch plays the original and the main
//! menu says why.
//!
//! The Mods page (`app::shell_mods`) shows what `Mods` holds ([`installed`])
//! and writes that line for the next start ([`Mods::keep_order`]); the game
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

use crate::assets::asset_manager::MediaArchiveMode;
use crate::assets::mod_definition::{ModDefinition, ResourceConfig};
use crate::util::ares_launch::AresSetting;
use crate::util::config::{MixChange, ModMix, PathsConfig, replace_folder};
use crate::util::file_system;
use crate::util::ini_roots::IniRootConfig;
use crate::util::mod_package::ModFolder;
use crate::util::time::{Duration, Instant};

const USE_SWITCH: &str = "--mod";
const NO_MOD_SWITCH: &str = "--no-mod";
const README: &str = "README.txt";
const START_RECORD: &str = "mod-start.txt";
/// How long the main menu has been at rest when a start with a mod counts as
/// good: its first frames, with the mod's own menu art and movie, have drawn.
const MENU_SETTLE: Duration = Duration::from_secs(2);

/// A launch switch's choice, which takes the place of VERA.INI's.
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
/// `android/src/lib.rs`). A dot-file: a mod's digest skips it
/// ([`left_by_a_system`]).
#[cfg(any(target_os = "android", test))]
const MOD_ID_FILE: &str = ".vera20k-mod-id";

/// A client module in the active mod or mix can use Allow Automation
/// independently of player-installed co-pilots.
pub fn has_client_module(dir: &Path) -> bool {
    crate::util::case_insensitive_path::find(dir, "ui.wasm").is_some_and(file_system::is_file)
        || crate::util::multi_mod_manifest::WasmOrderManifest::read_from_mod_dir(dir)
            .is_ok_and(|order| {
                order.is_some_and(|order| {
                    order.ui.iter().any(|layer| file_system::is_file(dir.join(&layer.relative_path)))
                })
            })
}

/// Android: `dir`'s stable id, or `None` when it has none.
#[cfg(any(target_os = "android", test))]
pub fn mod_id(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(MOD_ID_FILE)).ok()?;
    let id = text.trim();
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit())).then(|| id.to_owned())
}

/// Android: writes a stable id into `dir` when it has none, and returns it.
#[cfg(any(target_os = "android", test))]
pub fn ensure_mod_id(dir: &Path) -> Option<String> {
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
/// nothing. Android shortcuts pass it as an intent extra (`docs/en/android.md`).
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
pub struct ActiveMod {
    /// Its folder's name in `Mods`, as the file system spells it.
    pub folder: String,
    pub dir: ModFolder,
    /// What the player is shown: `mod.ini`'s `Name=` and `Version=`, else the
    /// folder's name.
    pub title: String,
    definition: ModDefinition,
}

impl ActiveMod {
    pub(crate) fn new(
        folder: String,
        dir: ModFolder,
        title: String,
        definition: ModDefinition,
    ) -> Self {
        Self {
            folder,
            dir,
            title,
            definition,
        }
    }
}

/// How a launch's mod choice came out; the app keeps it for the run.
#[derive(Default)]
pub struct Mods {
    active: Option<ActiveMod>,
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
    /// The mods VERA.INI asks for in load order (`PathsConfig::mod_order`),
    /// whatever this run plays: a switch, a missing folder or a start that
    /// died can differ.
    kept: Vec<String>,
    /// The mods this run plays, in load order; none is the original game.
    order: Vec<String>,
    /// The player's mixes, each a row of the Mods page.
    mixes: Vec<ModMix>,
    /// The mix just made on Mix Mods, which the Mods page opens on.
    made: Option<Vec<String>>,
    /// What is in the mix on Mix Mods, in load order, until the Mods page
    /// closes or the mix is made.
    draft: Option<Vec<String>>,
    /// The saved mix the Mix Mods draft was opened from with Edit Mix, by its
    /// mods in load order; saving rewrites that mix.
    edit_origin: Option<Vec<String>>,
    /// The Mods page's rows while it, Mix Mods or Get Mods is open
    /// (`App::open_mods_page`): what `Mods` held when it opened. Its list
    /// holds the row picked.
    page: Option<Vec<Listed>>,
    /// The Get Mods page's own list.
    library: crate::app::mod_library::ModLibrary,
    /// The pages' name dialog while it is up (`shell_mods::open_name_dialog`).
    name_dialog: Option<NameDialog>,
}

/// What the name dialog names: these mods as a mix, on Mix Mods, or on
/// Android's Mods page a new mod, or this folder under a new name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameDialog {
    Mix(Vec<String>),
    #[cfg(target_os = "android")]
    New,
    #[cfg(target_os = "android")]
    Rename(String),
}

impl NameDialog {
    /// The page it opens over.
    pub fn page(&self) -> crate::ui::shell::descriptor::DialogResourceId {
        match self {
            Self::Mix(_) => crate::ui::mix_mods_shell::DIALOG,
            #[cfg(target_os = "android")]
            Self::New | Self::Rename(_) => crate::ui::mods_shell::DIALOG,
        }
    }
}

impl Mods {
    pub fn active(&self) -> Option<&ActiveMod> {
        self.active.as_ref()
    }

    /// The folders of the mods this run plays, in load order.
    pub fn order(&self) -> &[String] {
        &self.order
    }

    /// [`Self::order`] where this run plays two or more mods together, else
    /// nothing.
    pub fn mix(&self) -> &[String] {
        if self.order.len() > 1 { &self.order } else { &[] }
    }

    /// The folders of the mods the next start plays, in load order.
    pub fn kept(&self) -> &[String] {
        &self.kept
    }

    /// Start Mix Mods from what the player left there, else with nothing in
    /// the mix, dropping folders that are no longer installed.
    pub fn open_draft(&mut self, rows: &[Listed]) {
        let mut draft = Vec::new();
        for wanted in self.draft.iter().flatten() {
            if let Some(actual) = rows.iter().find_map(|row| {
                row.folder
                    .as_deref()
                    .filter(|f| f.eq_ignore_ascii_case(wanted))
            }) && !draft.iter().any(|d: &String| d.eq_ignore_ascii_case(actual))
            {
                draft.push(actual.to_owned());
            }
        }
        self.draft = Some(draft);
    }

    pub fn clear_draft(&mut self) {
        self.draft = None;
        self.edit_origin = None;
    }

    pub fn set_draft(&mut self, draft: Vec<String>) {
        self.draft = Some(draft);
    }

    /// Start Mix Mods on the saved mix of `folders`, which saving rewrites.
    pub fn edit_mix(&mut self, folders: &[String]) {
        self.edit_origin = Some(folders.to_vec());
        self.draft = Some(folders.to_vec());
    }

    /// The saved mix's folders in load order that Mix Mods is editing, if any.
    pub fn edit_origin(&self) -> Option<&[String]> {
        self.draft.as_ref()?;
        self.edit_origin.as_deref()
    }

    /// Whether Mix Mods is editing a saved mix rather than making a new one.
    pub fn editing_mix(&self) -> bool {
        self.edit_origin().is_some()
    }

    pub fn draft(&self) -> Option<&[String]> {
        self.draft.as_deref()
    }

    /// 0-based position of `folder` in the draft, if enabled.
    pub fn position_of(&self, folder: &str) -> Option<usize> {
        self.draft
            .as_deref()?
            .iter()
            .position(|entry| entry.eq_ignore_ascii_case(folder))
    }

    /// Put `folder` in the mix, last, or take it out. Returns whether it is in
    /// the mix now (`false` too when refused because the mod needs a newer
    /// engine).
    pub fn toggle(&mut self, folder: &str) -> bool {
        let needs_newer = self.page.as_deref().is_some_and(|rows| {
            rows.iter().any(|row| {
                row.folder
                    .as_deref()
                    .is_some_and(|f| f.eq_ignore_ascii_case(folder))
                    && row.needs.is_some()
            })
        });
        let draft = self.draft.get_or_insert_with(Vec::new);
        if let Some(idx) = draft.iter().position(|f| f.eq_ignore_ascii_case(folder)) {
            draft.remove(idx);
            return false;
        }
        if needs_newer || draft.len() >= crate::util::multi_mod_manifest::MAX_MOD_LAYERS {
            return false;
        }
        draft.push(folder.to_owned());
        true
    }

    /// Move `folder` one place earlier (`delta = -1`) or later (`delta = 1`) in
    /// the mix, if it is in it and has a neighbour that way. Returns whether it
    /// moved.
    pub fn move_in_mix(&mut self, folder: &str, delta: isize) -> bool {
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        let Some(index) = draft.iter().position(|f| f.eq_ignore_ascii_case(folder)) else {
            return false;
        };
        let target = index as isize + delta;
        if !(0..draft.len() as isize).contains(&target) || target == index as isize {
            return false;
        }
        draft.swap(index, target as usize);
        true
    }

    /// Whether the mix has as many mods as can be played together.
    pub fn mix_is_full(&self) -> bool {
        self.draft().unwrap_or_default().len() >= crate::util::multi_mod_manifest::MAX_MOD_LAYERS
    }

    /// Whether there are two mods or more to put together.
    pub fn can_mix(&self) -> bool {
        let rows = self.page.iter().flatten();
        rows.filter(|row| row.folder.is_some()).count() > 1
    }

    /// Whether two or more mods are in the mix, enough to make it.
    pub fn mix_is_enough(&self) -> bool {
        self.draft().unwrap_or_default().len() > 1
    }

    /// The name of a mix of `folders` that has no name of its own: its first
    /// two mods, and how many more.
    pub fn name_for(&self, folders: &[String]) -> String {
        mix_name(self.page().unwrap_or_default(), folders)
    }

    /// The name the player gave the mix of `folders`, if any.
    pub fn given_name(&self, folders: &[String]) -> Option<&str> {
        let mix = self.mixes.iter().find(|mix| mix.plays(folders))?;
        Some(mix.name.as_str()).filter(|name| !name.is_empty())
    }

    /// What the mix of `folders` is called.
    pub fn mix_title(&self, folders: &[String]) -> String {
        self.given_name(folders).map_or_else(|| self.name_for(folders), str::to_owned)
    }

    /// The name to store for `folders` when the name dialog was left with or
    /// given `typed`: the name on offer keeps a mix following its mods, and
    /// an edited mix keeps its stored name (empty when it had none).
    pub fn stored_mix_name(&self, typed: &str, folders: &[String]) -> String {
        if let Some(origin) = self.edit_origin()
            && typed == self.mix_title(origin)
        {
            return self.given_name(origin).unwrap_or_default().to_owned();
        }
        if typed == self.name_for(folders) {
            String::new()
        } else {
            typed.to_owned()
        }
    }

    /// The player's mixes that `folder` is in, by title, for a question about
    /// it: those it has room for, and how many more there are.
    pub fn mixes_with(&self, folder: &str) -> Option<String> {
        const ROOM: usize = 90;
        let holds = |mix: &&ModMix| mix.folders.iter().any(|f| f.eq_ignore_ascii_case(folder));
        let mut titles = self.mixes.iter().filter(holds).map(|mix| self.mix_title(&mix.folders));
        let mut named = titles.next()?;
        let mut more = 0;
        for title in titles {
            if more == 0 && named.chars().count() + title.chars().count() <= ROOM {
                named = format!("{named}, {title}");
            } else {
                more += 1;
            }
        }
        Some(if more == 0 { named } else { format!("{named}, +{more}") })
    }

    /// Keep the mix of `folders` as `name`, or give the one there is that name.
    /// While editing a saved mix, rewrite that mix in place. The Mods page opens
    /// on it.
    pub fn keep_mix(&mut self, paths: &PathsConfig, name: &str, folders: Vec<String>) -> std::io::Result<()> {
        let name = name.chars().filter(|c| !c.is_control()).collect();
        let origin = self.edit_origin.clone();
        let change = match &origin {
            Some(from) => MixChange::Edit {
                from: from.clone(),
                to: ModMix {
                    name,
                    folders: folders.clone(),
                },
            },
            None => MixChange::Keep(ModMix {
                name,
                folders: folders.clone(),
            }),
        };
        let next_folders = folders.clone();
        self.save(paths, Some(change), |order| {
            if origin
                .as_deref()
                .is_some_and(|from| same_order(&order, from))
            {
                next_folders
            } else {
                order
            }
        })?;
        self.made = Some(folders);
        self.draft = None;
        self.edit_origin = None;
        Ok(())
    }

    /// Forget the mix of `folders`; its mods stay. The next start plays the
    /// original game where it was to play this.
    pub fn drop_mix(&mut self, paths: &PathsConfig, folders: &[String]) -> std::io::Result<()> {
        self.save(paths, Some(MixChange::Drop(folders.to_vec())), |order| {
            if same_order(&order, folders) { Vec::new() } else { order }
        })
    }

    /// The row of the mix just made, once.
    pub fn take_made(&mut self) -> Option<usize> {
        let made = self.made.take()?;
        self.page()?.iter().position(|row| !row.mix.is_empty() && same_order(&row.mix, &made))
    }

    /// The Mods page's rows: the original game, the player's mixes, then the
    /// `installed` mods.
    pub fn rows(&self, mut installed: Vec<Listed>) -> Vec<Listed> {
        let mixes: Vec<Listed> = self.mixes.iter().map(|mix| mix_row(mix, &installed)).collect();
        let after = installed.len().min(1);
        installed.splice(after..after, mixes);
        installed
    }

    /// Whether this run plays `folders` in this order.
    pub fn plays_order(&self, folders: &[String]) -> bool {
        same_order(folders, &self.order)
    }

    /// 1-based slot numbers in the draft that belong to
    /// full-conversion mods, when two or more such mods are enabled together.
    /// Empty when fewer than two full conversions are enabled.
    pub fn full_conversion_conflict_slots(&self) -> Vec<usize> {
        let (Some(draft), Some(rows)) = (self.draft.as_deref(), self.page.as_deref()) else {
            return Vec::new();
        };
        let slots: Vec<usize> = draft
            .iter()
            .enumerate()
            .filter_map(|(idx, folder)| {
                let is_full = rows.iter().any(|row| {
                    row.full_conversion
                        && row
                            .folder
                            .as_deref()
                            .is_some_and(|f| f.eq_ignore_ascii_case(folder))
                });
                is_full.then_some(idx + 1)
            })
            .collect();
        if slots.len() >= 2 { slots } else { Vec::new() }
    }

    /// Only a successfully selected mod can supply defaults. Keep explicit
    /// per-player choices, including a deliberate opt-out, for this launch.
    pub fn apply_hud_defaults(&self, graphics: &mut crate::util::config::GraphicsConfig) {
        if let Some(active) = self.active() {
            graphics
                .unit_command_panel
                .get_or_insert(active.definition.unit_command_panel);
            graphics
                .radar_coverage
                .get_or_insert(active.definition.radar_coverage);
        }
    }

    pub fn page(&self) -> Option<&[Listed]> {
        self.page.as_deref()
    }

    /// The name the Mods page shows for the mod in `folder`.
    pub fn title_of(&self, folder: &str) -> String {
        let mut rows = self.page.iter().flatten();
        rows.find(|row| row.folder.as_deref() == Some(folder))
            .map_or_else(|| folder.to_owned(), |row| row.title().into_owned())
    }

    pub fn page_mut(&mut self) -> Option<&mut Vec<Listed>> {
        self.page.as_mut()
    }

    /// A page that opens or closes ends the naming on the one before.
    pub fn set_page(&mut self, page: Option<Vec<Listed>>) {
        self.name_dialog = None;
        self.page = page;
    }

    pub fn library(&self) -> &crate::app::mod_library::ModLibrary {
        &self.library
    }

    pub fn library_mut(&mut self) -> &mut crate::app::mod_library::ModLibrary {
        &mut self.library
    }

    pub fn name_dialog(&self) -> Option<&NameDialog> {
        self.name_dialog.as_ref()
    }

    pub fn take_name_dialog(&mut self) -> Option<NameDialog> {
        self.name_dialog.take()
    }

    pub fn set_name_dialog(&mut self, dialog: Option<NameDialog>) {
        self.name_dialog = dialog;
    }

    /// The folder the game files and the maps are read from first.
    pub fn dir(&self) -> Option<&Path> {
        self.active.as_ref().map(|active| active.dir.path())
    }

    /// Apply only the mod this launch actually accepted, after crash fallback.
    /// A refused requirement leaves the original available from the menu.
    pub fn select_resources(
        &mut self,
        base: &IniRootConfig,
        media_mode: MediaArchiveMode,
        setting: AresSetting,
        kratos: crate::util::kratos_launch::KratosSetting,
        phobos: crate::util::phobos_launch::PhobosSetting,
    ) -> (
        ResourceConfig,
        AresSetting,
        crate::util::kratos_launch::KratosSetting,
        crate::util::phobos_launch::PhobosSetting,
    ) {
        match resources_for(
            self.active.as_ref(),
            base,
            media_mode,
            setting,
            kratos,
            phobos,
        ) {
            Ok(selected) => selected,
            Err(error) => {
                self.notice = Some(format!("{error}\n\nThis start uses the original game."));
                self.active = None;
                self.order.clear();
                if let Some(record) = self.record.take() {
                    record.clear();
                }
                (
                    ResourceConfig::from_ini(base.clone()),
                    setting,
                    kratos,
                    phobos,
                )
            }
        }
    }

    /// The mod in use's title, as the player is shown it.
    pub fn title(&self) -> Option<&str> {
        self.active.as_ref().map(|active| active.title.as_str())
    }

    /// The switch that gives a run this program starts the same mod, or none:
    /// such a run must not choose for itself from VERA.INI.
    pub fn child_args(&self) -> Vec<OsString> {
        self.active
            .as_ref()
            .map_or(ModSwitch::NoMod, |active| {
                ModSwitch::Use(active.folder.clone())
            })
            .args()
    }

    /// What the main menu says of the retired VERARULES.INI once it is at
    /// rest, after the mod's own notice (`persistence::rules_profile`).
    pub fn add_rules_file_notice(&mut self, text: String) {
        self.rules_file_notice = Some(text);
    }

    /// Why the mod this launch asked for is not in use, while the player has
    /// not been told. A launch by another program has no menu to say it in
    /// and ends on it (`App::start_spawn_session`).
    pub fn refusal(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Whether this run plays the mod in `folder`, alone or among others.
    pub fn plays(&self, folder: &str) -> bool {
        self.order.iter().any(|used| used.eq_ignore_ascii_case(folder))
    }

    /// Whether this run plays `row`: its mod alone, its mix, or the original
    /// game.
    pub fn in_use(&self, row: &Listed) -> bool {
        self.plays_order(&row.order())
    }

    /// `folder` was renamed `to`, or deleted: the next start, the player's mixes
    /// and the one on Mix Mods follow. A mix with one mod left is none.
    pub fn replace_folder(
        &mut self,
        paths: &PathsConfig,
        folder: &str,
        to: Option<&str>,
    ) -> std::io::Result<()> {
        if let Some(draft) = &mut self.draft {
            *draft = replace_folder(draft, folder, to);
        }
        if let Some(origin) = &mut self.edit_origin {
            *origin = replace_folder(origin, folder, to);
        }
        let holds = |order: &[String]| order.iter().any(|kept| kept.eq_ignore_ascii_case(folder));
        if !holds(&self.kept) && !self.mixes.iter().any(|mix| holds(&mix.folders)) {
            return Ok(());
        }
        let change = MixChange::Replace {
            folder: folder.to_owned(),
            to: to.map(str::to_owned),
        };
        self.save(paths, Some(change), |order| replace_folder(&order, folder, to))
    }

    /// Whether Play has something to do for `row`: this version can play it,
    /// a mix has all its mods, and it is not what this run and the next start
    /// play anyway.
    pub fn can_switch_to(&self, row: &Listed) -> bool {
        let order = row.order();
        row.needs.is_none()
            && row.missing.is_none()
            && !(self.plays_order(&order) && same_order(&order, &self.kept))
    }
}

/// [`Mods::name_for`] with the mods' names from `rows`.
fn mix_name(rows: &[Listed], folders: &[String]) -> String {
    let names: Vec<String> = folders.iter().take(2).map(|folder| name_in(rows, folder)).collect();
    let more = folders.len() - names.len();
    let names = names.join(" + ");
    if more > 0 { format!("{names} (+{more})") } else { names }
}

/// The name without a version of the mod in `folder`.
fn name_in(rows: &[Listed], folder: &str) -> String {
    let row = rows.iter().find(|row| row.is_folder(folder));
    row.and_then(|row| row.name.clone()).unwrap_or_else(|| folder.to_owned())
}

/// `mix` as a row of the Mods page over the `installed` mods.
fn mix_row(mix: &ModMix, installed: &[Listed]) -> Listed {
    let row_of = |folder: &String| installed.iter().find(|row| row.is_folder(folder));
    let gone: Vec<&str> = mix
        .folders
        .iter()
        .filter(|folder| row_of(folder).is_none())
        .map(String::as_str)
        .collect();
    let mods: Vec<String> = mix.folders.iter().map(|folder| name_in(installed, folder)).collect();
    Listed {
        mix: mix.folders.clone(),
        title: if mix.name.is_empty() { mix_name(installed, &mix.folders) } else { mix.name.clone() },
        about: Some(crate::i18n::tr_fill("VERA:MixAbout", &[("mods", &mods.join(", "))])),
        needs: mix.folders.iter().filter_map(row_of).find_map(|row| row.needs.clone()),
        missing: (!gone.is_empty()).then(|| gone.join(", ")),
        ..Listed::original()
    }
}

fn same_order(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// The mod in `dir` as its `mod.ini` names it: `Name=`, else `folder`, its
/// folder's name in `Mods`, and `Version=`, empty when it has none.
pub fn name_and_version(dir: &Path, folder: &str) -> (String, String) {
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
pub(crate) fn find_folder(mods_dir: &Path, name: &str) -> Option<(String, PathBuf)> {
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

/// Whether a file that makes the mod what it is (an INI, a MIX archive, a
/// Wasm module) in the mod's folder itself is encrypted (`content_crypt`): a
/// launcher encrypts these whenever it encrypts a mod, so a plain mod's
/// pictures and models, thousands in some, are not opened for this.
pub fn holds_encrypted_files(dir: &Path) -> bool {
    const DEFINING: [&str; 3] = ["ini", "mix", "wasm"];
    file_system::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            path.extension()
                .and_then(|kind| kind.to_str())
                .is_some_and(|kind| DEFINING.iter().any(|defining| kind.eq_ignore_ascii_case(defining)))
                && file_system::is_file(&path)
                && crate::util::content_crypt::file_is_encrypted(&path)
        })
    })
}

/// Whether any file inside an active mod directory (including loose assets and
/// subdirectories such as `ini/`, `mixfiles/`, `hd_art/`, or `Resources/`) is
/// encrypted (`content_crypt`). Uses a bounded breadth-first walk so shallow
/// defining/config directories are probed before deep art trees.
pub fn mod_has_encrypted_files(dir: &Path) -> bool {
    const MAX_DEPTH: usize = 6;
    const MAX_PROBES: usize = 4_096;

    if holds_encrypted_files(dir) {
        return true;
    }
    let mut queue = std::collections::VecDeque::new();
    queue.push_back((dir.to_path_buf(), 0usize));
    let mut probed = 0usize;
    while let Some((current, depth)) = queue.pop_front() {
        let Ok(entries) = file_system::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
                continue;
            }
            if file_system::is_dir(&path) {
                if depth < MAX_DEPTH {
                    queue.push_back((path, depth + 1));
                }
            } else if file_system::is_file(&path) {
                if probed >= MAX_PROBES {
                    return false;
                }
                probed += 1;
                if crate::util::content_crypt::file_is_encrypted(&path) {
                    return true;
                }
            }
        }
    }
    false
}

/// The mod that `wanted` names in `Mods`, or why it cannot be used, said in
/// the player's language. Prepare the selected sources before reading their
/// `mod.ini`, so a patch can replace it along with other files.
fn resolve(
    paths: &PathsConfig,
    wanted: &str,
    prepared: Option<&Path>,
) -> Result<ActiveMod, String> {
    let mods_dir = paths.mods_dir();
    let (folder, dir) = match prepared {
        Some(path) if path.is_absolute() && file_system::is_dir(path) => {
            (wanted.to_owned(), ModFolder::loose(path.to_owned()))
        }
        Some(_) => return Err(format!("The prepared files for {wanted} are unavailable")),
        None => {
            let Some((folder, raw_dir)) = find_folder(&mods_dir, wanted) else {
                log::warn!("Mod {wanted:?} is not a folder in {}", mods_dir.display());
                return Err(crate::i18n::tr_fill(
                    "VERA:ModNotFound",
                    &[("mod", &wanted), ("folder", &mods_dir.display())],
                ));
            };
            let opened = ModFolder::open(&raw_dir, None).map_err(|error| {
                format!("Could not load mod {folder}: {error}\n\nThis start uses the original game.")
            })?;
            (folder, opened)
        }
    };
    // The manifest itself may be encrypted. In that case only the folder name is available.
    if !crate::util::content_crypt::installed() && holds_encrypted_files(&dir) {
        log::warn!("Mod {folder} is encrypted and no content decoder was handed over");
        let title = ModDefinition::read(&dir)
            .map(|info| info.title(&folder))
            .unwrap_or_else(|_| folder.clone());
        return Err(crate::i18n::tr_fill("VERA:ModEncrypted", &[("mod", &title)]));
    }
    // Only the composer writes this folder. In an ordinary mod it would load
    // stacked modules without a stack. A prepared folder is one this game
    // already opened, a stack included.
    let reserved = crate::util::multi_mod_manifest::DIR_NAME;
    if prepared.is_none()
        && crate::util::case_insensitive_path::find(&dir, reserved).is_some()
    {
        return Err(format!(
            "Mod {folder} has a folder named {reserved}, which VERA20k keeps for mixing mods."
        ));
    }
    let info = ModDefinition::read(&dir)?;
    let title = info.title(&folder);
    let version = env!("VERA20K_VERSION");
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

/// The folders a launch asks for, in load order: its switch's one, else
/// VERA.INI's where `config_counts`. None is the original game.
fn wanted(
    paths: &PathsConfig,
    switch: Option<&ModSwitch>,
    config_counts: bool,
) -> Vec<String> {
    match switch {
        Some(ModSwitch::Use(folder) | ModSwitch::Picture { folder, .. }) => vec![folder.clone()],
        None if config_counts => paths.mod_order().to_vec(),
        Some(ModSwitch::NoMod) | None => Vec::new(),
    }
}

/// Resolve the same selected mods as game startup without claiming its start
/// record. Probes return a bad selection as an error, never a stock report.
pub fn launch_mod(
    paths: &PathsConfig,
    switch: Option<&ModSwitch>,
) -> Result<Option<ActiveMod>, String> {
    match wanted(paths, switch, true).as_slice() {
        [] => Ok(None),
        [single] => resolve(paths, single, None).map(Some),
        many => crate::app::multi_mod::compose(paths, many, MediaArchiveMode::STOCK_DIGITAL)
            .map(Some),
    }
}

/// One resource decision for startup, the probe and map generation.
pub fn resources_for(
    active: Option<&ActiveMod>,
    base: &IniRootConfig,
    media_mode: MediaArchiveMode,
    setting: AresSetting,
    kratos: crate::util::kratos_launch::KratosSetting,
    phobos: crate::util::phobos_launch::PhobosSetting,
) -> Result<
    (
        ResourceConfig,
        AresSetting,
        crate::util::kratos_launch::KratosSetting,
        crate::util::phobos_launch::PhobosSetting,
    ),
    String,
> {
    let resources = match active {
        Some(active) => {
            let mut resources = crate::assets::asset_manager::mod_resources_for_media(
                &active.dir,
                &active.definition,
                base,
                media_mode,
            )
            .map_err(|error| format!("{}: {error}", active.title))?;
            // Stacks that layer mods onto a ClientInstall base (such
            // as Mental Omega) emit synthesized [Files]/[Archives]/[Extensions]
            // in the staged mod.ini, which makes mod_resources_for_media skip
            // ClientInstall auto-discovery. Preserve the staged ClientInstall
            // catalog so client maps, modes, and campaigns stay available.
            if resources.client_install.is_none()
                && active
                    .folder
                    .starts_with(crate::util::multi_mod_manifest::COMPOSITE_KEY_PREFIX)
                && let Some(client) =
                    crate::assets::client_install::ClientInstall::read(&active.dir)
                        .map_err(|error| format!("{}: {error}", active.title))?
            {
                resources.client_install = Some(std::sync::Arc::new(client));
            }
            resources
        }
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
    let phobos = resources
        .effective_phobos(phobos)
        .map_err(|error| match active {
            Some(active) => format!("{}: {error}", active.title),
            None => error,
        })?;
    Ok((resources, setting, kratos, phobos))
}

/// One line of the Mods screen: a folder in `Mods`, a mix, or the original game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The folder's name in `Mods`; `None` is a mix or the original game.
    pub folder: Option<String>,
    /// A mix's folders in load order; empty for any other row.
    pub mix: Vec<String>,
    /// `mod.ini`'s `Name=` and `Version=`, which tell a mod of the library.
    pub name: Option<String>,
    pub version: Option<String>,
    /// `mod.ini`'s `Name=` and `Version=`, else the folder's name. Empty for
    /// the original game: [`Listed::title`] names it in the language in use.
    title: String,
    pub author: Option<String>,
    about: Option<String>,
    pub terms: Option<String>,
    /// The VERA20K version the mod needs, when this one is older and so
    /// cannot play it.
    pub needs: Option<String>,
    /// The folders of a mix that are gone, which it cannot be played without.
    pub missing: Option<String>,
    /// Whether the mod appears to be a standalone full conversion (external
    /// client install, full replacement `rules*.ini`, or full replacement
    /// `ai*.ini`) rather than a delta addon.
    full_conversion: bool,
}

impl Listed {
    /// The name the row shows.
    pub fn title(&self) -> std::borrow::Cow<'_, str> {
        if self.is_original() {
            crate::i18n::tr("VERA:NoMod").into()
        } else {
            self.title.as_str().into()
        }
    }

    fn original() -> Self {
        Self {
            folder: None,
            mix: Vec::new(),
            name: None,
            version: None,
            title: String::new(),
            author: None,
            about: None,
            terms: None,
            needs: None,
            missing: None,
            full_conversion: false,
        }
    }

    pub fn is_original(&self) -> bool {
        self.folder.is_none() && self.mix.is_empty()
    }

    fn is_folder(&self, folder: &str) -> bool {
        self.folder.as_deref().is_some_and(|here| here.eq_ignore_ascii_case(folder))
    }

    /// The load order that plays this row and nothing else.
    pub fn order(&self) -> Vec<String> {
        self.folder.iter().chain(&self.mix).cloned().collect()
    }

    /// Whether this mod ships a standalone full-conversion ruleset/AI/client.
    pub fn is_full_conversion(&self) -> bool {
        self.full_conversion
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(name: &str, version: &str) -> Self {
        Self {
            folder: Some(name.into()),
            name: Some(name.into()),
            version: Some(version.into()),
            title: format!("{name} {version}"),
            ..Self::original()
        }
    }

    /// One that this version is too old for.
    #[cfg(any(test, feature = "test-support"))]
    pub fn too_new_for_test(name: &str) -> Self {
        Self {
            needs: Some("99.0.0".into()),
            ..Self::for_test(name, "1.0")
        }
    }

    /// What the mod is, in its maker's words, or the game's for the original.
    pub fn about(&self) -> Option<std::borrow::Cow<'_, str>> {
        if self.is_original() {
            Some(crate::i18n::tr("VERA:NoModAbout").into())
        } else {
            self.about.as_deref().map(Into::into)
        }
    }
}

/// What the Mods screen lists: the original game, then every folder in `Mods`
/// by the name it shows. A packaged mod can supply more metadata at launch.
pub fn installed(paths: &PathsConfig) -> Vec<Listed> {
    let folders = crate::util::case_insensitive_path::native_listing(&paths.mods_dir());
    let mut mods: Vec<Listed> = folders
        .unwrap_or_default()
        .into_iter()
        .filter(|path| file_system::is_dir(path))
        .filter_map(|dir| {
            // A name that is not Unicode text cannot be written to VERA.INI.
            let folder = dir.file_name()?.to_str()?.to_owned();
            if left_by_a_system(&folder) {
                return None;
            }
            let info = ModDefinition::read(&dir).unwrap_or_default();
            Some(Listed {
                title: info.title(&folder),
                folder: Some(folder),
                name: info.name,
                version: info.version,
                author: info.author,
                about: info.about,
                terms: info.terms,
                needs: info
                    .needs
                    .filter(|needs| !version_serves(env!("VERA20K_VERSION"), needs)),
                mix: Vec::new(),
                missing: None,
                full_conversion: false,
            })
        })
        .collect();
    // Folders of one name keep the listing's order.
    mods.sort_by_cached_key(|listed| listed.title.to_lowercase());
    std::iter::once(Listed::original()).chain(mods).collect()
}

/// [`installed`] for Mix Mods, which also warns about two full
/// conversions in one stack. Telling them apart reads every mod's rules
/// and AI, so no other page asks.
pub fn installed_with_kinds(paths: &PathsConfig) -> Vec<Listed> {
    let mods_dir = paths.mods_dir();
    let mut rows = installed(paths);
    for row in &mut rows {
        if let Some(folder) = &row.folder {
            let dir = mods_dir.join(folder);
            let info = ModDefinition::read(&dir).unwrap_or_default();
            row.full_conversion = is_full_conversion_mod(&dir, &info);
        }
    }
    rows
}

/// The rows of Mix Mods: the mods of `mix` in load order, then the other
/// `installed` ones by title. The original game is not a mod to mix.
pub fn mix_rows(installed: &[Listed], mix: &[String]) -> Vec<Listed> {
    let is = |row: &Listed, folder: &str| {
        let here = row.folder.as_deref();
        here.is_some_and(|here| here.eq_ignore_ascii_case(folder))
    };
    let mixed = mix
        .iter()
        .filter_map(|folder| installed.iter().find(|row| is(row, folder)));
    let mut others: Vec<&Listed> = installed
        .iter()
        .filter(|row| row.folder.is_some() && !mix.iter().any(|folder| is(row, folder)))
        .collect();
    others.sort_by_cached_key(|row| row.title.to_lowercase());
    mixed.chain(others).cloned().collect()
}

/// What the Mods page says under its one row while `Mods` holds no mod: where
/// a mod goes, or how to import one in the desktop game.
pub fn none_installed_hint(rows: &[Listed]) -> Option<String> {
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

/// Delete the mod in `folder` for good. It is moved out of the list first, so a
/// folder that another program holds open stays whole. What an earlier
/// deletion could not take away goes too, or stays without being in the way.
pub fn delete_folder(paths: &PathsConfig, folder: &str) -> std::io::Result<()> {
    use crate::util::mod_package::DELETED;
    let mods_dir = paths.mods_dir();
    for left in std::fs::read_dir(&mods_dir)?.flatten() {
        if left.file_name().to_str().is_some_and(|name| name.starts_with(DELETED)) {
            let _ = std::fs::remove_dir_all(left.path());
        }
    }
    // Numbered: the mod's own name with this in front could be too long.
    let leaving = (0u32..)
        .map(|n| mods_dir.join(format!("{DELETED}{n}")))
        .find(|path| path.symlink_metadata().is_err())
        .expect("a free number");
    std::fs::rename(mods_dir.join(folder), &leaving)?;
    if let Err(error) = std::fs::remove_dir_all(&leaving) {
        log::warn!("Mods: {} was not fully deleted: {error}", leaving.display());
    }
    Ok(())
}

/// Show the `Mods` folder in the system's file manager, made first if it has
/// gone. Where no file manager could be started, the folder's path, for the
/// player to find it by hand.
pub fn open_folder(paths: &PathsConfig) -> Result<(), PathBuf> {
    let mods_dir = paths.mods_dir();
    prepare_folder(&mods_dir);
    if crate::app::web_link::open_folder(&mods_dir) {
        Ok(())
    } else {
        Err(mods_dir)
    }
}

/// A name that file managers and tools leave in folders, never a mod's own.
pub fn left_by_a_system(name: &str) -> bool {
    name.starts_with('.')
        // `__MACOSX`: what a zip made on a Mac leaves when Windows unpacks it.
        || ["Thumbs.db", "desktop.ini", "__MACOSX"]
            .iter()
            .any(|left| name.eq_ignore_ascii_case(left))
}

/// Maximum size scanned when classifying a loose INI root on the Mods page.
const FULL_CONVERSION_SCAN_LIMIT: u64 = 4 * 1024 * 1024;
/// Minimum size for a standalone `ai*.ini` to count as a full replacement AI.
const FULL_CONVERSION_MIN_AI_BYTES: usize = 64 * 1024;

/// Heuristic classification used by the Mods page's warning banner:
/// detects mods that ship an external client catalog (`Resources/ClientDefinitions.ini`),
/// a standalone replacement `rules*.ini`, or a standalone replacement `ai*.ini`.
fn is_full_conversion_mod(dir: &Path, info: &ModDefinition) -> bool {
    if has_client_definitions(dir) {
        return true;
    }
    let resolved = info.resources(&IniRootConfig::default());
    let mut rules_candidates: Vec<&str> = Vec::with_capacity(3);
    if let Some(custom) = resolved.ini.rules.as_deref() {
        rules_candidates.push(custom);
    }
    for stock in ["rulesmd.ini", "rules.ini"] {
        if !rules_candidates
            .iter()
            .any(|c| c.eq_ignore_ascii_case(stock))
        {
            rules_candidates.push(stock);
        }
    }
    for candidate in rules_candidates {
        if let Some(bytes) = read_root_ini_for_scan(dir, candidate)
            && is_standalone_full_rules(&bytes)
        {
            return true;
        }
    }

    let mut ai_candidates: Vec<&str> = Vec::with_capacity(3);
    if let Some(custom) = resolved.ini.ai.as_deref() {
        ai_candidates.push(custom);
    }
    for stock in ["aimd.ini", "ai.ini"] {
        if !ai_candidates.iter().any(|c| c.eq_ignore_ascii_case(stock)) {
            ai_candidates.push(stock);
        }
    }
    for candidate in ai_candidates {
        if let Some(bytes) = read_root_ini_for_scan(dir, candidate)
            && is_standalone_full_ai(&bytes)
        {
            return true;
        }
    }
    false
}

fn has_client_definitions(dir: &Path) -> bool {
    let Some(resources) = crate::util::case_insensitive_path::find(dir, "Resources") else {
        return false;
    };
    if !file_system::is_dir(&resources) {
        return false;
    }
    crate::util::case_insensitive_path::find(&resources, "ClientDefinitions.ini")
        .is_some_and(|path| file_system::is_file(&path))
}

fn read_root_ini_for_scan(dir: &Path, filename: &str) -> Option<Vec<u8>> {
    if filename.contains('/') || filename.contains('\\') || filename.is_empty() {
        return None;
    }
    let path = crate::util::case_insensitive_path::find(dir, filename)?;
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > FULL_CONVERSION_SCAN_LIMIT {
        return None;
    }
    if !crate::util::content_crypt::installed()
        && crate::util::content_crypt::file_is_encrypted(&path)
    {
        return None;
    }
    file_system::read(&path).ok()
}

fn scan_ini_sections(bytes: &[u8]) -> (bool, bool, bool, bool, bool, bool, bool) {
    let mut has_include = false;
    let mut has_countries = false;
    let mut has_sides = false;
    let mut has_ai = false;
    let mut has_task_forces = false;
    let mut has_team_types = false;
    let mut has_ai_triggers = false;
    for (idx, line) in bytes.split(|&b| b == b'\n').enumerate() {
        let mut trimmed = line.strip_suffix(b"\r").unwrap_or(line);
        if idx == 0 {
            trimmed = trimmed.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(trimmed);
        }
        let trimmed = trimmed.trim_ascii();
        let Some(rest) = trimmed.strip_prefix(b"[") else {
            continue;
        };
        let Some(end) = rest.iter().position(|&b| b == b']') else {
            continue;
        };
        let section = rest[..end].trim_ascii();
        if section.eq_ignore_ascii_case(b"$Include") || section.eq_ignore_ascii_case(b"#include") {
            has_include = true;
        } else if section.eq_ignore_ascii_case(b"Countries") {
            has_countries = true;
        } else if section.eq_ignore_ascii_case(b"Sides") {
            has_sides = true;
        } else if section.eq_ignore_ascii_case(b"AI") {
            has_ai = true;
        } else if section.eq_ignore_ascii_case(b"TaskForces") {
            has_task_forces = true;
        } else if section.eq_ignore_ascii_case(b"TeamTypes") {
            has_team_types = true;
        } else if section.eq_ignore_ascii_case(b"AITriggerTypes") {
            has_ai_triggers = true;
        }
    }
    (
        has_include,
        has_countries,
        has_sides,
        has_ai,
        has_task_forces,
        has_team_types,
        has_ai_triggers,
    )
}

fn is_standalone_full_rules(bytes: &[u8]) -> bool {
    let (has_include, has_countries, has_sides, has_ai, _, _, _) = scan_ini_sections(bytes);
    !has_include && has_countries && (has_sides || has_ai)
}

fn is_standalone_full_ai(bytes: &[u8]) -> bool {
    if bytes.len() < FULL_CONVERSION_MIN_AI_BYTES {
        return false;
    }
    let (has_include, _, _, _, has_task_forces, has_team_types, has_ai_triggers) =
        scan_ini_sections(bytes);
    !has_include && has_task_forces && has_team_types && has_ai_triggers
}

impl Mods {
    /// Keep `folders` as the load order for the next start, in the VERA.INI
    /// this process reads; none is the original game.
    pub fn keep_order(&mut self, paths: &PathsConfig, folders: &[String]) -> std::io::Result<()> {
        let folders = &folders[..folders.len().min(crate::util::multi_mod_manifest::MAX_MOD_LAYERS)];
        self.save(paths, None, |_| folders.to_vec())
    }

    /// Write `change` to the player's mixes and what the next start plays, which
    /// `next` answers from what it was to play, to VERA.INI as it is now:
    /// another copy of the game may have saved there since. A mix that only the
    /// order named stays one.
    fn save(
        &mut self,
        paths: &PathsConfig,
        change: Option<MixChange>,
        next: impl FnOnce(Vec<String>) -> Vec<String>,
    ) -> std::io::Result<()> {
        use crate::util::config::{
            change_mod_mixes, ini_value, read_mod_mixes, read_mod_order, write_mod_order,
        };
        let changed = |bytes: &[u8]| -> std::io::Result<(Vec<u8>, Vec<String>)> {
            let next = next(read_mod_order(bytes));
            let values: Vec<String> =
                next.iter().map(|folder| ini_value(folder)).collect::<std::io::Result<_>>()?;
            let bytes = change_mod_mixes(bytes, change.as_ref())?;
            Ok((write_mod_order(&bytes, &values), next))
        };
        let mut saved = Ok((Vec::new(), Vec::new()));
        crate::app::persistence::profile_file::update(paths.settings_dir(), |bytes| {
            saved = changed(bytes);
            saved.as_ref().map_or_else(|_| bytes.to_vec(), |(written, _)| written.clone())
        })?;
        let (written, next) = saved?;
        self.mixes = read_mod_mixes(&written);
        self.kept = next;
        Ok(())
    }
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
/// ignores the saved choice and uses a mod only when a switch names one.
pub fn begin(paths: &PathsConfig, switch: Option<&ModSwitch>, hidden: bool) -> Mods {
    let mut mods = Mods {
        kept: paths.mod_order().to_vec(),
        mixes: paths.mod_mixes().to_vec(),
        ..Mods::default()
    };
    if !hidden && HAS_FOLDER && mods.record.is_none() {
        prepare_folder(&paths.mods_dir());
        // Also without a stack this time: what a closed game left keeps the
        // disk space of the mods it links.
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        crate::util::mod_package::StackFolder::discard_closed(&paths.mods_dir());
    }
    let prepared = match switch {
        Some(ModSwitch::Picture { prepared, .. }) if hidden => Some(prepared.as_path()),
        _ => None,
    };
    let wanted = wanted(paths, switch, !hidden);
    let resolved = match wanted.as_slice() {
        [] => return mods,
        [single] => resolve(paths, single, prepared),
        many => {
            // Check the record of a start that died before staging the stack.
            if HAS_FOLDER {
                let key = crate::util::multi_mod_manifest::composite_folder_key(many);
                let record = paths.settings_dir().join(START_RECORD);
                match claim(&record, &key) {
                    Ok(Claim::Held(held)) => mods.record = Some(held),
                    Ok(Claim::Elsewhere) => {}
                    Ok(Claim::Died) => {
                        log::warn!("Mods {many:?} did not finish their last start; playing without them once");
                        mods.notice = Some(crate::i18n::tr_fill(
                            "VERA:ModSkipped",
                            &[("mod", &mods.given_name(many).map_or_else(|| many.join(" + "), str::to_owned))],
                        ));
                        return mods;
                    }
                    Err(error) => log::warn!("Could not keep {}: {error}", record.display()),
                }
            }
            crate::app::multi_mod::compose(paths, many, MediaArchiveMode::STOCK_DIGITAL)
        }
    };
    let active = match resolved {
        Ok(active) => active,
        Err(notice) => {
            mods.mark_started();
            mods.notice = Some(notice);
            return mods;
        }
    };
    if !hidden && HAS_FOLDER && mods.record.is_none() {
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
    mods.order = match wanted.as_slice() {
        // Spelled as the folder is, not as it was asked for.
        [_] => vec![active.folder.clone()],
        many => many.to_vec(),
    };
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
/// whenever the card came up and whichever way off it the player took (Quit,
/// or the app bundle's and the AppImage's Try Again).
fn on_leaving(error_card: bool) -> Verdict {
    if error_card {
        Verdict::Failed
    } else {
        Verdict::Passed
    }
}

/// What [`Mods::poll`] asks the frame loop to do next.
pub enum ModPoll {
    Idle,
    RetryAt(Instant),
    OpenNotice(String),
}

impl Mods {
    /// Loading is over ([`after_loading`]); `straight_to_match` is true for
    /// `-SPAWN`, a replay, or a launch that leaves the main menu directly. A
    /// mod that did not load stays on record, and the player is told what to
    /// do.
    pub fn finish_start(&mut self, error_card: bool, rules_loaded: bool, straight_to_match: bool) {
        let Some(active) = self.active.as_ref().filter(|_| self.record.is_some()) else {
            return;
        };
        match after_loading(error_card, rules_loaded, straight_to_match) {
            Verdict::Passed => self.mark_started(),
            Verdict::Open => {}
            Verdict::Failed => {
                log::warn!(
                    "Mod {} did not load; the next start is without it",
                    active.folder
                );
                // The error card says it for itself (`App::render_shell_error`).
                if !error_card {
                    self.notice = Some(start_failed_text(&active.title));
                }
                // Let go of the file and leave its name in it.
                self.record = None;
            }
        }
    }

    /// The start with a mod has passed: its record goes.
    fn mark_started(&mut self) {
        if let Some(record) = self.record.take() {
            record.clear();
        }
    }

    /// The game is left in the ordinary way ([`on_leaving`]).
    pub fn left(&mut self, error_card: bool) {
        if on_leaving(error_card) == Verdict::Passed {
            self.mark_started();
        }
    }

    /// Whether [`poll`](Self::poll) has a pending startup record or notice to
    /// inspect; callers can skip resolving menu state when this is false.
    pub fn has_pending_poll(&self) -> bool {
        self.record.is_some() || self.notice.is_some() || self.rules_file_notice.is_some()
    }

    /// Once the main menu has been at rest for [`MENU_SETTLE`]: a start with a
    /// mod has passed, and a mod that is not in use, or a VERARULES.INI that
    /// is no longer read, is explained.
    pub fn poll(&mut self, main_menu_at_rest: bool) -> ModPoll {
        if !self.has_pending_poll() {
            return ModPoll::Idle;
        }
        if !main_menu_at_rest {
            self.menu_rest_since = None;
            return ModPoll::Idle;
        }
        let now = Instant::now();
        let due = *self.menu_rest_since.get_or_insert(now) + MENU_SETTLE;
        if now < due {
            return ModPoll::RetryAt(due);
        }
        self.mark_started();
        let text = match (self.notice.take(), self.rules_file_notice.take()) {
            (Some(first), Some(second)) => Some(format!("{first}\n\n{second}")),
            (first, second) => first.or(second),
        };
        match text {
            Some(text) => ModPoll::OpenNotice(text),
            None => ModPoll::Idle,
        }
    }
}

/// What a start that failed with the mod `title` tells the player to do.
pub fn start_failed_text(title: &str) -> String {
    crate::i18n::tr_fill("VERA:ModStartFailed", &[("mod", &title)])
}

/// Make `Mods` and its README. The folder is the player's: nothing else in
/// it is touched, and a failure only goes to the log.
pub fn prepare_folder(mods_dir: &Path) {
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

#[cfg(all(test, tests_app_leaf))]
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
    fn copilot_permission_follows_client_modules_in_a_mod_or_mix() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        std::fs::write(dir.join("rules.wasm"), []).unwrap();
        assert!(!has_client_module(dir));
        std::fs::write(dir.join("UI.Wasm"), []).unwrap();
        assert!(has_client_module(dir));

        let mix = dir.join("Mix");
        std::fs::create_dir_all(mix.join("vera-multimod")).unwrap();
        let path = "vera-multimod/00-ui.wasm";
        std::fs::write(
            mix.join(crate::util::multi_mod_manifest::WASM_MANIFEST),
            format!("[UI]\n0.Path={path}\n"),
        )
        .unwrap();
        assert!(!has_client_module(&mix));
        std::fs::write(mix.join(path), []).unwrap();
        assert!(has_client_module(&mix));
    }

    #[test]
    fn an_encrypted_mod_is_told_by_its_defining_files_only() {
        // The start of an encrypted file is all the check reads.
        let sealed = crate::util::content_crypt::MAGIC;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mod.ini"), "[Mod]\nName=Plain\n").unwrap();
        std::fs::write(dir.path().join("rulesmd.ini"), "[General]\n").unwrap();
        // A picture is not opened: an encrypted mod's INIs, MIX archives and
        // Wasm modules always are encrypted too.
        std::fs::write(dir.path().join("CAMEO.png"), sealed).unwrap();
        assert!(!holds_encrypted_files(dir.path()));
        std::fs::write(dir.path().join("ARTMD.INI"), sealed).unwrap();
        assert!(holds_encrypted_files(dir.path()));
    }

    #[test]
    fn mod_has_encrypted_files_finds_encrypted_loose_and_subdirectory_assets() {
        let sealed = crate::util::content_crypt::MAGIC;

        let loose_dir = tempfile::tempdir().unwrap();
        std::fs::write(loose_dir.path().join("custom.shp"), sealed).unwrap();
        assert!(!holds_encrypted_files(loose_dir.path()));
        assert!(mod_has_encrypted_files(loose_dir.path()));

        let nested_dir = tempfile::tempdir().unwrap();
        let sub = nested_dir.path().join("hd_art").join("pack");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("reference.pal"), b"plain").unwrap();
        assert!(!mod_has_encrypted_files(nested_dir.path()));
        std::fs::write(sub.join("reference.pal"), sealed).unwrap();
        assert!(mod_has_encrypted_files(nested_dir.path()));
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
        let config = "[Paths]\nGameDir=game\nMod=winter war\n";
        let path = root.join("VERA.INI");
        std::fs::write(&path, config).unwrap();
        let paths = crate::util::config::GameConfig::load_from(&root, &root.join("vera20k"))
            .unwrap()
            .paths;
        (root, paths)
    }

    #[test]
    fn only_the_active_mod_supplies_missing_hud_settings() {
        use crate::app::config::Config;
        use crate::util::config::GameConfig;
        let (root, paths) = settings("hud-defaults");
        let manifest = paths.mods_dir().join("Winter War").join("mod.ini");
        std::fs::write(
            &manifest,
            "[HUD]\nUnitCommandPanel=yes\nRadarCoverage=yes\n",
        )
        .unwrap();
        let start = |switch: ModSwitch, settings: &str| {
            std::fs::write(
                root.join("VERA.INI"),
                format!("[Paths]\nGameDir=game\nMod=winter war\n[VERA]\n{settings}"),
            )
            .unwrap();
            let mut config = GameConfig::load_from(&root, &root.join("vera20k")).unwrap();
            let mods = begin(&config.paths, Some(&switch), true);
            mods.apply_hud_defaults(&mut config.graphics);
            let view = Config::new(Some(config));
            (
                view.unit_command_panel_enabled(),
                view.radar_coverage_enabled(),
            )
        };
        let selected = || ModSwitch::Use("Winter War".into());
        assert_eq!(start(selected(), ""), (true, true));
        assert_eq!(start(ModSwitch::NoMod, ""), (false, false));
        assert_eq!(start(ModSwitch::Use("missing".into()), ""), (false, false));
        assert_eq!(start(selected(), "UnitCommandPanel=no\n"), (false, true));
        assert_eq!(start(selected(), "RadarCoverage=off\n"), (true, false));
        assert_eq!(
            start(ModSwitch::NoMod, "UnitCommandPanel=yes\n"),
            (true, false)
        );
        assert!(!Config::new(None).unit_command_panel_enabled());
        std::fs::write(&manifest, "[Mod]\nName=Another mod\n").unwrap();
        assert_eq!(start(selected(), ""), (false, false));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mods_menu_preserves_profile_and_forgets_the_mod_on_request() {
        let (root, paths) = settings("persist-choice");
        let mut mods = Mods::default();
        let file = root.join("VERA.INI");
        std::fs::write(&file, b"[Audio]\nSoundVolume=0.25\n[Paths]\nGameDir=game\n").unwrap();
        let read = || {
            crate::util::config::GameConfig::load_from(&root, &root.join("vera20k"))
                .unwrap()
                .paths
        };
        mods.keep_order(&paths, &["冬天; test".into()]).unwrap();
        assert_eq!(read().mod_name(), Some("冬天; test"));
        mods.keep_order(&paths, &[]).unwrap();
        assert_eq!(read().mod_name(), None);
        assert!(
            std::fs::read(file)
                .unwrap()
                .starts_with(b"[Audio]\nSoundVolume=0.25\n")
        );
        std::fs::remove_dir_all(root).unwrap();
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

        // A run the game starts for itself takes no choice from VERA.INI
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
    fn refused_or_unselected_manifests_leave_the_base_resources() {
        let (root, paths) = settings("manifest-refusal");
        let manifest = paths.mods_dir().join("Winter War").join("mod.ini");
        let base = IniRootConfig {
            sound: Some("host-sound.ini".into()),
            ..Default::default()
        };
        std::fs::write(
            &manifest,
            "[Files]\nRules=storm.ini\n[Archives]\nExpansionPrefix=storm\n[Extensions]\nAres=yes\n[HUD]\nUnitCommandPanel=yes\nRadarCoverage=yes\n",
        )
        .unwrap();
        let mut selected = begin(&paths, None, false);
        let (resources, setting, _, _) = selected.select_resources(
            &base,
            MediaArchiveMode::STOCK_DIGITAL,
            AresSetting::Off,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
        );
        assert!(selected.active.is_none());
        let mut graphics = crate::util::config::GraphicsConfig::default();
        selected.apply_hud_defaults(&mut graphics);
        assert_eq!(graphics.unit_command_panel, None);
        assert_eq!(graphics.radar_coverage, None);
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
        let (resources, setting, _, _) = resources_for(
            selected.as_ref(),
            &base,
            MediaArchiveMode::STOCK_DIGITAL,
            AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
        )
        .unwrap();
        assert_eq!(setting, AresSetting::On);
        assert_eq!(
            resources.ini.sound, None,
            "a declared Files section starts from stock"
        );
        std::fs::write(&manifest, "[Extensions]\nPhobos=yes\n").unwrap();
        let mut phobos_selected = begin(&paths, None, false);
        let (resources, _, _, phobos) = phobos_selected.select_resources(
            &base,
            MediaArchiveMode::STOCK_DIGITAL,
            AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Off,
        );
        assert!(phobos_selected.active.is_none());
        assert!(
            phobos_selected
                .notice
                .as_deref()
                .unwrap()
                .contains("requires Phobos")
        );
        assert_eq!(resources, ResourceConfig::from_ini(base.clone()));
        assert_eq!(phobos, crate::util::phobos_launch::PhobosSetting::Off);
        let phobos_active = launch_mod(&paths, None).unwrap();
        let (resources, _, _, phobos) = resources_for(
            phobos_active.as_ref(),
            &base,
            MediaArchiveMode::STOCK_DIGITAL,
            AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
        )
        .unwrap();
        assert!(resources.requires_phobos);
        assert_eq!(phobos, crate::util::phobos_launch::PhobosSetting::On);
        let mut original = begin(&paths, Some(&ModSwitch::NoMod), true);
        assert_eq!(
            original.select_resources(
                &base,
                MediaArchiveMode::STOCK_DIGITAL,
                AresSetting::Auto,
                crate::util::kratos_launch::KratosSetting::Auto,
                crate::util::phobos_launch::PhobosSetting::Auto,
            ),
            (
                ResourceConfig::from_ini(base.clone()),
                AresSetting::Auto,
                crate::util::kratos_launch::KratosSetting::Auto,
                crate::util::phobos_launch::PhobosSetting::Auto,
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
                crate::util::kratos_launch::KratosSetting::Auto,
                crate::util::phobos_launch::PhobosSetting::Auto,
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
    fn a_kept_order_is_read_back_and_a_later_mod_line_wins() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("vera20k");
        let ini_path = root.path().join("VERA.INI");
        let read = || {
            crate::util::config::GameConfig::load_from(root.path(), &exe)
                .unwrap()
                .paths
        };
        // Settings of the experimental option, with a list of its own.
        std::fs::write(
            &ini_path,
            "[Paths]\nGameDir=game\nMod=Solo\n[VERA]\nExperimentalMaster=yes\n\
             MultiModMode=yes\n[MultiMod]\n0=Old\n1=List\n",
        )
        .unwrap();
        let paths = read();
        let mut mods = begin(&paths, Some(&ModSwitch::NoMod), false);
        assert_eq!(mods.kept(), ["Old", "List"]);

        mods.keep_order(&paths, &["Alpha".into(), "Beta;Two".into()])
            .unwrap();
        assert_eq!(read().mod_order(), ["Alpha", "Beta;Two"]);
        assert_eq!(read().mod_name(), Some("Alpha"));
        let saved = std::fs::read_to_string(&ini_path).unwrap();
        assert!(saved.contains("ExperimentalMaster=yes") && !saved.contains("MultiModMode"));

        // An older version or a launcher writes only `[Paths] Mod`.
        std::fs::write(&ini_path, saved.replace("Mod=Alpha", "Mod=Solo")).unwrap();
        assert_eq!(read().mod_order(), ["Solo"]);

        for one_or_none in [vec!["Beta".to_owned()], Vec::new()] {
            mods.keep_order(&paths, &["Alpha".into(), "Beta".into()])
                .unwrap();
            mods.keep_order(&paths, &one_or_none).unwrap();
            assert_eq!(read().mod_order(), one_or_none);
            let saved = std::fs::read_to_string(&ini_path).unwrap();
            assert!(!saved.contains("[MultiMod]"), "{saved}");
        }
    }

    #[test]
    fn one_mod_starts_alone_and_two_start_as_one_stack() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("vera20k");
        let mods_dir = root.path().join("Mods");
        std::fs::create_dir_all(mods_dir.join("Alpha")).unwrap();
        std::fs::create_dir_all(mods_dir.join("Beta")).unwrap();
        std::fs::write(mods_dir.join("Alpha/a.shp"), b"a").unwrap();
        std::fs::write(mods_dir.join("Beta/b.shp"), b"b").unwrap();

        // A list that `[Paths] Mod` does not start is left over.
        std::fs::write(
            root.path().join("VERA.INI"),
            "[Paths]\nGameDir=game\nMod=Alpha\n[MultiMod]\n0=Beta\n1=Alpha\n",
        )
        .unwrap();
        let cfg = crate::util::config::GameConfig::load_from(root.path(), &exe).unwrap();
        let single = begin(&cfg.paths, None, false);
        assert_eq!(single.active().map(|a| a.folder.as_str()), Some("Alpha"));
        assert_eq!(single.order(), ["Alpha"]);

        // 0 mods => original game
        std::fs::write(
            root.path().join("VERA.INI"),
            "[Paths]\nGameDir=game\n",
        )
        .unwrap();
        let cfg = crate::util::config::GameConfig::load_from(root.path(), &exe).unwrap();
        let none = begin(&cfg.paths, None, false);
        assert!(none.active().is_none());

        // 1 mod => opened by itself, spelled as its folder is
        std::fs::write(
            root.path().join("VERA.INI"),
            "[Paths]\nGameDir=game\nMod=alpha\n",
        )
        .unwrap();
        let cfg = crate::util::config::GameConfig::load_from(root.path(), &exe).unwrap();
        let one = begin(&cfg.paths, None, false);
        assert_eq!(one.active().map(|a| a.folder.as_str()), Some("Alpha"));
        assert_eq!(one.order(), &["Alpha"]);

        // 2 mods => composed + picture switch resolves prepared dir directly
        std::fs::write(
            root.path().join("VERA.INI"),
            "[Paths]\nGameDir=game\nMod=Alpha\n[MultiMod]\n0=Alpha\n1=Beta\n",
        )
        .unwrap();
        let cfg = crate::util::config::GameConfig::load_from(root.path(), &exe).unwrap();
        let two = begin(&cfg.paths, None, false);
        let active = two.active().expect("composed mod");
        assert!(active.folder.starts_with("multimod:"));
        let picture_switch = ModSwitch::Picture {
            folder: active.folder.clone(),
            prepared: active.dir.path().to_path_buf(),
        };
        let child = begin(&cfg.paths, Some(&picture_switch), true);
        assert_eq!(
            child.active().map(|a| a.folder.as_str()),
            Some(active.folder.as_str())
        );

        // Crash recovery: simulate dead start record for the same composite key.
        let composite_key = active.folder.clone();
        drop((single, none, one, child, two));
        std::fs::write(root.path().join(START_RECORD), composite_key.as_bytes()).unwrap();
        let skipped = begin(&cfg.paths, None, false);
        assert!(skipped.active().is_none());
        assert!(skipped.notice.is_some());
    }

    fn row(folder: &str) -> Listed {
        Listed::for_test(folder, "1.0")
    }

    fn order(folders: &[&str]) -> Vec<String> {
        folders.iter().map(|folder| (*folder).to_owned()).collect()
    }

    fn mix(name: &str, folders: &[&str]) -> ModMix {
        ModMix {
            name: name.into(),
            folders: order(folders),
        }
    }

    #[test]
    fn mods_go_in_the_mix_in_the_order_they_are_added() {
        let future = Listed::too_new_for_test("Future");
        let installed = vec![Listed::original(), row("Zulu"), row("Alpha"), future];
        let mut mods = Mods {
            // What is played is no part of a new mix.
            kept: order(&["Alpha", "Zulu"]),
            page: Some(installed.clone()),
            ..Mods::default()
        };
        mods.open_draft(&installed);
        assert_eq!(mods.draft(), Some(&[][..]));
        assert!(mods.can_mix() && !mods.mix_is_enough());

        assert!(!mods.toggle("Future"), "it needs a newer version");
        assert!(mods.toggle("Alpha"));
        assert!(!mods.mix_is_enough(), "one mod is no mix");
        assert!(mods.toggle("Zulu"));
        assert_eq!(mods.position_of("zulu"), Some(1));
        assert!(mods.mix_is_enough());
        // Out and in again: it loads last.
        assert!(!mods.toggle("Alpha"));
        assert!(mods.toggle("Alpha"));
        assert_eq!(mods.draft(), Some(&order(&["Zulu", "Alpha"])[..]));
        let ordered = mix_rows(&installed, mods.draft().unwrap());
        let folders: Vec<Option<&str>> = ordered.iter().map(|r| r.folder.as_deref()).collect();
        assert_eq!(folders, [Some("Zulu"), Some("Alpha"), Some("Future")]);

        // Back on the page, what the player left there is kept, except for a
        // mod that is gone.
        mods.open_draft(&installed);
        assert_eq!(mods.draft(), Some(&order(&["Zulu", "Alpha"])[..]));
        mods.open_draft(&installed[..2]);
        assert_eq!(mods.draft(), Some(&order(&["Zulu"])[..]));
        assert!(!mods.mix_is_enough());
    }

    #[test]
    fn a_mod_moves_one_place_up_or_down_in_the_mix() {
        let installed = vec![Listed::original(), row("Alpha"), row("Beta"), row("Gamma")];
        let mut mods = Mods {
            page: Some(installed.clone()),
            ..Mods::default()
        };
        mods.open_draft(&installed);
        assert!(!mods.move_in_mix("Alpha", -1), "nothing is in the mix yet");
        for folder in ["Alpha", "Beta", "Gamma"] {
            assert!(mods.toggle(folder));
        }
        assert_eq!(mods.draft(), Some(&order(&["Alpha", "Beta", "Gamma"])[..]));
        assert!(
            !mods.move_in_mix("Alpha", -1),
            "the first has no place above"
        );
        assert!(!mods.move_in_mix("Gamma", 1), "the last has no place below");
        assert!(!mods.move_in_mix("Other", 1), "not in the mix");
        assert!(mods.move_in_mix("Gamma", -1));
        assert_eq!(mods.draft(), Some(&order(&["Alpha", "Gamma", "Beta"])[..]));
        let listed: Vec<String> = mix_rows(&installed, mods.draft().unwrap())
            .iter()
            .filter_map(|row| row.folder.clone())
            .collect();
        assert_eq!(listed, ["Alpha", "Gamma", "Beta"]);
        assert!(mods.move_in_mix("Gamma", -1));
        assert_eq!(mods.draft(), Some(&order(&["Gamma", "Alpha", "Beta"])[..]));
        assert!(!mods.move_in_mix("Gamma", -1));
        assert!(mods.move_in_mix("Gamma", 1));
        assert_eq!(mods.draft(), Some(&order(&["Alpha", "Gamma", "Beta"])[..]));
        assert!(mods.move_in_mix("Alpha", 1));
        assert_eq!(mods.draft(), Some(&order(&["Gamma", "Alpha", "Beta"])[..]));
        assert_eq!(mods.position_of("Alpha"), Some(1));
    }

    #[test]
    fn a_mix_is_a_row_between_the_original_game_and_the_mods() {
        let future = Listed::too_new_for_test("Future");
        let installed = vec![Listed::original(), row("Alpha"), row("Beta"), future];
        let mods = Mods {
            mixes: vec![
                mix("Favourites", &["beta", "Alpha"]),
                mix("", &["Alpha", "Beta", "Gone"]),
                mix("", &["Alpha", "Future"]),
            ],
            ..Mods::default()
        };
        let rows = mods.rows(installed.clone());
        let titles: Vec<_> = rows.iter().skip(1).map(|row| row.title().into_owned()).collect();
        assert_eq!(
            titles,
            [
                "Favourites",
                "Alpha + Beta (+1)",
                "Alpha + Future",
                "Alpha 1.0",
                "Beta 1.0",
                "Future 1.0"
            ]
        );
        assert!(rows[0].is_original() && rows[1..].iter().all(|row| !row.is_original()));
        assert_eq!(rows[1].order(), order(&["beta", "Alpha"]));
        assert!(rows[1].about().unwrap().contains("Beta, Alpha"));
        assert!(mods.can_switch_to(&rows[1]));
        // A mix is only played whole.
        assert_eq!(rows[2].missing.as_deref(), Some("Gone"));
        assert!(!mods.can_switch_to(&rows[2]));
        assert_eq!(rows[3].needs.as_deref(), Some("99.0.0"));
        assert!(!mods.can_switch_to(&rows[3]));

        let listing = Mods { page: Some(rows), ..mods };
        assert_eq!(listing.mixes_with("BETA").unwrap(), "Favourites, Alpha + Beta (+1)");
        assert_eq!(listing.mixes_with("Other"), None);
        let long = |n: usize| mix(&format!("{n}{}", "x".repeat(40)), &["Alpha", &format!("B{n}")]);
        let many = Mods { mixes: (0..5).map(long).collect(), ..Mods::default() };
        let named = many.mixes_with("alpha").unwrap();
        assert!(named.starts_with("0x") && named.contains(", 1x") && named.ends_with(", +3"));
        assert_eq!(listing.mix_title(&order(&["Beta", "Alpha"])), "Favourites");
        assert_eq!(listing.given_name(&order(&["Alpha", "Future"])), None);
        assert!(Mods::default().rows(Vec::new()).is_empty());
    }

    #[test]
    fn play_is_lit_for_what_is_not_played_alone() {
        let (original, alpha, beta) = (Listed::original(), row("Alpha"), row("Beta"));
        let installed = [original.clone(), alpha.clone(), beta.clone()];
        let both = mix_row(&mix("", &["Alpha", "Beta"]), &installed);
        let turned = mix_row(&mix("", &["Beta", "Alpha"]), &installed);
        let playing = |run: &[&str], kept: &[&str]| Mods {
            order: order(run),
            kept: order(kept),
            ..Mods::default()
        };
        let stock = playing(&[], &[]);
        assert!(stock.in_use(&original) && !stock.can_switch_to(&original));
        assert!(stock.can_switch_to(&alpha) && stock.can_switch_to(&both));
        let alone = playing(&["Alpha"], &["alpha"]);
        assert!(alone.in_use(&alpha) && !alone.can_switch_to(&alpha));
        assert!(alone.can_switch_to(&beta) && alone.can_switch_to(&original));
        // Its mods are played too, but not alone.
        let mixed = playing(&["Alpha", "Beta"], &["Alpha", "Beta"]);
        assert!(mixed.in_use(&both) && !mixed.can_switch_to(&both));
        assert!(!mixed.in_use(&alpha) && mixed.can_switch_to(&alpha) && mixed.plays("alpha"));
        assert!(!mixed.in_use(&turned) && mixed.can_switch_to(&turned));
        // A start that failed plays something else than was asked for.
        assert!(playing(&[], &["Alpha"]).can_switch_to(&alpha));
        assert!(playing(&[], &["Alpha"]).can_switch_to(&original));
        assert!(playing(&[], &["Alpha", "Beta"]).can_switch_to(&both));
        assert!(!stock.can_switch_to(&Listed::too_new_for_test("Future")));
    }

    #[test]
    fn mixes_are_kept_played_and_deleted_by_themselves() {
        let root = tempfile::tempdir().unwrap();
        let ini_path = root.path().join("VERA.INI");
        let read = || {
            crate::util::config::GameConfig::load_from(root.path(), &root.path().join("vera20k"))
                .unwrap()
                .paths
        };
        let text = || std::fs::read_to_string(&ini_path).unwrap();
        // A mix saved before mixes were kept by themselves.
        std::fs::write(
            &ini_path,
            "[Paths]\nGameDir=game\nMod=Alpha\n[MultiMod]\nFollowsMod=yes\n0=Alpha\n1=Beta\n",
        )
        .unwrap();
        let paths = read();
        let mut mods = begin(&paths, Some(&ModSwitch::NoMod), true);
        assert_eq!(mods.mixes, [mix("", &["Alpha", "Beta"])]);

        // It stays when one mod or the original game is played instead.
        for played in [order(&["Beta"]), Vec::new()] {
            mods.keep_order(&paths, &played).unwrap();
            assert_eq!(read().mod_order(), played);
            assert_eq!(read().mod_mixes(), [mix("", &["Alpha", "Beta"])]);
        }

        // A new one is saved, opened on once, and not yet played.
        let turned = order(&["Beta", "Alpha"]);
        mods.set_draft(turned.clone());
        mods.keep_mix(&paths, "Snow; and\tice", turned.clone()).unwrap();
        assert_eq!(mods.draft(), None);
        let rows = mods.rows(vec![Listed::original(), row("Alpha"), row("Beta")]);
        mods.set_page(Some(rows));
        assert_eq!((mods.take_made(), mods.take_made()), (Some(2), None));
        let two = [mix("", &["Alpha", "Beta"]), mix("Snow; andice", &["Beta", "Alpha"])];
        assert_eq!(read().mod_mixes(), &two);
        assert!(read().mod_order().is_empty());

        // Another copy of the game knows nothing of one made here since, and
        // leaves it.
        let mut other = begin(&paths, Some(&ModSwitch::NoMod), true);
        assert_eq!(other.mixes.len(), 1);
        other.keep_order(&paths, &order(&["Alpha"])).unwrap();
        assert_eq!(read().mod_mixes(), &two);
        assert_eq!(other.mixes, two);
        // Nor does naming or deleting a mix here undo what that one plays next.
        mods.keep_mix(&paths, "Third", order(&["Alpha", "Gamma"])).unwrap();
        assert_eq!(read().mod_order(), ["Alpha"]);
        mods.drop_mix(&paths, &order(&["Alpha", "Gamma"])).unwrap();
        assert_eq!(read().mod_order(), ["Alpha"]);
        assert_eq!(mods.kept(), ["Alpha"]);

        // The same mods in the same order are the same mix, by a new name, also
        // where that is spelled otherwise.
        mods.keep_mix(&paths, "Ice", order(&["beta", "alpha"])).unwrap();
        assert_eq!(mods.take_made(), Some(2));
        assert_eq!(read().mod_mixes(), &[two[0].clone(), mix("Ice", &["Beta", "Alpha"])]);

        // Deleting the mix that is played next leaves the original game, and
        // the other mix.
        mods.keep_order(&paths, &turned).unwrap();
        mods.drop_mix(&paths, &turned).unwrap();
        assert_eq!(read().mod_mixes(), &two[..1]);
        assert!(mods.kept().is_empty());
        assert!(read().mod_order().is_empty() && !text().contains("[MultiMod]"));
        // Deleting another one leaves what is played.
        mods.keep_order(&paths, &order(&["Beta"])).unwrap();
        mods.drop_mix(&paths, &two[0].folders).unwrap();
        assert!(!text().contains("ModMix"), "{}", text());
        assert_eq!(read().mod_order(), ["Beta"]);
        assert!(mods.mixes.is_empty());
    }

    #[test]
    fn a_renamed_or_deleted_mod_is_followed_everywhere() {
        let (root, paths) = settings("replace-folder");
        let read = || {
            crate::util::config::GameConfig::load_from(&root, &root.join("vera20k")).unwrap().paths
        };
        let mut mods = begin(&paths, Some(&ModSwitch::NoMod), true);
        mods.keep_mix(&paths, "Three", order(&["Alpha", "Beta", "Gamma"])).unwrap();
        mods.keep_order(&paths, &order(&["Alpha", "Beta", "Gamma"])).unwrap();
        mods.set_draft(order(&["Beta", "Delta"]));
        mods.replace_folder(&paths, "beta", Some("New")).unwrap();
        assert_eq!(read().mod_order(), ["Alpha", "New", "Gamma"]);
        assert_eq!(read().mod_mixes(), &[mix("Three", &["Alpha", "New", "Gamma"])]);
        assert_eq!(mods.draft(), Some(&order(&["New", "Delta"])[..]));
        mods.replace_folder(&paths, "Alpha", None).unwrap();
        assert_eq!(read().mod_order(), ["New", "Gamma"]);
        assert_eq!(mods.mixes, [mix("Three", &["New", "Gamma"])]);
        // No mix and no start names it, so the settings are left alone.
        let before = std::fs::read(root.join("VERA.INI")).unwrap();
        mods.replace_folder(&paths, "Delta", None).unwrap();
        assert_eq!(std::fs::read(root.join("VERA.INI")).unwrap(), before);
        assert_eq!(mods.draft(), Some(&order(&["New"])[..]));
        mods.replace_folder(&paths, "Gamma", None).unwrap();
        assert_eq!(read().mod_order(), ["New"]);
        assert!(read().mod_mixes().is_empty() && mods.mixes.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn editing_a_saved_mix_rewrites_it_in_place() {
        let (root, paths) = settings("edit-mix");
        let read = || {
            crate::util::config::GameConfig::load_from(&root, &root.join("vera20k"))
                .unwrap()
                .paths
        };
        let mut mods = begin(&paths, Some(&ModSwitch::NoMod), true);
        mods.keep_mix(&paths, "Favourites", order(&["Alpha", "Beta", "Gamma"]))
            .unwrap();
        mods.keep_order(&paths, &order(&["Alpha", "Beta", "Gamma"]))
            .unwrap();
        mods.edit_mix(&order(&["Alpha", "Beta", "Gamma"]));
        assert!(mods.editing_mix());
        assert_eq!(
            mods.edit_origin(),
            Some(&order(&["Alpha", "Beta", "Gamma"])[..])
        );
        assert!(mods.move_in_mix("Beta", -1));
        let folders = mods.draft().unwrap().to_vec();
        // The name on offer is the saved mix's own and stays as it is.
        let name = mods.stored_mix_name("Favourites", &folders);
        assert_eq!(name, "Favourites");
        mods.keep_mix(&paths, &name, folders).unwrap();
        assert!(!mods.editing_mix() && mods.draft().is_none());
        assert_eq!(
            read().mod_mixes(),
            [mix("Favourites", &["Beta", "Alpha", "Gamma"])]
        );
        // It was what the next start played, so that follows the edit too.
        assert_eq!(read().mod_order(), ["Beta", "Alpha", "Gamma"]);
        // Editing another mix leaves what the next start plays alone.
        mods.keep_order(&paths, &order(&["Alpha"])).unwrap();
        mods.edit_mix(&order(&["Beta", "Alpha", "Gamma"]));
        assert!(mods.move_in_mix("Alpha", -1));
        let folders = mods.draft().unwrap().to_vec();
        let name = mods.stored_mix_name("Favourites", &folders);
        mods.keep_mix(&paths, &name, folders).unwrap();
        assert_eq!(
            read().mod_mixes(),
            [mix("Favourites", &["Alpha", "Beta", "Gamma"])]
        );
        assert_eq!(read().mod_order(), ["Alpha"]);
        // Removing the middle mod must shorten both lists on disk.
        let original = order(&["Alpha", "Beta", "Gamma"]);
        mods.keep_order(&paths, &original).unwrap();
        mods.edit_mix(&original);
        assert!(!mods.toggle("Beta"));
        let shorter = mods.draft().unwrap().to_vec();
        mods.keep_mix(&paths, "Favourites", shorter).unwrap();
        let saved = read();
        assert_eq!(saved.mod_mixes(), [mix("Favourites", &["Alpha", "Gamma"])]);
        assert_eq!(saved.mod_order(), ["Alpha", "Gamma"]);

        // An unnamed mix keeps following its mods after an edit.
        mods.keep_mix(&paths, "", order(&["Alpha", "Beta"]))
            .unwrap();
        mods.edit_mix(&order(&["Alpha", "Beta"]));
        assert_eq!(
            mods.stored_mix_name("Alpha + Beta", &order(&["Beta", "Alpha"])),
            ""
        );
    }

    #[test]
    fn a_deleted_mod_leaves_the_others_and_its_name_free() {
        let (root, paths) = settings("delete-folder");
        let mods_dir = root.join("Mods");
        let make = |folder: &str| {
            std::fs::create_dir_all(mods_dir.join(folder).join("Maps")).unwrap();
            std::fs::write(mods_dir.join(folder).join("Maps/a.map"), b"a").unwrap();
        };
        let listed = || {
            let rows = installed(&paths).into_iter().filter_map(|row| row.folder);
            rows.collect::<Vec<_>>()
        };
        make("Winter War");
        make("Snow");
        // What a deletion that was cut short left behind.
        make(".vera20k-deleted-0");
        delete_folder(&paths, "Snow").unwrap();
        assert_eq!(listed(), ["Winter War"]);
        assert!(!mods_dir.join("Snow").exists());
        assert!(!mods_dir.join(".vera20k-deleted-0").exists());
        assert!(mods_dir.join("Winter War/Maps/a.map").is_file());
        assert!(delete_folder(&paths, "Snow").is_err());
        // The longest name a folder can have.
        let long = "x".repeat(255);
        make(&long);
        delete_folder(&paths, &long).unwrap();
        assert_eq!(listed(), ["Winter War"]);

        // A folder kept elsewhere and linked here only loses the link.
        #[cfg(unix)]
        {
            let elsewhere = root.join("elsewhere");
            std::fs::create_dir_all(&elsewhere).unwrap();
            std::fs::write(elsewhere.join("rulesmd.ini"), b"[General]\n").unwrap();
            std::os::unix::fs::symlink(&elsewhere, mods_dir.join("Linked")).unwrap();
            delete_folder(&paths, "Linked").unwrap();
            assert_eq!(listed(), ["Winter War"]);
            assert!(elsewhere.join("rulesmd.ini").is_file());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_mod_cannot_bring_its_own_stack_folder() {
        let (root, paths) = settings("reserved-folder");
        let folder = root.join("Mods").join("Winter War");
        std::fs::create_dir_all(folder.join("Vera-MultiMod")).unwrap();
        let refused = resolve(&paths, "Winter War", None).unwrap_err();
        assert!(refused.contains("vera-multimod"), "{refused}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn full_conversion_detection_and_conflict_slots() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("vera20k");
        let mods_dir = root.path().join("Mods");
        std::fs::create_dir_all(mods_dir.join("ClientMO/Resources")).unwrap();
        std::fs::write(
            mods_dir.join("ClientMO/Resources/ClientDefinitions.ini"),
            "[Settings]\n",
        )
        .unwrap();

        std::fs::create_dir_all(mods_dir.join("StandaloneRules")).unwrap();
        std::fs::write(
            mods_dir.join("StandaloneRules/rulesmd.ini"),
            "[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n[AI]\nBuildConst=GACNST\n",
        )
        .unwrap();

        std::fs::create_dir_all(mods_dir.join("StandaloneAi")).unwrap();
        let mut big_ai =
            String::from("[TaskForces]\n0=TF1\n[TeamTypes]\n0=TT1\n[AITriggerTypes]\n0=TR1\n");
        big_ai.push_str(&"; padding line\n".repeat(5000));
        std::fs::write(mods_dir.join("StandaloneAi/aimd.ini"), big_ai).unwrap();

        std::fs::create_dir_all(mods_dir.join("DeltaAddon")).unwrap();
        std::fs::write(
            mods_dir.join("DeltaAddon/mod.ini"),
            "[Mod]\nName=Delta\n[Files]\nRules=delta-rules.ini\n",
        )
        .unwrap();
        std::fs::write(
            mods_dir.join("DeltaAddon/delta-rules.ini"),
            "[$Include]\n1=rulesmd.ini\n[InfantryTypes]\n+=SDOG\n",
        )
        .unwrap();

        std::fs::write(root.path().join("VERA.INI"), "[Paths]\nGameDir=game\n").unwrap();
        let cfg = crate::util::config::GameConfig::load_from(root.path(), &exe).unwrap();
        assert!(!installed(&cfg.paths).iter().any(Listed::is_full_conversion));
        let rows = installed_with_kinds(&cfg.paths);
        let is_full = |folder: &str| {
            rows.iter()
                .find(|r| r.folder.as_deref() == Some(folder))
                .expect(folder)
                .is_full_conversion()
        };
        assert!(is_full("ClientMO"));
        assert!(is_full("StandaloneRules"));
        assert!(is_full("StandaloneAi"));
        assert!(!is_full("DeltaAddon"));

        let mut mods = Mods {
            page: Some(rows),
            ..Mods::default()
        };
        mods.set_draft(vec!["DeltaAddon".into(), "ClientMO".into()]);
        assert!(mods.full_conversion_conflict_slots().is_empty());

        mods.set_draft(vec![
            "DeltaAddon".into(),
            "ClientMO".into(),
            "StandaloneRules".into(),
        ]);
        assert_eq!(mods.full_conversion_conflict_slots(), vec![2, 3]);

        mods.set_draft(vec![
            "ClientMO".into(),
            "DeltaAddon".into(),
            "StandaloneRules".into(),
        ]);
        assert_eq!(mods.full_conversion_conflict_slots(), vec![1, 3]);
    }
}
