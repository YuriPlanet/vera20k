//! Selection of retail INI bytes at the production archive boundary.
//!
//! Selection transfers parsed snapshots to NativeRulesProcessOwner. It does not
//! own registry transitions or implement another layer/parser. Source identities
//! describe exactly the consumed buffer, including loose-file winners.
use std::sync::Arc;

use crate::assets::asset_manager::{AssetManager, AssetResolutionRef};
use crate::assets::error::AssetError;
use crate::assets::mix_archive::MixArchive;
use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::directives::{
    DirectiveDiagnostic, DirectiveOptions, include_identity, process_directives,
};
use crate::rules::personal_rules::PersonalRules;
use crate::rules::process_owner::{NativeLangRuleSource, NativeRulesProcessOwner};
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};
use crate::util::sha256::sha256_hex;

const MAX_INCLUDED_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const INCLUDE_BYTES_EXCEEDED: &str = "INI included sources exceed the 32 MiB expansion budget";

#[derive(Clone, Debug, serde::Serialize)]
pub struct IniSourceIdentity {
    pub logical_name: String,
    pub source_archive: String,
    pub entry_id: i32,
    pub payload_len: usize,
    pub source_sha256: String,
}

#[derive(Debug, Clone)]
pub struct SelectedIni {
    pub ini: IniFile,
    /// Root bytes parsed before optional Ares include expansion. LANGRULE's
    /// native Digest covers this physical file, not the composed reader layer.
    pub physical_ini: IniFile,
    pub source: IniSourceIdentity,
    /// Physical child snapshots in traversal order (including repeated DAG
    /// references). Root identity still describes the original root bytes.
    pub included_sources: Vec<IniSourceIdentity>,
    pub directive_diagnostics: Vec<DirectiveDiagnostic>,
}

enum OptionalIniSelection {
    Absent,
    Selected(SelectedIni),
    SelectionFailed(String),
}

pub fn select_ini(assets: &AssetManager, name: &str) -> Result<SelectedIni, String> {
    select_game_ini(assets, name, assets.ships_ares())
}

/// `uimd.ini` as the game loads it, or `None` without the file. Ares.dll
/// hooks every `CCINIClass::ReadCCFile` (`0x004741F0`), so a game read the
/// Ares way expands the file's `[#include]` like any other INI ([`select_ini`]),
/// and every build expands the document's own `[$Include]` and `$Inherits`.
/// A file that fails to load reads as absent, as a missing one does.
pub fn select_uimd(assets: &AssetManager) -> Option<IniFile> {
    read_uimd(assets, assets.ships_ares())
}

/// A mod can put its only campaign setting behind `[#include]`. Scope Ares
/// reading to the campaign dialog so the sidebar still uses the launch mode.
/// As for other INIs, `[$Include]` takes precedence when both are present.
pub fn select_campaign_uimd(assets: &AssetManager) -> Option<IniFile> {
    read_uimd(assets, true)
}

fn read_uimd(assets: &AssetManager, ares: bool) -> Option<IniFile> {
    match select_optional_ini(assets, "UIMD.INI", ares) {
        OptionalIniSelection::Absent => None,
        OptionalIniSelection::Selected(selected) => Some(selected.ini),
        OptionalIniSelection::SelectionFailed(error) => {
            log::warn!("Could not load UIMD.INI: {error}");
            None
        }
    }
}

/// [`select_ini`] for a game that ships `ares.mix` or not: such a game loads
/// its INIs with Ares' syntax and `[#include]` (`ares_switch::ares_way`), as
/// its launch does. Every build then expands the document's own directives:
/// Phobos `[$Include]` and `$Inherits` are data, not a build capability.
pub(crate) fn select_game_ini(
    assets: &AssetManager,
    name: &str,
    ships_ares: bool,
) -> Result<SelectedIni, String> {
    if let Some(selected) = assets.room_inis.as_ref().and_then(|room| room.get(name)) {
        return selected
            .clone()
            .ok_or_else(|| format!("room INI {name} is absent"));
    }
    let _ares_way = crate::rules::ares_switch::read_ares_way(ships_ares);
    select_ini_with_options(assets, name, DirectiveOptions::production())
}

/// Explicit file-composition probe. Tool callers may inspect extension syntax
/// independently of the gameplay capability selected at compile time.
pub fn select_ini_with_options(
    assets: &AssetManager,
    name: &str,
    options: DirectiveOptions,
) -> Result<SelectedIni, String> {
    let mut selected = select_physical_ini(assets, name)?;
    let (expanded, included_sources) = expand_ini_with_assets(assets, selected.ini, name, options)?;
    selected.ini = expanded.ini;
    selected.included_sources = included_sources;
    selected.directive_diagnostics = expanded.diagnostics;
    Ok(selected)
}

