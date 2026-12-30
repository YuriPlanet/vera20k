//! Firestorm ice, world half (docs/en/ts-ice.md). The terrain half
//! (`map::resolved_terrain::ice`) knows the theater's ice tiles and writes
//! them; this owner runs Firestorm 2.0's chain over them with the Scenario
//! stream (cracking, breaking, the neighbour updates, growth and
//! solidifying) and publishes what changed to navigation, the radar and the
//! save. Every entry does nothing unless the map runs ice
//! ([`ResolvedTerrainGrid::ice_tiles`]), which stands in for Firestorm's
//! SNOW theater test (Scenario+0x7FC == 1): no draw, timer or hash input.
//!
//! [`ResolvedTerrainGrid::ice_tiles`]: crate::map::resolved_terrain::ResolvedTerrainGrid::ice_tiles

mod charges;
pub(super) use charges::IceCharges;
pub(crate) use charges::{plant_ice_charge, supports_ice_charge};

use super::{FrameEffects, SimSoundEvent, Simulation, UninitContext};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::DynamicTerrainCells;
use crate::map::resolved_terrain::IceTiles;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{CellObjectMember, VEHICLE_OCCUPATION_BIT};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_content::cell_has_bridge_head;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::sim_navigation_rebuild::{NavigationRequests, publish_recalculated_cells};
use crate::sim::world::sinking::begin_ice_sinking;
use crate::util::fixed_math::SimFixed;

/// A crack, an opening, or its new ice waiting for the next transition.
/// The saved terrain tile identifies the phase. There is only one timer
/// per recovering cell when variable strength is enabled.
/// An entry of Firestorm 2.0
/// MapClass+0x14C, appended by Crack_Ice (0x52073d..0x52079a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CrackedIce {
    cell: (i16, i16),
    /// Last frame in the current phase. Solidify waits until it has passed.
    frame: i32,
}

impl CrackedIce {
    #[cfg(any(test, feature = "test-support"))]
    pub const fn new_for_test(cell: (i16, i16), frame: i32) -> Self {
        Self { cell, frame }
    }
}

