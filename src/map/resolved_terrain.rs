//! Resolved terrain/topology stage built from raw map cells plus theater/TMP metadata.
//!
//! This module sits between `MapFile` parsing and downstream consumers such as
//! rendering, pathfinding, and building placement. It materializes raw
//! IsoMapPack5 tile values into theater-compatible actual IDs, then attaches
//! resolved per-cell metadata such as final LAT-adjusted tile choice,
//! land/slope bytes from TMP, and coarse blocking/buildability flags.

/// Zone classification constants matching gamemd.exe RecalcZoneType output.
/// These index columns of `MOVEMENT_ZONE_PASSABILITY` in pathfinding/passability.rs.
pub mod zone_class {
    pub const GROUND: u8 = 0;
    pub const CRUSHABLE: u8 = 1;
    pub const WALL: u8 = 2;
    pub const BEACH: u8 = 3;
    pub const WATER: u8 = 4;
    pub const BUILDING: u8 = 5;
    pub const IMPASSABLE: u8 = 6;
    pub const OUTSIDE: u8 = 7;
}

use crate::assets::tmp_file::{TmpFile, TmpTile};
use crate::map::authored_overlay::{FinalizedOverlayCell, NO_OVERLAY_IDENTITY};
use crate::map::bridge_facts::{
    BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_DESTROYED_OR_RAMP, BRIDGE_FLAG_STRUCTURAL,
    BridgeAnchorRelation, BridgeCellFacts, BridgeFlagStamp, BridgeStampFamily, BridgeStampSlot,
    MODELED_CELLCLASS_BRIDGE_FLAG_MASK, RETAINED_CELLCLASS_BRIDGE_FLAG_MASK,
};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::lat;
use crate::map::map_file::{MapCell, MapFile};
use crate::map::overlay::OverlayEntry;
use crate::map::playfield::PlayfieldBounds;
use crate::map::theater::{self, TheaterData, TileKey, TilesetLookup};
use crate::map::tile_variant_selector::TileVariantSelectionContext;
use crate::map::tube_facts::{NativeTubeCellIndex, TubeFact, TubeId};
use crate::map::tubes::NativeMapTubeReceipt;
use crate::rules::overlay_types::OverlayId;
use crate::rules::overlay_types::{
    OverlayTypeFlags, OverlayTypeRegistry, clears_tiberium_on_slope, retained_overlay_land,
    uses_early_recalc_land_branch,
};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::terrain_rules::{LandType, LandTypeSemantics, SpeedCostProfile, TerrainRules};
use crate::util::lookup_hash::LookupMap;
use crate::util::pixel_conversion::PixelConversionBounds;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{
    Arc,
    atomic::{AtomicI16, AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering},
};

mod allocated_order;
mod bridge_flags;
mod layered;
#[cfg(any(test, feature = "test-support"))]
pub mod build;
#[cfg(not(any(test, feature = "test-support")))]
mod build;
mod cell_recalc;
mod cliffs;
mod deformation;
mod ice;
mod mutation;
pub mod native_cell;
mod pavement;
mod recalc_catalog;
mod saved_terrain;
mod terrain_cells;
mod tubes;

#[cfg(all(test, tests_map))]
mod damaged_radar_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod tests;

pub use allocated_order::{AllocatedCellOrder, InteriorCells, ROW_NEIGHBORS};
pub use bridge_flags::RealCellBridgeFlags0x1180;
pub use build::OverlayLoadSource;
pub use build::map_tiles_exist;
pub use build::{AuthoredTerrainFill, RadarColorMetadata, current_tile_permissions};
use build::{presentation_tile_parts, wheel_speed_at_or_below_one_percent};
pub use cell_recalc::{
    AutomaticTubeAllocation, AutomaticTubeRequest, LoadCellRecalcEffects, LoadCellRecalcError,
    LoadCellRecalcOutcome, LoadCellRecalcState, is_behind_cliff, recalc_land_decision,
};
use cliffs::DestroyableCliffCatalog;
pub use ice::IceTiles;
pub use native_cell::SavedSharedCellDummy;
pub use native_cell::{CanonicalAttachRun, CanonicalWriteGuard, DetachedRun};
pub use native_cell::{CellClassProjectionView, NativeAllocatedCellCursor, NativeLocalCellCursor};
pub use native_cell::{NativeCellQuery, SharedCellDummy, SharedCellDummySnapshot};
use recalc_catalog::BridgeRecalcCatalog;
pub use recalc_catalog::BridgeRecalcCatalogError;
pub use saved_terrain::{SavedCellLandValues, SavedTerrainError, SavedTerrainTemplate};
pub use terrain_cells::HotTerrainCell;
#[cfg(any(test, feature = "test-support"))]
pub use tests::{
    bridge_constructor_terrain, install_bridge_batch_test_catalog,
    install_bridge_query_test_catalog, install_clear_test_catalog,
    install_no_registered_tiles_test_catalog, install_ordinary_repair_test_catalog,
    install_tunnel_repair_test_catalog, install_water_repair_test_catalog,
    install_water_repair_test_catalog_with_rules,
};
pub use tubes::NativeTubeRegistryBindError;

/// Exact overlay portion of RecalcZoneType. `Some(GROUND)` is the terminal
/// IsRubble result and is intentionally distinct from no overlay result.
pub fn overlay_reduced_zone_type(flags: Option<&OverlayTypeFlags>) -> Option<u8> {
    let flags = flags?;
    if flags.crushable {
        Some(zone_class::CRUSHABLE)
    } else if flags.wall {
        Some(zone_class::WALL)
    } else if flags.land_wheel_speed_zero || flags.is_a_rock {
        Some(zone_class::IMPASSABLE)
    } else if flags.is_rubble {
        Some(zone_class::GROUND)
    } else {
        None
    }
}

/// Shared RecalcZoneType priority writer for load and runtime attribute changes.
/// CellClass::RecalcZoneType483C80, original instructions483DFB/483E12:
/// compare the full theater-selected type dword with7, not its low-bit mask.
pub fn recalc_zone_type(
    outside: bool,
    overlay_zone_type: Option<u8>,
    land_type: u8,
    wheel_speed: Option<crate::util::native_x87::NativeF32Bits>,
    terrain_object_occupation: Option<i32>,
) -> u8 {
    recalc_zone_type_for_wheel_block(
        outside,
        overlay_zone_type,
        land_type,
        wheel_speed_at_or_below_one_percent(wheel_speed),
        terrain_object_occupation,
    )
}

/// [`recalc_zone_type`] with the object list's building arm
/// (`0x00483D94..0x00483DB0`), which runs after the wheel test and before
/// any later object: `building_impassable` is a building there whose cell is
/// Impassable (6, `0x00483D6B`). The stock arm's FirestormWall= branch
/// needs `HouseClass::FirestormActive` (`+0x1FA`), which only Ares sets
/// (its `Firestorm.Wall` sections take that branch: Ares 3.0 10014B70, hook
/// 0x483D94), so only a game where Ares plays calls it; the LaserFence
/// branch is not ported (no retail type is a laser fence).
pub(crate) fn recalc_zone_type_with_buildings(
    outside: bool,
    overlay_zone_type: Option<u8>,
    land_type: u8,
    wheel_speed: Option<crate::util::native_x87::NativeF32Bits>,
    terrain_object_occupation: Option<i32>,
    building_impassable: bool,
    destroyable_obstacle: bool,
) -> u8 {
    let wheel_blocked = wheel_speed_at_or_below_one_percent(wheel_speed);
    let reaches_objects = !outside
        && overlay_zone_type.is_none()
        && land_type != LandType::Water.as_index()
        && land_type != LandType::Beach.as_index()
        && !wheel_blocked;
    // Phobos BuildingType `IsDestroyableObstacle`: hook 0x483D8E runs before
    // the stock building arm and classifies the cell as Wall.
    if destroyable_obstacle && reaches_objects {
        return zone_class::WALL;
    }
    if building_impassable && reaches_objects {
        return zone_class::IMPASSABLE;
    }
    recalc_zone_type_for_wheel_block(
        outside,
        overlay_zone_type,
        land_type,
        wheel_blocked,
        terrain_object_occupation,
    )
}

/// [`recalc_zone_type`] for a caller that holds the land row's
/// `Wheel <= 1%` result (`0x00483D57..0x00483D69`) instead of the speed.
pub(crate) fn recalc_zone_type_for_wheel_block(
    outside: bool,
    overlay_zone_type: Option<u8>,
    land_type: u8,
    wheel_blocked: bool,
    terrain_object_occupation: Option<i32>,
) -> u8 {
    if outside {
        zone_class::OUTSIDE
    } else if let Some(zone_type) = overlay_zone_type {
        zone_type
    } else if land_type == LandType::Water.as_index() {
        zone_class::WATER
    } else if land_type == LandType::Beach.as_index() {
        zone_class::BEACH
    } else if wheel_blocked {
        zone_class::IMPASSABLE
    } else if terrain_object_occupation == Some(7) {
        zone_class::WALL
    } else if terrain_object_occupation.is_some() {
        // `RecalcZoneType @ 0x00483C80` picks the Building column from the
        // cell's Terrain pointer, not from its occupation dword, so a Phobos
        // `IsPassable` Terrain whose bits `0x71C110` zeroed still lands here.
        // Passability comes from `CellClass_CheckPassability @ 0x483DDF`,
        // which reads the zeroed bits, not from this cached zone.
        zone_class::BUILDING
    } else {
        zone_class::GROUND
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
/// Canonical ramp direction from TS++ TIBSUN_DEFINES.H (slope types 1-4).
/// These are the four basic full-edge ramps where two adjacent corners are raised.
///
/// Names are in **map coordinates** (as defined by TS++). In the isometric view,
/// map-North appears as screen upper-right. The actual tilt angles used for VXL
/// rendering come from the slope_type number (1-16) indexed into a pre-computed
/// matrix table — they don't depend on these labels.
pub enum RampDirection {
    West,
    North,
    East,
    South,
}

/// Bridge direction as expressed by the map overlay class. Do not derive high
/// bridge SHP body frames directly from these labels; rendering follows the
/// runtime bridge state-byte family (`Axis::NS => 0..=8`, `Axis::EW => 9..=17`).
/// Low bridges have no height offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BridgeDirection {
    /// BRIDGE1, BRIDGEB1 — EW direction. Height offset = CellHeight + 1 = 16px.
    EastWest,
    /// BRIDGE2, BRIDGEB2 — NS direction. Height offset = CellHeight * 2 + 1 = 31px.
    NorthSouth,
    /// LOBRDG*, LOBRDB* — ground-level bridge. No height offset.
    Low,
}

impl BridgeDirection {
    /// The direction of a bridge overlay class: BRIDGE1/BRIDGEB1 (24/237) run
    /// EW, BRIDGE2/BRIDGEB2 (25/238) NS, and every other bridge overlay is low.
    pub fn from_overlay_id(overlay_id: OverlayId) -> Self {
        match overlay_id {
            24 | 237 => Self::EastWest,
            25 | 238 => Self::NorthSouth,
            _ => Self::Low,
        }
    }
}

/// The deck a bridge overlay identity projects onto its cell. OverlayGrid owns
/// the identity itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BridgeLayer {
    /// Bridge deck height level (ground level + offset).
    pub deck_level: u8,
    /// Bridge direction — determines height offset and rendering.
    pub direction: BridgeDirection,
}

