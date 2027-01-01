//! Retail scenario discovery, retained archive registration and chooser metadata.
//!
//! Map source resolution and consumed-byte identity are owned by `map::source`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::assets::asset_manager::{AssetManager, retail_enumerated_file};
use crate::assets::csf_file::CsfFile;
use crate::map::preview::PreviewSection;
use crate::map::scenario_menu::MapMenuEntry;
use crate::map::scenario_menu::read_map_menu_entry_from_ini;
use crate::map::skirmish_scenarios::{
    PKT_DEFAULT_MAX_PLAYERS, PKT_DEFAULT_MIN_PLAYERS, PKT_GAME_MODE_CAPACITY, PktEntryFields,
    SkirmishScenarioRecord, SkirmishScenarioSource, read_game_modes,
};
use crate::map::source::{
    LoadedMapSource, game_folder_file_in, game_folders_in, read_map_ini_for_metadata,
};
use crate::map::waypoints::DEFAULT_SKIRMISH_PLAYER_CAPACITY;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::util::case_insensitive_path::{native_listing, native_listing_over};
use crate::util::config::GameConfig;
use crate::util::native_string::decode_widened_utf8;

/// Names the loose wildcard scans skip. Both are exclusions, not prerequisites:
/// the archived `MISSIONSMD.PKT` is already consumed as the first source, and
/// `MISSIONS.YRO` holds campaign missions that never belong in the multiplayer
/// chooser.
const MISSIONS_MD_PKT_FILE_NAME: &str = "MISSIONSMD.PKT";
const MISSIONS_YRO_FILE_NAME: &str = "MISSIONS.YRO";

/// List the maps in the RA2 directory: the Skirmish scenario records' fallback
/// when the asset-backed scan finds none.
///
/// Reads metadata from the five supported map extensions. Loose `.mpr` files
/// follow the same multiplayer eligibility rules as the main catalog.
pub fn list_available_maps(assets: Option<&AssetManager>) -> Result<Vec<MapMenuEntry>> {
    let config: GameConfig = GameConfig::load()?;
    list_available_maps_in(&config.paths.ra2_dir, assets)
}

fn list_available_maps_in(
    ra2_dir: &Path,
    assets: Option<&AssetManager>,
) -> Result<Vec<MapMenuEntry>> {
    let mut maps: Vec<MapMenuEntry> = Vec::new();
    for entry in crate::util::file_system::read_dir(ra2_dir)? {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if !retail_enumerated_file(&path) {
            continue;
        }
        if crate::map::source::is_loose_map_name(&path)
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
        {
            if crate::map::source::is_mpr_map_name(&path) {
                if let Some(record) = loose_map_record(&path, name.into(), maps.len(), assets) {
                    maps.push(record.to_map_menu_entry());
                }
            } else {
                maps.push(read_map_menu_entry(&path, name));
            }
        }
    }
    // No sort: the original game displays maps in source-enumeration order and
    // never alphabetizes. read_dir order is filesystem-dependent, but matching
    // the no-sort behavior is what parity requires here.
    Ok(maps)
}

/// Populate the native Choose Map sources through the retained process VFS.
///
/// Loose YRO archives become registered while this scan runs and therefore
/// remain available when the selected scenario is loaded later.
pub fn list_skirmish_scenario_records_with_assets(
    ra2_dir: &Path,
    assets: &mut AssetManager,
    csf: Option<&CsfFile>,
) -> Result<Vec<SkirmishScenarioRecord>> {
    skirmish_scenario_records_in(
        ra2_dir,
        assets,
        csf,
        crate::map::source::downloaded_maps_dir(),
    )
}