/// Adjacent_Cell's offsets (Firestorm 2.0 0x4578e0, table 0x761128): north,
/// then clockwise.
const ADJACENT: [(i16, i16); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

/// Edge_Ice's neighbours and mask bits (0x51fc12..0x51ffb2): north-east 1,
/// east 2, south-east 4, south 8, south-west 0x10, west 0x20, north-west
/// 0x40, north 0x80.
const EDGE_NEIGHBOURS: [((i16, i16), usize); 8] = [
    ((1, -1), 0x01),
    ((1, 0), 0x02),
    ((1, 1), 0x04),
    ((0, 1), 0x08),
    ((-1, 1), 0x10),
    ((-1, 0), 0x20),
    ((-1, -1), 0x40),
    ((0, -1), 0x80),
];

/// Edge_Ice's piece by solid-neighbour mask, Firestorm 2.0 table 0x6d3c04:
/// -1 open water, -2 piece 15.
#[rustfmt::skip]
const EDGE_PIECE: [i8; 256] = [
    -1, 33, 2, 2, 34, 37, 2, 2, 4, 26, 6, 6, 4, 26, 6, 6,
    35, 45, 17, 17, 38, 41, 17, 17, 4, 26, 6, 6, 4, 26, 6, 6,
    8, 21, 10, 10, 27, 31, 10, 10, 12, 23, 14, 14, 12, 23, 14, 14,
    8, 21, 10, 10, 27, 31, 10, 10, 12, 23, 14, 14, 12, 23, 14, 14,
    32, 36, 25, 25, 44, 40, 25, 25, 19, 30, 20, 20, 19, 30, 20, 20,
    39, 43, 29, 29, 42, 46, 29, 29, 19, 30, 20, 20, 19, 30, 20, 20,
    8, 21, 10, 10, 27, 31, 10, 10, 12, 23, 14, 14, 12, 23, 14, 14,
    8, 21, 10, 10, 27, 31, 10, 10, 12, 23, 14, 14, 12, 23, 14, 14,
    1, 1, 3, 3, 16, 16, 3, 3, 5, 5, 7, 7, 5, 5, 7, 7,
    24, 24, 18, 18, 28, 28, 18, 18, 5, 5, 7, 7, 5, 5, 7, 7,
    9, 9, 11, 11, 22, 22, 11, 11, 13, 13, -2, -2, 13, 13, -2, -2,
    9, 9, 11, 11, 22, 22, 11, 11, 13, 13, -2, -2, 13, 13, -2, -2,
    1, 1, 3, 3, 16, 16, 3, 3, 5, 5, 7, 7, 5, 5, 7, 7,
    24, 24, 18, 18, 28, 28, 18, 18, 5, 5, 7, 7, 5, 5, 7, 7,
    9, 9, 11, 11, 22, 22, 11, 11, 13, 13, -2, -2, 13, 13, -2, -2,
    9, 9, 11, 11, 22, 22, 11, 11, 13, 13, -2, -2, 13, 13, -2, -2,
];

/// Break_Ice's footprint step by the breaker's facing eighth, then 8 for an
/// explosion (table 0x8058e0). Rows 1, 3 and 6 repeat their neighbours and
/// none points north-west twice, as Firestorm fills it; with no breaker
/// every corner of the 2x2 footprint is the hit cell.
const BREAK_STEP: [(i16, i16); 9] = [
    (1, -1),
    (1, -1),
    (1, 1),
    (1, 1),
    (1, 1),
    (-1, 1),
    (-1, 1),
    (-1, -1),
    (0, 0),
];

fn offset((x, y): (i16, i16), (dx, dy): (i16, i16)) -> (i16, i16) {
    (x.wrapping_add(dx), y.wrapping_add(dy))
}

/// The four sides Update_Ice and Edge_Ice smooth, in their order: north,
/// south, east, west.
fn sides(coord: (i16, i16)) -> [(i16, i16); 4] {
    [(0, -1), (0, 1), (1, 0), (-1, 0)].map(|step| offset(coord, step))
}

/// A facing's eighth, `((facing >> 12) + 1) >> 1 & 7` (Break_Ice
/// 0x520962..0x52096f, UnitClass::AI 0x64e0a0..0x64e0ad).
pub(super) fn facing_eighth(facing: u16) -> usize {
    ((usize::from(facing >> 12) + 1) >> 1) & 7
}

/// What an explosion's or unit arrival's ice chain ([`explosion_ice`],
/// [`unit_arrival_ice_start`]) leaves
/// for [`Simulation::finish_explosion_ice`]: its run, and whether the ice
/// broke.
#[must_use = "drain call follow-ups then call finish_explosion_ice"]
pub(crate) struct ExplosionIce {
    run: IceRun,
    broke: bool,
}

impl ExplosionIce {
    pub(crate) fn broke(&self) -> bool {
        self.broke
    }
}

/// One ice chain's records, from its caller's clear of the dirty list to
/// its publication.
struct IceRun {
    tiles: IceTiles,
    individual_recovery: bool,
    thin_tile: Option<i32>,
    /// MapClass+0xDC, the coordinates Recalc_Ice recalculates. Update_Ice,
    /// Smooth and Edge move each one they touch to its end. Every caller
    /// that runs Recalc_Ice clears it first, so it never outlives a run.
    dirty: Vec<(i16, i16)>,
    /// Real cells whose tile changed.
    changed: Vec<(u16, u16)>,
    /// Real cells Recalc_Attributes (0x4531b0) ran on.
    recalced: Vec<(u16, u16)>,
    /// Recalc_Ice ran, with its whole zone rebuild.
    zones: bool,
}

impl IceRun {
    fn new(tiles: IceTiles, rules: &RuleSet) -> Self {
        let ice = &rules.general.ice;
        Self {
            tiles,
            individual_recovery: ice.variable_strength,
            thin_tile: (ice.variable_strength && ice.thin_ice_frames > 0)
                .then(|| tiles.thin_ice_tile()),
            dirty: Vec::new(),
            changed: Vec::new(),
            recalced: Vec::new(),
            zones: false,
        }
    }

    /// DynamicVector Delete then Add: `coord` moves to the end.
    fn touch(&mut self, coord: (i16, i16)) {
        if let Some(index) = self.dirty.iter().position(|&dirty| dirty == coord) {
            self.dirty.remove(index);
        }
        self.dirty.push(coord);
    }

    fn note(cells: &mut Vec<(u16, u16)>, cell: (u16, u16)) {
        if !cells.contains(&cell) {
            cells.push(cell);
        }
    }
}

/// The solidify list joins the world hash only while it holds a crack,
/// so a game without ice hashes as before.
pub(super) fn hash_ice_cracks(
    ice_cracks: &Vec<crate::sim::world::ice::CrackedIce>,
    hasher: &mut impl std::hash::Hasher,
) {
    use std::hash::Hash;
    if !ice_cracks.is_empty() {
        b"ice-cracks-v1".hash(hasher);
        ice_cracks.hash(hasher);
    }
}

pub fn ice_tiles(terrain: Option<&ResolvedTerrainGrid>) -> Option<IceTiles> {
    terrain?.ice_tiles()
}

/// Cell+0x28 through the Map lookup.
fn ice_tile(resolved_terrain: Option<&ResolvedTerrainGrid>, coord: (i16, i16)) -> i32 {
    resolved_terrain.map_or(IceTiles::DUMMY_TILE, |terrain| terrain.ice_tile_at(coord))
}

/// RandomIceSet 0x4f89b0: one Scenario `Random_Pick(0, 2)` for an ice
/// family's first tile.
fn random_ice_set(rng: &mut SimRng, tiles: IceTiles) -> i32 {
    tiles.ice[rng.next_range_u32_inclusive(0, 2) as usize]
}

/// A tile write alone, as the shore arm, Grow and Solidify make it.
fn write_ice_tile(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
    tile: i32,
) {
    if let Some(cell) = resolved_terrain
        .as_mut()
        .and_then(|terrain| terrain.set_ice_tile(coord, tile, false))
    {
        IceRun::note(&mut run.changed, cell);
    }
}

/// Recalc_Attributes 0x4531b0 on the cell at `coord`.
fn recalc_ice_at(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
) {
    if let Some(cell) = resolved_terrain
        .as_mut()
        .and_then(|terrain| terrain.recalc_ice_cell(coord))
    {
        IceRun::note(&mut run.recalced, cell);
    }
}

/// Tile, sub-tile 0 and Recalc_Attributes, as Smooth, Edge, Crack and
/// Break stamp a cell.
fn stamp_ice(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
    tile: i32,
) {
    if let Some(cell) = resolved_terrain
        .as_mut()
        .and_then(|terrain| terrain.set_ice_tile(coord, tile, true))
    {
        IceRun::note(&mut run.changed, cell);
        recalc_ice_at(resolved_terrain, run, coord);
    }
}

/// Smooth_Ice 0x51ef90 (its include-cracked argument is zero at every
/// caller): solid or smoothed ice takes the piece for its open sides
/// (north 1, east 2, south 4, west 8), base + 1 + mask, or a plain base
/// with none open, from a random family unless it already has it.
fn smooth_ice(
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
) {
    let tiles = run.tiles;
    let tile = ice_tile(resolved_terrain.as_ref(), coord);
    // Neighbour changes must not harden new ice ahead of its deadline.
    if Some(tile) == run.thin_tile || !tiles.smooth_eligible(tile) {
        return;
    }
    let mask = [((0, -1), 1), ((1, 0), 2), ((0, 1), 4), ((-1, 0), 8)]
        .into_iter()
        .filter(|&(step, _)| {
            tiles.smooth_open(ice_tile(resolved_terrain.as_ref(), offset(coord, step)))
        })
        .fold(0, |mask, (_, bit)| mask | bit);
    // A lone solid cell has four open sides. Base + 1 + 15 aliases
    // cracked ice, which would leave it permanently weak with no timer.
    let mask = if run.individual_recovery && mask == 15 {
        0
    } else {
        mask
    };
    if tiles.smooth_settled(tile, mask) {
        return;
    }
    let draw = random_ice_set(rng, tiles);
    stamp_ice(
        resolved_terrain,
        run,
        coord,
        draw + mask + i32::from(mask != 0),
    );
    run.touch(coord);
}

/// Edge_Ice 0x51fb30: water or an edge piece takes the piece table
/// 0x6d3c04 gives for its solid neighbours. Open water (-1) is
/// restamped from a random family even when it already is; another
/// piece keeps an Ice1 or Ice2 tile that has it (not Ice3) and otherwise
/// smooths the four sides after the stamp.
fn edge_ice(
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
) {
    let tiles = run.tiles;
    let tile = ice_tile(resolved_terrain.as_ref(), coord);
    if !tiles.edge_eligible(tile) {
        return;
    }
    let mask = EDGE_NEIGHBOURS
        .into_iter()
        .filter(|&(step, _)| {
            tiles.edge_solid(ice_tile(resolved_terrain.as_ref(), offset(coord, step)))
        })
        .fold(0, |mask, (_, bit)| mask | bit);
    let piece = match EDGE_PIECE[mask] {
        -2 => 15,
        piece => i32::from(piece),
    };
    if piece < 0 {
        let draw = random_ice_set(rng, tiles);
        stamp_ice(resolved_terrain, run, coord, draw + 0x3f);
        run.touch(coord);
        return;
    }
    let [ice1, ice2, _] = tiles.ice;
    if tile == ice1 + 0x10 + piece || tile == ice2 + 0x10 + piece {
        return;
    }
    let draw = random_ice_set(rng, tiles);
    stamp_ice(resolved_terrain, run, coord, draw + 0x10 + piece);
    run.touch(coord);
    for side in sides(coord) {
        smooth_ice(rng, resolved_terrain, run, side);
    }
}

/// Update_Ice 0x51eb40 (its RMG argument is zero at every caller, so
/// the arm at 0x51f520 never runs): solid ice beside shore becomes
/// Ice1's first edge piece (tile alone); the four sides are smoothed
/// after the cell itself unless it is solid ice; then the cell is
/// smoothed or edged and its eight neighbours edged.
fn update_ice(
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
) {
    let tiles = run.tiles;
    let mut tile = ice_tile(resolved_terrain.as_ref(), coord);
    run.touch(coord);
    if !run.individual_recovery
        && tiles.is_base(tile)
        && [0, 2, 4, 6].into_iter().any(|dir| {
            tiles.is_shore(ice_tile(
                resolved_terrain.as_ref(),
                offset(coord, ADJACENT[dir]),
            ))
        })
    {
        tile = tiles.ice[0] + 0x11;
        write_ice_tile(resolved_terrain, run, coord, tile);
    }
    let base = tiles.is_base(tile);
    if base {
        for side in sides(coord) {
            smooth_ice(rng, resolved_terrain, run, side);
        }
    }
    if tiles.is_smoothed_family(tile) {
        smooth_ice(rng, resolved_terrain, run, coord);
    } else if tiles.is_edge_piece(tile) {
        edge_ice(rng, resolved_terrain, run, coord);
    }
    if !base {
        for side in sides(coord) {
            smooth_ice(rng, resolved_terrain, run, side);
        }
    }
    for step in ADJACENT {
        edge_ice(rng, resolved_terrain, run, offset(coord, step));
    }
}

/// Recalc_Ice 0x52c580: Recalc_Attributes on each dirty cell, newest
/// first, then the zone rebuild (0x514a70) and its per-cell pass
/// (0x52bdb0), which publication runs as one navigation rebuild.
fn recalc_ice(resolved_terrain: &mut Option<ResolvedTerrainGrid>, run: &mut IceRun) {
    let dirty = std::mem::take(&mut run.dirty);
    for &coord in dirty.iter().rev() {
        recalc_ice_at(resolved_terrain, run, coord);
    }
    run.zones = true;
}

/// Crack_Ice 0x520670: cracked ice breaks (Break_Ice); ice up to the
/// last smoothed piece cracks to a random family's 0x10, waits
/// `IceSolidifyFrameTime=` frames in the solidify list and plays one of
/// `IceCrackSounds=` (a raw Scenario draw modulo their count) at full
/// volume, not placed on the map. Returns Break_Ice's result; a crack
/// alone returns false.
fn crack_ice(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    rng: &mut SimRng,
    sound_events: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    map: &mut WorldMap,
    binary_frame: u32,
    run: &mut IceRun,
    rules: &RuleSet,
    cell: (u16, u16),
    breaker: Option<u64>,
) -> bool {
    if breaker.is_some_and(|id| entities.on_bridge(id)) {
        return false;
    }
    let tiles = run.tiles;
    let coord = (cell.0 as i16, cell.1 as i16);
    let tile = ice_tile(map.resolved_terrain.as_ref(), coord);
    if tiles.is_cracked(tile) || Some(tile) == run.thin_tile {
        return break_ice(
            entities,
            call_follow_ups,
            rng,
            map,
            binary_frame,
            run,
            cell,
            breaker,
            rules,
        );
    }
    if !tiles.is_crackable(tile) {
        return false;
    }
    let draw = random_ice_set(&mut *rng, tiles);
    stamp_ice(&mut map.resolved_terrain, run, coord, draw + 0x10);
    update_ice(&mut *rng, &mut map.resolved_terrain, run, coord);
    recalc_ice_at(&mut map.resolved_terrain, run, coord);
    let frame = (binary_frame as i32).wrapping_add(rules.general.ice.solidify_frame_time);
    map.ice_cracks.push(CrackedIce { cell: coord, frame });
    let sounds = &rules.general.ice.crack_sounds;
    if !sounds.is_empty() {
        let pick = rng.next_u32() % sounds.len() as u32;
        sound_events.emit(SimSoundEvent::VocCentered {
            sound_id: rules.sound_name(&sounds[pick as usize]),
        });
    }
    false
}

/// Start the recovery delay when the cell opens. Never convert a permanent
/// water cell to ice or inherit the deadline of an earlier hairline crack.
fn open_ice_cell(
    map: &mut WorldMap,
    rng: &mut SimRng,
    run: &mut IceRun,
    coord: (i16, i16),
    binary_frame: u32,
    rules: &RuleSet,
) {
    // This can run after the charge pass, with regrowth before the next
    // one. Remove a charge at the moment it loses its support.
    map.ice_charges.dislodge(coord);
    let ice = &rules.general.ice;
    if ice.variable_strength
        && run
            .tiles
            .is_smoothed_family(ice_tile(map.resolved_terrain.as_ref(), coord))
    {
        map.ice_cracks.retain(|entry| entry.cell != coord);
        let can_grow = map
            .resolved_terrain
            .as_ref()
            .and_then(|terrain| terrain.cell(coord.0 as u16, coord.1 as u16))
            .is_some_and(|cell| cell.legacy_ice_byte != 0);
        if can_grow && ice.growth_rate.is_finite() && ice.growth_rate > 0.0 {
            let total = crate::rules::ruleset::native_minutes_to_frames(ice.growth_rate).max(1);
            let delay = total - ice.thin_ice_frames.min(total);
            map.ice_cracks.push(CrackedIce {
                cell: coord,
                frame: (binary_frame as i32).wrapping_add(delay),
            });
        }
    }
    let draw = random_ice_set(rng, run.tiles);
    stamp_ice(&mut map.resolved_terrain, run, coord, draw + 0x12);
    update_ice(rng, &mut map.resolved_terrain, run, coord);
    recalc_ice_at(&mut map.resolved_terrain, run, coord);
}

/// Break_Ice 0x520870: the 2x2 footprint from the hit cell, stepping
/// along the breaker's facing eighth (table 0x8058e0; an explosion's
/// footprint is the hit cell four times), breaks when all four cells
/// hold water or ice. Each cell is stamped with a random family's broken
/// piece 0x12, then each one's occupants go under: the occupant passes
/// are its last act, so they wait for the caller as
/// [`CallFollowUp::SinkIce`] notes. A breaker on a bridge breaks
/// nothing.
///
/// [`CallFollowUp::SinkIce`]: crate::sim::world::CallFollowUp::SinkIce
fn break_ice(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    rng: &mut SimRng,
    map: &mut WorldMap,
    binary_frame: u32,
    run: &mut IceRun,
    cell: (u16, u16),
    breaker: Option<u64>,
    rules: &RuleSet,
) -> bool {
    let row = match breaker {
        Some(id) => {
            let Some(status) = entities.status(id) else {
                return false;
            };
            // RESIDUAL: Techno vt+0xBC (0x5870a0) also refuses a unit
            // off a bridge whose centre stands over three levels above
            // its coordinate's ground on a bridge cell; OnBridge stands
            // in for it.
            if status.on_bridge() {
                return false;
            }
            facing_eighth(entities.body_facing_current(id, binary_frame).unwrap_or(0))
        }
        None => 8,
    };
    let (dx, dy) = BREAK_STEP[row];
    let origin = (cell.0 as i16, cell.1 as i16);
    let mut footprint: Vec<(i16, i16)> = (0..2i16)
        .flat_map(|i| {
            (0..2i16).map(move |j| offset(origin, (i.wrapping_mul(dx), j.wrapping_mul(dy))))
        })
        .collect();
    if !footprint.iter().all(|&coord| {
        run.tiles
            .breakable(ice_tile(map.resolved_terrain.as_ref(), coord))
    }) {
        // Both a successful roll and a guaranteed break can open the
        // occupied cell at a bank. Legacy maps need the full footprint.
        if !run.individual_recovery
            || !run
                .tiles
                .is_smoothed_family(ice_tile(map.resolved_terrain.as_ref(), origin))
        {
            return false;
        }
        footprint.truncate(1);
    }
    for &coord in &footprint {
        open_ice_cell(map, rng, run, coord, binary_frame, rules);
    }
    for &coord in &footprint {
        call_follow_ups.push(crate::sim::world::CallFollowUp::SinkIce { cell: coord });
    }
    true
}

impl Simulation {
    /// Cut a single connected lane as the hull crosses each cell, even on
    /// bends that do not receive a full arrival callback.
    pub fn cut_ship_channel(
        &mut self,
        id: u64,
        previous: (u16, u16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if !rules.general.ice.ship_channels {
            return;
        }
        let Some(tiles) = ice_tiles(self.map.resolved_terrain.as_ref()) else {
            return;
        };
        let Some((ship, status)) = self.substrate.entities.get_with_status(id) else {
            return;
        };
        let Some(ty) = self.object_type(ship.type_ref(), rules) else {
            return;
        };
        if !rules.general.ice.is_icebreaker(ty)
            || !status.is_object_alive()
            || status.on_bridge()
        {
            return;
        }
        let centre = (ship.position.rx() as i16, ship.position.ry() as i16);
        let from = (previous.0 as i16, previous.1 as i16);
        if centre == from {
            return;
        }
        let tile_at = |cell| ice_tile(self.map.resolved_terrain.as_ref(), cell);
        let entered = tile_at(centre);
        let cut_centre = tiles.is_smoothed_family(entered);
        if !cut_centre && !tiles.edge_eligible(entered) {
            return;
        }
        // Keep the water joined along shared sides. A diagonal needs just
        // one elbow, including when the bow reaches an existing pool. Reuse
        // open water first, then prefer unoccupied ice in stable map order.
        let elbow = if centre.0.abs_diff(from.0) == 1 && centre.1.abs_diff(from.1) == 1 {
            let corners = [(from.0, centre.1), (centre.0, from.1)];
            if corners
                .iter()
                .any(|&cell| tiles.edge_eligible(tile_at(cell)))
            {
                None
            } else {
                corners
                    .into_iter()
                    .filter(|&cell| tiles.is_smoothed_family(tile_at(cell)))
                    .min_by_key(|&(x, y)| {
                        let empty = self.substrate.occupancy.is_empty_on_layer(
                            x as u16,
                            y as u16,
                            MovementLayer::Ground,
                        );
                        (!empty, x, y)
                    })
            }
        } else {
            None
        };
        if !cut_centre && elbow.is_none() {
            return;
        }
        let mut run = IceRun::new(tiles, rules);
        for cell in elbow.into_iter().chain(cut_centre.then_some(centre)) {
            open_ice_cell(
                &mut self.map,
                &mut self.scenario_rng,
                &mut run,
                cell,
                self.session.binary_frame(),
                rules,
            );
            self.substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::SinkIce { cell });
        }
        self.apply_call_follow_ups(rules, effects);
        self.finish_explosion_ice(ExplosionIce { run, broke: true }, rules, registry);
    }

    /// Break_Ice's occupant pass (0x520b16..0x520cf3) over one cell's
    /// ground objects: infantry and aircraft spring their Tag's events 48
    /// then 29 while alive and are deleted with no kill; another Foot sinks
    /// (Unit+0x1F4, Stun) unless it is amphibious (MovementZone 3, 4 or 5),
    /// which skips it. Each one not skipped leaves a `Wake` anim at its
    /// centre (delay 0, loop 1, flags 0x600).
    pub(super) fn sink_ice_occupants(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        coord: (i16, i16),
    ) {
        // The Dummy's object list is empty.
        let Some(cell) = self
            .map
            .resolved_terrain
            .as_ref()
            .and_then(|terrain| terrain.ice_cell_index(coord))
            .map(|_| (coord.0 as u16, coord.1 as u16))
        else {
            return;
        };
        let occupants: Vec<u64> = cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            cell,
            MovementLayer::Ground,
        )
        .filter_map(|member| match member {
            CellObjectMember::Entity(id) => Some(id),
            CellObjectMember::Terrain(_) => None,
        })
        .collect();
        for id in occupants {
            let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
                continue;
            };
            // A dead object is already off its cell's list in Firestorm.
            if !entity.category().is_foot() || !status.is_object_alive() {
                continue;
            }
            let category = entity.category();
            let object = self.object_type(entity.type_ref(), rules);
            if rules.general.ice.variable_strength
                && object.is_some_and(|ty| ty.naval && ty.locomotor == LocomotorKind::Ship)
            {
                continue;
            }
            let zone = object.map(|ty| ty.movement_zone);
            let centre = position_world_coord(&entity.position);
            let mut context = UninitContext::new(rules).with_effects(effects);
            match category {
                EntityCategory::Infantry | EntityCategory::Aircraft => {
                    for event in [48, 29] {
                        if self.substrate.entities.is_object_alive(id) {
                            self.dispatch_object_tag_event(
                                id,
                                event,
                                Some(id),
                                None,
                                context.reborrow(),
                            );
                        }
                    }
                    self.uninit_with_context(id, context);
                }
                _ if matches!(
                    zone,
                    Some(
                        MovementZone::AmphibiousDestroyer
                            | MovementZone::AmphibiousCrusher
                            | MovementZone::Amphibious
                    )
                ) =>
                {
                    continue;
                }
                _ => {
                    begin_ice_sinking(
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        id,
                    );
                    self.apply_call_follow_ups(rules, context.effects());
                }
            }
            let wake = AnimWorldCoord {
                x: centre.x,
                y: centre.y,
                z: centre.z,
            };
            let type_id = self.interner.intern(&rules.general.wake.name);
            let (rx, ry, sub_x, sub_y, z) = wake.to_cell_sub_z();
            let descriptor = AnimClassSpawnDescriptor {
                draw_flags: 0x600,
                ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
            };
            if let Err(error) = self.spawn_anim_at_world(rules, descriptor, wake) {
                log::debug!(
                    "ice wake [{}] did not construct: {error}",
                    rules.general.wake.name
                );
            }
        }
    }
}