/// Maps already own their decoded physical INI (including MMX wrappers).
/// They enter the same traversal/provider instead of selecting a second root.
pub fn expand_ini_with_assets(
    assets: &AssetManager,
    ini: IniFile,
    name: &str,
    options: DirectiveOptions,
) -> Result<
    (
        crate::rules::ini_parser::directives::ExpandedIni,
        Vec<IniSourceIdentity>,
    ),
    String,
> {
    let mut included_sources = Vec::new();
    let mut included_bytes = 0usize;
    let mut exceeded_budget = false;
    let expanded = process_directives(
        ini,
        name,
        |reference| {
            // All references share the production VFS root; do not rebase on the
            // including document's host directory or open arbitrary host paths.
            let logical = include_identity(reference);
            let remaining = MAX_INCLUDED_SOURCE_BYTES - included_bytes;
            let resolved = match assets.resolve_ref_bounded(&logical, remaining) {
                Ok(Some(resolved)) => resolved,
                Ok(None) => return Ok(None),
                Err(AssetError::ReadLimitExceeded { .. }) => {
                    exceeded_budget = true;
                    return Err(INCLUDE_BYTES_EXCEEDED.into());
                }
                Err(error) => return Err(error.to_string()),
            };
            // An existing zero-byte file is present, not missing: Phobos loads
            // it through `CCFileClass`/`ReadCCFile` and Ares also keeps the
            // read. Only an unresolved reference answers `None`.
            // Charge every physical read, including repeated DAG references,
            // before parsing. Resolution enforces the remaining budget before
            // reading or retaining the first loose snapshot, not afterwards.
            included_bytes += resolved.bytes.len();
            log::info!(
                "Including {logical} ({} bytes) from {}",
                resolved.bytes.len(),
                resolved.source_archive
            );
            included_sources.push(source_identity(&logical, &resolved));
            Ok(Some(resolved.bytes.to_vec()))
        },
        options,
    );
    if exceeded_budget {
        return Err(INCLUDE_BYTES_EXCEEDED.into());
    }
    let expanded = expanded.map_err(|error| error.to_string())?;
    for diagnostic in &expanded.diagnostics {
        log::warn!("INI directive: {diagnostic}");
    }
    Ok((expanded, included_sources))
}

fn select_physical_ini(assets: &AssetManager, name: &str) -> Result<SelectedIni, String> {
    let selected = assets
        .resolve_ref(name)
        .ok_or_else(|| format!("retail INI {name} is unavailable"))?;
    parse_physical_ini(name, selected)
}

fn parse_physical_ini(name: &str, selected: AssetResolutionRef<'_>) -> Result<SelectedIni, String> {
    log::info!(
        "Loading {name} ({} bytes) from {}",
        selected.bytes.len(),
        selected.source_archive
    );
    let ini = IniFile::from_bytes(selected.bytes)
        .map_err(|error| format!("parse {name} from {}: {error}", selected.source_archive))?;
    Ok(SelectedIni {
        ini: ini.clone(),
        physical_ini: ini,
        included_sources: Vec::new(),
        directive_diagnostics: Vec::new(),
        source: source_identity(name, &selected),
    })
}

fn source_identity(name: &str, selected: &AssetResolutionRef<'_>) -> IniSourceIdentity {
    IniSourceIdentity {
        logical_name: name.to_owned(),
        source_archive: selected.source_archive.to_owned(),
        entry_id: selected.entry_id,
        payload_len: selected.bytes.len(),
        source_sha256: sha256_hex(selected.bytes),
    }
}

/// Select the native mode object's INI, if there is a mode object.
/// Reset668B8E..668BAA gates on that object, then always processes the INI
/// returned by 5D67B0. A missing file or empty filename therefore still adds
/// an empty Process pass, including its fixed-ART reads and weapon postpass.
/// `None` means no selected object, not an unavailable file. Missing sources
/// have no fabricated archive identity. Present parse failures propagate;
/// native behavior for malformed data is not established here.
pub fn select_mode_ini(
    assets: &AssetManager,
    selected_name: Option<&str>,
) -> Result<Option<IniFile>, String> {
    let Some(name) = selected_name else {
        return Ok(None);
    };
    let name = name.trim();
    if name.is_empty() {
        return Ok(Some(IniFile::empty()));
    }
    if let Some(selected) = assets.room_inis.as_ref().and_then(|room| room.get(name)) {
        return Ok(Some(
            selected
                .as_ref()
                .map_or_else(IniFile::empty, |ini| ini.ini.clone()),
        ));
    }
    if assets.resolve_ref(name).is_none() {
        log::warn!("Selected mode INI {name} is missing; processing an empty layer");
        return Ok(Some(IniFile::empty()));
    }
    select_ini(assets, name).map(|selected| Some(selected.ini))
}