fn skirmish_scenario_records_in(
    ra2_dir: &Path,
    assets: &mut AssetManager,
    csf: Option<&CsfFile>,
    maps_dir: Option<&Path>,
) -> Result<Vec<SkirmishScenarioRecord>> {
    collect_scenario_records(ra2_dir, assets, csf, maps_dir, MapScan::Menu)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MapScan {
    Menu,
    Options,
}

impl MapScan {
    /// A catalog entry claims its filename even when its map has no UI.
    /// Keep that row for precedence but skip the expensive terrain and preview
    /// text parse when Options needs only the presence of a client module.
    fn archived_ini(self, bytes: &[u8]) -> Option<IniFile> {
        if self == Self::Options && !could_have_ui(bytes) {
            Some(IniFile::empty())
        } else {
            IniFile::from_bytes(bytes).ok()
        }
    }

    fn needs_file(self, path: &Path) -> bool {
        self == Self::Menu
            || crate::util::content_crypt::read_bounded(path, crate::map::map_file::MAX_MAP_FILE_BYTES)
                .is_ok_and(|bytes| could_have_ui(&bytes))
    }
}

/// Skip long runs of packed data. A wrapper or include needs the normal
/// reader, and a marker alone never grants a map a control.
fn could_have_ui(mut bytes: &[u8]) -> bool {
    use std::io::BufRead;
    if bytes.starts_with(&[0, 0]) {
        return true;
    }
    let pack = crate::map::ext_module_pack::UI_PACK.as_bytes();
    while let Ok(1..) = bytes.skip_until(b'[') {
        let header = bytes.trim_ascii_start();
        if matches!(header.first(), Some(b'$' | b'#'))
            || header.get(..pack.len()).is_some_and(|name| name.eq_ignore_ascii_case(pack))
        {
            return true;
        }
    }
    false
}

/// The desktop settings probe must see exactly the maps Choose Map can
/// load, including PKT and YRO maps, but never install maps on a read.
pub fn installed_maps_have_ui(
    ra2_dir: &Path,
    assets: &mut AssetManager,
    maps_dir: &Path,
) -> bool {
    let _ares_way = crate::rules::ares_switch::read_ares_way(assets.ships_ares());
    collect_scenario_records(ra2_dir, assets, None, Some(maps_dir), MapScan::Options)
        .is_ok_and(|records| records.iter().any(|map| map.has_ui_module))
}

fn collect_scenario_records(
    ra2_dir: &Path,
    assets: &mut AssetManager,
    csf: Option<&CsfFile>,
    maps_dir: Option<&Path>,
    scan: MapScan,
) -> Result<Vec<SkirmishScenarioRecord>> {
    let mut records = Vec::new();

    if let (Some(client), Some(root)) = (assets.client_install(), assets.mod_dir()) {
        // A client catalog owns this folder's scenarios. The retail PKT is
        // unrelated and can list maps with the wrong rules for this game.
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(assets)?;
        for map in &client.maps {
            if !modes.iter().any(|mode| {
                map.game_modes
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&mode.map_filter))
            }) {
                continue;
            }
            let path = root.join(&map.file_name);
            if !scan.needs_file(&path) {
                continue;
            }
            let Some(ini) = read_map_ini_for_metadata(&path) else {
                continue;
            };
            let mut record = SkirmishScenarioRecord::concrete_from_ini(
                records.len(),
                SkirmishScenarioSource::ClientCatalog,
                &map.file_name,
                &ini,
            );
            if let Some(name) = &map.display_name {
                record.display_name.clone_from(name);
            }
            record.game_modes.clone_from(&map.game_modes);
            record.min_players = map.min_players;
            record.max_players = map.max_players;
            if let Some(max_players) = map.max_players {
                record.player_capacity = record.player_capacity.min(i32::from(max_players));
            }
            note_included_ui(&mut record, ini, Some(assets));
            records.push(record);
        }
        return Ok(records);
    }

    if let Some(pkt) = assets
        .get_ref(assets.ini_roots().map_catalog())
        .and_then(|bytes| IniFile::from_bytes(bytes).ok())
    {
        append_pkt_records(
            &mut records,
            &pkt,
            SkirmishScenarioSource::MissionsMdPkt,
            csf,
            Some(assets),
            |file_name| archived_map_ini(assets, file_name, scan),
        );
    }

    append_loose_pkt_records(&mut records, ra2_dir, assets, csf, scan)?;
    // `.yro` (official YR skirmish maps) is a Yuri's Revenge format. An
    // original-RA2 launch must not surface it in the Skirmish chooser — RA2
    // maps come from MAPS01/02 and missions.pkt. Loose-map scanning also reads
    // RA2's own `.mpr` maps, so it stays available in both modes.
    if !crate::util::ra2_launch::enabled() {
        append_loose_yro_records(&mut records, ra2_dir, assets, csf, scan)?;
    }
    let stock_yr = assets.mod_dir().is_none()
        && assets.ini_roots().is_stock()
        && !crate::util::ra2_launch::enabled();
    if scan == MapScan::Menu && stock_yr
        && let Some(dir) = maps_dir
        && let Err(error) = crate::map::installed::install_ice_crossings(dir, assets)
    {
        log::warn!("Could not prepare Arctic Circle ice maps: {error}");
    }
    append_loose_map_records(
        &mut records,
        &game_folders_in(ra2_dir, assets.mod_dir()),
        maps_dir,
        assets,
        scan,
    )?;

    // The stock YR catalog also looks up its release maps by name. The loose
    // scan above already handles files installed in the player's Maps folder.
    if stock_yr {
        use crate::map::installed::{ARCTIC_MAP, ICE_CROSSINGS, SPLIT_ICE};
        // The editable maps may already be in a fresh profile.
        // They must not displace the fallback for an uncatalogued install.
        let editable = [ARCTIC_MAP, ICE_CROSSINGS, SPLIT_ICE];
        let mut installed = Vec::new();
        if records.iter().all(|row| {
            matches!(row.source, SkirmishScenarioSource::LooseMap(_))
                && editable
                    .iter()
                    .any(|name| row.file_name.eq_ignore_ascii_case(name))
        }) {
            installed = std::mem::take(&mut records);
            // Keep the normal shell fallback for installs without a PKT/YRO
            // catalog, before Ice Lake makes this list nonempty.
            records.extend(
                list_available_maps_in(ra2_dir, Some(assets))?
                    .iter()
                    .enumerate()
                    .map(|(index, map)| SkirmishScenarioRecord::from_map_menu_entry(index, map)),
            );
        }
        for name in std::iter::once(crate::map::source::ICE_LAKE).chain(editable) {
            let listed = records
                .iter()
                .position(|record| record.file_name.eq_ignore_ascii_case(name));
            if let Some(index) = installed
                .iter()
                .position(|row| row.file_name.eq_ignore_ascii_case(name))
            {
                let mut row = installed.swap_remove(index);
                // A game-folder YRM also appears in the fallback. Keep its
                // position, but use the full header for mode and size filters.
                if let Some(ordinal) = listed {
                    row.source_ordinal = ordinal;
                    records[ordinal] = row;
                } else {
                    row.source_ordinal = records.len();
                    records.push(row);
                }
                continue;
            }
            if listed.is_some() {
                continue;
            }
            let Ok(loaded) =
                crate::map::source::load_map_ini_by_name_or_path_with_assets(ra2_dir, name, assets)
            else {
                continue;
            };
            // A same-name file in the YR root or in a MIX may have no PKT
            // row. Describe and preview the physical map the match will use.
            let source = match loaded.source {
                LoadedMapSource::Loose { .. } => SkirmishScenarioSource::LooseMap(name.to_owned()),
                LoadedMapSource::Mix { .. } => SkirmishScenarioSource::ArchiveMap,
                LoadedMapSource::Bundled { .. } => SkirmishScenarioSource::Bundled,
                LoadedMapSource::Generated { .. } | LoadedMapSource::LegacyFallback { .. } => {
                    continue;
                }
            };
            records.push(SkirmishScenarioRecord::concrete_from_ini(
                records.len(),
                source,
                name,
                &loaded.ini,
            ));
        }
    }

    Ok(records)
}

fn append_loose_pkt_records(
    records: &mut Vec<SkirmishScenarioRecord>,
    ra2_dir: &Path,
    assets: &AssetManager,
    csf: Option<&CsfFile>,
    scan: MapScan,
) -> Result<()> {
    let paths = native_listing_over(&game_folders_in(ra2_dir, assets.mod_dir()))?;
    for (path, file_name) in loose_files_with_extensions(paths, &["pkt"]) {
        // The wildcard scan would otherwise re-list every archived row a second
        // time from an extracted copy sitting beside the executable.
        if file_name.eq_ignore_ascii_case(MISSIONS_MD_PKT_FILE_NAME)
            || file_name.eq_ignore_ascii_case(assets.ini_roots().map_catalog())
        {
            continue;
        }
        let Some(pkt) = read_ini_file(&path) else {
            continue;
        };
        append_pkt_records(
            records,
            &pkt,
            SkirmishScenarioSource::LoosePkt(file_name),
            csf,
            Some(assets),
            |map_file| {
                read_map_ini_for_metadata(&game_folder_file_in(ra2_dir, assets.mod_dir(), map_file))
                    .or_else(|| archived_map_ini(assets, map_file, scan))
            },
        );
    }
    Ok(())
}

fn append_loose_yro_records(
    records: &mut Vec<SkirmishScenarioRecord>,
    ra2_dir: &Path,
    manager: &mut AssetManager,
    csf: Option<&CsfFile>,
    scan: MapScan,
) -> Result<()> {
    let paths = native_listing_over(&game_folders_in(ra2_dir, manager.mod_dir()))?;
    for (path, file_name) in
        loose_files_with_extensions(paths, crate::map::source::LOOSE_YRO_EXTENSIONS)
    {
        // The campaign archive is skipped by name so its missions never reach
        // the skirmish chooser.
        if file_name.eq_ignore_ascii_case(MISSIONS_YRO_FILE_NAME) {
            continue;
        }
        let Some(pkt_name) = Path::new(&file_name)
            .with_extension("PKT")
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
        else {
            continue;
        };

        if manager.register_loose_yro_archive(&path).is_err() {
            continue;
        }

        // Retail provenance: global YRO-derived PKT/map resolution —
        // `SessionClass::ScanMultiplayerMapFiles` @ `0x00699980`.
        let Some(pkt) = manager
            .get_ref(&pkt_name)
            .and_then(|bytes| IniFile::from_bytes(bytes).ok())
        else {
            continue;
        };
        append_pkt_records(
            records,
            &pkt,
            SkirmishScenarioSource::LooseYro(file_name),
            csf,
            Some(manager),
            |map_file| archived_map_ini(manager, map_file, scan),
        );
    }
    Ok(())
}