/// Grow_Ice 0x520d20, with `IceGrowthEnabled=`: walking the map with
/// its cell iterator (0x51e120), flag each cell its map lets grow ice
/// (Cell+0x91, the IsoMapPack5 byte) that holds Ice1 or Ice2 past solid
/// ice and not cracked; then, in the same order, freeze each flagged
/// cell whose tile is still past Ice1's cracked tile but at most Ice2's
/// first, or past Ice2's cracked tile, to Ice1's solid tile (tile alone)
/// and update it. Returns whether any cell froze.
fn grow_ice(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    session: &ScenarioSession,
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
) -> bool {
    if !session.ice_growth_enabled() {
        return false;
    }
    let tiles = run.tiles;
    let Some(terrain) = resolved_terrain.as_ref() else {
        return false;
    };
    let flag = |cell: &crate::map::resolved_terrain::ResolvedTerrainCell| {
        (cell.legacy_ice_byte != 0 && tiles.grow_candidate(cell.final_tile_index))
            .then_some((cell.rx as i16, cell.ry as i16))
    };
    let flagged: Vec<(i16, i16)> = match map_size_diamond(playfield_bounds, playfield_size_height) {
        Some((width, _)) => terrain
            .native_cell_iterator(width)
            .filter_map(flag)
            .collect(),
        // Rectangular test grids have no Map Size; walk them row by row.
        None => terrain.iter().filter_map(flag).collect(),
    };
    let mut changed = false;
    for coord in flagged {
        if tiles.grow_refreezes(ice_tile(resolved_terrain.as_ref(), coord)) {
            write_ice_tile(resolved_terrain, run, coord, tiles.ice[0]);
            update_ice(rng, resolved_terrain, run, coord);
            changed = true;
        }
    }
    changed
}

