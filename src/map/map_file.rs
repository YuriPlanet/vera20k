//! Parser for RA2 .map files (INI format with binary IsoMapPack5 terrain data).
//!
//! RA2 maps are INI files with special sections:
//! - `[Map]`: metadata (theater, size, local bounds)
//! - `[IsoMapPack5]`: base64-encoded, LZO-compressed terrain cell data
//!
//! Each terrain cell is 11 bytes: x(i16) y(i16) tile_index(i32)
//! sub_tile(u8) level(u8) legacy_ice_byte(u8). ReadIsoMapPack5 (gamemd.exe
//! 0x0056BAC0) stores the final byte unchanged; no growth behavior is inferred.
//!
//! ## Dependency rules
//! - Part of map/ — depends on assets/ (MIX archives), rules/ (INI parser), util/ (base64, lzo).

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

use std::borrow::Cow;
use std::collections::HashMap;
#[cfg(any(test, feature = "test-support"))]
use std::path::Path;

use crate::assets::error::AssetError;
use crate::assets::mix_archive::MixArchive;
use crate::map::actions::{self, ActionMap};
use crate::map::basic::{self, BasicSection, SpecialFlagsSection};
use crate::map::entities::{self, MapEntity};
use crate::map::events::{self, EventMap};
use crate::map::overlay::{
    self, OverlayDataPack, OverlayEntry, OverlayIdentityPack, TerrainObject,
};
use crate::map::preview::{self, PreviewSection};
use crate::map::tags::{self, TagMap};
use crate::map::triggers::{self, TriggerMap};
use crate::map::variable_names::{self, LocalVariableMap};
use crate::map::waypoints::{self, Waypoint};
use crate::rules::error::RulesError;
use crate::rules::ini_parser::IniFile;
use crate::rules::ini_value::{crt_atoi, strtok};
use crate::util::lzo::{self, LzoError};

/// Size of one terrain cell record in the decompressed IsoMapPack5 data.
const CELL_RECORD_SIZE: usize = 11;
/// Size of the coordinate header that precedes each terrain cell payload.
const CELL_HEADER_SIZE: usize = 4;
/// Engine admission capacity; decoding retains each map's selected budget.
const ISO_MAP_ROW_WIDTH: i32 = crate::map::cell_index::MAX_CELL_SIDE as i32;
const fn iso_map_max_bytes(grid: crate::map::cell_index::CellGrid) -> usize {
    let side = grid.side() as usize;
    side * side * CELL_RECORD_SIZE + CELL_HEADER_SIZE
}
const DEFAULT_SIZE_RECT: [i32; 4] = [1, 1, 50, 50];
// Untrusted wrappers must not multiply a small physical file into unbounded
// INI parsing work through many entries or repeated/overlapping ranges.
const MIX_MAP_MAX_CANDIDATES: usize = 64;
const MIX_MAP_MAX_PARSED_BYTES: usize = 32 * 1024 * 1024;

/// Errors during map file parsing.
#[derive(Debug)]
pub enum MapError {
    Ini(RulesError),
    MissingSection { name: String },
    MissingIsoMapPack,
    Base64(String),
    Lzo(LzoError),
    Asset(AssetError),
    InvalidDimensions { width: u32, height: u32 },
    CellDataTruncated { expected: usize, actual: usize },
    CellDataTooLarge { actual: usize, maximum: usize },
    TilesetRegistryTooLarge { attempted: usize, maximum: usize },
    TilesetOrdinalOverflow { ordinal: u32, maximum: u32 },
    WrappedMapWorkLimit,
    InvalidTransferContent(&'static str),
    Io(std::io::Error),
}

impl std::fmt::Display for MapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MapError::Ini(e) => write!(f, "Map INI error: {}", e),
            MapError::MissingSection { name } => write!(f, "Missing [{}] section in map", name),
            MapError::MissingIsoMapPack => write!(f, "No [IsoMapPack5] data in map"),
            MapError::Base64(e) => write!(f, "Base64 decode error: {}", e),
            MapError::Lzo(e) => write!(f, "LZO decompress error: {}", e),
            MapError::Asset(e) => write!(f, "Asset error: {}", e),
            MapError::InvalidDimensions { width, height } => {
                write!(
                    f,
                    "Map dimensions {width}x{height} exceed the fixed cell grid"
                )
            }
            MapError::CellDataTruncated { expected, actual } => {
                write!(
                    f,
                    "Cell data truncated: need {} bytes, got {}",
                    expected, actual
                )
            }
            MapError::CellDataTooLarge { actual, maximum } => {
                write!(f, "Map cell data has {actual} bytes, maximum is {maximum}")
            }
            MapError::TilesetRegistryTooLarge { attempted, maximum } => write!(
                f,
                "Theater tileset registry requires {attempted} slots, but Rust can represent at most {maximum} usable tile IDs"
            ),
            MapError::TilesetOrdinalOverflow { ordinal, maximum } => write!(
                f,
                "Theater tileset ordinal {ordinal} exceeds the supported maximum {maximum}"
            ),
            MapError::WrappedMapWorkLimit => {
                write!(f, "MIX map selection exceeds its parsing budget")
            }
            MapError::InvalidTransferContent(reason) => {
                write!(f, "Invalid transferred map: {reason}")
            }
            MapError::Io(e) => write!(f, "IO error: {}", e),
        }
    }
}

impl std::error::Error for MapError {}

impl From<RulesError> for MapError {
    fn from(e: RulesError) -> Self {
        MapError::Ini(e)
    }
}
impl From<LzoError> for MapError {
    fn from(e: LzoError) -> Self {
        MapError::Lzo(e)
    }
}
impl From<AssetError> for MapError {
    fn from(e: AssetError) -> Self {
        MapError::Asset(e)
    }
}
impl From<std::io::Error> for MapError {
    fn from(e: std::io::Error) -> Self {
        MapError::Io(e)
    }
}

/// Map header extracted from the [Map] INI section.
#[derive(Debug, Clone)]
pub struct MapHeader {
    /// Theater name: "TEMPERATE", "SNOW", "URBAN", etc.
    pub theater: String,
    /// Raw `[Map] Fill` value. Active YR defaults this to `Clear`; terrain
    /// initialization interprets the verified `Water` spelling.
    pub fill: String,
    /// Signed `[Map] Level` value. Map allocation consumes its low byte before
    /// explicit IsoMapPack records replace individual cell levels.
    pub level: i32,
    /// Full map width (from Size= 3rd value).
    pub width: u32,
    /// Full map height (from Size= 4th value).
    pub height: u32,
    /// Playable area left (from LocalSize= 1st value).
    pub local_left: u32,
    /// Playable area top (from LocalSize= 2nd value).
    pub local_top: u32,
    /// Playable area width (from LocalSize= 3rd value).
    pub local_width: u32,
    /// Playable area height (from LocalSize= 4th value).
    pub local_height: u32,
}

impl MapHeader {
    pub fn cell_grid(&self) -> crate::map::cell_index::CellGrid {
        crate::map::cell_index::CellGrid::for_map_size(self.width as i32, self.height as i32)
    }

    /// Bounded cell-grid capacity shared by admission and materialization.
    /// Keep signed-bit-pattern and oversized INI values out of allocation loops.
    pub(crate) fn fits_cell_grid(&self) -> bool {
        self.width != 0
            && self.height != 0
            && self
                .width
                .checked_add(self.height)
                .is_some_and(|span| span <= ISO_MAP_ROW_WIDTH as u32)
    }
}