/// Transient selected inputs, consumed when the process authority is constructed.
/// `langrule` contains a selected mod's optional source; with no mod selected,
/// VERA ignores it so localized installations share the original rules.
/// A physical absence and a selection/expansion failure are recorded separately.
/// Present empty and unverified files retain their physical byte count and parsed root
/// for the process owner's native Digest gate. ART is fixed and never enters
/// the scenario layer stack. Audio definitions are separately selected and
/// injected before Rules construction.
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub struct RetailRulesSources {
    pub rulesmd: SelectedIni,
    pub langrule: Option<SelectedIni>,
    langrule_selection_failure: Option<String>,
    pub artmd: SelectedIni,
    player_colors: Option<crate::rules::ini_parser::IniSection>,
    personal_rules: PersonalRules,
    /// The game is an Ares game (`AssetManager::ships_ares`): it mounted
    /// `ares.mix`, or the player's Ares setting is On.
    ships_ares: bool,
    /// The player's Ares setting is Off: no Ares key turns Ares on.
    ares_keys_off: bool,
    /// The player's Kratos setting (`AssetManager::kratos_setting`), which
    /// every game this owner loads carries into `RuleSet::kratos`.
    kratos_setting: crate::util::kratos_launch::KratosSetting,
    /// The player's NPatch setting (`AssetManager::npatch_setting`), which
    /// every game this owner loads carries into `RuleSet::npatch` and
    /// `RuleSet::npatch_fixes`.
    npatch_setting: crate::util::npatch_launch::NpatchSetting,
    /// The player's Phobos setting (AssetManager::phobos_setting), which
    /// every game this owner loads carries into RuleSet::phobos.
    phobos_setting: crate::util::phobos_launch::PhobosSetting,
    /// Whether a mod supplied the rules root, for the historical
    /// `[General] VeraAI=` default used by older recordings.
    mod_rules: bool,
}

impl RetailRulesSources {
    /// The game's startup sources, read as its asset manager says: an Ares
    /// game (`AssetManager::ships_ares`) or not, under the player's Ares
    /// setting (`AssetManager::ares_setting`).
    pub fn select(assets: &AssetManager) -> Result<Self, String> {
        Self::select_for_game(assets, assets.ships_ares())
    }

    /// [`Self::select`] for a game that ships `ares.mix` or not, whatever the
    /// archives `assets` mounted: a fixture that reads a stock install as an
    /// Ares game says so here.
    pub(crate) fn select_for_game(assets: &AssetManager, ships_ares: bool) -> Result<Self, String> {
        let rulesmd = select_game_ini(assets, assets.ini_roots().rules(), ships_ares)?;
        // VERA's Original mode deliberately omits the optional LANGRULE pass
        // of Load_Game_Rules (0x0052CD70) and Reset (0x00668B05). A selected
        // mod keeps it, including its native Digest validation and layering.
        let langrule = if assets.mod_selected() || assets.room_inis.is_some() {
            select_optional_ini(assets, "langrule.ini", ships_ares)
        } else {
            OptionalIniSelection::Absent
        };
        let (langrule, langrule_selection_failure) = match langrule {
            OptionalIniSelection::Absent => (None, None),
            OptionalIniSelection::Selected(selected) => (Some(selected), None),
            OptionalIniSelection::SelectionFailed(error) => (None, Some(error)),
        };
        let artmd = select_game_ini(assets, assets.ini_roots().art(), ships_ares)?;
        let player_colors = if assets.ares_setting() == crate::util::ares_launch::AresSetting::Off {
            None
        } else {
            read_uimd(assets, ships_ares).and_then(|ui| ui.section("Colors").cloned())
        };
        Ok(Self {
            rulesmd,
            langrule,
            langrule_selection_failure,
            artmd,
            player_colors,
            personal_rules: PersonalRules::default(),
            ships_ares,
            ares_keys_off: assets.ares_setting() == crate::util::ares_launch::AresSetting::Off,
            kratos_setting: assets.kratos_setting(),
            npatch_setting: assets.npatch_setting(),
            phobos_setting: assets.phobos_setting(),
            mod_rules: assets.room_inis.as_ref().map_or_else(
                || assets.mod_supplies(assets.ini_roots().rules()),
                |room| room.mod_rules,
            ),
        })
    }

    /// VERA-only source composition; physical source identities remain intact.
    /// No extra native Rules pass is introduced by a personal override: the
    /// owner composes it over each scenario's root and LANGRULE.
    pub fn with_personal_rules(mut self, personal_rules: PersonalRules) -> Self {
        self.personal_rules = personal_rules;
        self
    }

    /// The cold-started native Rules authority alone, without the shell
    /// compatibility projection [`Self::into_startup`] also derives.
    pub fn into_owner(
        self,
        sounds: Arc<SoundRegistry>,
        eva: Arc<EvaRegistry>,
    ) -> Result<NativeRulesProcessOwner, String> {
        let langrule = match (self.langrule, self.langrule_selection_failure) {
            (Some(source), _) => Some(NativeLangRuleSource::Selected(source)),
            (None, Some(error)) => Some(NativeLangRuleSource::SelectionFailed(error)),
            (None, None) => None,
        };
        let owner = NativeRulesProcessOwner::from_named_cold_start_sources(
            self.rulesmd.ini,
            langrule,
            self.artmd.ini,
            self.player_colors,
            sounds,
            eva,
            [
                self.rulesmd.source.logical_name,
                self.artmd.source.logical_name,
            ],
            self.personal_rules,
            self.ships_ares,
            self.ares_keys_off,
            self.kratos_setting,
            self.npatch_setting,
            self.phobos_setting,
            self.mod_rules,
        )
        .map_err(|error| format!("Native rules cold startup failed: {error}"))?;
        Ok(owner)
    }