/// Firestorm 2.0 LogicClass::AI 0x506eb7..0x506f6b, before the tiberium
/// updates: with `IceGrowthRate=` neither zero nor NaN, each time the
/// Scenario ice timer runs out it restarts at `ftol(rate * 900.0)`
/// frames, the dirty list clears and Grow runs, then Recalc_Ice when
/// anything froze.
pub fn tick_ice_growth(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    navigation: &mut NavigationRequests,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(tiles) = ice_tiles(resolved_terrain.as_ref()) else {
        return;
    };
    let rate = rules.general.ice.growth_rate;
    // With individual deadlines, solidify_ice handles holes as well as
    // cracks. The map-wide pass would close newly cut lanes too early.
    if rules.general.ice.variable_strength
        || rate == 0.0
        || rate.is_nan()
        || !session.poll_ice_growth(crate::rules::ruleset::native_minutes_to_frames(rate))
    {
        return;
    }
    let mut run = IceRun::new(tiles, rules);
    if grow_ice(
        playfield_bounds,
        playfield_size_height,
        &*session,
        rng,
        resolved_terrain,
        &mut run,
    ) {
        recalc_ice(resolved_terrain, &mut run);
    }
    publish_ice_run(
        playfield_bounds,
        entities,
        interner,
        navigation,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        dynamic_terrain_cells,
        bridge_state,
        overlay_grid,
        dirty_cells,
        run,
        rules,
        registry,
    );
}