/// A pre-placed smudge entry from the map's `[Smudge]` section.
///
/// Parsed format: `Key=TYPENAME,X,Y,IsBaked`.
/// Entries with `IsBaked != 0` are SKIPPED at parse time (they represent
/// smudges already baked into the underlying tile graphic).
#[derive(Debug, Clone)]
pub struct MapSmudgeEntry {
    pub type_name: String,
    pub rx: u16,
    pub ry: u16,
}

/// A single isometric terrain cell from IsoMapPack5.
///
/// Layout from gamemd.exe ReadIsoMapPack5 (0x0056BAC0): 11 bytes total.
/// `tile_index` is the signed raw value from the pack. Map materialization
/// translates it through the active theater's `LastTilesInSet` table before
/// treating it as an actual cumulative tileset index. Consequently, raw `-1`
/// is not intrinsically the runtime no-tile sentinel on a legacy/custom
/// theater with a reached compatibility record.
#[derive(Debug, Clone)]
pub struct MapCell {
    /// Canonical isometric X coordinate after the 512-wide native lookup.
    pub rx: u16,
    /// Canonical isometric Y coordinate after the 512-wide native lookup.
    pub ry: u16,
    /// Signed raw Pack5 tile value (i32, NOT u16). After the map-load
    /// compatibility seam, this field holds the translated actual tile index.
    pub tile_index: i32,
    /// Sub-tile index within a multi-cell TMP template (0 for single-cell tiles).
    pub sub_tile: u8,
    /// Elevation level (0 = ground, higher = elevated). Each level ~15px visual shift.
    pub z: u8,
    /// Raw CellClass+0x119 value, read without a boolean conversion or clamp
    /// by ReadIsoMapPack5 (gamemd.exe 0x0056BB93..0x0056BBA9).
    pub legacy_ice_byte: u8,
}

/// One native fixed-table lookup performed while decoding IsoMapPack5.
///
/// Payload-bearing `MapCell`s retain canonical coordinates; this separate,
/// load-only trace preserves the raw request needed when the lookup resolves
/// to MapClass's shared dummy instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsoMapPackLookup {
    pub(crate) raw_x: i16,
    pub(crate) raw_y: i16,
    pub(crate) canonical: Option<(u16, u16)>,
}

#[derive(Debug)]
struct ParsedIsoMapPack {
    cells: Vec<MapCell>,
    lookups: Vec<IsoMapPackLookup>,
}

/// The only capability accepted by the authored pack finalizer. Production
/// code can obtain it only by moving the one slot out of `MapFile`.
#[derive(Debug)]
pub(crate) struct AuthoredOverlayPackReceipt {
    identity: OverlayIdentityPack,
    data: OverlayDataPack,
}

impl AuthoredOverlayPackReceipt {
    pub(crate) fn into_parts(self) -> (OverlayIdentityPack, OverlayDataPack) {
        (self.identity, self.data)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_parts_for_test(
        identity: OverlayIdentityPack,
        data: OverlayDataPack,
    ) -> Self {
        Self { identity, data }
    }
}

/// Non-Clone single owner for the two independently gated raw pack bodies.
/// The public(crate) empty constructor exists only so synthetic `MapFile`
/// literals can represent a map with no bodies; it cannot mint or duplicate a
/// parsed receipt.
#[derive(Debug)]
pub struct AuthoredOverlayPackSlot {
    receipt: Option<AuthoredOverlayPackReceipt>,
}

impl AuthoredOverlayPackSlot {
    pub fn empty() -> Self {
        Self {
            receipt: Some(AuthoredOverlayPackReceipt {
                identity: OverlayIdentityPack::default(),
                data: OverlayDataPack::default(),
            }),
        }
    }

    fn from_parts(identity: OverlayIdentityPack, data: OverlayDataPack) -> Self {
        Self {
            receipt: Some(AuthoredOverlayPackReceipt { identity, data }),
        }
    }

    fn receipt(&self) -> Result<&AuthoredOverlayPackReceipt, OverlayPacksAlreadyConsumed> {
        self.receipt.as_ref().ok_or(OverlayPacksAlreadyConsumed)
    }

    fn receipt_mut(
        &mut self,
    ) -> Result<&mut AuthoredOverlayPackReceipt, OverlayPacksAlreadyConsumed> {
        self.receipt.as_mut().ok_or(OverlayPacksAlreadyConsumed)
    }

    fn take(&mut self) -> Result<AuthoredOverlayPackReceipt, OverlayPacksAlreadyConsumed> {
        self.receipt.take().ok_or(OverlayPacksAlreadyConsumed)
    }
}

/// A parsed RA2 map file.
#[derive(Debug)]
pub struct MapFile {
    pub header: MapHeader,
    /// Parsed `[Basic]` metadata such as title and briefing hooks.
    pub basic: BasicSection,
    /// Parsed campaign score text and difficulty par times from `[Ranking]`.
    pub ranking: crate::map::ranking::RankingSection,
    /// Parsed preview metadata from `[Preview]` / `[PreviewPack]`.
    pub preview: PreviewSection,
    pub cells: Vec<MapCell>,
    /// Ordered native lookup evidence for production IsoMapPack materialization.
    /// Synthetic and RMG maps leave this empty and use their explicit cells.
    pub iso_map_pack_lookups: Vec<IsoMapPackLookup>,
    /// Entity placements from [Units], [Infantry], [Structures], [Aircraft] sections.
    pub entities: Vec<MapEntity>,
    /// Overlay objects from [OverlayPack] + [OverlayDataPack] (ore, walls, fences, etc.).
    pub overlays: Vec<OverlayEntry>,
    /// Single raw `[OverlayPack]` / `[OverlayDataPack]` authority. Deliberately
    /// non-Clone and moved exactly once into the authored finalizer.
    pub authored_overlay_packs: AuthoredOverlayPackSlot,
    /// Pre-placed smudges from the map's `[Smudge]` section.
    /// `IsBaked != 0` entries are filtered at parse time.
    pub smudges: Vec<MapSmudgeEntry>,
    /// Terrain objects from [Terrain] section (trees, cacti, rocks).
    pub terrain_objects: Vec<TerrainObject>,
    /// Waypoint index -> cell coordinate mapping from [Waypoints].
    pub waypoints: HashMap<u32, Waypoint>,
    /// Exact key -> tag record from [Tags]. `[CellTags]` has one reader:
    /// the trigger runtime's native `Read_Map_Section` port.
    pub tags: TagMap,
    /// Exact key -> trigger header from [Triggers].
    pub triggers: TriggerMap,
    /// Exact key -> event record from [Events].
    pub events: EventMap,
    /// Exact key -> action record from [Actions].
    pub actions: ActionMap,
    /// Local variable definitions from [VariableNames].
    pub local_variables: LocalVariableMap,
    /// Parsed `[SpecialFlags]` section (TiberiumGrows, TiberiumSpreads overrides).
    pub special_flags: SpecialFlagsSection,
    /// Full parsed INI for accessing additional sections (e.g., [Houses]).
    pub ini: IniFile,
}

impl MapFile {
    /// ReadMap4AD0C5..4AD10A follows ReadWaypoints68BDC0 with a HomeCell
    /// fallback before the four view bookmarks and object-section consumers.
    /// Run at authored materialization, after early start-slot admission;
    /// metadata parsing and live random-map generation do not run this pass.
    pub(crate) fn initialize_authored_home_waypoint(&mut self) {
        let home = self.basic.home_cell.unwrap_or(699);
        let Some(index) = waypoints::waypoint_slot(home) else {
            // Native SetWaypoint68BF50 would write outside the Scenario.
            // Keep malformed indexes outside the portable waypoint contract.
            return;
        };
        if waypoints::waypoint_is_defined(home, |index| {
            self.waypoints
                .get(&index)
                .map(|waypoint| (waypoint.rx as i16, waypoint.ry as i16))
        }) {
            return;
        }
        // ADD/CDQ/SUB/SAR: wrapping i32 sum, divide toward zero, low word.
        let center = (self.header.width.wrapping_add(self.header.height) as i32 / 2) as u16;
        self.waypoints.insert(
            index,
            Waypoint {
                index,
                rx: center,
                ry: center,
            },
        );
    }