impl BridgeLayer {
    /// A high deck sits four levels above `level` (HighBridgeHeight=4); a low
    /// deck sits at ground level.
    pub fn for_overlay(overlay_id: OverlayId, level: u8) -> Self {
        let direction = BridgeDirection::from_overlay_id(overlay_id);
        let deck_level = match direction {
            BridgeDirection::Low => level,
            BridgeDirection::EastWest | BridgeDirection::NorthSouth => level.wrapping_add(4),
        };
        Self {
            deck_level,
            direction,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ResolvedTerrainCell {
    pub rx: u16,
    pub ry: u16,
    pub source_tile_index: i32,
    pub source_sub_tile: u8,
    pub final_tile_index: i32,
    pub final_sub_tile: u8,
    /// True when `final_tile_index` falls in the first 16 tiles of the
    /// theater's `WoodBridgeSet`. This is the CellClass+0x38 predicate used
    /// by Engineer CABHUT bridge-repair dispatch.
    pub is_wood_bridge_repair_tile: bool,
    pub level: u8,
    /// Raw CellClass+0x119 from ReadIsoMapPack5 (gamemd.exe 0x0056BAC0).
    /// Constructor47BBF0 initializes zero; Cell Save483C10/Load4839F0 retain
    /// the whole byte. Tile/overlay mutations do not reinterpret or reset it.
    pub legacy_ice_byte: u8,
    pub filled_clear: bool,
    pub tileset_index: Option<u16>,
    /// `CellClass+0xEC` LandType after TMP and overlay derivation: the one
    /// land attribute gamemd stores per cell (constructor `0x0047BC93`,
    /// RecalcAttributes `0x0047D2B0`). Water, cliff and the rest are asked of
    /// it, never cached beside it. Reduced `zone_type`, not this field, selects
    /// the movement matrix column. Only this module's load, Recalc,
    /// CliffBack, overlay and snapshot writers change it: the grid hands out
    /// no mutable cell outside this module.
    pub land_type: u8,
    pub slope_type: u8,
    /// Registered pristine TMP +0x28 height field (CellClass-owned).
    pub template_height: u8,
    /// Signed low-byte result of the pristine TMP effective-height formula.
    pub height_in_pixels: i8,
    /// Tactical render origin owned by the selected independent TMP.
    pub render_offset_x: i32,
    pub render_offset_y: i32,
    pub speed_costs: SpeedCostProfile,
    /// True when this cell's tileset has `Morphable=yes`. Smudge placement
    /// requires this gate (matches gamemd IsoTileTypeClass+0x2E0).
    pub accepts_smudge: bool,
    /// True when this cell's final resolved tile has `AllowTiberium=yes`.
    /// TIBTRE placement validation uses the current tile type, not the source
    /// map tile, matching gamemd IsoTileTypeClass+0x306.
    pub allows_tiberium: bool,
    /// Tile visual variant index: 0 = pristine, positive = suffix sibling.
    pub variant: u8,
    pub has_ramp: bool,
    pub canonical_ramp: Option<RampDirection>,
    pub ground_walk_blocked: bool,
    pub terrain_object_blocks: bool,
    /// Full current-theater occupation dword for a present terrain object.
    /// Low bits1/2/4 decide blockage; only raw7 selects the WALL zone.
    pub terrain_object_occupation: Option<i32>,
    /// Phobos terrain `MinimapColor=`: replaces the stock 200,200,160
    /// terrain-object color in `CellClass::GetRadarColor` (`0x0047C060`).
    #[serde(default)]
    pub terrain_object_minimap_color: Option<[u8; 3]>,
    pub overlay_blocks: bool,
    /// Explicit terminal overlay result used by RecalcZoneType. In particular,
    /// `Some(GROUND)` preserves IsRubble priority across later mutations.
    pub overlay_zone_type: Option<u8>,
    /// Production CellClass playfield result. Synthetic `from_cells` grids set
    /// this false so focused rectangular fixtures remain in-playfield.
    pub outside_playfield: bool,
    /// Cached zone classification (0-7) matching gamemd.exe RecalcZoneType (0x483C80).
    /// Indexes columns of `MOVEMENT_ZONE_PASSABILITY` in pathfinding/passability.rs.
    ///
    /// 0=Ground, 1=Crushable overlay, 2=Wall, 3=Beach, 4=Water,
    /// 5=Building/TerrainObject, 6=Impassable, 7=Outside.
    ///
    /// Dynamic building footprints are never inferred from `PathGrid` here or
    /// during zone construction. Their object-loop class writer belongs to the
    /// occupancy lifecycle and must update this byte before connectivity repair.
    /// Overlay mutation updates it through `recalc_overlay_passability`.
    pub zone_type: u8,
    /// Terrain-only walk block flag — true when the base terrain (rock, cliff) is
    /// impassable, EXCLUDING overlay and terrain-object contributions.
    /// Needed by `recalc_overlay_passability` to re-derive zone_type after overlay
    /// removal without the conflated `ground_walk_blocked` field.
    pub base_ground_walk_blocked: bool,
    pub base_build_blocked: bool,
    /// Underlying `land_type` before any overlay override (tiberium / road):
    /// the pristine TMP subtile land (`GetSubtileLandType 0x00544BE0`) or the
    /// CliffBack Rock reclass. Written with the pristine metadata by this
    /// module's load, Recalc, CliffBack, tile-replacement and snapshot writers;
    /// `recalc_overlay_passability` restores `land_type` from it when an
    /// overlay goes (an ore overlay fully harvested), where RecalcAttributes
    /// would re-read the TMP. Same pattern as `base_ground_walk_blocked`.
    pub base_land_type: u8,
    /// Underlying terrain speed-cost profile before overlay overrides. Restored
    /// on overlay removal so harvested ore cells revert to the original
    /// terrain's per-locomotor speed table.
    pub base_speed_costs: SpeedCostProfile,
    pub has_bridge_deck: bool,
    pub bridge_walkable: bool,
    pub bridge_transition: bool,
    pub bridge_deck_level: u8,
    pub bridge_layer: Option<BridgeLayer>,
    pub bridge_facts: BridgeCellFacts,
    /// Compatibility projection of an in-range nonnegative
    /// `CellClass+0x116` value. The exact signed authority is retained by the
    /// owning `ResolvedTerrainGrid`.
    pub tube_index: Option<TubeId>,
    /// Selected tactical owner's radar color for the diamond's left half.
    pub radar_left: [u8; 3],
    /// Selected tactical owner's radar color for the diamond's right half.
    pub radar_right: [u8; 3],
    /// True if this cell's registered pristine TMP sub-tile carries a baked
    /// damaged-variant pixel set. Drives the kickoff gate of the bridge damage flood-fill (only
    /// cells with baked damage art may initiate propagation) and the render-side
    /// substitution that swaps in variant=1 when the bridge sim flags the cell.
    pub has_damaged_data: bool,
}

impl ResolvedTerrainCell {
    /// Refresh byte-encoded height views of the current Cell, independently of
    /// its Recalc-owned class, flags and cached topology. The retained span
    /// elevation lives on the anchor's bridge facts. Preserve the encoded
    /// signed-level +4 result: raw252 (-4) has a structural deck at level0.
    /// Native47B3A0/5F5FA0: tools/ramp_height_{oracle.py,vectors.json}; this
    /// byte projection does not establish signed world-coordinate consumers.
    fn refresh_current_height_projection(&mut self) {
        if let Some(layer) = self.bridge_layer.as_mut() {
            layer.deck_level = match layer.direction {
                BridgeDirection::Low => self.level,
                _ => self.level.wrapping_add(4),
            };
        }
        self.bridge_deck_level = if self.bridge_facts.has_structural_bridge()
            || self
                .bridge_layer
                .as_ref()
                .is_some_and(|layer| layer.direction != BridgeDirection::Low)
        {
            self.level.wrapping_add(4)
        } else {
            self.level
        };
    }

    pub fn retained_high_bridge_base_level(&self) -> Option<u8> {
        let lift = crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16;
        let base = self.bridge_facts.fixed_deck_level?.checked_sub(lift)?;
        i8::try_from(base).ok().map(|base| base as u8)
    }

    /// Projection base for a live high-bridge overlay on this anchor. Damaged
    /// art can outlive the structural flags, so the retained height applies
    /// until the overlay is removed. The art provides its own four-level lift.
    pub fn high_bridge_art_base_level(&self) -> u8 {
        self.retained_high_bridge_base_level().unwrap_or(self.level)
    }

    pub fn bridge_deck_level_if_any(&self) -> Option<u8> {
        self.has_bridge_deck.then_some(self.bridge_deck_level)
    }

    /// The deck level of a high bridge; low bridges (LOBRDG/LOBRDB) sit at
    /// ground level and answer `None`.
    pub fn high_bridge_deck_level(&self) -> Option<u8> {
        self.bridge_deck_level_if_any().filter(|_| {
            !self
                .bridge_layer
                .as_ref()
                .is_some_and(|layer| layer.direction == BridgeDirection::Low)
        })
    }

    pub fn bridge_flags(&self) -> u32 {
        self.bridge_facts.raw_flags
    }

    pub fn is_low_bridge_tube_cell(&self) -> bool {
        self.tube_index.is_some() && self.land_type == LandType::Tunnel.as_index()
    }
}

/// One terrain-attached animation the map load resolved for a cell.
///
/// `CellClass::RecalcAttributes` spawns one AnimClass per cell whose tile
/// declares a `Tile%02dAnim` block and whose sub-tile equals that block's
/// `AttachesTo`, then latches a per-cell flag so no later attribute recompute
/// spawns a second one. Waterfalls and tunnel mouths are the stock users.
///
/// This is the load-time descriptor only: the animation's frame set and cadence
/// come from the named AnimType's `art(md).ini` row, and the spawner owns the
/// AnimClass lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerrainTileAnimation {
    pub rx: u16,
    pub ry: u16,
    /// AnimType id from `Tile%02dAnim` (e.g. `WA01X`, `TUNTOP01`).
    pub anim_name: String,
    /// Absolute world leptons: pixel offset converted to world, plus the cell
    /// centre.
    pub world_x: i32,
    pub world_y: i32,
    /// Cell ground height in leptons. The pixel-offset conversion contributes
    /// nothing here — it is a 2D screen-to-world transform.
    pub world_z: i32,
    /// `Tile%02dZAdjust`, forwarded to the spawned animation's sort bias.
    pub z_adjust: i32,
}

/// Scheduler asset roots required by this map's surviving runtime objects.
///
/// Damage-fire roots remain part of the established closure. Terrain animation
/// names come exclusively from resolved theater `Tile##Anim` data, so custom
/// names take the same path without a WA/TUNTOP name table in Rust.
///
/// MAINTENANCE: keep `rules::retail_art_hash::bare_scheduler_anim_roots` in
/// sync with the non-`tile_animations` roots collected here so shipped-archive
/// baseline hashes match stock theater binding.
pub fn scheduler_anim_roots(
    rules: &RuleSet,
    tile_animations: &[TerrainTileAnimation],
) -> Vec<String> {
    let overlay_registry = rules.overlay_registry();
    let mut roots = BTreeSet::new();
    roots.extend(
        rules
            .general
            .damage_fire_types
            .iter()
            .map(|anim| anim.name.trim().to_ascii_uppercase())
            .filter(|name| !name.is_empty()),
    );
    roots.extend(
        tile_animations
            .iter()
            .map(|anim| anim.anim_name.trim().to_ascii_uppercase())
            .filter(|name| !name.is_empty()),
    );
    // [General] Wake= is constructed as an ordinary AnimClass by the drive
    // locomotor's process (0x004B0823 region), so it needs the same loader
    // bounds as every other scheduler-owned anim or its constructor refuses it.
    {
        let wake = rules.general.wake.name.trim().to_ascii_uppercase();
        if !wake.is_empty() {
            roots.insert(wake);
        }
    }
    roots.extend(
        [
            rules.crate_rules.wood_crate_img.as_deref(),
            rules.crate_rules.crate_img.as_deref(),
            rules.crate_rules.water_crate_img.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter_map(|name| overlay_registry.id_for_name(name))
        .filter_map(|overlay_id| overlay_registry.flags(overlay_id))
        .filter_map(|flags| flags.cell_anim.as_deref())
        .map(|name| name.trim().to_ascii_uppercase())
        .filter(|name| !name.is_empty()),
    );
    //AnimAI42413B can create ore on a map that started without any. Its
    //Overlay Mark's CellAnim must already use the ordinary bound Anim owner.
    roots.extend(
        (0..overlay_registry.len())
            .filter_map(|index| OverlayId::try_from(index).ok())
            .filter(|&id| id != crate::rules::overlay_types::NO_OVERLAY_ID)
            .filter_map(|id| overlay_registry.flags(id))
            .filter(|flags| flags.tiberium)
            .filter_map(|flags| flags.cell_anim.as_deref())
            .map(str::to_ascii_uppercase),
    );
    roots.into_iter().collect()
}

/// Leptons per cell along one map axis.
const LEPTONS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;
/// Cell-centre offset used by the tile-animation spawn coordinate.
const CELL_CENTRE_LEPTONS: i32 = LEPTONS_PER_CELL / 2;

/// Serialized behavior authority for a CellClass whose isometric tile was
/// replaced after map construction. The live ResolvedTerrainGrid is derived
/// and skipped by Simulation snapshots, so collapse projects these exact
/// fields into Simulation and reapplies them after map reconstruction.
///
/// [`DynamicTerrainCells`] keeps one per replaced cell: only
/// [`Self::capture`] (or a saved game) makes one, and only
/// [`ResolvedTerrainGrid::apply_dynamic_cell_state`] writes it back.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DynamicTerrainCellState {
    pub final_tile_index: i32,
    pub final_sub_tile: u8,
    pub is_wood_bridge_repair_tile: bool,
    pub level: u8,
    pub filled_clear: bool,
    pub tileset_index: Option<u16>,
    pub land_type: u8,
    pub slope_type: u8,
    pub template_height: u8,
    pub height_in_pixels: i8,
    pub render_offset_x: i32,
    pub render_offset_y: i32,
    pub speed_costs: SpeedCostProfile,
    pub accepts_smudge: bool,
    pub allows_tiberium: bool,
    pub variant: u8,
    pub has_ramp: bool,
    pub canonical_ramp: Option<RampDirection>,
    pub ground_walk_blocked: bool,
    pub overlay_blocks: bool,
    pub overlay_zone_type: Option<u8>,
    pub zone_type: u8,
    pub base_ground_walk_blocked: bool,
    pub base_build_blocked: bool,
    pub base_land_type: u8,
    pub base_speed_costs: SpeedCostProfile,
    pub has_bridge_deck: bool,
    pub bridge_walkable: bool,
    pub bridge_transition: bool,
    pub bridge_deck_level: u8,
    pub bridge_layer: Option<BridgeLayer>,
    pub bridge_facts: BridgeCellFacts,
    pub radar_left: [u8; 3],
    pub radar_right: [u8; 3],
    pub has_damaged_data: bool,
}

/// The cell state of a running match that a world rebuilt from its saved
/// state and the map does not have again. Loading a save resets the land and
/// zone of every cell ([`ResolvedTerrainGrid::restore_user_loaded_land`]), so
/// a loaded match runs on other values than one that began on the map.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct ReplayCells {
    cells: Vec<ReplayCell>,
    zone_types_cleared_by_user_load: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ReplayCell {
    tileset_index: Option<u16>,
    filled_clear: bool,
    land_type: u8,
    zone_type: u8,
    ground_walk_blocked: bool,
    speed_costs: SpeedCostProfile,
}

impl ReplayCell {
    fn capture(cell: &ResolvedTerrainCell) -> Self {
        Self {
            tileset_index: cell.tileset_index,
            filled_clear: cell.filled_clear,
            land_type: cell.land_type,
            zone_type: cell.zone_type,
            ground_walk_blocked: cell.ground_walk_blocked,
            speed_costs: cell.speed_costs,
        }
    }

    fn apply(&self, cell: &mut ResolvedTerrainCell) {
        cell.tileset_index = self.tileset_index;
        cell.filled_clear = self.filled_clear;
        cell.land_type = self.land_type;
        cell.zone_type = self.zone_type;
        cell.ground_walk_blocked = self.ground_walk_blocked;
        cell.speed_costs = self.speed_costs;
    }
}

impl DynamicTerrainCellState {
    pub fn capture(cell: &ResolvedTerrainCell) -> Self {
        Self {
            final_tile_index: cell.final_tile_index,
            final_sub_tile: cell.final_sub_tile,
            is_wood_bridge_repair_tile: cell.is_wood_bridge_repair_tile,
            level: cell.level,
            filled_clear: cell.filled_clear,
            tileset_index: cell.tileset_index,
            land_type: cell.land_type,
            slope_type: cell.slope_type,
            template_height: cell.template_height,
            height_in_pixels: cell.height_in_pixels,
            render_offset_x: cell.render_offset_x,
            render_offset_y: cell.render_offset_y,
            speed_costs: cell.speed_costs,
            accepts_smudge: cell.accepts_smudge,
            allows_tiberium: cell.allows_tiberium,
            variant: cell.variant,
            has_ramp: cell.has_ramp,
            canonical_ramp: cell.canonical_ramp,
            ground_walk_blocked: cell.ground_walk_blocked,
            overlay_blocks: cell.overlay_blocks,
            overlay_zone_type: cell.overlay_zone_type,
            zone_type: cell.zone_type,
            base_ground_walk_blocked: cell.base_ground_walk_blocked,
            base_build_blocked: cell.base_build_blocked,
            base_land_type: cell.base_land_type,
            base_speed_costs: cell.base_speed_costs,
            has_bridge_deck: cell.has_bridge_deck,
            bridge_walkable: cell.bridge_walkable,
            bridge_transition: cell.bridge_transition,
            bridge_deck_level: cell.bridge_deck_level,
            bridge_layer: cell.bridge_layer.clone(),
            bridge_facts: cell.bridge_facts,
            radar_left: cell.radar_left,
            radar_right: cell.radar_right,
            has_damaged_data: cell.has_damaged_data,
        }
    }

    /// Every field but `level`, which the grid writes through its one level
    /// writer (`ResolvedTerrainGrid::set_cell_level`).
    fn apply(&self, cell: &mut ResolvedTerrainCell) {
        cell.final_tile_index = self.final_tile_index;
        cell.final_sub_tile = self.final_sub_tile;
        cell.is_wood_bridge_repair_tile = self.is_wood_bridge_repair_tile;
        cell.filled_clear = self.filled_clear;
        cell.tileset_index = self.tileset_index;
        cell.land_type = self.land_type;
        cell.slope_type = self.slope_type;
        cell.template_height = self.template_height;
        cell.height_in_pixels = self.height_in_pixels;
        cell.render_offset_x = self.render_offset_x;
        cell.render_offset_y = self.render_offset_y;
        cell.speed_costs = self.speed_costs;
        cell.accepts_smudge = self.accepts_smudge;
        cell.allows_tiberium = self.allows_tiberium;
        cell.variant = self.variant;
        cell.has_ramp = self.has_ramp;
        cell.canonical_ramp = self.canonical_ramp;
        cell.ground_walk_blocked = self.ground_walk_blocked;
        cell.overlay_blocks = self.overlay_blocks;
        cell.overlay_zone_type = self.overlay_zone_type;
        cell.zone_type = self.zone_type;
        cell.base_ground_walk_blocked = self.base_ground_walk_blocked;
        cell.base_build_blocked = self.base_build_blocked;
        cell.base_land_type = self.base_land_type;
        cell.base_speed_costs = self.base_speed_costs;
        cell.has_bridge_deck = self.has_bridge_deck;
        cell.bridge_walkable = self.bridge_walkable;
        cell.bridge_transition = self.bridge_transition;
        cell.bridge_deck_level = self.bridge_deck_level;
        cell.bridge_layer = self.bridge_layer.clone();
        cell.bridge_facts = self.bridge_facts;
        cell.radar_left = self.radar_left;
        cell.radar_right = self.radar_right;
        cell.has_damaged_data = self.has_damaged_data;
    }
}

/// Every CellClass whose isometric tile was replaced after map construction,
/// as its [`DynamicTerrainCellState`], keyed by cell. Tile replacement records
/// a cell when it changes it; snapshot restore reapplies every record onto the
/// rebuilt grid before overlay, bridge and navigation reconstruction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DynamicTerrainCells(BTreeMap<(u16, u16), DynamicTerrainCellState>);

impl DynamicTerrainCells {
    /// Record `cell`'s current replacement state, superseding an earlier one.
    pub fn record(&mut self, cell: &ResolvedTerrainCell) {
        self.0
            .insert((cell.rx, cell.ry), DynamicTerrainCellState::capture(cell));
    }

    /// Forget every record: a newly constructed map has replaced no tile.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Reapply every record onto `grid`; the error names the first recorded
    /// cell the grid does not allocate.
    pub fn apply_to(&self, grid: &mut ResolvedTerrainGrid) -> Result<(), (u16, u16)> {
        for (&(rx, ry), state) in &self.0 {
            if !grid.apply_dynamic_cell_state(rx, ry, state) {
                return Err((rx, ry));
            }
        }
        Ok(())
    }

    pub fn get(&self, cell: &(u16, u16)) -> Option<&DynamicTerrainCellState> {
        self.0.get(cell)
    }

    /// Fold the records into the simulation state hash without what the
    /// tile variant alone decides (the variant, its radar colours and draw
    /// offsets). The variant comes from the process-lifetime selector table
    /// ([`crate::map::tile_variant_selector`]), which each process builds
    /// from its own first map's presentation draws, and no simulation code
    /// reads it.
    pub fn hash_simulation(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.0.len().hash(hasher);
        for (cell, state) in &self.0 {
            cell.hash(hasher);
            DynamicTerrainCellState {
                variant: 0,
                render_offset_x: 0,
                render_offset_y: 0,
                radar_left: [0; 3],
                radar_right: [0; 3],
                ..state.clone()
            }
            .hash(hasher);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&(u16, u16), &DynamicTerrainCellState)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone)]
struct PristineTmpHeader {
    subtiles: Vec<(i32, bool)>,
    total_file_count: usize,
}

impl PristineTmpHeader {
    fn damaged_data(&self, sub: u8) -> bool {
        self.subtiles[usize::from(sub) % self.subtiles.len()].1
    }
}

/// An inclusive range of signed cell levels (`level as i8`, the height
/// `terrain::iso_to_screen` projects). See [`ResolvedTerrainGrid::level_span`].
/// The default holds level 0 alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LevelSpan {
    pub min: i8,
    pub max: i8,
}

impl LevelSpan {
    /// Every signed level.
    pub const FULL: Self = Self {
        min: i8::MIN,
        max: i8::MAX,
    };