/// Solidify_Ice 0x520eb0, called by LogicClass::AI 0x506f84 after the
/// tiberium updates, with `IceGrowthEnabled=`: newest first, each crack
/// whose frame has passed and whose cell still holds offsets 1..=0x10
/// of a family freezes to a random family's solid tile, as does each
/// cracked side (north, east, south, west, a draw each, tiles alone);
/// then the cell is updated and recalculated and each side updated, and
/// the entry leaves the list. Any other entry stays, so a crack that
/// broke stays listed for good (RESIDUAL in docs/en/ts-ice.md).
pub fn solidify_ice(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    navigation: &mut NavigationRequests,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    ice_cracks: &mut Vec<crate::sim::world::ice::CrackedIce>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(tiles) = ice_tiles(resolved_terrain.as_ref()) else {
        return;
    };
    if ice_cracks.is_empty() || !session.ice_growth_enabled() {
        return;
    }
    let now = session.binary_frame() as i32;
    let mut run = IceRun::new(tiles, rules);
    let mut closed_channel = false;
    for index in (0..ice_cracks.len()).rev() {
        let CrackedIce { cell: coord, frame } = ice_cracks[index];
        if rules.general.ice.variable_strength {
            if now.wrapping_sub(frame) <= 0 {
                continue;
            }
            let tile = ice_tile(resolved_terrain.as_ref(), coord);
            if tiles.is_edge_piece(tile) {
                // A moving ship reserves its next cell before its hull
                // enters the ground list. A bridge crossing uses the deck.
                let (x, y) = (coord.0 as u16, coord.1 as u16);
                if !substrate
                    .occupancy
                    .is_empty_on_layer(x, y, MovementLayer::Ground)
                    || substrate.raw_cell_occupation.ground_bits(x, y) & VEHICLE_OCCUPATION_BIT != 0
                {
                    ice_cracks[index].frame = now.wrapping_add(90);
                    continue;
                }
                closed_channel = true;
                if let Some(thin) = run.thin_tile {
                    // The water is now traversable ice, but still fragile.
                    // A ship that kept this cell open delays both stages.
                    stamp_ice(resolved_terrain, &mut run, coord, thin);
                    update_ice(rng, resolved_terrain, &mut run, coord);
                    ice_cracks[index].frame =
                        now.wrapping_add(rules.general.ice.thin_ice_frames - 1);
                    continue;
                }
            } else if !tiles.is_cracked(tile) && Some(tile) != run.thin_tile {
                ice_cracks.swap_remove(index);
                continue;
            }
            // Each cell keeps its own deadline, even beside an older fracture.
            let draw = random_ice_set(rng, tiles);
            stamp_ice(resolved_terrain, &mut run, coord, draw);
            update_ice(rng, resolved_terrain, &mut run, coord);
            ice_cracks.swap_remove(index);
            continue;
        }
        if frame >= now || !tiles.solidifies(ice_tile(resolved_terrain.as_ref(), coord)) {
            continue;
        }
        let draw = random_ice_set(rng, tiles);
        write_ice_tile(resolved_terrain, &mut run, coord, draw);
        let compass = [0, 2, 4, 6].map(|dir| offset(coord, ADJACENT[dir]));
        for side in compass {
            if tiles.is_cracked(ice_tile(resolved_terrain.as_ref(), side)) {
                let draw = random_ice_set(rng, tiles);
                write_ice_tile(resolved_terrain, &mut run, side, draw);
            }
        }
        update_ice(rng, resolved_terrain, &mut run, coord);
        recalc_ice_at(resolved_terrain, &mut run, coord);
        for side in compass {
            update_ice(rng, resolved_terrain, &mut run, side);
        }
        ice_cracks.remove(index);
    }
    if closed_channel {
        recalc_ice(resolved_terrain, &mut run);
    }
    publish_ice_run(
        playfield_bounds,
        &substrate.entities,
        interner,
        navigation,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        dynamic_terrain_cells,
        bridge_state,
        overlay_grid,
        dirty_cells,
        run,
        rules,
        registry,
    );
}