    /// Parse a map from raw INI bytes.
    pub fn from_bytes(data: &[u8]) -> Result<Self, MapError> {
        Self::from_ini(IniFile::from_bytes(data)?)
    }

    /// VERA: this map read again with a mod's map additions
    /// (`app::mod_additions`). Each addition in turn sets its keys over the
    /// map's and the earlier additions', and adds the sections and keys they
    /// lack, as a launcher merges such a file into the map it hands the game.
    /// gamemd has no such step.
    pub fn with_additions(self, additions: &[IniFile]) -> Result<Self, MapError> {
        let mut ini = self.ini;
        for addition in additions {
            ini.merge_source_sections(addition, true);
        }
        Self::from_ini(ini)
    }

    /// Decode already-resolved INI through the same bounded map parser as
    /// physical-source loading, without serializing it back into a second file.
    pub fn from_ini(mut ini: IniFile) -> Result<Self, MapError> {
        // Read_Scenario_INI6867BE calls ReadCCFile4741F0(checkDigest=1)
        // before any scenario readers; both matched and stale digests admit
        // the file. Metadata readers use the unchecked physical INI instead.
        ini.remove_digest_for_checked_load();
        let header: MapHeader = parse_header(&ini)?;
        if !header.fits_cell_grid() {
            return Err(MapError::InvalidDimensions {
                width: header.width,
                height: header.height,
            });
        }
        let basic: BasicSection = basic::parse_basic_section(&ini);
        let ranking: crate::map::ranking::RankingSection =
            crate::map::ranking::parse_ranking_section(&ini);
        let special_flags: SpecialFlagsSection = basic::parse_special_flags_section(&ini);
        let mut preview: PreviewSection = preview::parse_preview_section(&ini);
        match preview::decode_preview_image_from_ini(&ini) {
            Ok(Some(decoded)) => preview.decoded = Some(decoded),
            Ok(None) => {
                log::warn!(
                    "Map preview unavailable; continuing without preview because [Preview] size or [PreviewPack] data is missing"
                );
            }
            Err(err) => {
                log::warn!("Map preview decode failed; continuing without preview: {err}");
            }
        }
        let iso_map_pack = parse_iso_map_pack(&ini, header.cell_grid())?;
        let entities: Vec<MapEntity> =
            entities::parse_map_entities(&ini, basic.new_ini_format.unwrap_or(0));
        let overlay::ParsedOverlayPacks {
            identity: overlay_identity,
            entries: overlays,
            data: overlay_data,
        } = overlay::parse_overlay_packs(&ini, header.cell_grid());
        let terrain_objects: Vec<TerrainObject> =
            overlay::parse_terrain_objects(&ini, basic.new_ini_format.unwrap_or(0));
        let smudges: Vec<MapSmudgeEntry> = parse_map_smudges(&ini);
        let waypoints: HashMap<u32, Waypoint> = waypoints::parse_waypoints(&ini);
        let tags: TagMap = tags::parse_tags(&ini);
        let triggers: TriggerMap = triggers::parse_triggers(&ini);
        let events: EventMap = events::parse_events(&ini);
        let actions: ActionMap = actions::parse_actions(&ini);
        let local_variables: LocalVariableMap = variable_names::parse_local_variables(&ini);
        Ok(MapFile {
            header,
            basic,
            ranking,
            preview,
            cells: iso_map_pack.cells,
            iso_map_pack_lookups: iso_map_pack.lookups,
            entities,
            overlays,
            authored_overlay_packs: AuthoredOverlayPackSlot::from_parts(
                overlay_identity,
                overlay_data,
            ),
            smudges,
            terrain_objects,
            waypoints,
            tags,
            triggers,
            events,
            actions,
            local_variables,
            special_flags,
            ini,
        })
    }

    pub fn overlay_data_pack(&self) -> Result<&OverlayDataPack, OverlayPacksAlreadyConsumed> {
        self.authored_overlay_packs
            .receipt()
            .map(|packs| &packs.data)
    }

    pub(crate) fn replace_unconsumed_overlay_data(
        &mut self,
        data: OverlayDataPack,
    ) -> Result<(), OverlayPacksAlreadyConsumed> {
        self.authored_overlay_packs.receipt_mut()?.data = data;
        Ok(())
    }