    /// The span of `levels` and 0.
    fn of(levels: impl IntoIterator<Item = u8>) -> Self {
        let mut span = Self::default();
        for level in levels {
            span.widen(level);
        }
        span
    }

    fn of_terrain(
        cells: impl IntoIterator<Item = impl std::borrow::Borrow<ResolvedTerrainCell>>,
    ) -> Self {
        let mut span = Self::default();
        for cell in cells {
            let cell = cell.borrow();
            span.widen(cell.level);
            if let Some(base) = cell.retained_high_bridge_base_level() {
                span.widen(base);
            }
        }
        span
    }

    fn widen(&mut self, level: u8) {
        self.min = self.min.min(level as i8);
        self.max = self.max.max(level as i8);
    }

    pub fn contains(&self, level: u8) -> bool {
        (self.min..=self.max).contains(&(level as i8))
    }
}

/// Global input-version stamp for [`TrackRecalcClean`]. Per-cell overlay and
/// structure/path/zone freshness are validated directly per cell so mining ore
/// or building a structure on one cell never invalidates the rest of the map.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackRecalcStamp {
    pub playfield_bounds: Option<PlayfieldBounds>,
    pub terrain_writes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TrackRecalcCleanEntry {
    epoch: u32,
    overlay_identity: i16,
    overlay_state: u8,
}

/// Transient per-cell memo of cells already reconciled as fixed points by
/// `recalculate_track_cell` under `stamp` and the cell's finalized overlay.
/// Never serialized or hashed; cleared on clone or when `stamp` changes.
#[derive(Debug, Default)]
struct TrackRecalcClean {
    stamp: Option<TrackRecalcStamp>,
    epoch: u32,
    entries: Vec<TrackRecalcCleanEntry>,
}

impl Clone for TrackRecalcClean {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl TrackRecalcClean {
    #[inline]
    fn clear(&mut self) {
        self.stamp = None;
    }