    pub fn into_startup(
        self,
        sounds: Arc<SoundRegistry>,
        eva: Arc<EvaRegistry>,
    ) -> Result<StartupRulesLoad, String> {
        let native_owner = self.into_owner(sounds, eva)?;
        let (compatibility_rules, compatibility_projection) =
            match native_owner.startup_compatibility_projection() {
                Ok(processed) => {
                    let mut compatibility_rules = native_owner
                        .project_rules(&processed)
                        .map_err(|error| {
                            log::warn!("Failed to parse startup rules projection: {error}")
                        })
                        .ok()
                        .map(|rules| *rules);
                    if let Some(rules) = compatibility_rules.as_mut() {
                        native_owner.bind_type_audio_references(rules, &processed);
                    }
                    let compatibility_projection =
                        processed.into_projection_discarding_native_receipt();
                    (compatibility_rules, Some(compatibility_projection))
                }
                Err(error) => {
                    log::warn!("Failed to build startup rules projection: {error}");
                    (None, None)
                }
            };

        Ok(StartupRulesLoad {
            compatibility_rules,
            compatibility_projection,
            native_owner,
        })
    }
}

/// Optional LANGRULE selection uses the same physical parser and Ares include
/// expansion as the original selector. Probe availability first to retain a
/// physical absence separately from a selected file whose expansion fails.
fn select_optional_ini(
    assets: &AssetManager,
    name: &str,
    ships_ares: bool,
) -> OptionalIniSelection {
    if let Some(selected) = assets.room_inis.as_ref().and_then(|room| room.get(name)) {
        return selected
            .clone()
            .map_or(OptionalIniSelection::Absent, OptionalIniSelection::Selected);
    }
    if assets.resolve_ref(name).is_none() {
        return OptionalIniSelection::Absent;
    }
    match select_game_ini(assets, name, ships_ares) {
        Ok(selected) => OptionalIniSelection::Selected(selected),
        Err(error) => OptionalIniSelection::SelectionFailed(error),
    }
}

/// The archives a retail install ships, by outermost name and in lookup
/// order: the language archives (mounted ahead of the expansions), the
/// YR 1.001 patch `expandmd01.mix` (retail `rulesmd.ini` comes from it) and
/// the masters. Retail installs ship no other expansion.
pub(crate) const SHIPPED_ARCHIVES: [&str; 5] = [
    "langmd.mix",
    "language.mix",
    "expandmd01.mix",
    "ra2md.mix",
    "ra2.mix",
];
/// The master archive whose nested `localmd.mix` ships most YR INIs, and the
/// base master whose nested `local.mix` ships classic RA2 INIs.
const SHIPPED_MASTER: &str = "ra2md.mix";
const SHIPPED_LOCAL: &str = "localmd.mix";
const SHIPPED_RA2_MASTER: &str = "ra2.mix";
const SHIPPED_RA2_LOCAL: &str = "local.mix";

/// Whether a source (`AssetResolutionRef::source_archive`, an archive's name)
/// is a shipped archive or nested in one. A loose file never is.
pub fn shipped_source(source: &str) -> bool {
    !source.starts_with("loose:")
        && SHIPPED_ARCHIVES
            .iter()
            .any(|shipped| outermost_archive(source).eq_ignore_ascii_case(shipped))
}

/// The game-folder file a source comes from: a loose file's name, else the
/// archive's outermost name (`expandmd99.mix`).
pub fn game_folder_file(source: &str) -> String {
    match source.strip_prefix("loose:") {
        Some(path) => std::path::Path::new(path).file_name().map_or_else(
            || path.to_owned(),
            |file| file.to_string_lossy().into_owned(),
        ),
        None => outermost_archive(source).to_owned(),
    }
}

/// One archive a retail install searches ([`retail_archive`]): the name its
/// files report as their source, the game-folder source it stands in for,
/// and the archive.
pub type RetailArchive<'a> = (&'a str, Option<&'a str>, std::borrow::Cow<'a, MixArchive>);

/// The registered archives as a retail install searches them, in their
/// order ([`retail_archive`]).
pub fn registered_retail(asset_manager: &AssetManager) -> Vec<RetailArchive<'_>> {
    asset_manager
        .registered_archives()
        .filter_map(|(source, archive)| {
            let (replaces, retail) = retail_archive(asset_manager, source, Some(archive))?;
            Some((source, replaces, retail))
        })
        .collect()
}