    pub(crate) fn take_authored_overlay_packs(
        &mut self,
    ) -> Result<AuthoredOverlayPackReceipt, OverlayPacksAlreadyConsumed> {
        self.authored_overlay_packs.take()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("authored OverlayPack/OverlayDataPack receipt was already consumed")]
pub struct OverlayPacksAlreadyConsumed;

/// Load a map file from disk, auto-detecting MIX-wrapped vs raw INI.
///
/// Retail map files (`.mmx`, `.yro`, sometimes `.map`) are MIX archives
/// containing two entries: the actual map INI and a tiny `[MultiMaps]`
/// description stub. Editor-saved maps (`.map`, `.mpr`, `.yrm`) are raw INI
/// text. We dispatch on the first two header bytes — `00 00` is the
/// new-format MIX marker; anything else is treated as INI text.
#[cfg(any(test, feature = "test-support"))]
pub fn load_from_path(path: &Path) -> Result<MapFile, MapError> {
    load_from_bytes(crate::util::file_system::read(path)?)
}

/// Parse one consumed file buffer, auto-detecting MIX-wrapped vs raw INI.
///
/// Callers recording source identity can hash this same buffer before passing
/// ownership here. Wrapped maps retain the existing inner-entry selection.
pub fn load_from_bytes(bytes: Vec<u8>) -> Result<MapFile, MapError> {
    MapFile::from_ini(ini_from_file_bytes(bytes.into())?)
}

/// Select and parse the map INI without decoding terrain or preview packs.
/// Menu metadata and full loading share this raw/wrapped-file decision.
pub(crate) fn ini_from_file_bytes(bytes: Cow<'_, [u8]>) -> Result<IniFile, MapError> {
    if is_mix_header(&bytes) {
        let archive = MixArchive::from_bytes(bytes.into_owned())?;
        pick_map_ini(&archive, false)
    } else {
        Ok(IniFile::from_bytes(&bytes)?)
    }
}

/// Network-only admission for physical map/seed bytes. Identity remains the
/// complete original file; this never rewrites or mounts transferred assets.
/// Plaintext is a format boundary, not a claim that arbitrary text is benign.
pub(crate) fn ini_from_transfer_bytes(
    bytes: Vec<u8>,
    allow_mix: bool,
) -> Result<IniFile, MapError> {
    if is_mix_header(&bytes) {
        if !allow_mix {
            return Err(MapError::InvalidTransferContent(
                "seed must be plaintext INI",
            ));
        }
        let archive = MixArchive::from_bytes(bytes)?;
        if archive.entry_count() > MIX_MAP_MAX_CANDIDATES {
            return Err(MapError::WrappedMapWorkLimit);
        }
        archive.validate_complete_layout(|byte| byte == 0 || is_legacy_text_byte(byte))?;
        pick_map_ini(&archive, true)
    } else {
        validate_transfer_text(&bytes)?;
        Ok(IniFile::from_bytes(&bytes)?)
    }
}

fn is_legacy_text_byte(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\r' | b'\n' | 0x20..=0x7e | 0x80..=0xff)
}

fn validate_transfer_text(bytes: &[u8]) -> Result<(), MapError> {
    if bytes.iter().all(|&byte| is_legacy_text_byte(byte)) {
        Ok(())
    } else {
        Err(MapError::InvalidTransferContent(
            "INI contains binary control bytes",
        ))
    }
}

fn validate_map_description(ini: &IniFile) -> Result<(), MapError> {
    let Some(list) = ini
        .section("MultiMaps")
        .filter(|section| section.name == "MultiMaps")
    else {
        return Err(MapError::InvalidTransferContent(
            "MIX member is not a map description",
        ));
    };
    let names: std::collections::HashSet<_> = list
        .keys()
        .filter_map(|key| list.read_name(key, 0x80))
        .collect();
    // Retail descriptions contain [MultiMaps] and the sections its values
    // name, e.g. [Hills] with Description/CD/player-count/mode metadata.
    if names.is_empty()
        || ini
            .section_names()
            .into_iter()
            .any(|name| name != "MultiMaps" && !names.contains(name))
    {
        return Err(MapError::InvalidTransferContent(
            "Unrelated MIX metadata section",
        ));
    }
    Ok(())
}

/// New-format MIX marker: first two bytes are `0x00 0x00`.
fn is_mix_header(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0 && bytes[1] == 0
}

/// Pick the inner MIX entry that contains the actual map INI.
///
/// Retail map MIXes always pack two entries: the real map (~100 KB+) and a
/// ~120-byte `[MultiMaps]` description stub. We try entries in descending
/// size order and return the first one whose bytes parse as INI containing
/// a `[Map]` section.
fn pick_map_ini(archive: &MixArchive, transferred: bool) -> Result<IniFile, MapError> {
    let mut entries: Vec<_> = archive.entries().to_vec();
    if entries.is_empty() {
        return Err(MapError::MissingIsoMapPack);
    }
    entries.sort_by_key(|a| std::cmp::Reverse(a.size));
    let mut parsed_bytes = 0usize;
    let mut selected = None;
    for (index, entry) in entries.iter().enumerate() {
        if index >= MIX_MAP_MAX_CANDIDATES {
            return Err(MapError::WrappedMapWorkLimit);
        }
        let Some(data) = archive.get_by_id(entry.id) else {
            continue;
        };
        parsed_bytes = parsed_bytes
            .checked_add(data.len())
            .filter(|&total| total <= MIX_MAP_MAX_PARSED_BYTES)
            .ok_or(MapError::WrappedMapWorkLimit)?;
        if transferred {
            validate_transfer_text(data)?;
        }
        match IniFile::from_bytes(data) {
            Ok(ini) => match ini.section("Map").map(|map| map.name == "Map") {
                Some(_) if !transferred => return Ok(ini),
                Some(exact_name) => {
                    if selected.is_some() || !exact_name {
                        return Err(MapError::InvalidTransferContent("Ambiguous MIX map member"));
                    }
                    selected = Some(ini);
                }
                None if transferred => validate_map_description(&ini)?,
                None => {}
            },
            Err(error) if transferred => return Err(error.into()),
            Err(_) => {}
        }
    }
    selected.ok_or(MapError::MissingIsoMapPack)
}

/// Extract the [Map] header fields.
pub fn parse_header(ini: &IniFile) -> Result<MapHeader, MapError> {
    let map_section = ini
        .section("Map")
        .ok_or(MapError::MissingSection { name: "Map".into() })?;

    // `Read_Map_Section_And_IsoMapPacks @ 0x004ACE70`: the theater read
    // ([`crate::rules::object_image::read_map_theater`]), `Fill` as a
    // 0x20-byte ReadString, ReadInt `Level`, and ReadRect for both rectangles.
    let theater = crate::rules::object_image::read_map_theater(ini);
    let fill = map_section.read_string("Fill", "Clear", 0x20);
    let level = map_section.read_int("Level", 0);

    // Full-map resizing stores Size width/height but normalizes its origin before LocalSize is read.
    let size_parts = map_section.read_rect("Size", DEFAULT_SIZE_RECT);
    let normalized_size = [0, 0, size_parts[2], size_parts[3]];
    let local_parts = map_section.read_rect("LocalSize", normalized_size);

    Ok(MapHeader {
        theater,
        fill,
        level,
        width: size_parts[2] as u32,
        height: size_parts[3] as u32,
        local_left: local_parts[0] as u32,
        local_top: local_parts[1] as u32,
        local_width: local_parts[2] as u32,
        local_height: local_parts[3] as u32,
    })
}

/// Read the [IsoMapPack5] entries in file order and decompress the LZO
/// blocks requested by the cell reader, within this map's grid budget.
fn parse_iso_map_pack(
    ini: &IniFile,
    grid: crate::map::cell_index::CellGrid,
) -> Result<ParsedIsoMapPack, MapError> {
    let section = ini
        .section("IsoMapPack5")
        .ok_or(MapError::MissingIsoMapPack)?;

    let b64_data = section.read_packed_text();

    if b64_data.is_empty() {
        return Err(MapError::MissingIsoMapPack);
    }

    let blocks = super::packed::decoded_blocks(
        &b64_data,
        iso_map_max_bytes(grid),
        super::packed::EmptyFrame::End,
        lzo::lzo1x_decompress,
        |size, remaining| {
            if size > remaining {
                Err(LzoError::OutputOverflow)
            } else {
                Ok(())
            }
        },
    );
    let parsed = parse_iso_map_blocks(blocks, grid)?;

    // Diagnostic: tile_index distribution. Lets a reader of the load logs see
    // how high a map's IsoMapPack5 reaches vs. what the theater INI defines.
    let mut min_idx: i32 = i32::MAX;
    let mut max_idx: i32 = i32::MIN;
    let mut raw_negative: usize = 0;
    let mut no_tile_sentinel: usize = 0;
    #[cfg(debug_assertions)]
    let mut distinct: std::collections::HashSet<i32> = std::collections::HashSet::new();
    for c in &parsed.cells {
        if c.tile_index < 0 {
            raw_negative += 1;
        }
        if c.tile_index == i32::from(u16::MAX) {
            no_tile_sentinel += 1;
        }
        min_idx = min_idx.min(c.tile_index);
        max_idx = max_idx.max(c.tile_index);
        #[cfg(debug_assertions)]
        distinct.insert(c.tile_index);
    }
    #[cfg(debug_assertions)]
    let distinct_count = distinct.len();
    #[cfg(not(debug_assertions))]
    let distinct_count = 0;
    log::info!(
        "IsoMapPack5: {} cells, {} raw-negative, {} positive-0xFFFF no-tile, tile_index min={}, max={}, distinct={} (release distinct scan disabled)",
        parsed.cells.len(),
        raw_negative,
        no_tile_sentinel,
        if min_idx == i32::MAX { -1 } else { min_idx },
        if max_idx == i32::MIN { -1 } else { max_idx },
        distinct_count
    );

    Ok(parsed)
}

/// ReadIsoMapPack5 (0x56BAC0) asks for four coordinate bytes, then seven
/// payload bytes per cell. It stops on an empty coordinate before asking
/// the LZO straw for another block. A record can span two blocks.
fn parse_iso_map_blocks<B: AsRef<[u8]>>(
    blocks: impl IntoIterator<Item = Result<B, LzoError>>,
    grid: crate::map::cell_index::CellGrid,
) -> Result<ParsedIsoMapPack, MapError> {
    let mut cells = Vec::new();
    let mut lookups = Vec::new();
    let mut pending = Vec::new();
    for block in blocks {
        pending.extend_from_slice(block?.as_ref());
        let mut remaining = pending.as_slice();
        while remaining.len() >= CELL_HEADER_SIZE {
            let x = i16::from_le_bytes([remaining[0], remaining[1]]);
            let y = i16::from_le_bytes([remaining[2], remaining[3]]);
            if x == 0 && y == 0 {
                return Ok(ParsedIsoMapPack { cells, lookups });
            }
            let Some((d, tail)) = remaining.split_at_checked(CELL_RECORD_SIZE) else {
                break;
            };
            remaining = tail;
            let tile_index: i32 = i32::from_le_bytes([d[4], d[5], d[6], d[7]]);
            let sub_tile: u8 = d[8];
            let z: u8 = d[9];
            let legacy_ice_byte: u8 = d[10];

            // ReadIsoMapPack5 0x0056BB15..0x0056BB27 sign-extends both words
            // before the fixed-table lookup. The shared owner also preserves our
            // map-owned extended-grid policy.
            let canonical = grid.canonical_coord(i32::from(x), i32::from(y));
            lookups.push(IsoMapPackLookup {
                raw_x: x,
                raw_y: y,
                canonical,
            });
            let Some((rx, ry)) = canonical else {
                continue;
            };

            cells.push(MapCell {
                rx,
                ry,
                tile_index,
                sub_tile,
                z,
                legacy_ice_byte,
            });
        }
        let consumed = pending.len() - remaining.len();
        pending.drain(..consumed);
    }
    // After a record, 0x56BBAE..0x56BBB7 resets the next coordinate to
    // the end marker. A short all-zero read leaves both components zero.
    let reset_coordinate = !lookups.is_empty()
        && pending.len() < CELL_HEADER_SIZE
        && pending.iter().all(|&byte| byte == 0);
    if !pending.is_empty() && !reset_coordinate {
        let expected = if pending.len() < CELL_HEADER_SIZE {
            CELL_HEADER_SIZE
        } else {
            CELL_RECORD_SIZE
        };
        return Err(MapError::CellDataTruncated {
            expected,
            actual: pending.len(),
        });
    }
    Ok(ParsedIsoMapPack { cells, lookups })
}

/// Parse pre-placed smudges from the map's `[Smudge]` section.
///
/// Section uses numbered keys: `0=TYPENAME,X,Y,IsBaked`. Entries with
/// `IsBaked != 0` are skipped (they're baked into the terrain graphic and
/// shouldn't be re-instantiated as runtime smudges).
fn parse_map_smudges(ini: &IniFile) -> Vec<MapSmudgeEntry> {
    let Some(section) = ini.section("Smudge") else {
        return Vec::new();
    };
    // The `[Smudge]` reader (`0x006B4C80`): a 0x80-byte ReadString split by
    // `strtok(",")`, coordinates as `(short)atoi`. Native reads a missing Y
    // as `atoi(NULL)`; Rust drops the row.
    let mut out: Vec<MapSmudgeEntry> = Vec::new();
    for key in section.keys() {
        let Some(value) = section.read_name(key, 0x80) else {
            continue;
        };
        let parts: Vec<&str> = strtok(value, &[',']).collect();
        if parts.len() < 3 {
            continue;
        }
        let is_baked = parts.get(3).map_or(0, |value| crt_atoi(value));
        if is_baked != 0 {
            continue;
        }
        let rx = crt_atoi(parts[1]) as i16 as u16;
        let ry = crt_atoi(parts[2]) as i16 as u16;
        out.push(MapSmudgeEntry {
            type_name: parts[0].to_uppercase(),
            rx,
            ry,
        });
    }
    out
}

#[cfg(all(test, tests_map))]
mod smudge_parse_tests {
    use super::*;