fn append_loose_map_records(
    records: &mut Vec<SkirmishScenarioRecord>,
    game_folders: &[&Path],
    maps_folder: Option<&Path>,
    assets: &AssetManager,
    scan: MapScan,
) -> Result<()> {
    let installed = native_listing_over(game_folders)?;
    // Lookup tries each name literally, then with a map suffix appended, in
    // the mod folder before the game folder and both before the user's Maps.
    // A lower folder's row must never describe a different file than it loads.
    // None is the user's Maps folder, below the game and selected mod.
    let folder_rank = |path: &Path| {
        game_folders
            .iter()
            .position(|dir| Some(*dir) == path.parent())
    };
    let mut installed_names = HashMap::new();
    for path in installed
        .iter()
        .filter(|path| crate::map::source::is_loose_map_name(path))
    {
        let rank = folder_rank(path);
        for name in [path.file_name(), path.file_stem()].into_iter().flatten() {
            if let Some(name) = name.to_str() {
                let highest = installed_names
                    .entry(name.to_ascii_lowercase())
                    .or_insert(rank);
                *highest = (*highest).max(rank);
            }
        }
    }
    // Retail ScanMultiplayerMapFiles (0x00699980) lists *.YRM. VERA also
    // allows the original Red Alert 2 multiplayer extension in these folders.
    let mut files = loose_files_with_extensions(
        installed,
        crate::map::source::INSTALLED_MULTIPLAYER_MAP_EXTENSIONS,
    );
    if let Some(downloaded) = maps_folder
        && crate::util::file_system::exists(downloaded)
    {
        let paths = native_listing(downloaded).unwrap_or_else(|error| {
            log::warn!("Could not list {}: {error}", downloaded.display());
            Vec::new()
        });
        let packs = crate::map::source::nested_map_entries(&paths, game_folders);
        files.extend(loose_files_with_extensions(
            paths,
            crate::map::source::CUSTOM_MAP_EXTENSIONS,
        ));
        files.extend(
            packs
                .into_iter()
                .filter(|(path, _)| retail_enumerated_file(path)),
        );
    }
    let mut listed: HashSet<_> = records
        .iter()
        .map(|record| record.file_name.to_ascii_lowercase())
        .collect();
    for (path, file_name) in files {
        let key = file_name.to_ascii_lowercase();
        if installed_names
            .get(&key)
            .is_some_and(|&rank| rank > folder_rank(&path))
            || !listed.insert(key)
            || !scan.needs_file(&path)
        {
            continue;
        }
        if let Some(record) = loose_map_record(&path, file_name, records.len(), Some(assets)) {
            records.push(record);
        }
    }
    Ok(())
}

/// The Choose Map row of a loose multiplayer map, from its own `[Basic]`;
/// `None` when it does not read as a map.
pub fn loose_map_record(
    path: &Path,
    file_name: String,
    ordinal: usize,
    assets: Option<&AssetManager>,
) -> Option<SkirmishScenarioRecord> {
    let mpr = crate::map::source::is_mpr_map_name(path);
    let ini = match assets.filter(|_| mpr) {
        Some(assets) => crate::map::source::read_effective_loose_map_ini(path, assets)?,
        None => read_map_ini_for_metadata(path)?,
    };
    if mpr {
        let basic = ini.section("Basic")?;
        if ini.section("Map").is_none() || !basic.read_bool("MultiplayerOnly", true) {
            return None;
        }
    }
    let mut record = SkirmishScenarioRecord::concrete_from_ini(
        ordinal,
        SkirmishScenarioSource::LooseMap(file_name.clone()),
        &file_name,
        &ini,
    );
    if !mpr {
        note_included_ui(&mut record, ini, assets);
    }
    Some(record)
}

/// Only the UI marker follows includes here. Preserve the chooser's physical
/// map title, modes, player limits and preview. MPR headers are already expanded.
fn note_included_ui(
    record: &mut SkirmishScenarioRecord,
    ini: IniFile,
    assets: Option<&AssetManager>,
) {
    let Some(assets) = assets else { return };
    let options = crate::rules::ini_parser::directives::DirectiveOptions::production();
    if !record.has_ui_module && options.expands_includes(&ini) {
        record.has_ui_module = crate::rules::retail_sources::expand_ini_with_assets(
            assets, ini, &record.file_name, options,
        )
        .is_ok_and(|(map, _)| map.ini.section(crate::map::ext_module_pack::UI_PACK).is_some());
    }
}

/// Keep eligible map files in native enumeration order.
fn loose_files_with_extensions(paths: Vec<PathBuf>, extensions: &[&str]) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();

    // `SessionClass::ScanMultiplayerMapFiles` (`0x00699980`) lists with
    // FindFirstFileA (`0x00699AE6`, `0x00699C5D`, `0x0069A007`) and registers
    // each YRO as it is listed.
    for path in paths {
        if !retail_enumerated_file(&path) {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if extensions
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
            && let Some(name) = path.file_name().and_then(|name| name.to_str())
        {
            let name = name.to_owned();
            files.push((path, name));
        }
    }
    files
}

/// How a PKT-backed row's title is finished after the record is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PktTitleStyle {
    /// `MISSIONSMD.PKT` and loose `*.PKT` rows show the title verbatim.
    Verbatim,
    /// Only the `*.YRO` branch appends the entry's player-count span.
    YroPlayerCountSuffix,
}

impl PktTitleStyle {
    fn of(source: &SkirmishScenarioSource) -> Self {
        match source {
            SkirmishScenarioSource::LooseYro(_) => Self::YroPlayerCountSuffix,
            _ => Self::Verbatim,
        }
    }
}

/// Longest title the record's title slot holds, in characters.
///
/// The native slot is 0x2C wide chars, but after the copy-and-append the
/// terminator is forced into the last one, so the visible title caps one short
/// of the slot. An over-long custom title is cut, not wrapped.
const PKT_TITLE_MAX_CHARS: usize = 0x2C - 1;

/// Native formats the span as `(n)` when min equals max, else `(min-max)`, and
/// joins it to the title with a single space.
fn yro_player_count_suffix(min_players: u8, max_players: u8) -> String {
    if min_players == max_players {
        format!(" ({min_players})")
    } else {
        format!(" ({min_players}-{max_players})")
    }
}

fn truncate_pkt_title(title: &str) -> String {
    title.chars().take(PKT_TITLE_MAX_CHARS).collect()
}

/// Sets `record`'s title from `title`, its PKT entry's own text, finished in
/// the style of the record's source.
fn finish_pkt_title(record: &mut SkirmishScenarioRecord, title: String) {
    let style = PktTitleStyle::of(&record.source);
    record.display_name = match (style, record.min_players, record.max_players) {
        (PktTitleStyle::YroPlayerCountSuffix, Some(min), Some(max)) => {
            truncate_pkt_title(&format!("{title}{}", yro_player_count_suffix(min, max)))
        }
        _ => title,
    };
}

/// VERA: reads each title the string table names again from `csf`. The scan
/// read them in the language then in use, and a language picked since gives
/// the table other texts.
pub fn relabel_records(records: &mut [SkirmishScenarioRecord], csf: &CsfFile) {
    for record in records {
        if let Some(label) = record.title_label.clone() {
            finish_pkt_title(record, csf.text(&label).into_owned());
        }
    }
}

/// The INI of a map a PKT lists, read once for its Choose Map row. The
/// browser build reads it as a share its archive does not keep: the retail
/// archives list hundreds of maps, and wasm memory never shrinks.
fn archived_map_ini(assets: &AssetManager, name: &str, scan: MapScan) -> Option<IniFile> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        scan.archived_ini(assets.get_ref(name)?)
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        scan.archived_ini(&assets.get_shared(name)?)
    }
}