    #[inline]
    fn is_clean(
        &self,
        stamp: TrackRecalcStamp,
        index: usize,
        overlay: FinalizedOverlayCell,
    ) -> bool {
        if self.stamp != Some(stamp) || self.epoch == 0 {
            return false;
        }
        let Ok(identity) = i16::try_from(overlay.identity()) else {
            return false;
        };
        self.entries.get(index).is_some_and(|entry| {
            entry.epoch == self.epoch
                && entry.overlay_identity == identity
                && entry.overlay_state == overlay.state()
        })
    }

    fn mark_clean(
        &mut self,
        stamp: TrackRecalcStamp,
        index: usize,
        total_cells: usize,
        overlay: FinalizedOverlayCell,
    ) {
        let Ok(identity) = i16::try_from(overlay.identity()) else {
            return;
        };
        if self.stamp != Some(stamp) {
            if self.entries.len() < total_cells {
                self.entries
                    .resize(total_cells, TrackRecalcCleanEntry::default());
            }
            if self.epoch == u32::MAX {
                self.entries.fill(TrackRecalcCleanEntry::default());
                self.epoch = 1;
            } else {
                self.epoch += 1;
            }
            self.stamp = Some(stamp);
        } else if index >= self.entries.len() {
            self.entries
                .resize(index + 1, TrackRecalcCleanEntry::default());
        }
        self.entries[index] = TrackRecalcCleanEntry {
            epoch: self.epoch,
            overlay_identity: identity,
            overlay_state: overlay.state(),
        };
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedTerrainGrid {
    bridge_spans: Option<Arc<crate::map::bridge_spans::BridgeSpans>>,
    width: u16,
    height: u16,
    /// Immutable projection of the scenario's TerrainRules speed rows. Real
    /// cells retain their resolved row; the shared Dummy retains only Land
    /// (+EC), so CheckCellPassability4834A0 indexes this same rule source.
    /// Rebuilt with the grid on each scenario load, including empty grids;
    /// independent of whether a theater/bridge asset catalog was available.
    land_speed_costs: [SpeedCostProfile; LandType::ALL.len()],
    /// Immutable projection of the scenario's `[OverlayTypes]` `Wall=` and
    /// `Crushable=`, in registry order. CheckCellPassability4834A0 reads the
    /// type through the live `CellClass+0x44` identity (`OverlayGrid` for a
    /// real cell, the shared Dummy's own). Bound beside `land_speed_costs`
    /// from the same scenario's registry; empty when no registry was bound.
    overlay_passability: crate::util::synced::Synced<Vec<OverlayPassability>>,
    /// Phobos' rule for deck cells without `0x200`, in CheckCellPassability
    /// 4834A0 ([`Self::bind_deck_edge_rule`]).
    refuses_deck_edges: bool,
    /// Pristine TMP dimensions used by Techno draw depth (0x547150/0x704350).
    /// Derived asset data, keyed by tile identity rather than mutable cell:
    /// never serialized or included in simulation hashes. Every drawn object
    /// asks it each frame and nothing walks it, so it takes the lookup hasher.
    native_tmp_draw_heights: crate::util::synced::Synced<LookupMap<u16, PristineTmpHeader>>,
    /// Synced in chunks into the presentation copy ([`terrain_cells::TerrainCells`]).
    cells: terrain_cells::TerrainCells,
    /// Derived bound on the signed levels in `cells`, always holding 0 (the
    /// level presentation assumes for a cell the grid lacks). Every
    /// constructor computes it from `cells`; [`Self::set_cell_level`], the one
    /// level writer, widens it and nothing narrows it. The raw test accessors
    /// widen it to [`LevelSpan::FULL`]. A restored cell (the rollback in
    /// [`Self::apply_dynamic_cell_state`]) brings back a level it already held.
    /// Presentation and tactical picking bound a cell's projected height with it;
    /// [`Self::level_span`] checks it in debug builds.
    level_span: LevelSpan,
    /// One live identity handle, normally bound to the process owner before
    /// scenario construction. Synthetic constructors own a fresh detached
    /// handle; derived clones share it.
    shared_cell_dummy: SharedCellDummy,
    /// Bumped by direct cell edits and once for a recalc that publishes
    /// a changed cell. The terrain-object occupation writer uses this
    /// channel. Other direct indexing requires tracking `cells_writes` too.
    mutation_epoch: u64,
    /// Transient memo of cells whose `recalculate_track_cell` is already clean
    /// for the current map/overlay/structure/navigation stamp.
    track_recalc_clean: TrackRecalcClean,
    /// `true` after [`Self::restore_user_loaded_land`] cleared every cell's
    /// `zone_type` (`Cell+0x4C`) to `zone_class::GROUND` to mirror native
    /// `CellClass::Load` (`0x00483A12`). Later full zone rebuilds must consume
    /// `ZoneGrid`'s retained `Map+0x68` movement classes rather than
    /// re-scanning cleared `Cell+0x4C` bytes.
    zone_types_cleared_by_user_load: bool,
    /// Production-only membership for native Size-diamond CellClass slots.
    /// `None` keeps synthetic/from_cells grids rectangular for focused tests.
    native_allocated: Option<crate::util::synced::Synced<Vec<bool>>>,
    /// Selected TMP subimage-pointer validity, aligned with `cells`. Black
    /// header RGB remains valid and therefore cannot be used as the sentinel.
    radar_color_valid: crate::util::synced::Synced<Vec<bool>>,
    /// Keep the uncommon damaged sibling off the dense grid. Most cells
    /// have no damaged artwork, including all slots outside the diamond.
    /// Parsed first sibling TMP radar metadata for pristine cells whose
    /// subimage advertises damaged data. `None` means native VariantCount is
    /// below two (or the sibling could not be loaded), so bit 0x2000 wraps to
    /// the pristine chain head instead of inventing a damaged color.
    damaged_radar_metadata: crate::util::synced::Synced<
        Vec<Option<Box<Result<RadarColorMetadata, BridgeRecalcCatalogError>>>>,
    >,
    tube_facts: Vec<TubeFact>,
    /// Exact signed `CellClass+0x116` authority aligned with `cells`.
    native_tube_indices: Vec<NativeTubeCellIndex>,
    /// Load-only native identities aligned with `tube_facts`. Explicit rows and
    /// automatic Recalc shells share this one registry order.
    tube_native_ids: Vec<Option<i32>>,
    /// Theater `[General] ClearTile` resolved to a flat tile id.
    ///
    /// Presentation consumers use this for `NO_TILE` cells while
    /// `ResolvedTerrainCell::final_tile_index` retains the sentinel for sim.
    clear_tile_id: u16,
    /// Active theater tile-family bases: WaterSet (global AA0738, not the
    /// sticky Fill cache), ShorePieces (ABAD28) and the four waterfall sets.
    /// ReadTheater545150 resets each to -1; Lunar keeps -1 for them.
    water_tiles: crate::map::rmg::tiles::TileIds,
    /// Active theater tile registry length. Positive out-of-range ids present
    /// as ClearTile while their stored semantic id remains untouched.
    tile_registry_len: Option<usize>,
    /// Saved IsometricTileTypeClass+0x305 values in physical registry order.
    /// Cell486FF0 indexes these using its current signed tile, independently
    /// of the rendered ClearTile fallback. None means no bound tile registry.
    tile_burrowing_permissions: Option<Vec<bool>>,
    /// Smudge CanPlace's Morphable read of the shared dummy's constructor
    /// tile 0xFFFF, derived once from the active theater registry: every
    /// index below 0 or at least the count reads theater tile 0. False
    /// without a theater.
    dummy_accepts_smudge: bool,
    /// First flat tile id of the active theater's concrete high-bridge set.
    bridge_set_start: Option<u16>,
    /// Immutable signed ReadTheater545150 identities for high-rim selection.
    high_bridge_rim_tiles: Option<super::bridge_rim_tiles::HighBridgeRimTiles>,
    wood_bridge_rim_tiles: super::bridge_rim_tiles::WoodBridgeRimTiles,
    /// First flat tile id of the active theater's wooden high-bridge set.
    wood_bridge_set_start: Option<u16>,
    /// Terrain animations the load resolved, in the native anti-diagonal cell
    /// order so a spawner reproduces the engine's animation creation order.
    tile_animations: Vec<TerrainTileAnimation>,
    /// Immutable active-theater sparse TMP authority used only by the two
    /// verified destroyable-cliff callers.
    destroyable_cliff_catalog: Option<DestroyableCliffCatalog>,
    /// Immutable active-theater clear and ramp stamps for terrain
    /// deformation.
    deformation_catalog: Option<deformation::DeformationCatalog>,
    /// Immutable active-theater Firestorm ice tiles; None runs no ice.
    ice_catalog: Option<ice::IceCatalog>,
    /// Whether the scenario's rules switched terrain deformation on
    /// (`[CombatDamage] TerrainDeformation=`); see
    /// [`Self::set_terrain_deformation`].
    deformation_enabled: bool,
    /// Immutable pristine/policy inputs, shared by derived clones and snapshot
    /// templates. Mutable terrain, bounds and overlays remain separate owners.
    bridge_recalc_catalog: Option<Arc<BridgeRecalcCatalog>>,
    /// Derived from the allocation; see [`Self::allocated_cell_order`] and
    /// [`Self::interior_cells`].
    allocation_caches: allocated_order::AllocationCaches,
}

/// A test hook for the engine's tests of the terrain owner, which build this
/// crate with `test-support`.
#[cfg(any(test, feature = "test-support"))]
impl ResolvedTerrainGrid {
    /// Install one pristine TMP header, as the theater load records it.
    pub fn insert_native_tmp_draw_height_for_test(
        &mut self,
        tile: u16,
        subtiles: Vec<(i32, bool)>,
        total_file_count: usize,
    ) {
        self.native_tmp_draw_heights.insert(
            tile,
            PristineTmpHeader {
                subtiles,
                total_file_count,
            },
        );
    }
}

/// A `size` x `size` flat level-0 grid whose land rows admit Foot, Track and
/// Wheel at 100%: the inputs the native Foot `Can_Enter_Cell` reads.
#[cfg(any(test, feature = "test-support"))]
pub fn test_flat_ground_grid(size: u16) -> ResolvedTerrainGrid {
    let costs = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        ..Default::default()
    };
    test_grid(size, size, |rx, ry| ResolvedTerrainCell {
        speed_costs: costs,
        base_speed_costs: costs,
        ..test_flat_cell(rx, ry)
    })
}

/// Retail `rulesmd.ini` `[Clear]` speed keys; a resolved-terrain test pins
/// them to the retail file through the production land reader.
#[cfg(any(test, feature = "test-support"))]
pub const TEST_RETAIL_CLEAR_INI: &str = "[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\n\
    Hover=50%\nAmphibious=80%\nFloatBeach=0%\n";

/// The row the production land reader makes of retail `[Clear]`.
#[cfg(any(test, feature = "test-support"))]
pub fn test_retail_clear_speed_costs() -> SpeedCostProfile {
    static ROW: std::sync::OnceLock<SpeedCostProfile> = std::sync::OnceLock::new();
    *ROW.get_or_init(|| {
        TerrainRules::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            TEST_RETAIL_CLEAR_INI,
        ))
        .row(LandType::Clear)
        .speed_costs
    })
}

/// Retail `[Clear]` read by the production land reader, for binding a test
/// grid's land rows as a scenario load binds its rules.
#[cfg(any(test, feature = "test-support"))]
pub fn test_retail_clear_rules() -> TerrainRules {
    TerrainRules::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        TEST_RETAIL_CLEAR_INI,
    ))
}