    #[test]
    fn rejects_malformed_entries() {
        let ini = IniFile::from_bytes(
            b"[Smudge]\n\
              0=CR1,5,6\n\
              1=,5,6,0\n\
              2=CR1,X,6,0\n\
              3=CR1,5,6,0\n",
        )
        .unwrap();
        let smudges = parse_map_smudges(&ini);
        // Three-token entries default IsBaked to zero; malformed numerics use atoi's zero.
        // Entry 1: strtok skips the empty first field, so "5" is the type name.
        assert_eq!(smudges.len(), 4);
        assert_eq!(smudges[0].type_name, "CR1");
        assert_eq!((smudges[0].rx, smudges[0].ry), (5, 6));
        assert_eq!(smudges[1].type_name, "5");
        assert_eq!((smudges[1].rx, smudges[1].ry), (6, 0));
        assert_eq!((smudges[2].rx, smudges[2].ry), (0, 6));
        assert_eq!(smudges[3].type_name, "CR1");
    }

    #[test]
    fn gsi_04_11_smudge_parser_accepts_three_tokens_atoi_and_signed_short_narrowing() {
        let ini = IniFile::from_str(
            "[Smudge]\n\
             0=CR1,-1,5cells\n\
             1=CR2,40000,+7,0junk\n\
             2=BAKED,2,3,1tail\n",
        );
        let smudges = parse_map_smudges(&ini);
        assert_eq!(smudges.len(), 2);
        assert_eq!((smudges[0].rx, smudges[0].ry), (u16::MAX, 5));
        assert_eq!(smudges[1].rx, (40_000_i32 as i16) as u16);
        assert_eq!(smudges[1].ry, 7);
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::util::base64;

    fn parse_iso_map_pack_records(
        bytes: &[u8],
        grid: crate::map::cell_index::CellGrid,
    ) -> Result<ParsedIsoMapPack, MapError> {
        parse_iso_map_blocks([Ok(bytes)], grid)
    }

    const ONE_CELL_ISO_MAP_PACK: &str = "DwALABwBAAIA/////wAAABEAAA==";
    const TWO_PIXEL_PREVIEW_PACK: &str = "CgAGABcBAgMEBQYRAAA=";

    #[test]
    fn packed_terrain_ends_on_short_read_after_a_complete_cell() {
        let mut packed = lzo::compress_chunks(&iso_map_record(2, 3, 17, 1, 0), 8192);
        packed.extend_from_slice(&[8, 0, 11, 0, 1, 2]);
        let text = base64::base64_encode(&packed);
        let map = MapFile::from_ini(IniFile::from_str(&format!(
            "[Map]\nSize=0,0,8,8\n[IsoMapPack5]\n1={}\n",
            text.trim_end_matches('=')
        )))
        .expect("the next block ended before its compressed payload was available");
        assert_eq!(map.cells.len(), 1);
        assert_eq!(map.cells[0].tile_index, 17);
    }

    #[test]
    fn packed_terrain_short_zero_coordinate_uses_the_previous_cell_reset() {
        for count in [1, 3] {
            let mut cell = iso_map_record(2, 3, 17, 1, 0).to_vec();
            cell.extend_from_slice(&[0; 3][..count]);
            let mut packed = lzo::compress_chunks(&cell, 8192);
            packed.extend_from_slice(&[0; 4]); // LZO's empty frame ends this stream.
            packed.extend(lzo::compress_chunks(&iso_map_record(4, 5, 18, 0, 0), 8192));
            let text = base64::base64_encode(&packed);
            let map = MapFile::from_ini(IniFile::from_str(&format!(
                "[Map]\nSize=0,0,8,8\n[IsoMapPack5]\n1={text}\n"
            )))
            .expect("the next coordinate remains zero");
            assert_eq!(map.cells.len(), 1);
            assert_eq!(map.cells[0].tile_index, 17);
        }
    }

    #[test]
    fn packed_terrain_stops_at_a_cell_end_marker_across_blocks() {
        let mut records = iso_map_record(1, 2, 8, 0, 0).to_vec();
        records.extend_from_slice(&[0; 4]);
        let mut packed = lzo::compress_chunks(&records, 13);
        // A complete but unreadable LZO block follows the four-byte end marker.
        packed.extend_from_slice(&[1, 0, 11, 0, 0xff]);
        let text = base64::base64_encode(&packed);
        let map = MapFile::from_ini(IniFile::from_str(&format!(
            "[Map]\nSize=0,0,8,8\n[IsoMapPack5]\n1={text}\n"
        )))
        .expect("the map reader has already reached its end marker");
        assert_eq!(map.cells.len(), 1);
        assert_eq!(map.cells[0].tile_index, 8);
    }

    /// VERA: a mod's map additions set their keys over the map's, as a
    /// launcher merges such a file into the map, a later addition over an
    /// earlier one, and reach what is read from the INI.
    #[test]
    fn map_additions_set_their_keys_over_the_map_and_earlier_files() {
        let map = MapFile::from_ini(IniFile::from_str(&format!(
            "[Map]\nSize=0,0,500,500\n[IsoMapPack5]\n1={ONE_CELL_ISO_MAP_PACK}\n\
             [Basic]\nName=Own\nIgnoreGlobalAITriggers=no\n[TeamTypes]\n0=OWN\n[OWN]\nMax=1\n"
        )))
        .unwrap();
        let first = IniFile::from_str(
            "[Basic]\nIgnoreGlobalAITriggers=yes\n[TeamTypes]\nMODTEAM=MOD\n\
             [OWN]\nMax=5\nPriority=9\n[MOD]\nMax=2\n",
        );
        let second = IniFile::from_str("[OWN]\nMax=7\n");
        let merged = map.with_additions(&[first, second]).unwrap();
        assert_eq!(merged.basic.name.as_deref(), Some("Own"));
        assert_eq!(merged.basic.ignore_global_ai_triggers, Some(true));
        let teams: Vec<_> = merged
            .ini
            .section("TeamTypes")
            .unwrap()
            .raw_entries()
            .collect();
        assert_eq!(teams, [("0", "OWN"), ("MODTEAM", "MOD")]);
        let own = merged.ini.section("OWN").unwrap();
        assert_eq!(
            (own.get_for_test("Max"), own.get_for_test("Priority")),
            (Some("7"), Some("9"))
        );
        assert!(merged.ini.section("MOD").is_some());
    }

    #[test]
    fn large_map_parser_admits_literal_500_size_and_keeps_high_cell_identity() {
        let ini = IniFile::from_str(&format!(
            "[Map]\nSize=0,0,500,500\n[IsoMapPack5]\n1={ONE_CELL_ISO_MAP_PACK}\n"
        ));
        let map = MapFile::from_ini(ini).unwrap();
        assert_eq!((map.header.width, map.header.height), (500, 500));
        let starts =
            crate::sim::scenario_bootstrap::NativeStartBounds::from_map_header(&map.header)
                .unwrap();
        assert_eq!((starts.width, starts.height), (999, 999));
        let mut record = Vec::new();
        record.extend_from_slice(&700i16.to_le_bytes());
        record.extend_from_slice(&600u16.to_le_bytes());
        record.extend_from_slice(&0i32.to_le_bytes());
        record.extend_from_slice(&[0, 0, 0]);
        let parsed = parse_iso_map_pack_records(&record, map.header.cell_grid()).unwrap();
        assert_eq!((parsed.cells[0].rx, parsed.cells[0].ry), (700, 600));
        assert_eq!(parsed.lookups[0].canonical, Some((700, 600)));
        let mut bad = map.header.clone();
        bad.width = 1024;
        assert!(!bad.fits_cell_grid(), "the extension remains bounded");
    }

    fn aliasing_wrapper(aliases: u16, junk_size: usize) -> Vec<u8> {
        let map = full_map_with_preview("");
        assert!(junk_size > map.len());
        let mut bytes = vec![0; 4];
        bytes.extend_from_slice(&(aliases + 1).to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(junk_size + map.len()).unwrap().to_le_bytes());
        for id in 0..aliases {
            bytes.extend_from_slice(&i32::from(id).to_le_bytes());
            bytes.extend_from_slice(&0u32.to_le_bytes());
            bytes.extend_from_slice(&u32::try_from(junk_size).unwrap().to_le_bytes());
        }
        bytes.extend_from_slice(&i32::MAX.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(junk_size).unwrap().to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(map.len()).unwrap().to_le_bytes());
        bytes.resize(bytes.len() + junk_size, b' ');
        bytes.extend_from_slice(&map);
        bytes
    }

    #[test]
    fn wrapped_map_selection_bounds_candidate_attempts() {
        // One shared physical range can be named by many index entries. The
        // physical-file loader selects the inner INI before map decoding;
        // MapFile::from_bytes intentionally accepts raw INI only.
        let accepted = load_from_bytes(aliasing_wrapper(63, 256)).expect("64 candidates fit");
        assert_eq!(accepted.header.theater, "TEMPERATE");
        assert!(matches!(
            load_from_bytes(aliasing_wrapper(64, 256)),
            Err(MapError::WrappedMapWorkLimit)
        ));
    }

    #[test]
    fn wrapped_map_selection_charges_repeated_bytes_to_total_budget() {
        // The physical body is only ~1 MiB, so a per-file limit alone cannot
        // bound the repeated INI scans. The next candidate crosses 32 MiB.
        let accepted = load_from_bytes(aliasing_wrapper(31, 1024 * 1024))
            .expect("31 MiB plus the selected map fits");
        assert_eq!(accepted.header.theater, "TEMPERATE");
        assert!(matches!(
            load_from_bytes(aliasing_wrapper(32, 1024 * 1024)),
            Err(MapError::WrappedMapWorkLimit)
        ));
    }

    #[test]
    fn received_map_rejects_out_of_grid_size_and_cumulative_iso_expansion() {
        let root = crate::map::source::test_support::TestDirectory::new("bounded-map");
        let cache = root.path().join("NetworkMaps");
        let dimensions =
            format!("[Map]\nSize=0,0,513,512\n[IsoMapPack5]\n1={ONE_CELL_ISO_MAP_PACK}\n");
        let error = crate::map::source::test_support::install_received_map(
            &cache,
            dimensions.as_bytes().to_vec(),
            &crate::util::sha256::sha256_hex(dimensions.as_bytes()),
            dimensions.len(),
        )
        .err()
        .expect("out-of-grid size is rejected");
        assert!(matches!(
            error.downcast_ref::<MapError>(),
            Some(MapError::InvalidDimensions { .. })
        ));

        // Each 270-byte chunk uses a two-byte 0x01 literal and an M3
        // distance-one match to produce 65535 bytes. The 45th exceeds the grid.
        let chunk = "CgH//xMBASAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA3AAAEQAA";
        let packed = chunk.repeat(45);
        let mut bomb = "[Map]\nSize=0,0,2,1\n[IsoMapPack5]\n".to_owned();
        for (index, line) in packed.as_bytes().chunks(72).enumerate() {
            bomb.push_str(&format!("{index}={}\n", std::str::from_utf8(line).unwrap()));
        }
        let error = crate::map::source::test_support::install_received_map(
            &cache,
            bomb.as_bytes().to_vec(),
            &crate::util::sha256::sha256_hex(bomb.as_bytes()),
            bomb.len(),
        )
        .err()
        .expect("cumulative terrain expansion is rejected");
        assert!(matches!(
            error.downcast_ref::<MapError>(),
            Some(MapError::Lzo(LzoError::OutputOverflow))
        ));
        assert!(!cache.exists(), "rejected maps must not be published");
    }

    #[test]
    fn terrain_coordinates_follow_the_basic_format_boundary_and_missing_default() {
        // Terrain Read_Map_Section71CAE3..71CB44 uses signed format<4
        // for radix128; ReadBasic68A151 supplies0 when the key is absent.
        for (basic, expected) in [
            ("", (2, 2)),
            ("[Basic]\nNewINIFormat=3\n", (2, 2)),
            ("[Basic]\nNewINIFormat=4\n", (258, 0)),
        ] {
            let text = format!(
                "[Map]\nSize=0,0,128,128\n\
                 [Terrain]\n258=TREE01\n\
                 [IsoMapPack5]\n1={ONE_CELL_ISO_MAP_PACK}\n{basic}"
            );
            let map = MapFile::from_bytes(text.as_bytes()).unwrap();
            let tree = &map.terrain_objects[0];
            assert_eq!((tree.rx, tree.ry), expected, "{basic:?}");
            assert_eq!(tree.name, "TREE01");
        }
    }

    #[test]
    fn authored_home_waypoint_is_defined_before_scenario_consumers() {
        // Original ReadMap4AD0C5..4AD10A controls: missing699 on65x120,
        // retained14, and missing18 on113x108. These are map Size fields,
        // not LocalSize or the raster dimensions.
        for (width, height, basic, waypoints, slot, expected) in [
            (65, 120, "", "", 699, (92, 92)),
            (65, 120, "HomeCell=14\n", "14=110100\n", 14, (100, 110)),
            (113, 108, "HomeCell=18\n", "", 18, (110, 110)),
            (
                65,
                120,
                "HomeCell=14\nAltHomeCell=18\n",
                "14=0\n",
                14,
                (92, 92),
            ),
        ] {
            let text = format!(
                "[Map]\nSize=0,0,{width},{height}\nLocalSize=4,7,12,16\n\
                 [Basic]\n{basic}[Waypoints]\n{waypoints}\
                 [IsoMapPack5]\n1={ONE_CELL_ISO_MAP_PACK}\n"
            );
            let mut map = MapFile::from_bytes(text.as_bytes()).unwrap();
            if waypoints.is_empty() {
                assert!(
                    map.waypoints.is_empty(),
                    "metadata parsing keeps the authored slots"
                );
            }
            map.initialize_authored_home_waypoint();
            let home = map.waypoints.get(&slot).expect("materialized HomeCell");
            assert_eq!((home.rx, home.ry), expected);
            assert_eq!(home.index, slot);
            assert!(
                !map.waypoints.contains_key(&18) || slot == 18,
                "fallback must not fill an undefined alternate waypoint"
            );
        }
    }

    fn full_map_with_preview(preview_sections: &str) -> Vec<u8> {
        format!(
            "[Map]\n\
             Theater=TEMPERATE\n\
             Size=0,0,2,1\n\
             LocalSize=0,0,2,1\n\
             [IsoMapPack5]\n\
             1={ONE_CELL_ISO_MAP_PACK}\n\
             {preview_sections}"
        )
        .into_bytes()
    }

    fn iso_map_record(
        x: i16,
        y: u16,
        tile_index: i32,
        sub_tile: u8,
        z: u8,
    ) -> [u8; CELL_RECORD_SIZE] {
        let mut record = [0u8; CELL_RECORD_SIZE];
        record[0..2].copy_from_slice(&x.to_le_bytes());
        record[2..4].copy_from_slice(&y.to_le_bytes());
        record[4..8].copy_from_slice(&tile_index.to_le_bytes());
        record[8] = sub_tile;
        record[9] = z;
        record
    }

    #[test]
    fn authored_overlay_pack_receipt_can_be_taken_only_once() {
        let mut map = MapFile::from_bytes(&full_map_with_preview("")).expect("minimal parsed map");
        let first = map
            .take_authored_overlay_packs()
            .expect("first authored receipt");
        let (identity, data) = first.into_parts();
        assert!(!identity.has_positive_length());
        assert!(!data.has_positive_length());
        assert!(matches!(
            map.take_authored_overlay_packs(),
            Err(OverlayPacksAlreadyConsumed)
        ));
        assert!(matches!(
            map.overlay_data_pack(),
            Err(OverlayPacksAlreadyConsumed)
        ));
    }

    #[test]
    fn gsi_04_02_map_fill_defaults_to_clear_and_preserves_present_value() {
        let default_ini = IniFile::from_str("[Map]\nSize=0,0,3,2\n");
        let default_header = parse_header(&default_ini).expect("default Fill parses");
        assert_eq!(default_header.fill, "Clear");

        let water_ini = IniFile::from_str("[Map]\nSize=0,0,3,2\nFill=  wAtEr \t\n");
        let water_header = parse_header(&water_ini).expect("present Fill parses");
        assert_eq!(water_header.fill, "wAtEr");
    }

    #[test]
    fn gsi_04_03a_map_level_defaults_and_preserves_signed_values() {
        let default_ini = IniFile::from_str("[Map]\nSize=0,0,3,2\n");
        let default_header = parse_header(&default_ini).expect("default Level parses");
        assert_eq!(default_header.level, 0);

        let present_ini = IniFile::from_str("[Map]\nSize=0,0,3,2\nLevel=260\n");
        let present_header = parse_header(&present_ini).expect("present Level parses");
        assert_eq!(present_header.level, 260);

        let negative_ini = IniFile::from_str("[Map]\nSize=0,0,3,2\nLevel=-2\n");
        let negative_header = parse_header(&negative_ini).expect("negative Level parses");
        assert_eq!(negative_header.level, -2);
    }

    #[test]
    fn gsi_04_01_loaded_empty_rect_values_are_omitted_and_become_missing_zeros() {
        let ini = IniFile::from_str("[Map]\nTheater=TEMPERATE\nSize=\nLocalSize= \t \n");
        let map_section = ini.section("Map").expect("Map section");

        assert!(map_section.get_for_test("Size").is_none());
        assert!(map_section.get_for_test("LocalSize").is_none());

        let header = parse_header(&ini).expect("omitted empty rectangles should remain loadable");
        assert_eq!(header.width, 0);
        assert_eq!(header.height, 0);
        assert_eq!(header.local_left, 0);
        assert_eq!(header.local_top, 0);
        assert_eq!(header.local_width, 0);
        assert_eq!(header.local_height, 0);
    }

    #[test]
    fn gsi_04_01_short_size_and_local_size_partially_overlay_defaults() {
        let ini = IniFile::from_str("[Map]\nSize=2,3,40\nLocalSize=5,6\n");

        let header = parse_header(&ini).expect("short rectangles retain unassigned defaults");

        assert_eq!(header.width, 40);
        assert_eq!(header.height, 50);
        assert_eq!(header.local_left, 5);
        assert_eq!(header.local_top, 6);
        assert_eq!(header.local_width, 40);
        assert_eq!(header.local_height, 50);
    }

    #[test]
    fn gsi_04_01_invalid_field_stops_after_prior_assignments() {
        let spaced = IniFile::from_str("[Map]\nSize=2 ,3,40,41\n");
        assert_eq!(
            spaced
                .section_or_empty("Map")
                .read_rect("Size", DEFAULT_SIZE_RECT),
            [2, 1, 50, 50]
        );

        let ini = IniFile::from_str("[Map]\nSize=2,invalid,40,41\nLocalSize=5,invalid,30,31\n");
        let header = parse_header(&ini).expect("valid prefixes should remain assigned");

        assert_eq!(header.width, 50);
        assert_eq!(header.height, 50);
        assert_eq!(header.local_left, 5);
        assert_eq!(header.local_top, 0);
        assert_eq!(header.local_width, 50);
        assert_eq!(header.local_height, 50);
    }

    #[test]
    fn gsi_04_01_signed_rect_fields_round_trip_through_u32_storage() {
        let ini = IniFile::from_str("[Map]\nSize=-1,-2,-40,-41\nLocalSize=-5,-6,-30,-31\n");

        let header = parse_header(&ini).expect("signed rectangle fields should parse");

        assert_eq!(header.width as i32, -40);
        assert_eq!(header.height as i32, -41);
        assert_eq!(header.local_left as i32, -5);
        assert_eq!(header.local_top as i32, -6);
        assert_eq!(header.local_width as i32, -30);
        assert_eq!(header.local_height as i32, -31);
    }

    #[test]
    fn gsi_04_01_rects_ignore_fields_after_the_first_four() {
        let ini = IniFile::from_str("[Map]\nSize=2,3,40,41,invalid\nLocalSize=5,6,30,31,invalid\n");

        let header = parse_header(&ini).expect("trailing fields do not invalidate a rectangle");

        assert_eq!(header.width, 40);
        assert_eq!(header.height, 41);
        assert_eq!(header.local_left, 5);
        assert_eq!(header.local_top, 6);
        assert_eq!(header.local_width, 30);
        assert_eq!(header.local_height, 31);
    }

    #[test]
    fn gsi_02_09_zero_header_terminates_before_later_records() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&iso_map_record(1, 0, 7, 2, 3));
        bytes.extend_from_slice(&[0; CELL_HEADER_SIZE]);
        bytes.extend_from_slice(&iso_map_record(2, 0, 8, 4, 5));