/// Register loose `.yro` multiplayer map archives (excluding `MISSIONS.YRO`)
/// in `ra2_dir` and any active mod folder so bare logical map names inside
/// retail `.yro` packs (such as `RiverRam.MAP` in `RiverRam.yro`) resolve in
/// `AssetManager` without performing a full scenario catalog scan.
pub fn register_loose_yro_archives(ra2_dir: &Path, manager: &mut AssetManager) -> Result<()> {
    let paths = native_listing_over(&game_folders_in(ra2_dir, manager.mod_dir()))?;
    for (path, file_name) in
        loose_files_with_extensions(paths, crate::map::source::LOOSE_YRO_EXTENSIONS)
    {
        if file_name.eq_ignore_ascii_case(MISSIONS_YRO_FILE_NAME) {
            continue;
        }
        let _ = manager.register_loose_yro_archive(&path);
    }
    Ok(())
}

/// The map menu and duel probe read the same title, modes and player limits
/// from each `[MultiMaps]` entry. Reading the modes first lets the duel probe
/// skip incompatible maps before opening them. The map supplies the start
/// positions and the fallback title.
struct PktMultiMapEntry<'a> {
    file_name: String,
    entry_section: &'a IniSection,
    game_modes: Vec<String>,
}

impl<'a> PktMultiMapEntry<'a> {
    fn read(multimaps: &IniSection, pkt: &'a IniFile, key: &str) -> Option<Self> {
        // The map list reads the stem into a 64-byte buffer.
        let map_stem = multimaps.read_name(key, 0x40)?;
        let entry_section = pkt.section_or_empty(map_stem);
        Some(Self {
            file_name: format!("{map_stem}.MAP"),
            entry_section,
            game_modes: read_game_modes(entry_section, PKT_GAME_MODE_CAPACITY),
        })
    }

    fn project(
        self,
        source_ordinal: usize,
        source: SkirmishScenarioSource,
        map_ini: &IniFile,
        csf: Option<&CsfFile>,
    ) -> SkirmishScenarioRecord {
        let (display_name, title_label) =
            pkt_display_name(self.entry_section, csf).unwrap_or_else(|| {
                (
                    display_name_from_basic_or_file(map_ini, &self.file_name),
                    None,
                )
            });
        let fields = PktEntryFields {
            display_name,
            game_modes: self.game_modes,
            min_players: pkt_player_count(
                self.entry_section
                    .read_int("MinPlayers", PKT_DEFAULT_MIN_PLAYERS.into()),
            ),
            max_players: pkt_player_count(
                self.entry_section
                    .read_int("MaxPlayers", PKT_DEFAULT_MAX_PLAYERS.into()),
            ),
        };
        let mut record = SkirmishScenarioRecord::pkt_from_ini(
            source_ordinal,
            source,
            &self.file_name,
            map_ini,
            fields,
        );
        record.title_label = title_label;
        let title = std::mem::take(&mut record.display_name);
        finish_pkt_title(&mut record, title);
        record
    }
}

/// Official 2-player concrete Yuri's Revenge maps from the archived retail PKT
/// catalog (`missionsmd.pkt`) that `mode` admits, in catalog order.
/// Used by `--probe` so external launchers pick Quick Match maps guaranteed to
/// exist on every YR 1.001 installation (matching `official_duel` on stock
/// installs without scanning loose directories). Empty in classic RA2 mode
/// (Quick Match is Yuri's Revenge only) and on standalone client installs.
pub fn official_duel_pkt_maps(
    assets: &AssetManager,
    mode: &crate::skirmish_modes::SkirmishGameMode,
    csf: Option<&CsfFile>,
) -> Vec<(String, String)> {
    if assets.client_install().is_some() || crate::util::ra2_launch::enabled() {
        return Vec::new();
    }
    let Some(pkt) = assets
        .get_ref(assets.ini_roots().map_catalog())
        .and_then(|bytes| IniFile::from_bytes(bytes).ok())
    else {
        return Vec::new();
    };
    official_duel_pkt_maps_from_pkt(&pkt, mode, csf, |file_name| {
        archived_map_ini(assets, file_name, MapScan::Menu)
    })
}

fn official_duel_pkt_maps_from_pkt<F>(
    pkt: &IniFile,
    mode: &crate::skirmish_modes::SkirmishGameMode,
    csf: Option<&CsfFile>,
    mut map_ini: F,
) -> Vec<(String, String)>
where
    F: FnMut(&str) -> Option<IniFile>,
{
    let Some(multimaps) = pkt.section("MultiMaps") else {
        return Vec::new();
    };
    let mut maps = Vec::new();
    for key in multimaps.keys() {
        let Some(entry) = PktMultiMapEntry::read(multimaps, pkt, key) else {
            continue;
        };
        // Pre-filter on mode list before parsing archived map bytes, then rely
        // strictly on `[Waypoints]` `player_capacity == 2` below so capacity
        // decisions cannot diverge from `official_duel`.
        let mode_ok = if entry.game_modes.is_empty() {
            mode.map_filter == "standard"
        } else {
            entry.game_modes.iter().any(|gm| gm == &mode.map_filter)
        };
        if !mode_ok {
            continue;
        }
        let Some(ini) = map_ini(&entry.file_name) else {
            continue;
        };
        let record = entry.project(maps.len(), SkirmishScenarioSource::MissionsMdPkt, &ini, csf);
        if record.official
            && record.player_capacity == 2
            && crate::map::skirmish_scenarios::record_matches_mode(&record, mode)
        {
            maps.push((record.file_name, record.display_name));
        }
    }
    maps
}

fn append_pkt_records<F>(
    records: &mut Vec<SkirmishScenarioRecord>,
    pkt: &IniFile,
    source: SkirmishScenarioSource,
    csf: Option<&CsfFile>,
    assets: Option<&AssetManager>,
    mut map_ini: F,
) where
    F: FnMut(&str) -> Option<IniFile>,
{
    let Some(multimaps) = pkt.section("MultiMaps") else {
        return;
    };
    // `ScanMultiplayerMapFiles` 0x00699980: each entry through ReadString(0x40).
    for key in multimaps.keys() {
        let Some(entry) = PktMultiMapEntry::read(multimaps, pkt, key) else {
            continue;
        };
        let Some(map_ini) = map_ini(&entry.file_name) else {
            continue;
        };
        let mut record = entry.project(records.len(), source.clone(), &map_ini, csf);
        note_included_ui(&mut record, map_ini, assets);
        records.push(record);
    }
}

fn pkt_player_count(value: i32) -> Option<u8> {
    u8::try_from(value).ok()
}

/// `MPGameFileEntry__Constructor`: `DescriptionText` is read into 0x2C bytes;
/// otherwise `Description` is a string-table label (`0x00529160`, 0x3FF
/// bytes). Native branches on `DescriptionText` being present and fetches
/// even an empty label, and caps the fetched text at 0x2B units; Rust falls
/// through to the next source instead. A label's text comes with the label,
/// which [`relabel_records`] reads again. `entry_section` is the PKT's
/// already-resolved `[<MultiMaps entry>]` section.
fn pkt_display_name(
    entry_section: &IniSection,
    csf: Option<&CsfFile>,
) -> Option<(String, Option<String>)> {
    if let Some(value) = entry_section.read_name("DescriptionText", 0x2C) {
        return Some((decode_widened_utf8(value).into_owned(), None));
    }
    entry_section.read_name("Description", 0x400).map(|label| {
        let text = csf.map_or_else(|| label.to_string(), |csf| csf.text(label).into_owned());
        (text, Some(label.to_string()))
    })
}