/// What a retail install searches in place of one archive (`None` when it
/// does not open): the archive itself when it ships; else the shipped copy of
/// the archive of its name, with the source it stands in for; else nothing
/// (`expandmd99.mix`).
pub fn retail_archive<'a>(
    assets: &AssetManager,
    source: &'a str,
    archive: Option<&'a MixArchive>,
) -> Option<(Option<&'a str>, std::borrow::Cow<'a, MixArchive>)> {
    if let Some(archive) = archive.filter(|_| shipped_source(source)) {
        return Some((None, std::borrow::Cow::Borrowed(archive)));
    }
    let name = source.rsplit("->").next().unwrap_or(source).trim();
    shipped_nested_archive(assets, name).map(|copy| (Some(source), std::borrow::Cow::Owned(copy)))
}

/// VERA: a binder's reads of picture and model files, telling a file the
/// game folder supplies from the copy a retail install reads. The asset
/// binders read through it where a network start certifies what they take
/// (`RuleSet::file_inputs_hash`), so a refused start can name the files that
/// change it (`RuleSet::file_input_folder_files`).
pub(crate) struct FolderFiles<'a> {
    assets: &'a AssetManager,
    /// [`registered_retail`], found by the first read no shipped archive
    /// supplies; a game without such files never builds it.
    retail: std::cell::OnceCell<Vec<RetailArchive<'a>>>,
}

impl<'a> FolderFiles<'a> {
    pub fn new(assets: &'a AssetManager) -> Self {
        Self {
            assets,
            retail: std::cell::OnceCell::new(),
        }
    }

    /// `name` as the game reads it (`AssetManager::get_ref`'s bytes), with
    /// the game-folder file that supplies it ([`game_folder_file`]) when no
    /// shipped archive does ([`shipped_source`]).
    pub fn read(&self, name: &str) -> Option<(&'a [u8], Option<String>)> {
        let (bytes, source) = self.assets.get_with_source_ref(name)?;
        Some((
            bytes,
            (!shipped_source(source)).then(|| game_folder_file(source)),
        ))
    }

    /// The copy of `name` a retail install reads from the registered
    /// archives; `None` when it ships none.
    pub fn shipped(&self, name: &str) -> Option<&[u8]> {
        let id = crate::assets::mix_hash::mix_hash(name);
        self.retail
            .get_or_init(|| registered_retail(self.assets))
            .iter()
            .find(|(_, _, archive)| archive.contains_id(id))
            .and_then(|(_, _, archive)| archive.get_by_id(id))
    }

    /// [`Self::read`]'s bytes, noting the game-folder file in `changed` when
    /// `value` of them is not `value` of the shipped copy's: the file then
    /// changes what the binder takes. A name a retail install lacks differs.
    pub(crate) fn read_noting<V: PartialEq>(
        &self,
        name: &str,
        value: impl Fn(&[u8]) -> V,
        changed: &mut std::collections::BTreeSet<String>,
    ) -> Option<&'a [u8]> {
        let (bytes, folder_file) = self.read(name)?;
        if let Some(file) = folder_file
            && self.shipped(name).map(&value) != Some(value(bytes))
        {
            changed.insert(file);
        }
        Some(bytes)
    }

    /// VERA-only, experimental (docs/en/picture-model-art.md): notes in
    /// `changed` the picture or model `file` a binder read in place of an
    /// SHP or VXL when what it took from it, `taken` (None when the file
    /// gave nothing), is not what the copy a retail install reads of the
    /// first of `retail` it ships gives (`value`; None when it ships none).
    /// The file noted is the game-folder file that supplies `file`
    /// ([`game_folder_file`]), else `file` itself when nothing does; a
    /// shipped archive's is never noted. Equal values note nothing, so a
    /// pack that keeps the original's facts is never named while the
    /// retail file is there; where a repacked archive dropped it, the
    /// stand-in is named whatever its fact. Naming only: no hash may depend
    /// on this, as the retail file's presence is no fact the simulation
    /// reads. Whether the values differ, noted or not.
    pub(crate) fn note_stand_in<V: PartialEq, N: AsRef<str>>(
        &self,
        file: &str,
        taken: Option<V>,
        retail: impl IntoIterator<Item = N>,
        value: impl FnOnce(&[u8]) -> Option<V>,
        changed: &mut std::collections::BTreeSet<String>,
    ) -> bool {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let shipped = retail
            .into_iter()
            .find_map(|name| self.shipped(name.as_ref()))
            .and_then(value);
        // The browser build reads the retail copy for this value alone, not
        // kept by its archive in wasm memory, which never shrinks.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let shipped = retail
            .into_iter()
            .find_map(|name| self.shipped_shared(name.as_ref()))
            .and_then(|bytes| value(&*bytes));
        if shipped == taken {
            return false;
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        match self.assets.get_with_source_ref(file) {
            Some((_, source)) if shipped_source(source) => {}
            Some((_, source)) => {
                changed.insert(game_folder_file(source));
            }
            None => {
                changed.insert(file.to_owned());
            }
        }
        // The browser build's: where `file` comes from, without its archive
        // keeping it. Where a repacked archive dropped the retail file (every
        // picture of an HD pack), this ran for every picture a binder read,
        // and a borrowed lookup kept each one in wasm memory for good.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        match self
            .assets
            .resolve_file_unkept_with_limit(file, None)
            .expect("unbounded asset resolution cannot exceed a read limit")
            .map(|resolved| resolved.source_archive())
        {
            Some(source) if shipped_source(source) => {}
            Some(source) => {
                changed.insert(game_folder_file(source));
            }
            None => {
                changed.insert(file.to_owned());
            }
        }
        true
    }

    /// The browser build's [`Self::shipped`], read for its caller alone.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn shipped_shared(&self, name: &str) -> Option<crate::assets::mix_archive::SharedBytes> {
        let id = crate::assets::mix_hash::mix_hash(name);
        self.retail
            .get_or_init(|| registered_retail(self.assets))
            .iter()
            .find(|(_, _, archive)| archive.contains_id(id))
            .and_then(|(_, _, archive)| archive.get_shared_by_id(id))
    }
}