impl Simulation {
    /// Firestorm 2.0 UnitClass::Per_Cell_Process 0x651890..0x651975, on
    /// arrival after the mission promotion: the dirty list clears; a unit
    /// whose `Weight=` reaches `IceBreakingWeight=` breaks the ice at its
    /// centre, else one reaching `IceCrackingWeight=` cracks it. When the
    /// ice broke the unit sinks (Unit+0x1F4, Stun) whatever its
    /// MovementZone, and Recalc_Ice runs.
    ///
    /// VERA deviation: Firestorm cracks and breaks from whatever cell the
    /// unit reached, so a heavy enough ship or hovercraft would turn open
    /// water into broken ice and go under. Here only a unit on ice (offsets
    /// 0..=0x10, the only Ice land the theater patch leaves an ice family)
    /// does. Firestorm reaches no other case: its only unit at
    /// `IceBreakingWeight=` is a ground unit, and none that can leave Ice
    /// land reaches `IceCrackingWeight=`.
    /// Test composite for [`unit_arrival_ice_start`] + `begin_ice_sinking`
    /// + [`Self::finish_explosion_ice`] (production DRAIN:
    /// `unit_per_cell_process`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn unit_arrival_ice(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(ice) = unit_arrival_ice_start(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &mut self.scenario_rng,
            &mut self.sound_events,
            &mut self.map,
            &self.session,
            id,
            rules,
        ) else {
            return;
        };
        self.apply_call_follow_ups(rules, effects);
        if ice.broke() {
            begin_ice_sinking(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                id,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        self.finish_explosion_ice(ice, rules, registry);
    }
}