fn display_name_from_basic_or_file(ini: &IniFile, file_name: &str) -> String {
    crate::map::basic::parse_basic_section(ini)
        .name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| file_name.to_string())
}

const MAX_PKT_INI_BYTES: u64 = 16 * 1024 * 1024;

fn read_ini_file(path: &Path) -> Option<IniFile> {
    crate::util::content_crypt::read_bounded(path, MAX_PKT_INI_BYTES)
        .ok()
        .and_then(|bytes| IniFile::from_bytes(&bytes).ok())
}

pub(crate) fn read_map_menu_entry(path: &Path, file_name: &str) -> MapMenuEntry {
    let fallback = || MapMenuEntry {
        file_name: file_name.to_string(),
        display_name: file_name.to_string(),
        author: None,
        preview: PreviewSection::default(),
        multiplayer_start_waypoints: Vec::new(),
        player_capacity: DEFAULT_SKIRMISH_PLAYER_CAPACITY,
        preview_source_bounds: None,
    };

    let ini = match read_map_ini_for_metadata(path) {
        Some(ini) => ini,
        None => return fallback(),
    };

    read_map_menu_entry_from_ini(&ini, file_name)
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::preview::{PreviewSourceBounds, PreviewStartPoint};
    use crate::map::source::test_support::TestDirectory;

    #[test]
    fn installed_crossings_keep_the_uncatalogued_game_folder_fallback() {
        use crate::map::installed::{ARCTIC_MAP, ICE_CROSSINGS, SPLIT_ICE};
        let game = TestDirectory::new("ice-fallback-game");
        let maps = TestDirectory::new("ice-fallback-maps");
        let header = b"[Basic]\nName=Test map\nGameMode=standard\n[Map]\nSize=0,0,16,16\n";
        game.write("LocalArena.map", header);
        maps.write(ARCTIC_MAP, header);
        maps.write(ICE_CROSSINGS, header);
        maps.write(SPLIT_ICE, header);
        let mut assets = AssetManager::from_loose_root_for_test(game.path());
        let rows = skirmish_scenario_records_in(game.path(), &mut assets, None, Some(maps.path()))
            .unwrap();
        for expected in [
            "LocalArena.map",
            ARCTIC_MAP,
            ICE_CROSSINGS,
            SPLIT_ICE,
            crate::map::source::ICE_LAKE,
        ] {
            assert_eq!(
                rows.iter().filter(|row| row.file_name == expected).count(),
                1,
                "{expected}"
            );
        }
        assert!(
            rows.iter()
                .enumerate()
                .all(|(i, row)| row.source_ordinal == i)
        );
    }

    #[test]
    fn uncatalogued_game_folder_crossings_keeps_its_own_filters() {
        use crate::map::installed::ICE_CROSSINGS;
        let game = TestDirectory::new("ice-override-game");
        let maps = TestDirectory::new("ice-override-maps");
        let profile = b"[Basic]\nName=Profile\nGameMode=standard\n[Map]\nSize=0,0,16,16\n";
        maps.write(ICE_CROSSINGS, profile);
        game.write("LocalArena.map", profile);
        game.write(
            ICE_CROSSINGS,
            b"[Basic]\nName=Override\nGameMode=freeforall\nMinPlayers=3\nMaxPlayers=6\n\
              [Map]\nSize=0,0,72,48\n",
        );
        let mut assets = AssetManager::from_loose_root_for_test(game.path());
        let rows = skirmish_scenario_records_in(game.path(), &mut assets, None, Some(maps.path()))
            .unwrap();
        let mut matches = rows.iter().filter(|row| row.file_name == ICE_CROSSINGS);
        let row = matches.next().unwrap();
        assert!(matches.next().is_none());
        assert_eq!(row.display_name, "Override");
        assert_eq!(row.game_modes, ["freeforall"]);
        assert_eq!(row.dimensions, Some([72, 48]));
        assert_eq!((row.min_players, row.max_players), (Some(3), Some(6)));
        assert!(rows.iter().any(|row| row.file_name == "LocalArena.map"));
        assert!(
            rows.iter()
                .enumerate()
                .all(|(i, row)| row.source_ordinal == i)
        );
    }

    #[test]
    fn ice_crossings_uses_the_local_arctic_circle_with_eight_starts_and_no_practice_units() {
        use crate::map::installed::{ICE_CROSSINGS, SPLIT_ICE};
        use crate::map::map_file::MapFile;
        use crate::map::skirmish_scenarios::is_valid_map;

        let Some((root, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        assets.register_neutral_archives().unwrap();
        let maps = TestDirectory::new("arctic-crossings");
        let rows =
            skirmish_scenario_records_in(&root, &mut assets, None, Some(maps.path())).unwrap();
        let original = MapFile::from_bytes(assets.get_ref("XMP22S8.MAP").unwrap()).unwrap();
        let second = TestDirectory::new("arctic-crossings-repeat");
        crate::map::installed::install_ice_crossings(second.path(), &assets).unwrap();
        for (name, title, ice_cells) in [
            (ICE_CROSSINGS, "[8] Arctic Circle - Ice Crossings", 2535),
            (SPLIT_ICE, "[8] Arctic Circle - Split Ice", 2197),
        ] {
            let mut matches = rows
                .iter()
                .filter(|row| row.file_name.eq_ignore_ascii_case(name));
            let row = matches.next().expect("eight-player ice map");
            assert!(matches.next().is_none());
            assert_eq!(row.display_name, title);
            assert_eq!(row.player_capacity, 8);
            assert_eq!(row.max_players, Some(8));
            assert_eq!(row.multiplayer_start_waypoints.len(), 8);
            let modes = crate::skirmish_modes::stock_skirmish_modes();
            let battle = crate::skirmish_modes::default_skirmish_mode(&modes).unwrap();
            assert!(is_valid_map(row, battle, false));
            let file = maps.path().join(&row.file_name);
            let map = crate::map::source::load_map_by_name_or_path_with_assets(
                &root,
                file.to_str().unwrap(),
                &assets,
            )
            .unwrap()
            .map;
            assert_eq!(map.cells.len(), original.cells.len());
            assert_eq!(
                map.cells.iter().filter(|c| c.legacy_ice_byte == 1).count(),
                ice_cells
            );
            assert!(map.ini.section_or_empty("Map").read_bool("VeraIce", false));
            assert!(
                map.ini
                    .section_or_empty("General")
                    .read_bool("VeraIceRisk", false)
            );
            assert_eq!(
                map.ini
                    .section_or_empty("AudioVisual")
                    .read_int("VeraThinIceFrames", 0),
                625
            );
            let preview = crate::map::preview::decode_preview_image_from_ini;
            assert_ne!(
                preview(&map.ini).unwrap().unwrap().rgba,
                preview(&original.ini).unwrap().unwrap().rgba
            );
            let displayed = crate::map::preview::decode_menu_preview(&map.ini)
                .unwrap()
                .unwrap();
            assert_ne!(displayed.rgba, preview(&map.ini).unwrap().unwrap().rgba);
            for section in original.ini.differing_sections(&map.ini) {
                assert!(
                    matches!(
                        section.as_str(),
                        "Basic"
                            | "Map"
                            | "PreviewPack"
                            | "IsoMapPack5"
                            | "General"
                            | "AudioVisual"
                            | "MTNK"
                            | "HTNK"
                            | "APOC"
                    ),
                    "unexpected change in [{section}]"
                );
            }
            assert_eq!(
                std::fs::read(&file).unwrap(),
                std::fs::read(second.path().join(name)).unwrap()
            );
            std::fs::remove_file(&file).unwrap();
            crate::map::installed::install_ice_crossings(maps.path(), &assets).unwrap();
            assert!(!file.exists());
        }
    }

    #[test]
    fn copilot_probe_recognizes_listed_map_clients_only() {
        let game = TestDirectory::new("map-ui-game");
        let maps = TestDirectory::new("map-ui-maps");
        let available = || {
            let mut assets = AssetManager::from_loose_root_for_test(game.path());
            installed_maps_have_ui(game.path(), &mut assets, maps.path())
        };
        let client = b"[Basic]\nName=Local\n[Map]\nSize=0,0,64,64\n[VeraWasmUIPack]\n1=payload\n";
        maps.write("Mission.mpr", b"[Basic]\nMultiplayerOnly=no\n[Map]\nSize=0,0,64,64\n[VeraWasmUIPack]\n1=payload\n");
        maps.write("Other.map", b"; [VeraWasmUIPack]\n[VeraWasmRulesPack]\n1=payload\n");
        maps.write("Notes.txt", client);
        game.write("Shadow.yrm", b"[Basic]\nName=Plain\n");
        maps.write("Shadow.yrm", client);
        assert!(!available());
        std::fs::create_dir_all(maps.path().join("Arena")).unwrap();
        maps.write("Arena/Local.map", client);
        assert!(available());
    }

    #[test]
    fn copilot_probe_recognizes_catalog_and_included_clients_without_installing_maps() {
        let pkt = b"[MultiMaps]\n0=TEST\n[TEST]\nGameMode=standard\n";
        let client = b"[Basic]\nName=Map\n[Map]\nSize=0,0,64,64\n[VeraWasmUIPack]\n1=payload\n";
        for kind in ["pkt", "yro", "mpr"] {
            let game = TestDirectory::new("map-ui-catalog");
            let maps = game.path().join("Maps");
            match kind {
                "pkt" => {
                    game.write("Pack.pkt", pkt);
                    game.write("TEST.MAP", client);
                }
                "yro" => {
                    let bytes = crate::map::source::test_support::make_new_format_mix_bytes(&[
                        ("Pack.PKT", pkt), ("TEST.MAP", client),
                    ]);
                    game.write("Pack.yro", &bytes);
                }
                _ => {
                    game.write("Test.mpr", b"[$Include]\n0=Extra.ini\n");
                    game.write("Extra.ini", client);
                }
            }
            let mut assets = AssetManager::from_loose_root_for_test(game.path());
            assert!(installed_maps_have_ui(game.path(), &mut assets, &maps), "{kind}");
            assert!(!maps.exists());
        }
    }

    #[test]
    fn copilot_included_ui_does_not_change_map_titles_or_player_limits() {
        let game = TestDirectory::new("map-ui-includes");
        let maps = TestDirectory::new("map-ui-downloaded");
        let base = b"[Basic]\nName=Local\nMaxPlayers=4\n[Map]\nSize=0,0,64,64\n[$Include]\n0=Extra.ini\n";
        game.write("Extra.ini", b"[Basic]\nName=Included\nMaxPlayers=8\n[VeraWasmUIPack]\n1=payload\n");
        game.write("Local.yrm", base);
        maps.write("Arena.map", base);
        game.write("Pack.pkt", b"[MultiMaps]\n0=TEST\n[TEST]\nDescriptionText=Local\nMaxPlayers=4\n");
        game.write("TEST.MAP", base);
        let mut assets = AssetManager::from_loose_root_for_test(game.path());
        let rows = skirmish_scenario_records_in(game.path(), &mut assets, None, Some(maps.path())).unwrap();
        for name in ["Local.yrm", "Arena.map", "TEST.MAP"] {
            let row = rows.iter().find(|map| map.file_name == name).unwrap();
            assert!(row.has_ui_module, "{name}");
            assert_eq!(row.display_name, "Local");
            assert_eq!(row.max_players, Some(4));
        }
    }

    #[test]
    fn copilot_probe_keeps_archive_precedence_and_reads_wrapped_maps() {
        use crate::map::source::test_support::make_new_format_mix_bytes;
        let game = TestDirectory::new("map-ui-precedence");
        let maps = TestDirectory::new("map-ui-wrapped");
        let header = b"[Map]\nSize=0,0,64,64\n[Basic]\nName=Map\n";
        let client = [header.as_slice(), b"[VeraWasmUIPack]\n1=payload\n"].concat();
        game.write("Pack.yro", &make_new_format_mix_bytes(&[
            ("Pack.PKT", b"[MultiMaps]\n0=TEST\n"),
            ("TEST.MAP", header),
        ]));
        maps.write("TEST.MAP", &client);
        let available = || {
            let mut assets = AssetManager::from_loose_root_for_test(game.path());
            installed_maps_have_ui(game.path(), &mut assets, maps.path())
        };
        assert!(!available());
        maps.write("Wrapped.map", &make_new_format_mix_bytes(&[("Inner.MAP", &client)]));
        assert!(available());
    }

    #[test]
    fn nested_maps_keep_relative_names_and_respect_game_folder_precedence() {
        let game = TestDirectory::new("pack-game");
        let maps = TestDirectory::new("pack-maps");
        for folder in ["A pack/雪", "B", ".hidden"] {
            std::fs::create_dir_all(maps.path().join(folder)).unwrap();
        }
        std::fs::create_dir_all(game.path().join("B")).unwrap();
        let header = b"[Map]\nSize=0,0,64,64\n[Basic]\nName=Arena\nGameMode=standard\n";
        for name in [
            "Arena.map",
            "B/Arena.map",
            "A pack/雪/Arena.map",
            "A pack/Snow.YRM",
            "B/Coast.MpR",
            "B/masked.map",
            "B/other.map",
            "B/Notes.txt",
            ".hidden/skip.map",
        ] {
            maps.write(name, header);
        }
        maps.write("B/mission.mpr", b"[Map]\n[Basic]\nMultiplayerOnly=no\n");
        game.write("B/MASKED.MAP", header);
        game.write("B/other.map.yrm", header);
        game.write("B/unlisted.yrm", header);
        #[cfg(all(unix, not(target_os = "horizon")))]
        {
            use std::os::unix::fs::symlink;
            symlink(maps.path(), maps.path().join("B/loop")).unwrap();
            symlink(game.path(), maps.path().join("outside")).unwrap();
            symlink(
                game.path().join("B/unlisted.yrm"),
                maps.path().join("B/link.map"),
            )
            .unwrap();
        }

        let assets = AssetManager::from_loose_root_for_test(game.path());
        let mut rows = Vec::new();
        append_loose_map_records(&mut rows, &[game.path()], Some(maps.path()), &assets, MapScan::Menu)
            .unwrap();
        let expected = [
            "Arena.map",
            "A pack/Snow.YRM",
            "B/Arena.map",
            "B/Coast.MpR",
            "A pack/雪/Arena.map",
        ];
        assert_eq!(rows.len(), expected.len());
        for (row, name) in rows.iter().zip(expected) {
            assert_eq!(row.file_name, name);
            assert_eq!(row.source, SkirmishScenarioSource::LooseMap(name.into()));
            assert_eq!(row.to_map_menu_entry().file_name, name);
        }
    }

    #[test]
    fn skirmish_mpr_discovery_uses_the_games_active_include_rules() {
        let dir = TestDirectory::new("mpr-include");
        dir.write("Coast.MPR", b"[#include]\n0=CoastData.ini\n");
        dir.write(
            "CoastData.ini",
            b"[Map]\nSize=0,0,16,16\n[Basic]\nName=Included coast\n",
        );
        let mut assets = AssetManager::from_loose_root_for_test(dir.path());
        for enabled in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(enabled);
            let records =
                list_skirmish_scenario_records_with_assets(dir.path(), &mut assets, None).unwrap();
            assert_eq!(
                records
                    .iter()
                    .find(|r| r.file_name.eq_ignore_ascii_case("Coast.MPR"))
                    .map(|r| r.display_name.as_str()),
                enabled.then_some("Included coast")
            );
        }
    }

    #[test]
    fn menu_entry_exposes_sorted_multiplayer_start_waypoints() {
        let ini = IniFile::from_str(
            "[Basic]\nName=Waypoint Test\nNewINIFormat=5\n[Waypoints]\n7=120034\n0=100011\n99=55098\n3=110022\n",
        );
        let entry = read_map_menu_entry_from_ini(&ini, "test.map");
        let indices: Vec<u32> = entry
            .multiplayer_start_waypoints
            .iter()
            .map(|wp| wp.index)
            .collect();
        assert_eq!(indices, vec![0, 3, 7]);
        assert_eq!(entry.multiplayer_start_waypoints[0].rx, 11);
        assert_eq!(entry.multiplayer_start_waypoints[0].ry, 100);
        assert_eq!(entry.player_capacity, 3);
        assert_eq!(entry.preview_source_bounds, None);
    }

    #[test]
    fn map_text_saved_as_utf8_reads_as_its_characters() {
        let directory = TestDirectory::new("utf8-map-text");
        let path = directory.path().join("Daxian.yrm");
        std::fs::write(&path, "[Basic]\nName=大仙防守\nAuthor=小明\n").unwrap();
        let entry = read_map_menu_entry(&path, "Daxian.yrm");
        assert_eq!(entry.display_name, "大仙防守");
        assert_eq!(entry.author.as_deref(), Some("小明"));

        // gamemd's 64-byte buffer ends this name inside a character.
        std::fs::write(&path, format!("[Basic]\nName=A{}\n", "大".repeat(30))).unwrap();
        let entry = read_map_menu_entry(&path, "Daxian.yrm");
        assert_eq!(entry.display_name, format!("A{}", "大".repeat(20)));

        let pkt = "[MultiMaps]\n1=Arena\n[Arena]\nDescriptionText=大仙防守\n";
        let pkt = IniFile::from_bytes(pkt.as_bytes()).unwrap();
        let mut records = Vec::new();
        append_pkt_records(
            &mut records,
            &pkt,
            SkirmishScenarioSource::MissionsMdPkt,
            None,
            None,
            bare_map_payload,
        );
        assert_eq!(records[0].display_name, "大仙防守");

        assert_eq!(
            crate::map::basic::briefing_text("[Basic]\nBriefing=守住@大桥\n".as_bytes()).as_deref(),
            Some("守住\n大桥")
        );
    }

    #[test]
    fn menu_entry_carries_random_map_capacity_fallback() {
        let ini = IniFile::from_str("[RandomMap]\nNumPlayers=4\n");
        let entry = read_map_menu_entry_from_ini(&ini, "RandMap.Sed");

        assert!(entry.multiplayer_start_waypoints.is_empty());
        assert_eq!(entry.player_capacity, 4);
    }

    #[test]
    fn menu_entry_exposes_header_preview_start_bounds() {
        let ini = IniFile::from_str(
            "[Basic]\nName=Header Starts\nNewINIFormat=5\n\
             [Header]\nStartX=10\nStartY=20\nWidth=100\nHeight=80\n\
             NumberStartingPoints=2\nWaypoint1=25,30\nWaypoint2=90,70\n",
        );
        let entry = read_map_menu_entry_from_ini(&ini, "test.map");
        assert_eq!(
            entry.preview_source_bounds,
            Some(PreviewSourceBounds {
                origin_x: 10,
                origin_y: 20,
                width: 100,
                height: 80,
                start_points: vec![
                    PreviewStartPoint { x: 25, y: 30 },
                    PreviewStartPoint { x: 90, y: 70 },
                ],
            })
        );
    }

    /// Shaped after the real `MISSIONSMD.PKT`: the entry section carries the
    /// filter list and bounds, the map payload carries neither.
    fn retail_shaped_pkt() -> IniFile {
        IniFile::from_str(
            "[MultiMaps]\n1=XMP02T2\n2=XMP21\n\
             [XMP02T2]\nDescriptionText=Dustbowl\nCD=2\nMinPlayers=2\nMaxPlayers=2\n\
             GameMode=standard, meatgrind\n\
             [XMP21]\nDescriptionText=Circuit Board\nMinPlayers=2\nMaxPlayers=4\n\
             GameMode=teamgame\n",
        )
    }

    fn bare_map_payload(_file_name: &str) -> Option<IniFile> {
        Some(IniFile::from_str("[Basic]\nOfficial=yes\n"))
    }

    #[test]
    fn pkt_rows_carry_the_entry_game_mode_list_so_non_standard_modes_list_maps() {
        let mut records = Vec::new();
        append_pkt_records(
            &mut records,
            &retail_shaped_pkt(),
            SkirmishScenarioSource::MissionsMdPkt,
            None,
            None,
            bare_map_payload,
        );

        assert_eq!(records.len(), 2);
        assert_eq!(records[0].game_modes, vec!["standard", "meatgrind"]);
        assert_eq!(records[0].min_players, Some(2));
        assert_eq!(records[0].max_players, Some(2));
        assert_eq!(records[1].game_modes, vec!["teamgame"]);
        assert_eq!(records[1].max_players, Some(4));
    }

    #[test]
    fn yro_title_suffix_is_bounded_to_the_native_title_slot() {
        // 0x2C wide slots less the forced terminator.
        assert_eq!(PKT_TITLE_MAX_CHARS, 43);
        let long = "M".repeat(PKT_TITLE_MAX_CHARS + 8);
        let pkt = IniFile::from_str(&format!(
            "[MultiMaps]\n1=Long\n[Long]\nDescriptionText={long}\nMinPlayers=2\nMaxPlayers=4\n"
        ));
        let mut records = Vec::new();
        append_pkt_records(
            &mut records,
            &pkt,
            SkirmishScenarioSource::LooseYro("long.yro".to_string()),
            None,
            None,
            bare_map_payload,
        );

        assert_eq!(records[0].display_name.chars().count(), 43);
    }

    #[test]
    fn official_duel_pkt_maps_filters_to_2p_standard_maps_in_catalog_order() {
        let pkt = IniFile::from_str(
            "[MultiMaps]\n1=DUEL1\n2=FOURP\n3=TEAMONLY\n4=DUEL2\n5=MISLABELED\n6=MAX4BUT2WP\n\
             [DUEL1]\nDescriptionText=First Duel\nMinPlayers=2\nMaxPlayers=2\nGameMode=standard, meatgrind\n\
             [FOURP]\nDescriptionText=Four Player\nMinPlayers=2\nMaxPlayers=4\nGameMode=standard\n\
             [TEAMONLY]\nDescriptionText=Team Only\nMinPlayers=2\nMaxPlayers=2\nGameMode=teamgame\n\
             [DUEL2]\nDescriptionText=Second Duel\nGameMode=standard\n\
             [MISLABELED]\nDescriptionText=Claims Two But Has Four\nMinPlayers=2\nMaxPlayers=2\nGameMode=standard\n\
             [MAX4BUT2WP]\nDescriptionText=Max4 Two Waypoints\nMinPlayers=2\nMaxPlayers=4\nGameMode=standard\n",
        );
        let battle = crate::skirmish_modes::SkirmishGameMode {
            id: 1,
            class: crate::skirmish_modes::MpModeClass::Battle,
            ui_name_key: "GUI:Battle".into(),
            tooltip_key: "STT:ModeBattle".into(),
            override_file: "MPBattleMD.ini".into(),
            map_filter: "standard".into(),
            random_maps_allowed: true,
            allies_allowed: true,
            must_ally: false,
            client_teams: Default::default(),
            wonline_tournament_allowed: true,
            wonline_clan_tournament_allowed: true,
        };
        let mut parsed = Vec::new();
        let duel = official_duel_pkt_maps_from_pkt(&pkt, &battle, None, |file| {
            parsed.push(file.to_string());
            match file {
                "DUEL1.MAP" | "DUEL2.MAP" | "MAX4BUT2WP.MAP" => {
                    Some(IniFile::from_str("[Waypoints]\n0=100\n1=200\n"))
                }
                "FOURP.MAP" | "MISLABELED.MAP" => Some(IniFile::from_str(
                    "[Waypoints]\n0=100\n1=200\n2=300\n3=400\n",
                )),
                _ => panic!("mode pre-filter should skip {file}"),
            }
        });
        assert_eq!(
            duel,
            vec![
                ("DUEL1.MAP".to_string(), "First Duel".to_string()),
                ("DUEL2.MAP".to_string(), "Second Duel".to_string()),
                (
                    "MAX4BUT2WP.MAP".to_string(),
                    "Max4 Two Waypoints".to_string()
                ),
            ]
        );
        assert_eq!(
            parsed,
            vec![
                "DUEL1.MAP",
                "FOURP.MAP",
                "DUEL2.MAP",
                "MISLABELED.MAP",
                "MAX4BUT2WP.MAP"
            ]
        );
    }

    #[test]
    fn pkt_multimaps_projection_matches_for_listing_and_duel_paths() {
        let csf = crate::assets::csf_file::test_csf(&[("GUI:PKT_DUEL", "Localized Duel")]);
        let pkt = IniFile::from_str(
            "[MultiMaps]\n1=TITLE1\n2=LABEL1\n3=BASIC1\n4=TEAMONLY\n\
             [TITLE1]\nDescriptionText=Direct Duel\nMinPlayers=2\nMaxPlayers=2\nGameMode=standard, meatgrind\n\
             [LABEL1]\nDescription=GUI:PKT_DUEL\nMinPlayers=2\nMaxPlayers=3\nGameMode=standard\n\
             [BASIC1]\nMinPlayers=1\nMaxPlayers=2\nGameMode=\n\
             [TEAMONLY]\nDescriptionText=Team Only\nMinPlayers=2\nMaxPlayers=2\nGameMode=teamgame\n",
        );
        let payloads = |file: &str| match file {
            "TITLE1.MAP" => Some(IniFile::from_str(
                "[Basic]\nName=Ignored Title Basic\n[Waypoints]\n0=100\n1=200\n",
            )),
            "LABEL1.MAP" => Some(IniFile::from_str(
                "[Basic]\nName=Ignored Label Basic\n[Waypoints]\n0=100\n1=200\n",
            )),
            "BASIC1.MAP" => Some(IniFile::from_str(
                "[Basic]\nName=Basic Fallback\n[Waypoints]\n0=100\n1=200\n",
            )),
            "TEAMONLY.MAP" => Some(IniFile::from_str(
                "[Basic]\nName=Ignored Team Basic\n[Waypoints]\n0=100\n1=200\n",
            )),
            _ => None,
        };
        let mut records = Vec::new();
        append_pkt_records(
            &mut records,
            &pkt,
            SkirmishScenarioSource::MissionsMdPkt,
            Some(&csf),
            None,
            payloads,
        );
        let expected: [(&str, &str, Option<&str>, &[&str], Option<u8>, Option<u8>); 4] = [
            (
                "TITLE1.MAP",
                "Direct Duel",
                None,
                &["standard", "meatgrind"],
                Some(2),
                Some(2),
            ),
            (
                "LABEL1.MAP",
                "Localized Duel",
                Some("GUI:PKT_DUEL"),
                &["standard"],
                Some(2),
                Some(3),
            ),
            ("BASIC1.MAP", "Basic Fallback", None, &[], Some(1), Some(2)),
            (
                "TEAMONLY.MAP",
                "Team Only",
                None,
                &["teamgame"],
                Some(2),
                Some(2),
            ),
        ];
        assert_eq!(records.len(), expected.len());
        for (record, (file, name, label, modes, min, max)) in records.iter().zip(expected) {
            assert_eq!(record.file_name, file);
            assert_eq!(record.display_name, name);
            assert_eq!(record.title_label.as_deref(), label);
            assert_eq!(
                record
                    .game_modes
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
                modes
            );
            assert_eq!(record.min_players, min);
            assert_eq!(record.max_players, max);
            assert!(record.official);
        }

        let battle = crate::skirmish_modes::SkirmishGameMode {
            id: 1,
            class: crate::skirmish_modes::MpModeClass::Battle,
            ui_name_key: "GUI:Battle".into(),
            tooltip_key: "STT:ModeBattle".into(),
            override_file: "MPBattleMD.ini".into(),
            map_filter: "standard".into(),
            random_maps_allowed: true,
            allies_allowed: true,
            must_ally: false,
            client_teams: Default::default(),
            wonline_tournament_allowed: true,
            wonline_clan_tournament_allowed: true,
        };
        let mut parsed = Vec::new();
        let duel = official_duel_pkt_maps_from_pkt(&pkt, &battle, Some(&csf), |file| {
            parsed.push(file.to_string());
            payloads(file)
        });
        assert_eq!(
            duel,
            vec![
                ("TITLE1.MAP".to_string(), "Direct Duel".to_string()),
                ("LABEL1.MAP".to_string(), "Localized Duel".to_string()),
                ("BASIC1.MAP".to_string(), "Basic Fallback".to_string()),
            ]
        );
        assert_eq!(parsed, vec!["TITLE1.MAP", "LABEL1.MAP", "BASIC1.MAP"]);
    }

    #[test]
    fn register_loose_yro_archives_loads_skirmish_packs_and_skips_missions_yro() {
        let dir = crate::assets::asset_manager::test_support::TestDirectory::new("yro-probe-reg");
        let duel_map = b"[Basic]\nName=River Ram\n[Waypoints]\n0=100\n1=200\n[Digest]\n1=abc123\n";
        let campaign_map = b"[Basic]\nName=Campaign\n";
        dir.write_mix("RiverRam.yro", "RiverRam.MAP", duel_map);
        dir.write_mix("MISSIONS.YRO", "ALL01T.MAP", campaign_map);

        let mut assets = AssetManager::from_loose_root_for_test(dir.path());
        assert!(assets.get_ref("RiverRam.MAP").is_none());

        register_loose_yro_archives(dir.path(), &mut assets).unwrap();
        assert_eq!(assets.get_ref("RiverRam.MAP"), Some(duel_map.as_slice()));
        assert!(
            assets.get_ref("ALL01T.MAP").is_none(),
            "MISSIONS.YRO must stay excluded"
        );
    }
}