fn outermost_archive(source: &str) -> &str {
    source.split(" -> ").next().unwrap_or(source).trim()
}

/// The shipped copy of the nested archive `name` (`isosnomd.mix`): the
/// first shipped archive, in lookup order, that holds one.
pub(crate) fn shipped_nested_archive(assets: &AssetManager, name: &str) -> Option<MixArchive> {
    let id = crate::assets::mix_hash::mix_hash(name);
    SHIPPED_ARCHIVES.iter().find_map(|archive| {
        assets
            .archive_with_source(archive)?
            .1
            .nested_archive_by_id(id)
            .ok()
            .flatten()
    })
}

/// VERA: the game-folder files that change any of `names` from the copy the
/// retail game ships, for Quick Match, which plays the original game. Each
/// is a loose file's name or an archive's outermost name (`expandmd99.mix`),
/// once. A copy from a shipped archive counts as the original here: a
/// replaced or edited shipped archive is named by [`original_files`], from
/// the CRCs the join compares, and only for those INIs. Any other copy is compared
/// with the shipped one: a shipped archive's own entry, else the one in
/// `ra2md.mix`'s own `localmd.mix`, read there because a mod's archive can
/// mount another `localmd.mix` first. The same entries
/// (`IniFile::multiplayer_digest`, without [`vera_drawing_keys`]) are
/// unchanged, and so is a name nothing supplies.
pub fn files_changing_shipped_inis(assets: &AssetManager, names: &[&str]) -> Vec<String> {
    let shipped = ShippedInis::new(assets);
    let mut files = Vec::new();
    for name in names {
        let Some(used) = shipped.used(name) else {
            continue;
        };
        if used.shipped == ShippedCopy::Same {
            continue;
        }
        let file = game_folder_file(used.source);
        if !files.contains(&file) {
            files.push(file);
        }
    }
    files
}

/// VERA: the copies of INIs the game reads held against the ones a retail
/// install ships, as [`files_changing_shipped_inis`] compares them.
pub struct ShippedInis<'a> {
    assets: &'a AssetManager,
    /// `ra2md.mix`'s own `localmd.mix`, opened by the first comparison that
    /// needs it.
    local: std::cell::OnceCell<Option<MixArchive>>,
    /// `ra2.mix`'s own `local.mix`, opened by the first comparison that
    /// needs it.
    ra2_local: std::cell::OnceCell<Option<MixArchive>>,
}

/// One INI as the game reads it ([`ShippedInis::used`]).
pub struct UsedIni<'a> {
    /// Where it comes from (`AssetResolutionRef::source_archive`).
    pub source: &'a str,
    pub bytes: &'a [u8],
    pub shipped: ShippedCopy<'a>,
}

/// How an INI the game reads stands to the copy a retail install ships.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShippedCopy<'a> {
    /// The shipped copy, or one with the same entries.
    Same,
    /// Another copy: the shipped one's bytes, `None` when retail ships no
    /// such file.
    Changed(Option<&'a [u8]>),
}

impl<'a> UsedIni<'a> {
    /// The copy a retail install ships: this one when it is the same.
    pub fn shipped_bytes(&self) -> Option<&'a [u8]> {
        match self.shipped {
            ShippedCopy::Same => Some(self.bytes),
            ShippedCopy::Changed(shipped) => shipped,
        }
    }
}

impl<'a> ShippedInis<'a> {
    pub fn new(assets: &'a AssetManager) -> Self {
        Self {
            assets,
            local: std::cell::OnceCell::new(),
            ra2_local: std::cell::OnceCell::new(),
        }
    }