/// Firestorm 2.0 UnitClass::Per_Cell_Process 0x651890..0x651975, on
/// arrival after the mission promotion: cracks or breaks the ice tile at
/// `id`'s cell and leaves Break_Ice's occupant passes as notes for the
/// caller, which then drains, sinks `id` if broken, and finishes via
/// [`Simulation::finish_explosion_ice`].
pub(crate) fn unit_arrival_ice_start(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    rng: &mut SimRng,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    map: &mut WorldMap,
    session: &ScenarioSession,
    id: u64,
    rules: &RuleSet,
) -> Option<ExplosionIce> {
    let tiles = ice_tiles(map.resolved_terrain.as_ref())?;
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let weight = object.weight;
    let cell = (entity.position.rx(), entity.position.ry());
    let tile = ice_tile(
        map.resolved_terrain.as_ref(),
        (cell.0 as i16, cell.1 as i16),
    );
    if !tiles.is_smoothed_family(tile) {
        return None;
    }
    let ice = &rules.general.ice;
    if ice.variable_strength && object.naval && object.locomotor == LocomotorKind::Ship {
        // Ships cut the actual cells swept through on a turn, before arrival.
        return None;
    }
    let overweight = weight >= ice.breaking_weight;
    if !overweight && weight < ice.cracking_weight {
        return None;
    }
    // A fresh roll belongs to a vehicle arrival, never to a frame or a
    // render. A surviving second crossing must not call crack_ice again:
    // in the original rules that would unconditionally break the cell.
    let collapse = if !overweight && let Some(pattern) = ice.strength_pattern(session.ice_layout_seed()) {
        if entities.on_bridge(id)
            || !matches!(
                object.movement_zone,
                MovementZone::Normal
                    | MovementZone::Crusher
                    | MovementZone::Destroyer
                    | MovementZone::CrusherAll
            )
        {
            return None;
        }
        let cracked = tiles.is_cracked(tile);
        let thin = pattern.staged_regrowth && tile == tiles.thin_ice_tile();
        let weak = cracked || pattern.is_weak(cell.0, cell.1);
        // Each two units of Weight add 1% per arrival. Newly frozen
        // ice carries twice the risk of ordinary weak or cracked ice.
        // Roll in the same fixed-point units to preserve fractional weights.
        const ROLL_RANGE: u32 = 200 * SimFixed::ONE.to_bits() as u32;
        let load = weight.to_bits().max(0) as u32;
        let multiplier = if thin {
            4
        } else if weak {
            2
        } else {
            1
        };
        let threshold = load.saturating_mul(multiplier);
        if rng.next_range_u32(ROLL_RANGE) < threshold {
            true
        } else if weak && !cracked && !thin {
            false
        } else {
            return None;
        }
    } else {
        overweight
    };
    let binary_frame = session.binary_frame();
    let mut run = IceRun::new(tiles, rules);
    let broke = if collapse {
        break_ice(
            entities,
            call_follow_ups,
            rng,
            map,
            binary_frame,
            &mut run,
            cell,
            Some(id),
            rules,
        )
    } else {
        crack_ice(
            entities,
            call_follow_ups,
            rng,
            sounds,
            map,
            binary_frame,
            &mut run,
            rules,
            cell,
            Some(id),
        )
    };
    Some(ExplosionIce { run, broke })
}