/// [`test_clear_cell`] carrying the retail Clear row.
#[cfg(any(test, feature = "test-support"))]
pub fn test_retail_clear_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        speed_costs: test_retail_clear_speed_costs(),
        base_speed_costs: test_retail_clear_speed_costs(),
        ..test_clear_cell(rx, ry)
    }
}

/// A grid of [`test_retail_clear_cell`] with [`test_retail_clear_rules`]
/// bound as its land rows: the Clear row reaches the shared Dummy and a wall
/// a mover passes, as on a loaded map.
#[cfg(any(test, feature = "test-support"))]
pub fn test_retail_clear_grid(width: u16, height: u16) -> ResolvedTerrainGrid {
    let mut grid = test_grid(width, height, test_retail_clear_cell);
    grid.set_land_speed_rules_for_test(&test_retail_clear_rules());
    grid
}

/// A `width` x `height` grid of `cell(rx, ry)`, in row-major order.
#[cfg(any(test, feature = "test-support"))]
pub fn test_grid(
    width: u16,
    height: u16,
    mut cell: impl FnMut(u16, u16) -> ResolvedTerrainCell,
) -> ResolvedTerrainGrid {
    let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
    for ry in 0..height {
        for rx in 0..width {
            cells.push(cell(rx, ry));
        }
    }
    ResolvedTerrainGrid::from_cells(width, height, cells)
}

/// Every SpeedType at 100%.
#[cfg(any(test, feature = "test-support"))]
pub const TEST_OPEN_SPEED_COSTS: SpeedCostProfile = SpeedCostProfile {
    foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
    track: Some(crate::util::native_x87::NativeF32Bits::ONE),
    wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
    float: Some(crate::util::native_x87::NativeF32Bits::ONE),
    amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
    float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
    hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
    winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
};

/// [`test_flat_cell`], named for the Clear land it carries.
#[cfg(any(test, feature = "test-support"))]
pub fn test_clear_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    test_flat_cell(rx, ry)
}

/// [`test_clear_cell`] that accepts smudges.
#[cfg(any(test, feature = "test-support"))]
pub fn test_smudge_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        accepts_smudge: true,
        ..test_clear_cell(rx, ry)
    }
}

/// [`test_smudge_cell`] that also allows tiberium.
#[cfg(any(test, feature = "test-support"))]
pub fn test_tiberium_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        allows_tiberium: true,
        ..test_smudge_cell(rx, ry)
    }
}

/// [`test_flat_cell`] that is `filled_clear` and accepts smudges.
#[cfg(any(test, feature = "test-support"))]
pub fn test_filled_smudge_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        filled_clear: true,
        accepts_smudge: true,
        ..test_flat_cell(rx, ry)
    }
}

/// [`test_smudge_cell`] as the map loader fills a clear cell: `filled_clear`
/// and no tileset.
#[cfg(any(test, feature = "test-support"))]
pub fn test_loader_clear_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        filled_clear: true,
        tileset_index: None,
        ..test_smudge_cell(rx, ry)
    }
}

/// A fully-populated flat `ResolvedTerrainCell`, for tests in other modules that
/// need a grid and should not carry a copy of this whole literal.
#[cfg(any(test, feature = "test-support"))]
pub fn test_flat_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        legacy_ice_byte: 0,
        rx,
        ry,
        source_tile_index: 0,
        source_sub_tile: 0,
        final_tile_index: 0,
        final_sub_tile: 0,
        is_wood_bridge_repair_tile: false,
        level: 0,
        filled_clear: false,
        tileset_index: Some(0),
        land_type: 0,
        slope_type: 0,
        template_height: 0,
        render_offset_x: 0,
        render_offset_y: 0,
        speed_costs: SpeedCostProfile::default(),
        height_in_pixels: 0,
        variant: 0,
        accepts_smudge: false,
        allows_tiberium: false,
        has_ramp: false,
        canonical_ramp: None,
        ground_walk_blocked: false,
        terrain_object_blocks: false,
        terrain_object_occupation: None,
        terrain_object_minimap_color: None,
        overlay_blocks: false,
        overlay_zone_type: None,
        outside_playfield: false,
        zone_type: 0,
        base_ground_walk_blocked: false,
        base_build_blocked: false,
        base_land_type: 0,
        base_speed_costs: Default::default(),
        has_bridge_deck: false,
        bridge_walkable: false,
        bridge_transition: false,
        bridge_deck_level: 0,
        bridge_layer: None,
        bridge_facts: crate::map::bridge_facts::BridgeCellFacts::default(),
        tube_index: None,
        radar_left: [0, 0, 0],
        radar_right: [0, 0, 0],
        has_damaged_data: false,
    }
}

/// The rules row a cell of `land` takes: the scenario's (the zero row for an
/// unauthored section), or, with no rules table bound at all (test fixtures
/// only; every production builder binds one), the unbound row: no SpeedType
/// rows, not blocked, buildable.
fn land_row(rules: Option<&TerrainRules>, land: LandType) -> LandTypeSemantics {
    rules.map_or(
        LandTypeSemantics {
            buildable: true,
            ground_blocked: false,
            speed_costs: SpeedCostProfile::default(),
        },
        |rules| *rules.row(land),
    )
}

fn land_speed_cost_profiles(
    rules: Option<&TerrainRules>,
) -> [SpeedCostProfile; LandType::ALL.len()] {
    LandType::ALL.map(|land| land_row(rules, land).speed_costs)
}

/// The two `OverlayTypeClass` fields `CellClass::CheckCellPassability @
/// 0x004834A0` reads through `CellClass+0x44`: `Wall=` (`+0x2A8`,
/// `0x00483598`) and `Crushable=` (`+0x22D`, `0x004835BB`), as
/// [`OverlayTypeRegistry::from_ini`] parses them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayPassability {
    pub wall: bool,
    pub crushable: bool,
}

fn overlay_passability_flags(registry: Option<&OverlayTypeRegistry>) -> Vec<OverlayPassability> {
    let Some(registry) = registry else {
        return Vec::new();
    };
    // `OverlayCell` stores the `+0x44` identity as a word in the wide format.
    (0..u16::MAX)
        .map_while(|id| registry.flags(id))
        .map(|flags| OverlayPassability {
            wall: flags.wall,
            crushable: flags.crushable,
        })
        .collect()
}

/// The parts of a [`ResolvedTerrainGrid`] its presentation copy takes only
/// where they changed ([`ResolvedTerrainGrid::sync_into`]).
#[derive(Default)]
struct SyncedTerrain {
    cells: terrain_cells::TerrainCells,
    overlay_passability: crate::util::synced::Synced<Vec<OverlayPassability>>,
    native_tmp_draw_heights: crate::util::synced::Synced<LookupMap<u16, PristineTmpHeader>>,
    native_allocated: Option<crate::util::synced::Synced<Vec<bool>>>,
    radar_color_valid: crate::util::synced::Synced<Vec<bool>>,
    damaged_radar_metadata: crate::util::synced::Synced<
        Vec<Option<Box<Result<RadarColorMetadata, BridgeRecalcCatalogError>>>>,
    >,
}

impl ResolvedTerrainGrid {
    /// Freeze once, after the last scenario writer. The allocation mask,
    /// hot column, fixed-slot identities and variant catalog remain live.
    pub fn freeze_map_picture(&mut self) {
        if self.cells.is_picture() {
            self.cells.finish_picture();
        } else if self.cells.len() == usize::from(self.width) * usize::from(self.height)
            && let Some(cells) = self.cells.picture(self.width)
        {
            self.cells = cells;
        }
        self.track_recalc_clean = Default::default();
        self.destroyable_cliff_catalog = None;
        self.deformation_catalog = None;
        self.ice_catalog = self
            .ice_catalog
            .take()
            .and_then(ice::IceCatalog::into_picture);
    }

    /// The placement pass needs the pre-placement terrain while it writes
    /// into the live one. Avoid another full grid during picture startup.
    pub fn picture_placement_snapshot(&mut self) -> Self {
        let Some(cells) = self.cells.picture(self.width) else {
            return self.clone();
        };
        let live = std::mem::take(&mut self.cells);
        let mut copy = self.clone();
        self.cells = live;
        copy.cells = cells;
        copy
    }

    /// Whether this grid stores row-major slots in a shared attribute table.
    pub fn is_picture(&self) -> bool {
        self.cells.is_picture()
    }

    /// The same order and allocation as iter(), without materializing any
    /// positioned terrain records for lighting or shroud.
    pub fn surface_cells(&self) -> impl Iterator<Item = ((u16, u16), HotTerrainCell)> {
        (0..self.cells.len())
            .filter(|&i| self.is_allocated(i))
            .map(|i| (self.cells.coord(i), self.hot_cell(i)))
    }

    /// The attributes do not carry the position for picture tiles.
    pub(crate) fn tile_attributes(
        &self,
    ) -> impl Iterator<Item = ((u16, u16), &ResolvedTerrainCell)> {
        (0..self.cells.len())
            .filter(|&i| self.is_allocated(i))
            .map(|i| {
                (
                    self.cells.coord(i),
                    self.cells.attributes(i).expect("real slot"),
                )
            })
    }

    pub fn heights(&self) -> impl Iterator<Item = ((u16, u16), u8)> {
        self.surface_cells()
            .map(|(coord, cell)| (coord, cell.level))
    }

    fn take_synced(&mut self) -> SyncedTerrain {
        SyncedTerrain {
            cells: std::mem::take(&mut self.cells),
            overlay_passability: std::mem::take(&mut self.overlay_passability),
            native_tmp_draw_heights: std::mem::take(&mut self.native_tmp_draw_heights),
            native_allocated: self.native_allocated.take(),
            radar_color_valid: std::mem::take(&mut self.radar_color_valid),
            damaged_radar_metadata: std::mem::take(&mut self.damaged_radar_metadata),
        }
    }

    fn put_synced(&mut self, parts: SyncedTerrain) {
        self.cells = parts.cells;
        self.overlay_passability = parts.overlay_passability;
        self.native_tmp_draw_heights = parts.native_tmp_draw_heights;
        self.native_allocated = parts.native_allocated;
        self.radar_color_valid = parts.radar_color_valid;
        self.damaged_radar_metadata = parts.damaged_radar_metadata;
    }