        let parsed = parse_iso_map_pack_records(&bytes, crate::map::cell_index::CellGrid::Retail)
            .expect("sentinel terminates decoding");
        let cells = parsed.cells;

        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].rx, 1);
        assert_eq!(cells[0].tile_index, 7);
    }

    #[test]
    fn gsi_02_09_incomplete_header_is_an_error() {
        for actual in 1..CELL_HEADER_SIZE {
            let mut bytes = iso_map_record(1, 0, 1, 0, 0).to_vec();
            bytes.extend(std::iter::repeat_n(1, actual));
            assert!(matches!(
                parse_iso_map_pack_records(&bytes, crate::map::cell_index::CellGrid::Retail),
                Err(MapError::CellDataTruncated {
                    expected: CELL_HEADER_SIZE,
                    actual: got,
                }) if got == actual
            ));
        }
    }

    #[test]
    fn gsi_02_09_incomplete_non_sentinel_payload_is_an_error() {
        let mut bytes = vec![0; CELL_RECORD_SIZE - 1];
        bytes[0] = 1;

        assert!(matches!(
            parse_iso_map_pack_records(&bytes, crate::map::cell_index::CellGrid::Retail),
            Err(MapError::CellDataTruncated {
                expected: CELL_RECORD_SIZE,
                actual,
            }) if actual == CELL_RECORD_SIZE - 1
        ));
    }

    #[test]
    fn gsi_02_09_tile_index_preserves_raw_i32_values() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&iso_map_record(1, 0, 0x0000_FFFF, 0, 0));
        bytes.extend_from_slice(&iso_map_record(2, 0, -1, 0, 0));

        let parsed = parse_iso_map_pack_records(&bytes, crate::map::cell_index::CellGrid::Retail)
            .expect("records are valid");
        let cells = parsed.cells;

        assert_eq!(cells[0].tile_index, 65_535);
        assert_eq!(cells[1].tile_index, -1);
    }

    #[test]
    fn gsi_04_01_isomap_parser_retains_ordered_raw_lookup_trace() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&iso_map_record(-1, 0, 101, 1, 2));
        bytes.extend_from_slice(&iso_map_record(-1, 1, 102, 3, 4));
        bytes.extend_from_slice(&iso_map_record(511, 511, 103, 5, 6));
        bytes.extend_from_slice(&[0; CELL_HEADER_SIZE]);

        let parsed = parse_iso_map_pack_records(&bytes, crate::map::cell_index::CellGrid::Retail)
            .expect("complete records parse");

        assert_eq!(
            parsed.lookups,
            vec![
                IsoMapPackLookup {
                    raw_x: -1,
                    raw_y: 0,
                    canonical: None,
                },
                IsoMapPackLookup {
                    raw_x: -1,
                    raw_y: 1,
                    canonical: Some((511, 0)),
                },
                IsoMapPackLookup {
                    raw_x: 511,
                    raw_y: 511,
                    canonical: Some((511, 511)),
                },
            ]
        );
        assert_eq!(parsed.cells.len(), 2);
        assert_eq!((parsed.cells[0].rx, parsed.cells[0].ry), (511, 0));
        assert_eq!((parsed.cells[1].rx, parsed.cells[1].ry), (511, 511));
        assert_eq!(
            parsed
                .cells
                .iter()
                .map(|cell| cell.tile_index)
                .collect::<Vec<_>>(),
            vec![102, 103]
        );
    }

    #[test]
    fn packed_map_lookup_sign_extends_both_coordinate_words() {
        // ReadIsoMapPack5 56BB15/56BB18 uses MOVSX on Y and X. This
        // header aliases cell(2,2) in the native 512-wide pointer table.
        let record = iso_map_record(1538, u16::MAX, 7, 0, 0);
        let parsed =
            parse_iso_map_pack_records(&record, crate::map::cell_index::CellGrid::Retail).unwrap();
        assert_eq!(parsed.lookups[0].canonical, Some((2, 2)));
        assert_eq!(parsed.cells.len(), 1);
        assert_eq!((parsed.cells[0].rx, parsed.cells[0].ry), (2, 2));
    }

    #[test]
    fn test_missing_map_section() {
        let text: &str = "[General]\nKey=Value\n";
        let ini: IniFile = IniFile::from_str(text);
        let result = parse_header(&ini);
        assert!(result.is_err());
    }

    #[test]
    fn full_map_parse_decodes_its_preview_pack() {
        let bytes = full_map_with_preview(&format!(
            "[Preview]\nSize=0,0,2,1\n[PreviewPack]\n1={TWO_PIXEL_PREVIEW_PACK}\n"
        ));

        let map = MapFile::from_bytes(&bytes).expect("valid full map");
        let decoded = map.preview.decoded.expect("decoded map preview");

        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.height, 1);
        assert_eq!(decoded.rgba, vec![1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn full_map_parse_keeps_invalid_preview_nonfatal() {
        let bytes =
            full_map_with_preview("[Preview]\nSize=0,0,2,1\n[PreviewPack]\n1=not valid base64!\n");

        let map = MapFile::from_bytes(&bytes).expect("preview failure is non-fatal");

        assert_eq!(map.preview.size, Some((2, 1)));
        assert!(map.preview.has_packed_preview);
        assert!(map.preview.decoded.is_none());
    }
}