    /// The copy of `name` the game reads and how it stands to the shipped
    /// one; `None` when nothing supplies `name`.
    pub fn used(&self, name: &str) -> Option<UsedIni<'_>> {
        let name = name.trim();
        let (source, bytes) = (!name.is_empty())
            .then(|| self.assets.installed_file(name))
            .flatten()?;
        let mut found = UsedIni {
            source,
            bytes,
            shipped: ShippedCopy::Same,
        };
        if shipped_source(source) {
            return Some(found);
        }
        let shipped = self.shipped(name).map(|(_, bytes)| bytes);
        let dropped = vera_drawing_keys(self.assets, name);
        if !shipped.is_some_and(|shipped| same_entries(shipped, bytes, dropped)) {
            found.shipped = ShippedCopy::Changed(shipped);
        }
        Some(found)
    }

    /// The copy of `name` a retail install ships, with the shipped archive
    /// that holds it by outermost name: a shipped archive's own entry, else
    /// `ra2md.mix`'s `localmd.mix`, else `ra2.mix`'s `local.mix`.
    pub fn shipped(&self, name: &str) -> Option<(&'static str, &[u8])> {
        SHIPPED_ARCHIVES
            .iter()
            .find_map(|&archive| {
                self.assets
                    .archive_with_source(archive)
                    .and_then(|(_, mix)| mix.get_by_name(name))
                    .map(|bytes| (archive, bytes))
            })
            .or_else(|| Some((SHIPPED_MASTER, self.local()?.get_by_name(name)?)))
            .or_else(|| Some((SHIPPED_RA2_MASTER, self.ra2_local()?.get_by_name(name)?)))
    }

    fn nested_local(&self, master: &str, local: &str) -> Option<MixArchive> {
        self.assets
            .archive_with_source(master)
            .and_then(|(_, archive)| {
                archive
                    .nested_archive_by_id(crate::assets::mix_hash::mix_hash(local))
                    .ok()
                    .flatten()
            })
    }

    fn local(&self) -> Option<&MixArchive> {
        self.local
            .get_or_init(|| self.nested_local(SHIPPED_MASTER, SHIPPED_LOCAL))
            .as_ref()
    }

    fn ra2_local(&self) -> Option<&MixArchive> {
        self.ra2_local
            .get_or_init(|| self.nested_local(SHIPPED_RA2_MASTER, SHIPPED_RA2_LOCAL))
            .as_ref()
    }
}

/// VERA: the original game's own files that keep a game out of the original
/// game's rooms ([`original_files`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OriginalFiles {
    /// The rules root is `ra2md.mix`'s own copy, as no YR 1.001 patch
    /// archive (`expandmd01.mix`) holds one: Yuri's Revenge without patch
    /// 1.001, whose rules differ from the patched game's.
    pub unpatched: bool,
    /// The shipped archives, by outermost name (`expandmd01.mix`,
    /// `ra2md.mix`), that hold another copy of one of those INIs than the
    /// original game's, each once.
    pub edited: Vec<String>,
}

/// VERA: where the game's copies of `inis` come from, INIs the join's rules
/// hash reads whose CRCs are not the original game's
/// (`native_ini_hash::NativeIniCrcs::not_original`). Each name comes with
/// whether the hash reads the shipped copy whatever the game folder holds
/// (the joined AI INI, `AiFile::Original`). A copy the game folder changes
/// is a changed game file ([`files_changing_shipped_inis`]) and is left out
/// here, as is a name no shipped archive holds; a folder copy with the
/// shipped one's entries stands for it. [`files_changing_shipped_inis`]
/// takes every shipped archive for the original, so a replaced or edited
/// one is named only here. Each finding is logged with its INI.
pub fn original_files(
    assets: &AssetManager,
    rules_root: &str,
    inis: &[(&str, bool)],
) -> OriginalFiles {
    let shipped = ShippedInis::new(assets);
    let mut found = OriginalFiles::default();
    for &(name, reads_shipped) in inis {
        if !reads_shipped
            && shipped
                .used(name)
                .is_some_and(|used| used.shipped != ShippedCopy::Same)
        {
            continue;
        }
        let Some((archive, _)) = shipped.shipped(name) else {
            continue;
        };
        if name.eq_ignore_ascii_case(rules_root) && archive == SHIPPED_MASTER {
            log::warn!(
                "Yuri's Revenge without patch 1.001: {name} comes from {archive}'s \
                 {SHIPPED_LOCAL}, as no expandmd01.mix holds one"
            );
            found.unpatched = true;
        } else {
            log::warn!("{name} in {archive} is not the original game's");
            if !found.edited.iter().any(|edited| edited == archive) {
                found.edited.push(archive.to_owned());
            }
        }
    }
    found
}

/// VERA: which AI INI (`IniRoots::ai`) a match reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiFile {
    /// The one the game folder supplies, as every other INI root.
    GameFolder,
    /// The copy a retail install ships, whatever the game folder supplies.
    Original,
}