/// Firestorm 2.0 Explosion_Damage 0x4601b4..0x46024f, after the
/// warhead's particle system: a `Wall=` or `Fire=` warhead cracks the
/// ice of the cell it hits (an explosion breaks cracked ice), unless it
/// went off at or above a bridge deck over that cell. Break_Ice's
/// occupant passes wait as notes; the caller applies them, then
/// [`Self::finish_explosion_ice`] runs Recalc_Ice when the ice broke and
/// publishes the run, in Explosion_Damage's order.
pub(crate) fn explosion_ice(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    rng: &mut SimRng,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    map: &mut WorldMap,
    binary_frame: u32,
    rules: &RuleSet,
    warhead: &WarheadType,
    impact: ProjectileCoord,
    cell: (u16, u16),
) -> Option<ExplosionIce> {
    let tiles = ice_tiles(map.resolved_terrain.as_ref())?;
    if !warhead.wall && !warhead.fire {
        return None;
    }
    // RESIDUAL: Firestorm tests its cell flag 0x1000 (0x4601d7); the
    // bridge head flag stands in for it.
    if cell_has_bridge_head(map.resolved_terrain.as_ref(), cell) {
        let ground = map.resolved_terrain.as_ref().and_then(|terrain| {
            let cell = terrain.cell(cell.0, cell.1)?;
            crate::util::lepton::ground_height_leptons(
                cell.level,
                cell.slope_type,
                impact.x,
                impact.y,
            )
            .ok()
        });
        if ground.is_some_and(|ground| {
            impact.z >= ground + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
        }) {
            return None;
        }
    }
    let mut run = IceRun::new(tiles, rules);
    let broke = crack_ice(
        entities,
        call_follow_ups,
        rng,
        sounds,
        map,
        binary_frame,
        &mut run,
        rules,
        cell,
        None,
    );
    Some(ExplosionIce { run, broke })
}

impl Simulation {
    /// The rest of Explosion_Damage's ice chain ([`explosion_ice`])
    /// once Break_Ice's occupants went under: Recalc_Ice when the ice
    /// broke, then the run's publication.
    pub(crate) fn finish_explosion_ice(
        &mut self,
        ice: ExplosionIce,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        finish_explosion_ice(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.navigation_requests,
            &mut self.map,
            &mut self.dirty_cells,
            ice,
            rules,
            registry,
        )
    }
}

/// The rest of Explosion_Damage's ice chain ([`explosion_ice`])
/// once Break_Ice's occupants went under: Recalc_Ice when the ice
/// broke, then the run's publication.
pub(crate) fn finish_explosion_ice(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    navigation_requests: &mut crate::sim::world::NavigationRequests,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    ice: ExplosionIce,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let ExplosionIce { mut run, broke } = ice;
    if broke {
        recalc_ice(&mut map.resolved_terrain, &mut run);
    }
    publish_ice_run(
        playfield_bounds,
        entities,
        interner,
        &mut *navigation_requests,
        &mut map.zone_grid,
        &mut map.path_grid,
        &mut map.structure_navigation_cells,
        &mut map.resolved_terrain,
        &mut map.dynamic_terrain_cells,
        map.bridge_state.as_ref(),
        &mut map.overlay_grid,
        &mut *dirty_cells,
        run,
        rules,
        registry,
    );
}

/// Publish one run: the overlay land each Recalc reset, the path view
/// of each recalculated cell (gamemd's pathfinder reads cells live),
/// the radar and tactical redraw of each changed tile, and each changed
/// or recalculated cell for the save. Ice tiles keep their cell's
/// level, so lighting stays.
///
/// Sim-scale deviation: Recalc_Ice rebuilds the zones (0x514a70) at
/// once, each time ice breaks; here the frame tail rebuilds them once
/// (`finalize_frame_overlays_and_navigation`), so a frame with many
/// breaks pays one rebuild. Until then the path view already holds the
/// new land; only zone connectivity lags, within the frame.
fn publish_ice_run(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    navigation: &mut NavigationRequests,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    run: IceRun,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if run.changed.is_empty() && run.recalced.is_empty() {
        return;
    }
    if let (Some(grid), Some(terrain), Some(registry)) =
        (overlay_grid.as_mut(), resolved_terrain.as_mut(), registry)
    {
        for &(x, y) in &run.recalced {
            crate::sim::overlay_grid::recalc_overlay_passability(grid, terrain, registry, x, y);
        }
    }
    publish_recalculated_cells(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain.as_ref(),
        bridge_state,
        overlay_grid.as_ref(),
        rules,
        &run.recalced,
    );
    if run.zones {
        navigation.land_changed();
    }
    for &cell in &run.changed {
        dirty_cells.mark_radar([cell]);
        dirty_cells.mark_tactical_once(cell);
    }
    if let Some(terrain) = resolved_terrain.as_ref() {
        for &(x, y) in run.changed.iter().chain(&run.recalced) {
            if let Some(cell) = terrain.cell(x, y) {
                dynamic_terrain_cells.record(cell);
            }
        }
    }
}