    /// Bring `mirror`, the presentation copy of the live grid, up to this
    /// one (docs/en/sim-thread.md): the cell chunks and per-cell tables written
    /// since the last sync, and the rest whole. The copy keeps a Dummy of
    /// its own, a copy of this grid's, which the simulation stamps.
    pub fn sync_into(&mut self, mirror: &mut Self) {
        let mut theirs = mirror.take_synced();
        let mut mine = self.take_synced();
        // The copy builds its own allocation caches and keeps its own copy
        // of the bridge catalog: both are fixed once the terrain exists.
        let caches = std::mem::take(&mut mirror.allocation_caches);
        let catalog = mirror.bridge_recalc_catalog.take();
        *mirror = self.clone();
        mirror.allocation_caches = caches;
        // A grid binds its catalog once, before its first sync.
        mirror.bridge_recalc_catalog = match (catalog, self.bridge_recalc_catalog.as_ref()) {
            (Some(own), Some(_)) => Some(own),
            (_, live) => live.map(|live| Arc::new((**live).clone())),
        };
        mine.cells.sync_into(&mut theirs.cells);
        mine.overlay_passability
            .sync_into(&mut theirs.overlay_passability);
        mine.native_tmp_draw_heights
            .sync_into(&mut theirs.native_tmp_draw_heights);
        theirs.native_allocated = match (mine.native_allocated.as_mut(), theirs.native_allocated) {
            (Some(own), Some(mut copy)) => {
                own.sync_into(&mut copy);
                Some(copy)
            }
            (Some(own), None) => {
                let mut copy = crate::util::synced::Synced::default();
                own.sync_into(&mut copy);
                Some(copy)
            }
            (None, _) => None,
        };
        mine.radar_color_valid
            .sync_into(&mut theirs.radar_color_valid);
        mine.damaged_radar_metadata
            .sync_into(&mut theirs.damaged_radar_metadata);
        self.put_synced(mine);
        mirror.put_synced(theirs);
        mirror.fork_cell_dummy();
    }
}

impl ResolvedTerrainGrid {
    pub fn from_cells(width: u16, height: u16, cells: Vec<ResolvedTerrainCell>) -> Self {
        Self::from_cells_with_tubes(width, height, cells, Vec::new())
    }

    pub fn from_cells_with_tubes(
        width: u16,
        height: u16,
        cells: Vec<ResolvedTerrainCell>,
        tube_facts: Vec<TubeFact>,
    ) -> Self {
        let tube_native_ids = vec![None; tube_facts.len()];
        let native_tube_indices = cells
            .iter()
            .map(|cell| {
                cell.tube_index
                    .map_or(NativeTubeCellIndex::NONE, |tube_id| {
                        NativeTubeCellIndex::from_registry_ordinal(tube_id.as_usize())
                    })
            })
            .collect();
        let radar_color_valid: Vec<bool> = cells
            .iter()
            .map(|cell| cell.radar_left != [0, 0, 0] || cell.radar_right != [0, 0, 0])
            .collect();
        let damaged_radar_metadata = vec![None; cells.len()];
        Self {
            width,
            height,
            bridge_spans: None,
            level_span: LevelSpan::of_terrain(&cells),
            cells: terrain_cells::TerrainCells::new(cells),
            land_speed_costs: land_speed_cost_profiles(None),
            overlay_passability: Default::default(),
            refuses_deck_edges: false,
            native_tmp_draw_heights: Default::default(),
            shared_cell_dummy: SharedCellDummy::fresh(),
            mutation_epoch: 0,
            track_recalc_clean: TrackRecalcClean::default(),
            zone_types_cleared_by_user_load: false,
            native_allocated: None,
            radar_color_valid: radar_color_valid.into(),
            damaged_radar_metadata: damaged_radar_metadata.into(),
            tube_facts,
            native_tube_indices,
            tube_native_ids,
            clear_tile_id: 0,
            water_tiles: crate::map::rmg::tiles::TileIds::from_keys(&Default::default()),
            tile_registry_len: None,
            tile_burrowing_permissions: None,
            dummy_accepts_smudge: false,
            bridge_set_start: None,
            high_bridge_rim_tiles: None,
            wood_bridge_rim_tiles: Default::default(),
            wood_bridge_set_start: None,
            tile_animations: Vec::new(),
            destroyable_cliff_catalog: None,
            deformation_catalog: None,
            ice_catalog: None,
            deformation_enabled: false,
            bridge_recalc_catalog: None,
            allocation_caches: Default::default(),
        }
    }

    /// Cell486FF0 skips the AllowBurrowing read when Cell+38 is outside the
    /// active tile array; valid indices read the saved TileType+0x305 value.
    pub fn tile_allows_burrowing(&self, tile: i32) -> bool {
        usize::try_from(tile)
            .ok()
            .and_then(|index| self.tile_burrowing_permissions.as_ref()?.get(index))
            .copied()
            .unwrap_or(true)
    }

    /// VERA's future-affecting terrain identity includes the retained flags.
    /// Native Tile ComputeCRC549B70 omits +0x305; this is not that diagnostic.
    pub fn hash_burrowing_permissions(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if let Some(permissions) = &self.tile_burrowing_permissions {
            b"tile-burrowing-permissions-v1".hash(hasher);
            permissions.hash(hasher);
        }
    }