/// VERA: the AI INI a match reads. A network match of the original game
/// that seats no computer reads the original AI INI. No house in it runs
/// the computer's teams, and the teams a map's triggers create are then the
/// original game's for every player, so players whose game folders hold
/// other AI files load one world and their rules agreement compares the
/// original (the app's `ProcessAssets::multiplayer_match_rules_digest`).
/// `computers` is whether the match seats a house the computer runs
/// (`SkirmishLaunchSession::seats_computers`; a campaign always does).
/// Every other match reads the game folder's: one with a computer, a
/// selected mod's, whose AI file is its game, one whose AI root is not
/// YR's, and every match off the network.
pub fn match_ai_file(assets: &AssetManager, network: bool, computers: bool) -> AiFile {
    let stock_root = assets
        .ini_roots()
        .ai()
        .eq_ignore_ascii_case(crate::util::ini_roots::IniRoots::default().ai());
    if network && !computers && !assets.mod_selected() && stock_root {
        AiFile::Original
    } else {
        AiFile::GameFolder
    }
}

/// The AI root as `file` names it, read as [`select_ini`] reads it. The game
/// folder's too where a retail install ships no AI INI.
pub fn select_ai_ini(assets: &AssetManager, file: AiFile) -> Result<IniFile, String> {
    let name = assets.ini_roots().ai();
    if let Some(selected) = assets.room_inis.as_ref().and_then(|room| room.get(name)) {
        return selected
            .as_ref()
            .map(|ini| ini.ini.clone())
            .ok_or_else(|| "room AI INI is absent".into());
    }
    let shipped = ShippedInis::new(assets);
    let from_folder = assets
        .resolve_ref(name)
        .is_some_and(|used| !shipped_source(used.source_archive));
    if file == AiFile::Original
        && from_folder
        && let Some((_, bytes)) = shipped.shipped(name)
    {
        let ships_ares = assets.ships_ares();
        let _ares_way = crate::rules::ares_switch::read_ares_way(ships_ares);
        let ini = IniFile::from_bytes(bytes)
            .map_err(|error| format!("parse the original {name}: {error}"))?;
        return expand_ini_with_assets(assets, ini, name, DirectiveOptions::production())
            .map(|(expanded, _)| expanded.ini);
    }
    select_ini(assets, name).map(|selected| selected.ini)
}

/// Whether `used` holds `shipped`'s entries as the multiplayer digest reads
/// them, without the keys `dropped` ([`vera_drawing_keys`]).
fn same_entries(shipped: &[u8], used: &[u8], dropped: &[&str]) -> bool {
    shipped == used
        || match (IniFile::from_bytes(shipped), IniFile::from_bytes(used)) {
            (Ok(shipped), Ok(used)) => {
                shipped.multiplayer_digest_without(dropped)
                    == used.multiplayer_digest_without(dropped)
            }
            _ => false,
        }
}

/// VERA-only, experimental (docs/en/picture-model-art.md): the keys of the INI
/// `name` the game reads that only choose what is drawn, which every
/// agreement on that INI leaves out (`IniFile::multiplayer_digest_without`):
/// VERA's art keys in the Art root (`art_data::VERA_ART_KEYS`), the tile
/// pictures' key in a theater INI (`theater::VERA_THEATER_KEYS`), none
/// in any other. So an art pack's INIs that add only those keys are the
/// original game's to rooms, Quick Match and the rules parts. Retail INIs
/// hold none of them.
pub fn vera_drawing_keys(assets: &AssetManager, name: &str) -> &'static [&'static str] {
    let name = name.trim();
    if name.eq_ignore_ascii_case(assets.ini_roots().art()) {
        crate::rules::art_data::VERA_ART_KEYS
    } else if crate::rules::theater::theater_ini_names(assets)
        .iter()
        .any(|theater| theater.eq_ignore_ascii_case(name))
    {
        crate::rules::theater::VERA_THEATER_KEYS
    } else {
        &[]
    }
}

/// Cold-start native Rules authority plus the one shell compatibility
/// projection derived from the same selected INI snapshots.
pub struct StartupRulesLoad {
    compatibility_rules: Option<RuleSet>,
    compatibility_projection: Option<IniFile>,
    native_owner: NativeRulesProcessOwner,
}

impl StartupRulesLoad {
    pub fn into_parts(self) -> (Option<RuleSet>, Option<IniFile>, NativeRulesProcessOwner) {
        (
            self.compatibility_rules,
            self.compatibility_projection,
            self.native_owner,
        )
    }
}

/// Production cold-start selection of the native registry owner alone: only
/// selection/cold construction can fail. The shell's compatibility projection
/// ([`RetailRulesSources::into_startup`]) is left out; none of these callers
/// reads it, and deriving it took about half of each headless scenario's
/// startup Rules load.
pub fn load_startup_rules(
    assets: &AssetManager,
    sounds: Arc<SoundRegistry>,
    eva: Arc<EvaRegistry>,
) -> Option<NativeRulesProcessOwner> {
    RetailRulesSources::select(assets)
        .and_then(|sources| sources.into_owner(sounds, eva))
        .map_err(|error| log::warn!("{error}"))
        .ok()
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "ini_root_tests.rs"]
mod ini_root_tests;