    /// Original4835D5..4835DE indexes the 89EA40 table using retained Land.
    /// The existing TerrainRules owner supplies these rows (the zero row for
    /// an unauthored section); this grid does not parse or independently
    /// mutate rules. A value outside the twelve land types is the unbound
    /// profile, every cost absent.
    pub fn land_speed_costs(&self, land: i32) -> SpeedCostProfile {
        usize::try_from(land)
            .ok()
            .and_then(|index| self.land_speed_costs.get(index))
            .copied()
            .unwrap_or_default()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_land_speed_rules_for_test(&mut self, rules: &TerrainRules) {
        self.land_speed_costs = land_speed_cost_profiles(Some(rules));
    }

    /// `Wall=`/`Crushable=` of the overlay type a `CellClass+0x44` identity
    /// names; `None` for `-1` (`0x00483589`) or a type the bound registry
    /// does not hold.
    pub fn overlay_passability(&self, overlay: i32) -> Option<OverlayPassability> {
        usize::try_from(overlay)
            .ok()
            .and_then(|index| self.overlay_passability.get(index))
            .copied()
    }

    /// Whether CheckCellPassability4834A0 refuses the deck of a bridge cell
    /// without `0x200`. The simulation binds it from its rules every frame.
    pub fn bind_deck_edge_rule(&mut self, refuses: bool) {
        self.refuses_deck_edges = refuses;
    }

    pub fn refuses_deck_edges(&self) -> bool {
        self.refuses_deck_edges
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_overlay_types_for_test(&mut self, registry: &OverlayTypeRegistry) {
        self.overlay_passability = overlay_passability_flags(Some(registry)).into();
    }

    /// Terrain animations to spawn once at map load, in native creation order.
    pub fn tile_animations(&self) -> &[TerrainTileAnimation] {
        &self.tile_animations
    }

    #[inline]
    pub fn slot_count(&self) -> usize {
        self.cells.len()
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn projectile_water_set_base(&self) -> i32 {
        self.water_tiles.water_base
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_projectile_water_set_base(&mut self, base: i32) {
        self.water_tiles.water_base = base;
    }

    /// `CellClass @ 0x004865D0` (the database's HasBridgeOverlay), which
    /// reads only the cell's tile (`+0x38`): a WaterSet, ShorePieces or
    /// waterfall tile ([`TileIds::is_water_shore_or_waterfall`], the one
    /// port). The shared dummy's tile is 0xFFFF.
    ///
    /// Absent bases still describe signed windows: Lunar ShorePieces=-1
    /// admits tiles0..40. PostWarpValidation718AA9 uses this decision after
    /// an entry refusal to choose living sinking rather than C4 destruction.
    ///
    /// [`TileIds::is_water_shore_or_waterfall`]:
    /// crate::map::rmg::tiles::TileIds::is_water_shore_or_waterfall
    pub fn native_cell_is_water_tile(&self, cell: NativeCellIdentity) -> bool {
        self.water_tiles
            .is_water_shore_or_waterfall(self.native_cell_tile_index(cell))
    }

    /// `CellClass @ 0x00485060`: the cell's tile (`+0x38`) is one of the 14
    /// open-water tiles from the theater's WaterSet base (`0x00AA0738`), a
    /// signed window that the -1 base of a theater without one (Lunar) does
    /// not disable: there tiles -1..12 answer true. CellClass vt+0x50
    /// (`0x004867E0`) answers its negation, and Is_Clear_To_Build inlines it
    /// for a Naval building (`0x0047CA0F..0x0047CA25`).
    pub fn native_cell_is_water_set_tile(&self, cell: NativeCellIdentity) -> bool {
        self.tile_is_water_set(self.native_cell_tile_index(cell))
    }

    /// [`Self::native_cell_is_water_set_tile`] on a tile already read from a
    /// cell's `+0x38`.
    pub fn tile_is_water_set(&self, tile: i32) -> bool {
        let base = self.water_tiles.water_base;
        tile >= base && tile < base.wrapping_add(14)
    }

    pub fn current_tile_radar_metadata(&self, rx: u16, ry: u16) -> Option<RadarColorMetadata> {
        let index = self.index(rx, ry)?;
        let cell = self.cells.attributes(index)?;
        if cell.bridge_facts.raw_flags & super::bridge_pavement::DAMAGED_PAVEMENT != 0
            && let Some(metadata) = self
                .damaged_radar_metadata
                .get(index)
                .and_then(Option::as_deref)
        {
            // A non-null invalid native RGB pointer has no available color.
            // Preserve that boundary instead of displaying pristine or gray.
            return metadata.as_ref().ok().copied();
        }
        Some(RadarColorMetadata {
            left: cell.radar_left,
            right: cell.radar_right,
            valid: self.radar_color_valid.get(index).copied().unwrap_or(false),
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_damaged_radar_metadata(
        &mut self,
        rx: u16,
        ry: u16,
        metadata: RadarColorMetadata,
    ) {
        let index = self.index(rx, ry).expect("test damaged-radar cell exists");
        self.damaged_radar_metadata[index] = Some(Box::new(Ok(metadata)));
    }

    #[inline]
    pub fn height(&self) -> u16 {
        self.height
    }

    /// Native GetSubtileDimensions height, not the union image canvas height.
    /// 0x704350 uses the pristine TMP even when a damaged sibling is displayed.
    pub fn native_tmp_draw_height(&self, tile: i32, sub_tile: u8) -> i32 {
        let key = if matches!(tile, -1 | 0xFF | 0xFFFF) {
            (self.clear_tile_id, 0)
        } else if let Ok(tile) = u16::try_from(tile) {
            (tile, sub_tile)
        } else {
            return 30;
        };
        if let Some(heights) = self.native_tmp_draw_heights.get(&key.0) {
            // 0x547165..0x547174 divides by the complete template cell count.
            return heights.subtiles[usize::from(key.1) % heights.subtiles.len()].0;
        }
        // VERA fallback for synthetic/no-assets grids or a missing/invalid
        // registered header (diagnosed once at load). This is not a claim of
        // native behavior for unavailable data; valid production types use
        // their pristine header above, including future live replacements.
        30
    }

    /// Original5471F0 uses the registered pristine head and wraps unsigned11A
    /// modulo its complete template size. No sentinel/ClearTile substitution:
    /// the56E990 caller owns its two explicit sentinel checks. None diagnoses
    /// missing resident input; it is not native's sparse-entry false result.
    pub fn native_tmp_has_damaged_data(&self, tile: i32, sub: u8) -> Option<bool> {
        let tile = u16::try_from(tile).ok()?;
        self.native_tmp_draw_heights
            .get(&tile)
            .map(|head| head.damaged_data(sub))
    }

    /// Tactical480350 pins the pristine file when the native file count is
    /// below two. Keep this distinct from the pristine damaged-data predicate.
    pub fn native_tmp_file_count(&self, tile: i32) -> Option<usize> {
        let tile = u16::try_from(tile).ok()?;
        self.native_tmp_draw_heights
            .get(&tile)
            .map(|head| head.total_file_count)
    }

    pub fn concrete_bridge_set_base(&self) -> i32 {
        self.bridge_set_start.map_or(-1, i32::from)
    }

    /// Cell486750 selects the concrete bridge's first sixteen tile IDs.
    /// It reads neither the bridge occupancy flags nor the wooden tile set.
    /// Mirage746997 uses this predicate for its neighbour Infantry list.
    pub fn native_cell_is_concrete_bridge(&self, cell: NativeCellIdentity) -> bool {
        let base = self.concrete_bridge_set_base();
        let tile = self.native_cell_tile_index(cell);
        base != -1 && tile >= base && tile < base.wrapping_add(16)
    }

    pub fn wood_bridge_set_base(&self) -> i32 {
        self.wood_bridge_set_start.map_or(-1, i32::from)
    }

    pub fn high_bridge_rim_tiles(&self) -> Option<super::bridge_rim_tiles::HighBridgeRimTiles> {
        self.high_bridge_rim_tiles
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_high_bridge_rim_tiles(
        &mut self,
        tiles: super::bridge_rim_tiles::HighBridgeRimTiles,
    ) {
        self.high_bridge_rim_tiles = Some(tiles);
    }

    /// Resolve a cell's presentation tile without rewriting its semantic tile.
    ///
    /// Active YR substitutes the theater ClearTile and sub-tile zero when the
    /// stored IsoTileTypeIndex is absent, the no-tile sentinel, or outside the
    /// active theater registry.
    pub fn presentation_tile(&self, cell: &ResolvedTerrainCell) -> (u16, u8) {
        let positive_out_of_range = self.tile_registry_len.is_some_and(|len| {
            cell.final_tile_index >= 0
                && cell.final_tile_index != 0xFFFF
                && cell.final_tile_index as usize >= len
        });
        if cell.filled_clear || positive_out_of_range {
            return (self.clear_tile_id, 0);
        }
        presentation_tile_parts(
            cell.final_tile_index,
            cell.final_sub_tile,
            self.clear_tile_id,
        )
    }

    #[inline]
    pub fn index(&self, rx: u16, ry: u16) -> Option<usize> {
        if rx < self.width && ry < self.height {
            let index = ry as usize * self.width as usize + rx as usize;
            self.is_allocated(index).then_some(index)
        } else {
            None
        }
    }

    #[inline]
    pub fn cell(&self, rx: u16, ry: u16) -> Option<&ResolvedTerrainCell> {
        self.index(rx, ry).and_then(|i| self.cells.get(i))
    }

    /// A single exact record, including fixed-slot aliases, without borrowing
    /// the entire simulation array for a draw-depth query.
    #[inline]
    pub fn draw_cell_at(&self, index: usize) -> &ResolvedTerrainCell {
        &self.cells[index]
    }

    /// A picture shares every field except the position. Callers supply the
    /// position separately, including when choosing a coordinate-based tile.
    #[inline]
    pub fn draw_attributes(&self, rx: u16, ry: u16) -> Option<&ResolvedTerrainCell> {
        self.cells.attributes(self.index(rx, ry)?)
    }

    /// Dense 8-byte hot terrain projection for real storage `index`.
    #[inline]
    pub fn hot_cell(&self, index: usize) -> HotTerrainCell {
        self.cells.hot_cell(index)
    }

    /// Checked 8-byte hot terrain projection for allocated `(rx, ry)`,
    /// returning `None` on out-of-bounds or sparse/partial terrain grids.
    #[inline]
    pub fn hot_cell_at(&self, rx: u16, ry: u16) -> Option<HotTerrainCell> {
        let index = self.index(rx, ry)?;
        self.cells.get_hot(index)
    }

    /// Hot `(level, slope_type)` lookup for allocated `(rx, ry)` without
    /// touching the cold ~256-byte `ResolvedTerrainCell` record.
    #[inline]
    pub fn ground_fields_at(&self, rx: u16, ry: u16) -> Option<(u8, u8)> {
        let index = self.index(rx, ry)?;
        let hot = self.cells.get_hot(index)?;
        Some((hot.level, hot.slope_type))
    }

    /// Flush any direct non-shadowed cell mutations into the dense hot column.
    pub fn refresh_hot_cells(&mut self) {
        self.cells.refresh_hot();
    }

    /// Whether any cell in the grid may have `LandType::Water` (conservatively
    /// `true` while unrefreshed direct mutations or a cell shadow are active).
    #[inline]
    pub fn has_water(&self) -> bool {
        self.cells.summary().has_water
    }

    /// Single terrain level shared by every cell when the grid is non-empty
    /// and has no sloped cells (`None` when levels vary, slopes exist, or
    /// unrefreshed direct mutations are pending).
    #[inline]
    pub fn uniform_flat_level(&self) -> Option<u8> {
        self.cells.summary().uniform_flat_level()
    }

    /// Whether no pair of real cells can form a cliff (`>= 4` level step)
    /// under either signed or unsigned level rules, and no cell has a
    /// bridge-deck height flag.
    #[inline]
    pub fn no_cliffs(&self) -> bool {
        self.cells.summary().no_cliffs()
    }

    /// Whether every cell shares one flat level with zero slopes and zero
    /// bridge-deck height flags.
    #[inline]
    pub fn uniform_flat_no_cliffs(&self) -> bool {
        self.cells.summary().uniform_flat_no_cliffs()
    }

    /// Whether any cell may carry a structural or anchor bridge-deck flag.
    #[inline]
    pub fn has_bridge_height_flags(&self) -> bool {
        self.cells.summary().any_bridge_height_flag
    }

    /// Whether every cell `(x, y)` inside `[x_min..=x_max] x [y_min..=y_max]`
    /// resolves to a real allocated cell without stamping the shared fallback
    /// cell.
    #[inline]
    pub fn rect_all_allocated(&self, x_min: i32, y_min: i32, x_max: i32, y_max: i32) -> bool {
        if x_min < 0 || y_min < 0 || x_min > x_max || y_min > y_max {
            return false;
        }
        if x_max >= i32::from(self.width) || y_max >= i32::from(self.height) {
            return false;
        }
        if self.native_allocated.is_none() {
            return usize::from(self.width) * usize::from(self.height) <= self.cells.len();
        }
        self.interior_cells().is_some_and(|interior| {
            interior.rect_all_allocated(x_min as u16, y_min as u16, x_max as u16, y_max as u16)
        })
    }

    pub fn radar_color_valid(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .and_then(|index| self.radar_color_valid.get(index))
            .copied()
            .unwrap_or(false)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_radar_color_valid(&mut self, rx: u16, ry: u16, valid: bool) {
        if let Some(index) = self.index(rx, ry)
            && let Some(slot) = self.radar_color_valid.get_mut(index)
        {
            *slot = valid;
        }
    }

    /// What a replay keeps of the cells beside the saved world.
    pub fn replay_cells(&self) -> ReplayCells {
        ReplayCells {
            cells: self.cells().iter().map(ReplayCell::capture).collect(),
            zone_types_cleared_by_user_load: self.zone_types_cleared_by_user_load,
        }
    }

    /// Give a world rebuilt on the same map the cells of the recorded one.
    /// False when they are another map's.
    pub fn resume_replay_cells(&mut self, saved: &ReplayCells) -> bool {
        self.resume_replay_cells_with_blocks(saved, |_, _| {})
    }

    /// Report retained water obstacles to the replay path grid. A removed
    /// overlay can leave its last zone projection until the next cell update.
    /// On water, RecalcZoneType selects WATER before checking wheel speed,
    /// so IMPASSABLE here unambiguously came from an overlay.
    pub fn resume_replay_cells_with_blocks(
        &mut self,
        saved: &ReplayCells,
        mut block: impl FnMut(u16, u16),
    ) -> bool {
        if self.cells.len() != saved.cells.len() {
            return false;
        }
        for (cell, saved) in self.cells.iter_mut().zip(&saved.cells) {
            saved.apply(cell);
            if cell.land_type == LandType::Water.as_index()
                && cell.zone_type == zone_class::IMPASSABLE
                && !cell.overlay_blocks
            {
                cell.overlay_zone_type = Some(zone_class::IMPASSABLE);
                cell.overlay_blocks = true;
                block(cell.rx, cell.ry);
            }
        }
        self.cells.refresh_hot();
        self.zone_types_cleared_by_user_load = saved.zone_types_cleared_by_user_load;
        true
    }

    /// Immutable cells in the grid's established storage order.
    /// Synced in chunks into the presentation copy (see `terrain_cells`).
    #[inline]
    pub fn cells(&self) -> &crate::util::synced::SharedChunks<ResolvedTerrainCell> {
        self.cells.all()
    }

    /// Direct writers can change terrain-object occupation, so the movement
    /// cache must see them even in game builds. A recalc edits a private
    /// copy and publishes its own change notification at the end.
    fn cell_mut(&mut self, rx: u16, ry: u16) -> Option<&mut ResolvedTerrainCell> {
        let idx = self.index(rx, ry)?;
        if !self.cells.is_shadowed(idx) {
            self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
        }
        self.cells.get_mut(idx)
    }

    fn finish_cell_recalc(&mut self) {
        if self.cells.end_shadow() {
            self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
        }
    }

    /// [`Self::cell_mut`] for fixtures outside this module. A fixture may
    /// write any level through it, so the level span becomes
    /// [`LevelSpan::FULL`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn cell_mut_for_test(&mut self, rx: u16, ry: u16) -> Option<&mut ResolvedTerrainCell> {
        self.level_span = LevelSpan::FULL;
        self.cell_mut(rx, ry)
    }

    /// The cell storage, for fixtures that reshape a grid. Does not move
    /// `mutation_epoch`; widens the level span to [`LevelSpan::FULL`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn cells_mut_for_test(
        &mut self,
    ) -> &mut crate::util::synced::SharedChunks<ResolvedTerrainCell> {
        self.level_span = LevelSpan::FULL;
        self.cells.all_mut()
    }

    /// The one writer of a stored cell's level; keeps [`Self::level_span`].
    fn set_cell_level(&mut self, index: usize, level: u8) {
        self.cells[index].level = level;
        self.level_span.widen(level);
    }

    /// Signed bounds for ground and retained bridge projection bases, including
    /// zero. They only widen while the grid lives.
    pub fn level_span(&self) -> LevelSpan {
        debug_assert!(
            (0..self.cells.len()).all(|i| self.level_span.contains(self.hot_cell(i).level)),
            "a cell level was written past set_cell_level"
        );
        self.level_span
    }

    /// Tiles terrain deformation may write at runtime, for the atlas
    /// pre-load; empty without the theater's tiles.
    pub fn deformation_atlas_tiles(&self) -> Vec<u16> {
        self.deformation_catalog
            .as_ref()
            .map_or_else(Vec::new, deformation::DeformationCatalog::tile_ids)
    }

    /// O(1) read of the maintained signed minimum cell level for hot per-entity
    /// queries (same bound checked by [`Self::level_span`]).
    #[inline]
    pub fn level_span_min(&self) -> i8 {
        self.level_span.min
    }

    /// O(1) read of the maintained signed maximum cell level for hot per-entity
    /// queries (same bound checked by [`Self::level_span`]).
    #[inline]
    pub fn level_span_max(&self) -> i8 {
        self.level_span.max
    }

    /// Epoch of mutable cell access; see the field note.
    pub fn mutation_epoch(&self) -> u64 {
        self.mutation_epoch
    }

    /// Monotonic counter bumped whenever any terrain cell chunk is written.
    pub fn cells_writes(&self) -> u64 {
        self.cells.writes()
    }

    /// Whether this terrain grid has a resident bridge recalc catalog loaded.
    #[inline]
    pub fn has_bridge_recalc_catalog(&self) -> bool {
        self.bridge_recalc_catalog.is_some()
    }

    /// Whether `recalculate_track_cell` has already reconciled `index` as a
    /// fixed point for `stamp` and `overlay`.
    #[inline]
    pub fn is_track_recalc_clean(
        &self,
        stamp: TrackRecalcStamp,
        index: usize,
        overlay: FinalizedOverlayCell,
    ) -> bool {
        self.track_recalc_clean.is_clean(stamp, index, overlay)
    }

    /// Record `index` as clean for `stamp` and `overlay` after a fixed-point
    /// `recalculate_track_cell`.
    pub fn mark_track_recalc_clean(
        &mut self,
        stamp: TrackRecalcStamp,
        index: usize,
        overlay: FinalizedOverlayCell,
    ) {
        let len = self.cells.len();
        self.track_recalc_clean
            .mark_clean(stamp, index, len, overlay);
    }

    pub fn apply_dynamic_cell_state(
        &mut self,
        rx: u16,
        ry: u16,
        state: &DynamicTerrainCellState,
    ) -> bool {
        let Some(index) = self.index(rx, ry) else {
            return false;
        };
        // Scalar-only updates (including56E990 pavement) keep the exact
        // resident TMP entry and its sparse/valid damaged sibling metadata.
        // A changed entry reconstructs independent presentation inputs from
        // the resident catalog, including sparse/error damaged radar results.
        let same_entry = self.cells[index].final_tile_index == state.final_tile_index
            && self.cells[index].final_sub_tile == state.final_sub_tile
            && self.cells[index].variant == state.variant;
        let before = (!same_entry && self.bridge_recalc_catalog.is_some())
            .then(|| self.cells[index].clone());
        state.apply(&mut self.cells[index]);
        self.set_cell_level(index, state.level);
        if let Some(base) = self.cells[index].retained_high_bridge_base_level() {
            self.level_span.widen(base);
        }
        if !same_entry {
            if let Some(before) = before {
                if let Err(error) = self.refresh_saved_cell_presentation(index) {
                    // The restored level was in the span, which never narrows.
                    self.cells[index] = before;
                    log::error!("terrain snapshot presentation unavailable at {rx},{ry}: {error}");
                    return false;
                }
            } else {
                self.radar_color_valid[index] = true;
                self.damaged_radar_metadata[index] = None;
            }
        }
        self.cells.refresh_hot();
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = &ResolvedTerrainCell> {
        self.cells
            .iter()
            .enumerate()
            .filter_map(|(index, cell)| self.is_allocated(index).then_some(cell))
    }

    /// A loaded map has an allocation mask for its Size diamond. Rectangular
    /// terrain grids have no such boundary, even if a local view is set.
    #[inline]
    pub fn has_size_diamond(&self) -> bool {
        self.native_allocated.is_some()
    }

    /// Whether the cell at storage `index` is allocated, one [`Self::iter`]
    /// yields.
    #[inline]
    pub fn is_allocated(&self, index: usize) -> bool {
        self.native_allocated
            .as_ref()
            .is_none_or(|mask| mask.get(index).copied().unwrap_or(false))
    }

    /// A destroyed span can leave just its ramps. Check these at load
    /// so repairing one never triggers the first bridge color upload.
    pub fn has_high_bridge_tiles(&self) -> bool {
        self.has_bridge_height_flags()
            || self.tile_attributes().any(|(_, cell)| {
                self.high_bridge_tile_offset(cell).is_some()
                    || self.high_bridge_rim_tiles.is_some_and(|tiles| {
                        tiles.is_ramp(cell.final_tile_index, cell.final_sub_tile)
                    })
            })
    }

    /// Return the cell's zero-based slot in the first sixteen tiles of either
    /// active high-bridge set. Concrete wins if malformed theater data makes
    /// the two ranges overlap, matching the engine's predicate order.
    pub fn high_bridge_tile_offset(&self, cell: &ResolvedTerrainCell) -> Option<usize> {
        let tile_id = u16::try_from(cell.final_tile_index).ok()?;
        [self.bridge_set_start, self.wood_bridge_set_start]
            .into_iter()
            .flatten()
            .find_map(|start| {
                let offset = u32::from(tile_id).checked_sub(u32::from(start))?;
                (offset < 16).then_some(offset as usize)
            })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_high_bridge_set_starts(
        &mut self,
        bridge_set_start: Option<u16>,
        wood_bridge_set_start: Option<u16>,
    ) {
        self.bridge_set_start = bridge_set_start;
        self.wood_bridge_set_start = wood_bridge_set_start;
    }
}

impl crate::map::terrain::TacticalCellLookup for ResolvedTerrainGrid {
    fn bridge_spans(&self) -> Option<&crate::map::bridge_spans::BridgeSpans> {
        ResolvedTerrainGrid::bridge_spans(self)
    }

    fn max_cell_level(&self) -> i8 {
        self.level_span().max
    }

    fn min_cell_level(&self) -> i8 {
        self.level_span().min
    }

    fn cell_level(&self, rx: u16, ry: u16) -> Option<u8> {
        // Original6D6753 reads the current candidate, not a load-time level.
        self.cell(rx, ry).map(|cell| cell.level)
    }

    fn corrected_bridge_base_level(&self, rx: u16, ry: u16) -> Option<u8> {
        self.corrected_high_bridge_base_level((rx, ry))
    }

    fn bridge_cell(&self, rx: u16, ry: u16) -> Option<crate::map::terrain::TacticalBridgeCell> {
        let facts = &self.cell(rx, ry)?.bridge_facts;
        // Original6D6760/6D6793 reads raw100/800, independent of inferred
        // topology or deck-walkability. Collapse and restore already update
        // this authoritative cell word; retaining a second map makes it stale.
        // Executed reader: tools/bridge_click_state_oracle/README.md.
        Some(crate::map::terrain::TacticalBridgeCell {
            structural: facts.has_structural_bridge(),
            direction_zero: facts.has_flag(crate::map::bridge_facts::BRIDGE_FLAG_DIRECTION_ZERO),
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ResolvedTerrainCell {
    /// A clear, level, walkable cell for focused terrain fixtures. Mirrors the
    /// template the terrain-object tests build by hand; `zone_type` and the
    /// overlay fields are the knobs a test turns.
    pub fn clear_for_test(rx: u16, ry: u16) -> Self {
        let speed_costs = SpeedCostProfile {
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..Default::default()
        };
        Self {
            tileset_index: None,
            speed_costs,
            base_speed_costs: speed_costs,
            ..test_clear_cell(rx, ry)
        }
    }
}

#[cfg(all(test, tests_map))]
mod mutation_epoch_tests {
    use super::*;

    #[test]
    fn only_a_published_recalc_invalidates_movement_reads() {
        let mut grid =
            ResolvedTerrainGrid::from_cells(1, 1, vec![ResolvedTerrainCell::clear_for_test(0, 0)]);
        let before = (grid.mutation_epoch(), grid.cells_writes());
        let level = grid.cells()[0].level;
        grid.cells.begin_shadow(0);
        grid.cell_mut(0, 0).unwrap().level = level.wrapping_add(1);
        grid.cell_mut(0, 0).unwrap().level = level;
        grid.finish_cell_recalc();
        assert_eq!((grid.mutation_epoch(), grid.cells_writes()), before);

        grid.cells.begin_shadow(0);
        grid.cell_mut(0, 0).unwrap().level = level.wrapping_add(1);
        grid.cell_mut(0, 0).unwrap().level = level.wrapping_add(2);
        grid.finish_cell_recalc();
        assert_eq!(grid.mutation_epoch(), before.0 + 1);
        assert_eq!(grid.cells_writes(), before.1 + 1);
        assert_eq!(grid.hot_cell(0).level, level.wrapping_add(2));
    }

    /// The production terrain-object writer must move the epoch the movement
    /// blocker-plane cache keys on. `set_terrain_object_occupation` is compiled
    /// identically in game and test builds, so this covers the shipped path.
    #[test]
    fn terrain_object_occupation_writer_moves_the_mutation_epoch() {
        let mut grid =
            ResolvedTerrainGrid::from_cells(1, 1, vec![ResolvedTerrainCell::clear_for_test(0, 0)]);
        let before = grid.mutation_epoch();
        grid.set_terrain_object_occupation((0, 0), Some(1));
        grid.set_terrain_object_minimap_color((0, 0), Some([12, 34, 56]));
        assert!(
            grid.mutation_epoch() > before,
            "occupation write must bump the epoch"
        );
        assert!(grid.cell(0, 0).unwrap().terrain_object_blocks);
        let marked = grid.mutation_epoch();
        grid.set_terrain_object_occupation((0, 0), None);
        assert_eq!(
            grid.cell(0, 0).unwrap().terrain_object_minimap_color,
            None,
            "clearing the occupant clears its radar color"
        );
        assert!(
            grid.mutation_epoch() > marked,
            "occupation clear must bump the epoch"
        );
        // A miss leaves the epoch alone.
        let stable = grid.mutation_epoch();
        grid.set_terrain_object_occupation((5, 5), Some(1));
        assert_eq!(grid.mutation_epoch(), stable);
    }

    /// Phobos `IsPassable` keeps the Terrain in the cell but zeroes its bits
    /// (`0x71C110`), and the cell reads as completely passable (`0x483DDF`).
    /// `RecalcZoneType @ 0x00483C80` still files the cell under Building,
    /// because that column comes from the Terrain pointer and not its dword;
    /// only the passability readers consult the zeroed bits.
    #[test]
    fn zero_terrain_occupation_keeps_the_building_zone_but_stops_blocking() {
        let mut grid =
            ResolvedTerrainGrid::from_cells(1, 1, vec![ResolvedTerrainCell::clear_for_test(0, 0)]);
        let land_zone = grid.cell(0, 0).unwrap().zone_type;
        assert_eq!(land_zone, zone_class::GROUND);

        grid.set_terrain_object_occupation((0, 0), Some(0));
        let cell = grid.cell(0, 0).unwrap();
        assert_eq!(
            cell.terrain_object_occupation,
            Some(0),
            "the cell must still report a Terrain for the radar colour"
        );
        assert!(!cell.terrain_object_blocks);
        assert!(!cell.ground_walk_blocked);
        assert_eq!(cell.zone_type, zone_class::BUILDING);

        grid.set_terrain_object_occupation((0, 0), Some(4));
        assert_eq!(grid.cell(0, 0).unwrap().zone_type, zone_class::BUILDING);
        grid.set_terrain_object_occupation((0, 0), Some(7));
        assert_eq!(grid.cell(0, 0).unwrap().zone_type, zone_class::WALL);
    }

    #[test]
    fn hot_cell_at_returns_none_on_partial_grid_without_panicking() {
        let grid =
            ResolvedTerrainGrid::from_cells(4, 4, vec![ResolvedTerrainCell::clear_for_test(0, 0)]);
        assert!(grid.hot_cell_at(0, 0).is_some());
        assert!(grid.hot_cell_at(3, 3).is_none());
        assert!(grid.hot_cell_at(4, 0).is_none());
    }
}

#[cfg(all(test, tests_map))]
mod level_span_tests {
    use super::*;

    /// Presentation windows project with the span, so a raw native level
    /// store above every built level (Cell+11B, 568E40) must widen it, and a
    /// signed-negative byte must reach its minimum.
    #[test]
    fn native_level_write_beyond_the_built_levels_widens_the_span() {
        let mut grid = test_grid(2, 1, |rx, ry| ResolvedTerrainCell {
            level: 2,
            ..test_flat_cell(rx, ry)
        });
        assert_eq!(grid.level_span(), LevelSpan { min: 0, max: 2 });
        let cell = grid.native_cell_identity((1, 0));
        grid.write_native_cell_level(cell, 9);
        assert_eq!(grid.level_span(), LevelSpan { min: 0, max: 9 });
        grid.write_native_cell_level(cell, 0xF8);
        assert_eq!(grid.level_span(), LevelSpan { min: -8, max: 9 });
    }
}
