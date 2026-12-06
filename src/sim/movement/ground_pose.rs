//! Grounded ObjectClass coordinate writes shared by movement and placement.
//!
//! `ObjectClass::SetHeight @ 0x005F5FA0` ([`set_height`]) samples the committed
//! world XY through GetGroundHeight @ 0x00578080, then adds the explicit
//! OnBridge offset. Callers own cadence: Drive/Ship residual movement does
//! not call this setter and retains the last raw coordinate Z.

use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::mark_entity_put_leaving_discovery;
use crate::sim::world::lifecycle::unmark_entity_remove;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::{
    BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS, ground_height_leptons,
};

/// World position in isometric cell coordinates plus sub-cell lepton offset.
///
/// RA2 uses leptons as its spatial unit (256 leptons = 1 cell). We store the
/// cell coordinate (rx, ry) plus a sub-cell lepton offset (sub_x, sub_y) to
/// get sub-cell precision without overflowing SimFixed on large maps.
///
/// It is an object's Location (`ObjectClass+0x9C..+0xA4`), owned by this
/// module. Its writers are the gamemd Location writes: SetLocation
/// ([`Self::put_location`], [`Self::put_world_xy`]), the in-cell offset
/// ([`Self::put_cell_offset`]), the Z store ([`Self::put_z`]), SetHeight
/// ([`Self::set_height`]), VERA's level cache ([`Self::store_cell_level`],
/// [`Self::put_location_with_level`], [`Self::copy_level_from`]) and the
/// whole-Location copy ([`Self::copy_from`]).
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Position {
    /// Isometric cell X coordinate.
    rx: u16,
    /// Isometric cell Y coordinate.
    ry: u16,
    /// Elevation level (0 = ground). Each level is 15px visual offset.
    z: u8,
    /// Exact native ObjectClass coordinate Z, in signed leptons.
    ///
    /// Ground movement retains ramp height at the native height-write points;
    /// Drive/Ship residual XY interpolation can retain an earlier sampled Z.
    /// TubeMovement also retains its signed interpolation remainder after exit.
    /// Neither coordinate can be reconstructed from the coarse `z` level or
    /// indiscriminately replaced with the current surface on idle ticks.
    /// None is the legacy coarse/independent-altitude representation.
    #[serde(default)]
    exact_z_leptons: Option<i32>,
    /// Sub-cell lepton offset X (0..256). 128 = cell center.
    /// Provides sub-cell precision for smooth movement and accurate range checks.
    sub_x: SimFixed,
    /// Sub-cell lepton offset Y (0..256). 128 = cell center.
    sub_y: SimFixed,
}

impl Position {
    /// Cell (`rx`, `ry`) at level `z`, with the exact Z and the sub-cell offset.
    pub const fn new(
        rx: u16,
        ry: u16,
        z: u8,
        exact_z_leptons: Option<i32>,
        sub_x: SimFixed,
        sub_y: SimFixed,
    ) -> Self {
        Self {
            rx,
            ry,
            z,
            exact_z_leptons,
            sub_x,
            sub_y,
        }
    }

    /// Isometric cell X coordinate.
    pub const fn rx(&self) -> u16 {
        self.rx
    }

    /// Isometric cell Y coordinate.
    pub const fn ry(&self) -> u16 {
        self.ry
    }

    /// Elevation level (0 = ground).
    pub const fn z(&self) -> u8 {
        self.z
    }

    /// Exact native ObjectClass coordinate Z, in signed leptons; see the field.
    pub const fn exact_z_leptons(&self) -> Option<i32> {
        self.exact_z_leptons
    }

    /// Sub-cell lepton offset X (0..256).
    pub const fn sub_x(&self) -> SimFixed {
        self.sub_x
    }

    /// Sub-cell lepton offset Y (0..256).
    pub const fn sub_y(&self) -> SimFixed {
        self.sub_y
    }

    /// `ObjectClass::SetLocation @ 0x005F6940`: the Location becomes `coord`.
    pub fn put_location(&mut self, coord: DriveCoord) {
        self.put_world_xy([coord.x, coord.y]);
        self.put_z(coord.z);
    }

    /// Store a Location's world XY, SetLocation's X and Y (`+0x9C`, `+0xA0`)
    /// with the Z kept. On the map the cell is the Location's cell
    /// (`0x0041BEA0`: each axis divided by 256 toward zero) and the sub-cell the
    /// remainder. Off it the unsigned cell clamps to 0 or 65535 and the sub-cell
    /// keeps the rest, so a negative or 16-bit-aliased coordinate from -32768 to
    /// 65535 * 256 + 32767 still reads back unchanged through
    /// [`position_world_xy`]; its native cell word comes from that full XY.
    /// Beyond that range the sub-cell overflows (a debug panic, a wrap in
    /// release), where native keeps any `i32`; no mover on a map reaches it.
    pub(crate) fn put_world_xy(&mut self, xy: [i32; 2]) {
        let [x, y] = xy;
        let cell_x = crate::util::lepton::lepton_to_cell(x).clamp(0, i32::from(u16::MAX));
        let cell_y = crate::util::lepton::lepton_to_cell(y).clamp(0, i32::from(u16::MAX));
        self.rx = cell_x as u16;
        self.ry = cell_y as u16;
        self.sub_x = SimFixed::from_num(x.wrapping_sub(cell_x * 256));
        self.sub_y = SimFixed::from_num(y.wrapping_sub(cell_y * 256));
    }

    /// The Location's XY inside its current cell: the cell stays and the
    /// sub-cell offset becomes (`sub_x`, `sub_y`), which a Walk step may carry
    /// past the cell's edge. Walk stages its step's proposed XY this way for the
    /// crossing test (native keeps it in a local and sets it at `0x0075C20F`,
    /// or keeps the old Location for the crossing at `0x0075C12E`); a naval
    /// factory's exit puts its object at the cell centre after the `+0x1B4`
    /// SetLocation; an authored infantry takes its sub-cell spot.
    pub(crate) fn put_cell_offset(&mut self, sub_x: SimFixed, sub_y: SimFixed) {
        self.sub_x = sub_x;
        self.sub_y = sub_y;
    }

    /// The Location's Z (`ObjectClass+0xA4`) in signed leptons, as every
    /// SetLocation, SetHeight (`0x005F5FFF`, `0x005F6047`), SetZ (`0x005F607A`,
    /// `0x005F6092`) and the fall in `ObjectClass::AI` (`0x005F3F52`,
    /// `0x005F3F60`) store it.
    pub(crate) fn put_z(&mut self, z: i32) {
        self.exact_z_leptons = Some(z);
    }

    /// `ObjectClass::SetHeight @ 0x005F5FA0` (every object vtable's `+0x1CC`)
    /// writing the Location's Z: [`z_at_height`] over the ground under its XY.
    ///
    /// Callers that hold the object through a borrow call this where native runs
    /// SetHeight unmarked: between Mark(REMOVE) and Mark(PUT), or with `+0x74`
    /// cleared around it, as Drive (`0x004B1A88`, `0x004B209F`) and Walk
    /// (`0x0075C1FB`) do. [`Simulation::set_object_height`] is the entry point for
    /// an object id.
    ///
    /// Without resolved terrain, the headless movement hosts that pass their
    /// PathGrid take the cell's level and slope from it. Otherwise (mapless
    /// fixtures) every lookup would be the Dummy cell, whose constructor ground is
    /// flat level 0. An unsupported slope leaves Z unchanged.
    pub(crate) fn set_height(
        &mut self,
        on_bridge: bool,
        height: i32,
        terrain: Option<&ResolvedTerrainGrid>,
        path_grid: Option<&PathGrid>,
    ) {
        let world_xy = position_world_xy(self);
        if on_bridge && let Some(deck) = corrected_deck_z_at_xy(world_xy, terrain) {
            self.put_z(deck.wrapping_add(height));
            return;
        }
        let ground = ground_at(world_xy, terrain, path_grid).unwrap_or(Ok(0));
        if let Some(ground) = supported_ground(ground, world_xy) {
            self.put_z(z_at_height(ground, height, on_bridge));
        }
    }

    /// Store the level of the cell the object has entered, of terrain level
    /// `cell_level` (the cell's raw signed byte):
    /// [`stored_level`](super::movement_bridge::stored_level), that level
    /// plus the deck when OnBridge, as `ObjectClass::SetHeight @ 0x005F5FA0`
    /// places Z at height 0.
    pub(crate) fn store_cell_level(&mut self, cell_level: u8, on_bridge: bool) {
        self.z = super::movement_bridge::stored_level(cell_level, on_bridge);
    }

    /// [`Self::store_cell_level`] for a cell that may carry a fixed
    /// high-bridge deck (`deck`, in whole levels): an OnBridge object stands
    /// at that deck, not at the cell's own ground plus four. Every mover that
    /// enters a cell stores its level through this, so the level agrees with
    /// the Z [`Self::set_height`] gives.
    pub(crate) fn store_cell_level_on_deck(
        &mut self,
        cell_level: u8,
        on_bridge: bool,
        deck: Option<i16>,
    ) {
        match deck.filter(|_| on_bridge) {
            Some(deck) => self.store_cell_level(deck as u8, false),
            None => self.store_cell_level(cell_level, on_bridge),
        }
    }

    /// SetLocation of `coord` ([`Self::put_location`]) with the level its Z
    /// gives in whole levels: the constructor's zero Location and a reveal
    /// at a coordinate.
    pub(crate) fn put_location_with_level(&mut self, coord: DriveCoord) {
        self.put_location(coord);
        self.z = (coord.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS) as u8;
    }

    /// This position moved to `coord` as [`Self::put_location_with_level`]
    /// moves it: an Unlimbo's request, which the reveal stores.
    pub(crate) fn at_location_with_level(mut self, coord: DriveCoord) -> Self {
        self.put_location_with_level(coord);
        self
    }

    /// Take `owner`'s level: a spawn launched from its owner keeps the
    /// owner's level while it flies.
    pub(crate) fn copy_level_from(&mut self, owner: &Position) {
        self.z = owner.z;
    }

    /// Take `other` as the whole Location, its level and exact Z included: an
    /// Unlimbo's SetLocation of the revealed object (vt+0x1B4 at `0x005F4FA8`),
    /// an OpenTopped transport's riders taking its Location (`0x007104F0`), and
    /// Walk putting back the Location its staged boundary step replaced.
    pub(crate) fn copy_from(&mut self, other: Position) {
        *self = other;
    }

    /// A fixture's cell X.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rx_for_test(&mut self, rx: u16) {
        self.rx = rx;
    }

    /// A fixture's cell Y.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ry_for_test(&mut self, ry: u16) {
        self.ry = ry;
    }

    /// A fixture's level.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_z_for_test(&mut self, z: u8) {
        self.z = z;
    }

    /// A fixture's exact Z.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_exact_z_leptons_for_test(&mut self, exact_z_leptons: Option<i32>) {
        self.exact_z_leptons = exact_z_leptons;
    }

    /// A fixture's sub-cell offset X.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sub_x_for_test(&mut self, sub_x: SimFixed) {
        self.sub_x = sub_x;
    }

    /// A fixture's sub-cell offset Y.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sub_y_for_test(&mut self, sub_y: SimFixed) {
        self.sub_y = sub_y;
    }
}

/// Object+1C4, Object5F6A10: query virtual+4C with a null requester,
/// truncate its XY to signed cell words, then perform one Map5657A0
/// lookup. A Foot therefore uses its tube exit or paid head through
/// Foot4DBDF0; this is distinct from physical Object+1BC below.
/// Executed G730D60 callers: tools/input_oracle/area_guard.json.
pub(crate) fn object_navigation_cell(
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<(i16, i16), String> {
    let cell = object_navigation_cell_identity(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        resolved_terrain,
        id,
        rules,
    )?;
    let terrain = resolved_terrain.ok_or("Object navigation-cell query requires the native map")?;
    Ok(terrain.native_cell_coord(cell))
}

/// The same Object+1C4 lookup when the caller retains its Cell pointer.
/// Patrol's post and return-leg inputs must keep this allocation across
/// subsequent bridge, archive and zone-cost queries which can move Dummy.
pub(crate) fn object_navigation_cell_identity(
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<NativeCellIdentity, String> {
    let coordinate = navigation_target_coordinate(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        resolved_terrain,
        crate::sim::components::NavTargetRef::object(id),
        None,
        rules,
    )?;
    let terrain = resolved_terrain.ok_or("Object navigation-cell query requires the native map")?;
    Ok(navigation_cell_lookup(
        coordinate,
        &NativeCellQuery::canonical(terrain),
    ))
}

/// ObjectClass::SetZ5F6060 writes only Object+A4. A marked owner runs
/// virtual Mark(REMOVE), stores Z at5F607A, then Mark(PUT). The unmarked
/// leaf5F6092 stores Z directly; it does not move OpenTopped riders.
/// Executed native controls: spatial_oracle/jumpjet_states.py.
pub(crate) fn set_object_z(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    z: i32,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let marked = substrate
        .entities
        .get(id)
        .expect("SetZ owner exists")
        .lifecycle
        .cell_marked();
    if marked {
        foot_mark_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            id,
            rules,
            registry,
        );
    }
    substrate.entities.get_mut(id).unwrap().position.put_z(z);
    if marked {
        foot_mark_put(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            rules,
            registry,
        );
    }
}

/// Map578080 through the caller's query identity. Input queries isolate Dummy;
/// simulation callbacks use the canonical retained Dummy and its lookup order.
pub fn query_ground_height(cells: &NativeCellQuery<'_>, point: DriveCoord) -> Result<i32, String> {
    let cell = cells.lookup_world(point.x, point.y);
    ground_height_in_cell(cells, cell, point)
}

fn ground_height_in_cell(
    cells: &NativeCellQuery<'_>,
    cell: NativeCellIdentity,
    point: DriveCoord,
) -> Result<i32, String> {
    let (level, slope) = cells.ground_fields(cell);
    ground_height_leptons(level, slope, point.x, point.y)
        .map_err(|error| format!("native ground query: {error:?}"))
}

/// Surface Z in leptons for a caller that already knows its layer. Keep the
/// Map578080 lookup and its Dummy identity even on a corrected bridge.
pub fn query_surface_z(
    cells: &NativeCellQuery<'_>,
    point: DriveCoord,
    on_bridge: bool,
) -> Result<i32, String> {
    let cell = cells.lookup_world(point.x, point.y);
    if on_bridge && let Some(deck) = corrected_deck_z(cells.terrain(), cell) {
        return Ok(deck);
    }
    let ground = ground_height_in_cell(cells, cell, point)?;
    Ok(z_at_height(ground, 0, on_bridge))
}

/// Deck Z for a caller that samples ground before its separate bridge lookup
/// (e.g. FootClass click input at 0x004DE242).
pub(crate) fn deck_surface_z(
    cells: &NativeCellQuery<'_>,
    cell: NativeCellIdentity,
    ground: i32,
) -> i32 {
    corrected_deck_z(cells.terrain(), cell).unwrap_or_else(|| z_at_height(ground, 0, true))
}

/// Object+1BC receiver5F6960 performs two Map565730 lookups from physical
/// Object+9C. The first lookup is observable when it stamps the shared Dummy;
/// the second returns the identity retained by the caller.
pub fn query_object_cell(cells: &NativeCellQuery<'_>, physical: DriveCoord) -> NativeCellIdentity {
    let _ = cells.lookup_world(physical.x, physical.y);
    cells.lookup_world(physical.x, physical.y)
}

/// Object5F5F00: signed current-cell level plus four for OnBridge, through
/// the same Object+1BC query used by firing and movement.
pub(crate) fn query_object_cell_height(
    cells: &NativeCellQuery<'_>,
    physical: DriveCoord,
    on_bridge: bool,
) -> i32 {
    let cell = query_object_cell(cells, physical);
    if on_bridge && let Some(deck) = cells.terrain().corrected_high_bridge_deck_at(cell) {
        return i32::from(deck);
    }
    i32::from(cells.ground_fields(cell).0 as i8) + if on_bridge { 4 } else { 0 }
}

/// Techno70C620, virtual+2B0: compare Map6D6410's terrain projection to
/// Object41BEA0's current packed cell. Both consume raw Location XY; Z is
/// ignored. Callers retain the projection's ordered canonical Dummy lookups.
/// Native body/caller: tools/spatial_oracle/unit_simple_deploy.md.
pub(crate) fn terrain_projection_differs(cells: &NativeCellQuery<'_>, [x, y]: [i32; 2]) -> bool {
    let cell = (
        i32::from(crate::util::lepton::lepton_to_cell_packed(x)),
        i32::from(crate::util::lepton::lepton_to_cell_packed(y)),
    );
    crate::sim::find_nearby_cell::project_world_coordinate_with_terrain(
        x,
        y,
        Some(cells.terrain()),
        |cx, cy| cells.projection_view(cx, cy),
    ) != cell
}

/// The terrain exit that the Event IDLE (`0x004C752A..0x004C7577`) and
/// DEPLOY (`0x004C7719..0x004C775C`) arms share. Off a bridge (`+0x8C`), the
/// cell at the actor's Location (`0x00565730`) is flat (slope byte `+0x11C`
/// is 0) and [`terrain_projection_differs`] (vt+0x2B0) finds its screen
/// projection in another cell: the event then ends at `0x004C8109` with no
/// effect.
pub(crate) fn event_hidden_flat_cell(
    entities: &crate::sim::entity_store::EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> bool {
    let (Some(terrain), Some(actor)) = (resolved_terrain, entities.get(id)) else {
        return false;
    };
    if actor.on_bridge() {
        return false;
    }
    let cells = NativeCellQuery::canonical(terrain);
    let [x, y] = position_world_xy(&actor.position);
    cells.ground_fields(cells.lookup_world(x, y)).1 == 0
        && terrain_projection_differs(&cells, [x, y])
}

/// Foot+BC4DDC40(false) -> Object5F6A70. The navigation coordinate can be a
/// paid head; source bridge selection is independent of the cached path layer.
/// Both ground samples precede the conditional structural-cell lookup.
/// Original-byte layer and consumer-seam receipts, including312/313 and
/// Tube/Dummy ordering: tools/spatial_oracle/foot_bridge_layer.{json,md}.
pub(crate) fn navigation_should_be_on_bridge(
    cells: &NativeCellQuery<'_>,
    navigation: DriveCoord,
    current: DriveCoord,
    on_bridge: bool,
    in_tube: bool,
) -> Result<bool, String> {
    if in_tube {
        return Ok(false);
    }
    let head_cell = cells.lookup_world(navigation.x, navigation.y);
    let head_ground = ground_height_in_cell(cells, head_cell, navigation)?;
    let current_cell = cells.lookup_world(current.x, current.y);
    let current_ground = ground_height_in_cell(cells, current_cell, current)?;
    if !on_bridge && current_ground.wrapping_sub(head_ground) > 3 * GROUND_LEVEL_HEIGHT_LEPTONS {
        return Ok(cells.flags(cells.lookup_world(navigation.x, navigation.y)) & 0x100 != 0);
    }
    if on_bridge && head_ground.wrapping_sub(current_ground) > 3 * GROUND_LEVEL_HEIGHT_LEPTONS {
        // Object5F6A70's ground rise also fires between two cells of a flat
        // span over a depression. Keep the deck layer for a corrected span.
        return Ok(adjacent_matching_bridge_decks(
            cells,
            current_cell,
            head_cell,
        ));
    }
    Ok(on_bridge)
}

fn adjacent_matching_bridge_decks(
    cells: &NativeCellQuery<'_>,
    current: NativeCellIdentity,
    head: NativeCellIdentity,
) -> bool {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;

    let terrain = cells.terrain();
    let current_deck = terrain.corrected_high_bridge_deck_at(current);
    let head_deck = terrain.corrected_high_bridge_deck_at(head);
    if current_deck.is_none() && head_deck.is_none() {
        return false;
    }
    if !matches!(
        (current, head),
        (NativeCellIdentity::Real(_), NativeCellIdentity::Real(_))
    ) || cells.flags(current) & BRIDGE_FLAG_STRUCTURAL == 0
        || cells.flags(head) & BRIDGE_FLAG_STRUCTURAL == 0
    {
        return false;
    }
    let (x, y) = cells.coord(current);
    let (hx, hy) = cells.coord(head);
    let stock_deck = |cell| {
        i16::from(cells.ground_fields(cell).0 as i8)
            + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16
    };
    x.abs_diff(hx).max(y.abs_diff(hy)) == 1
        && current_deck.unwrap_or_else(|| stock_deck(current))
            == head_deck.unwrap_or_else(|| stock_deck(head))
}

/// The world XY of an object's Location (`ObjectClass+0x9C`, `+0xA0`) from
/// the cell and sub-cell [`Position::put_world_xy`] stores.
pub fn position_world_xy(position: &Position) -> [i32; 2] {
    [
        i32::from(position.rx())
            .wrapping_mul(256)
            .wrapping_add(position.sub_x().to_num::<i32>()),
        i32::from(position.ry())
            .wrapping_mul(256)
            .wrapping_add(position.sub_y().to_num::<i32>()),
    ]
}

/// `FootClass::SetLocation` (vt+0x1B4 = `0x004DB810`): the Location becomes
/// `coord` ([`put_location`]) whether or not it changed, then, only when it
/// changed (`0x004DB819..0x004DB83D`), an `OpenTopped=` transport's riders
/// take it (`0x004DB870..0x004DB88A` -> `0x007104F0`,
/// [`open_topped_riders_follow`]). Drive, Ship, Walk, Hover, Jumpjet, the
/// tube, Fly crash fall and Unit sinking move a Foot through it.
///
/// This is its unmarked arm; [`Simulation::foot_set_location_marked`] adds
/// the marked one (`0x004DB83F..0x004DB866`, Mark(UP),
/// `ObjectClass::SetLocation`, Mark(DOWN) while `+0x74` is set), which the
/// Chronosphere's warp-in, a hull its PostWarpValidation sank and every
/// Rocket Process move (`0x006622C0`) reach. Every
/// other native call a Rust caller ports runs it unmarked: Drive,
/// Hover and Walk Mark(UP) first on a cell change (`0x004B2071`,
/// `0x005148E3`, `0x0075BD7D`, `0x0075C11E`) and Drive and Hover clear
/// `+0x74` around it otherwise (`0x004B209F`, `0x005149F7`); Jumpjet clears
/// `+0x74` around it (`0x0054C189..0x0054C1A3`) or Mark(UP)s first
/// (`0x0054C820`, `0x0054CBE1`); a tube mover is out of the lists until its
/// exit's Mark(DOWN); the Fly crash fall Mark(UP)s first (`0x004CD766`);
/// and a sinking Unit was unmarked by its fatal receiver (`0x00737F7A`)
/// before Unit AI's call (`0x007364E3`).
/// The Jumpjet replay also sets the Location it Mark(UP)s from while marked,
/// which moves nothing. Natively `ObjectClass::Paradrop` calls it on the
/// object Unlimbo just marked, with the same coordinate (`0x005F5A3D`,
/// `0x005F5A50`); VERA's Reveal commits the drop coordinate instead, which
/// skips a Pick_Up/Place_Down pair that leaves the list order as it was, and
/// its two Recalcs. Trigger: every paradrop. Effect: none on the lists. Risk:
/// a new caller that sets a marked object's Location.
///
/// RESIDUAL: the change test reads [`position_world_coord`], whose Z is the
/// stored level when no exact Z is kept (a missile or a tube owner).
/// Only the rider copy depends on it; an
/// extra copy changes nothing, and a Z-only change it misses leaves riders
/// at the old Z.
///
/// [`open_topped_riders_follow`]: crate::sim::passenger::open_topped_riders_follow
pub(crate) fn foot_set_location(
    entities: &mut crate::sim::entity_store::EntityStore,
    id: u64,
    coord: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let changed = position_world_coord(&entity.position) != coord;
    entity.position.put_location(coord);
    if changed {
        // Ares 3.0 FootClass_SetLocation_Parasite (1005CA50, hook 0x4DB87E),
        // ahead of the riders: the parasite eating this Foot takes the new
        // Location through its own SetLocation.
        if rules.parasite_follows_set_location()
            && let Some(eater) = entities.get(id).and_then(|victim| victim.parasite.eater())
        {
            foot_set_location(entities, eater, coord, rules, interner);
        }
        crate::sim::passenger::open_topped_riders_follow(entities, id, rules, interner);
    }
}

/// Read retained ObjectClass coordinates without resampling changed terrain.
/// Legacy positions without an exact Z use their stored signed level until a
/// real coordinate writer supplies raw leptons. That level omits the slope, a
/// Hover or Air height and a parachute's height, so a reader of an object's
/// Z asks [`object_location`] or [`object_get_coords`] instead.
pub fn position_world_coord(position: &Position) -> DriveCoord {
    let [x, y] = position_world_xy(position);
    DriveCoord {
        x,
        y,
        z: position.exact_z_leptons().unwrap_or_else(|| {
            i32::from(position.z() as i8) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
        }),
    }
}

/// ObjectClass GetCoords Z (virtual +0x48, Object+0xA4) of any object: the
/// one answer to "how high is this object". An exact coordinate a native
/// writer retained is already total world Z. An object without one stands on
/// its ground ([`object_ground_z_leptons`]): every Reveal commits an exact Z
/// (`unlimbo_z`) except a tube owner's, whose tube movement inserts one at its
/// first step, so only objects never revealed, and headless fixtures, read
/// this ground. InRange's low-flying snap is its caller's rule, not part of
/// this read.
pub fn object_world_z_leptons(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> i32 {
    entity
        .position
        .exact_z_leptons()
        .unwrap_or_else(|| object_ground_z_leptons(entity, terrain))
}

/// The ground an object without an exact coordinate stands on: the live
/// sloped ground at its XY plus the OnBridge deck, or without terrain its
/// stored signed level (which already includes a deck).
pub(crate) fn object_ground_z_leptons(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> i32 {
    let [x, y] = position_world_xy(&entity.position);
    if entity.on_bridge()
        && let Some(deck) = corrected_deck_z_at_xy([x, y], terrain)
    {
        return deck;
    }
    terrain
        .and_then(|terrain| terrain.ground_fields_at(entity.position.rx(), entity.position.ry()))
        .and_then(|(level, slope_type)| ground_height_leptons(level, slope_type, x, y).ok())
        .map(|ground| {
            ground.wrapping_add(if entity.on_bridge() {
                BRIDGE_DECK_HEIGHT_LEPTONS
            } else {
                0
            })
        })
        .unwrap_or_else(|| i32::from(entity.position.z() as i8) * GROUND_LEVEL_HEIGHT_LEPTONS)
}

/// Building render-coordinate459EF0 and GetYSort449410's type adjustment.
/// One459EF0 port for ART, damage fires, destruction, muzzle coordinates,
/// Temporal sparkles, display registration and presentation. YSort stays
/// separate from the coordinate; neither uses foundation-center coords.
pub fn building_render_order_parts(
    mut location: DriveCoord,
    turret_anim_is_voxel: bool,
    gate: bool,
) -> (DriveCoord, i32) {
    location.x = location.x.wrapping_sub(128);
    location.y = location.y.wrapping_sub(128);
    (
        location,
        i32::from(turret_anim_is_voxel) * 32 - i32::from(gate) * 16,
    )
}

/// `BuildingClass::GetCoords @ 0x00447AC0`'s XY: a building's Location plus
/// `(dimension - 1) * 128` leptons along each axis of its foundation. The
/// Location is its north-west cell's centre, so the result is the
/// foundation's geometric centre.
fn foundation_center_xy(
    location: [i32; 2],
    foundation: &crate::rules::foundation::Foundation,
) -> [i32; 2] {
    let (width, height) = foundation.dimensions();
    [
        location[0].wrapping_add(i32::from(width).wrapping_mul(128).wrapping_sub(128)),
        location[1].wrapping_add(i32::from(height).wrapping_mul(128).wrapping_sub(128)),
    ]
}

/// The XY of an object's GetCoords (virtual +0x48). A Unit, Infantry or
/// Aircraft returns its Location (`ObjectClass::GetCoords @ 0x005F65A0`). A
/// building returns its foundation centre ([`foundation_center_xy`]), read
/// from the foundation its type stamped on it at construction.
pub fn object_center_xy(entity: &crate::sim::game_entity::GameEntity) -> [i32; 2] {
    let location = position_world_xy(&entity.position);
    if entity.category() == crate::map::entities::EntityCategory::Structure {
        foundation_center_xy(location, entity.seldom.type_facts.foundation())
    } else {
        location
    }
}

/// An object's Location (`ObjectClass+0x9C..+0xA4`) at its world Z
/// ([`object_world_z_leptons`]).
pub fn object_location(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> DriveCoord {
    let [x, y] = position_world_xy(&entity.position);
    DriveCoord {
        x,
        y,
        z: object_world_z_leptons(entity, terrain),
    }
}

/// An object's GetCoords (virtual +0x48) in full: [`object_center_xy`] at the
/// object's world Z ([`object_world_z_leptons`]). A building keeps its
/// Location's Z. That Z is the floor at its Location: its Unlimbo coordinate
/// passes through `BuildingTypeClass` virtual +0x6C (`0x00464A70`), which
/// replaces the Z with `0x00578080`'s ground height at that XY.
///
/// This is not a building's +0x4C approach coordinate for docks and bunkers.
pub fn object_get_coords(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> DriveCoord {
    let [x, y] = object_center_xy(entity);
    DriveCoord {
        x,
        y,
        z: object_world_z_leptons(entity, terrain),
    }
}

/// The cell an object physically stands in, as the Cell target the Foot
/// missions anchor their scan on: the raw physical Map565730 Cell receiver,
/// never Foot's HeadTo. Real map cells retain their canonical coordinates;
/// the tagged Cell adapter does not yet preserve a retained Dummy pointer
/// across subsequent stamps.
///
/// Without terrain the object's own cell division answers; with it, the
/// canonical lookup of the object's world XY does. An object's cell is its
/// ground cell whatever its layer, so an aircraft over the map answers the
/// cell below it.
pub(crate) fn physical_cell_target(
    entities: &crate::sim::entity_store::EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<crate::sim::combat::TargetKind> {
    let actor = entities.get(id)?;
    let coord = position_world_coord(&actor.position);
    let cell = resolved_terrain.map_or(
        ((coord.x / 256) as i16, (coord.y / 256) as i16),
        |terrain| {
            let query = NativeCellQuery::canonical(terrain);
            terrain.native_cell_coord(query.lookup_world(coord.x, coord.y))
        },
    );
    Some(crate::sim::combat::TargetKind::Cell(
        cell.0 as u16,
        cell.1 as u16,
    ))
}

/// Object virtual+A4: Object41BDD0 forwards GetCoords; Building4500A0 adds
/// its type's retained TargetCoordOffset in world leptons. This differs from
/// virtual+58, whose Object410540 forwarding must keep the unshifted centre.
/// No RNG, timer or state mutation. The integer adds match4500CD/4500D5/4500D9.
pub(crate) fn object_target_coords(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
    object_type: Option<&crate::rules::object_type::ObjectType>,
) -> DriveCoord {
    let mut coord = object_get_coords(entity, terrain);
    if entity.category() == crate::map::entities::EntityCategory::Structure
        && let Some(kind) = object_type
    {
        let [x, y, z] = kind.target_coord_offset();
        coord.x = coord.x.wrapping_add(x);
        coord.y = coord.y.wrapping_add(y);
        coord.z = coord.z.wrapping_add(z);
    }
    coord
}

/// Dispatch a retained Target's virtual+48 without changing its identity.
/// Object5F65A0/Building447AC0 and Cell486840 remain the coordinate owners;
/// navigation+4C and Cell+58 (deck target coordinates) are different queries.
/// Rescue4DE04E/4DE073 and AreaGuard4D6F00 pass this XYZ to their scanner.
pub fn target_get_coords(
    target: crate::sim::combat::TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    cells: Option<&NativeCellQuery<'_>>,
) -> Option<DriveCoord> {
    match target {
        crate::sim::combat::TargetKind::Cell(rx, ry) => {
            Some(super::navcom::retained_cell_coord(rx, ry, cells))
        }
        crate::sim::combat::TargetKind::Entity(id) => {
            if let Some(entity) = entities.get(id) {
                Some(object_get_coords(
                    entity,
                    cells.map(NativeCellQuery::terrain),
                ))
            } else {
                // Terrain7F522C+48 inherits Object5F65A0: its constructor's
                // retained Location survives ground changes and expiry. So
                // does VoxelAnim7F6318+48, an AttachedSystem's owner
                // (`0x007498A5`): only its flight tail moves Location.
                if let Some(terrain) = terrain_objects.objects().get(&id) {
                    let coord = terrain.world_coord();
                    return Some(DriveCoord {
                        x: coord.x,
                        y: coord.y,
                        z: coord.z,
                    });
                }
                let coord = voxel_anims.get(id)?.world_coord();
                Some(DriveCoord {
                    x: coord.x,
                    y: coord.y,
                    z: coord.z,
                })
            }
        }
    }
}

/// Target virtual+58: Object410540 forwards virtual+48; Cell486890 uses
/// structural bridge height. FireAt70BCB0 and planning Foot4D8560 share it.
pub(crate) fn target_get_target_coords(
    target: crate::sim::combat::TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<DriveCoord> {
    match target {
        crate::sim::combat::TargetKind::Cell(..) => {
            target.cell_target_coord(terrain).map(|coord| DriveCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            })
        }
        crate::sim::combat::TargetKind::Entity(_) => target_get_coords(
            target,
            entities,
            voxel_anims,
            terrain_objects,
            terrain.map(NativeCellQuery::canonical).as_ref(),
        ),
    }
}

/// Foot4D8560/Techno705CA0, virtual+42C. An attacking object uses TarCom;
/// another Foot prefers auxiliary NavCom, then NavCom. Without a retained
/// target the raw Object+9C Location is returned, not its foundation center.
pub(crate) fn current_destination_coords(
    entity: &crate::sim::game_entity::GameEntity,
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<DriveCoord> {
    use crate::sim::{combat::TargetKind, mission::MissionType};
    let attacking = entity.mission.effective().known() == Some(MissionType::Attack);
    let target = if attacking {
        entity.attack_target.target()
    } else if entity.category() != crate::map::entities::EntityCategory::Structure {
        entity
            .navigation
            .nav_com_aux()
            .or(entity.navigation.nav_com())
            .map(TargetKind::from)
    } else {
        None
    };
    target.map_or_else(
        || Some(position_world_coord(&entity.position)),
        |target| target_get_target_coords(target, entities, voxel_anims, terrain_objects, terrain),
    )
}

/// Resolve the `to` endpoint of `ObjectClass::Distance @ 0x005F6360`
/// (its virtual `+0x48` coordinate plus its building foundation, if any).
pub(crate) fn resolve_target_distance_endpoint(
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: crate::sim::combat::TargetKind,
) -> Option<(DriveCoord, Option<(i32, i32)>)> {
    let cells = terrain.map(NativeCellQuery::canonical);
    let to = target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )?;
    let foundation = match target {
        crate::sim::combat::TargetKind::Entity(target) => entities
            .get(target)
            .filter(|entity| entity.category() == crate::map::entities::EntityCategory::Structure)
            .map(|building| {
                let (width, height) = building.seldom.type_facts.foundation().dimensions();
                (i32::from(width), i32::from(height))
            }),
        crate::sim::combat::TargetKind::Cell(..) => None,
    };
    Some((to, foundation))
}

/// [`object_distance_to`] for a caller that already holds `&GameEntity`,
/// avoiding a second id-index lookup on the source object.
#[inline]
pub(crate) fn entity_distance_to(
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
    target: crate::sim::combat::TargetKind,
) -> Option<i32> {
    let from = object_get_coords(entity, terrain);
    let (to, foundation) =
        resolve_target_distance_endpoint(entities, voxel_anims, terrain_objects, terrain, target)?;
    Some(crate::util::native_x87::object_distance(
        [from.x, from.y, from.z],
        [to.x, to.y, to.z],
        foundation,
    ))
}

/// `ObjectClass::Distance @ 0x005F6360` from object `id` to `target`: both
/// ends' GetCoords (virtual +0x48 at `0x005F6383` and `0x005F6391`,
/// [`target_get_coords`]) through
/// [`crate::util::native_x87::object_distance`], less a building Target's
/// foundation. None where either object is gone.
pub(crate) fn object_distance_to(
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    target: crate::sim::combat::TargetKind,
) -> Option<i32> {
    let cells = terrain.map(NativeCellQuery::canonical);
    let from = target_get_coords(
        crate::sim::combat::TargetKind::Entity(id),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )?;
    let (to, foundation) =
        resolve_target_distance_endpoint(entities, voxel_anims, terrain_objects, terrain, target)?;
    Some(crate::util::native_x87::object_distance(
        [from.x, from.y, from.z],
        [to.x, to.y, to.z],
        foundation,
    ))
}

/// `CellClass::GetGroundHeight @ 0x00578080` at full world XY. With resolved
/// terrain that is [`query_ground_height`] through the canonical query. A
/// PathGrid supplies the cell's level and slope only for headless callers
/// without resolved terrain; `None` when neither holds the cell.
fn ground_at(
    world_xy: [i32; 2],
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> Option<Result<i32, String>> {
    if let Some(terrain) = terrain {
        let point = DriveCoord {
            x: world_xy[0],
            y: world_xy[1],
            z: 0,
        };
        return Some(query_ground_height(
            &NativeCellQuery::canonical(terrain),
            point,
        ));
    }
    let rx = (world_xy[0] / 256) as i16;
    let ry = (world_xy[1] / 256) as i16;
    let cell = path_grid?.cell(rx as u16, ry as u16)?;
    Some(
        ground_height_leptons(cell.ground_level, cell.slope_type, world_xy[0], world_xy[1])
            .map_err(|error| format!("{error:?}")),
    )
}

/// The sampled ground, or `None` (keeping the raw Z) for a slope the evaluator
/// does not model.
fn supported_ground(ground: Result<i32, String>, world_xy: [i32; 2]) -> Option<i32> {
    ground
        .inspect_err(|error| log::warn!("ground pose at {world_xy:?}: {error}; retaining raw Z"))
        .ok()
}

/// Sample the live surface at full world XY: the ground plus the deck when
/// `on_bridge`, which is the Z SetHeight(0) writes. Missing headless terrain
/// leaves the caller's existing coordinate authoritative.
pub(crate) fn ground_surface_z_at(
    world_xy: [i32; 2],
    on_bridge: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> Option<i32> {
    if on_bridge && let Some(deck) = corrected_deck_z_at_xy(world_xy, terrain) {
        return Some(deck);
    }
    let ground = supported_ground(ground_at(world_xy, terrain, path_grid)?, world_xy)?;
    Some(z_at_height(ground, 0, on_bridge))
}

fn corrected_deck_z_at_xy(
    world_xy: [i32; 2],
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<i32> {
    let [x, y] = world_xy;
    let packed = crate::util::lepton::lepton_to_cell_packed;
    let terrain = terrain?;
    let index = terrain.native_fixed_cell_index(packed(x), packed(y))?;
    corrected_deck_z(terrain, NativeCellIdentity::Real(index))
}

/// Retained live high-bridge Z for a caller that already resolved its Cell.
pub fn corrected_deck_z(terrain: &ResolvedTerrainGrid, cell: NativeCellIdentity) -> Option<i32> {
    terrain
        .corrected_high_bridge_deck_at(cell)
        .map(|level| i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS)
}

/// `ObjectClass::SetHeight @ 0x005F5FA0`'s Z for a sampled ground: the
/// requested height gains the deck (`[0x00AC13BC]`) when OnBridge
/// (`0x005F5FAB..0x005F5FB5`), then the ground under the Location
/// (`0x00578080`) is added (`0x005F5FFB`, `0x005F6044`).
pub(crate) fn z_at_height(ground: i32, height: i32, on_bridge: bool) -> i32 {
    ground.wrapping_add(height).wrapping_add(if on_bridge {
        BRIDGE_DECK_HEIGHT_LEPTONS
    } else {
        0
    })
}

/// `ObjectClass::GetHeight @ 0x005F5F40` for a sampled ground: the Z less the
/// ground and, OnBridge, the deck. The inverse of [`z_at_height`].
pub fn height_at_z(z: i32, ground: i32, on_bridge: bool) -> i32 {
    z.wrapping_sub(ground).wrapping_sub(if on_bridge {
        BRIDGE_DECK_HEIGHT_LEPTONS
    } else {
        0
    })
}

impl Simulation {
    /// `FootClass::SetLocation` in full: a marked object (`+0x74`) leaves its
    /// cell through Mark(UP) and rejoins it through Mark(DOWN) around the
    /// write (`0x004DB83F..0x004DB866`); either way [`foot_set_location`]
    /// does the write and the OpenTopped riders.
    pub fn foot_set_location_marked(
        &mut self,
        id: u64,
        coord: DriveCoord,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) {
        foot_set_location_marked(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            coord,
            rules,
            registry,
        )
    }
}

/// `FootClass::SetLocation` in full: a marked object (`+0x74`) leaves its
/// cell through Mark(UP) and rejoins it through Mark(DOWN) around the
/// write (`0x004DB83F..0x004DB866`); either way [`foot_set_location`]
/// does the write and the OpenTopped riders.
pub(crate) fn foot_set_location_marked(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    coord: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let marked = substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.lifecycle.cell_marked());
    if marked {
        foot_mark_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            id,
            rules,
            registry,
        );
    }
    foot_set_location(&mut substrate.entities, id, coord, rules, interner);
    if marked {
        foot_mark_put(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            rules,
            registry,
        );
    }
}

impl Simulation {
    /// `ObjectClass::SetHeight @ 0x005F5FA0` for an object id. A marked object
    /// (`+0x74`) leaves its cell through its own Mark (vt+0x124, `0x005F5FC8`)
    /// before the Z write and marks again after it (`0x005F6009`), so a Foot
    /// is prepended to its cell's list again and the cell recalculates. That
    /// happens at a crash impact (Fly `0x004CD7BF`, Jumpjet notice
    /// `0x007461B9`, Infantry notice `0x00522B7D`/`0x00522B8B`) and a fall's
    /// landing (`0x005F3F7A`). An unmarked object takes the Z write alone
    /// ([`Self::set_object_height_unmarked`]).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_object_height(
        &mut self,
        id: u64,
        height: i32,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        set_object_height(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            height,
            rules,
            effects,
        )
    }
}

/// `ObjectClass::SetHeight @ 0x005F5FA0` for an object id. A marked object
/// (`+0x74`) leaves its cell through its own Mark (vt+0x124, `0x005F5FC8`)
/// before the Z write and marks again after it (`0x005F6009`), so a Foot
/// is prepended to its cell's list again and the cell recalculates. That
/// happens at a crash impact (Fly `0x004CD7BF`, Jumpjet notice
/// `0x007461B9`, Infantry notice `0x00522B7D`/`0x00522B8B`) and a fall's
/// landing (`0x005F3F7A`). An unmarked object takes the Z write alone
/// ([`Self::set_object_height_unmarked`]).
pub(crate) fn set_object_height(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    height: i32,
    rules: &crate::rules::ruleset::RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);
    let marked = substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.lifecycle.cell_marked());
    if marked {
        unmark_entity_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            session,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            &mut *structure_navigation_cells,
            &mut *resolved_terrain,
            bridge_state,
            &mut *overlay_grid,
            id,
            context.reborrow(),
        );
    }
    Simulation::set_object_height_unmarked(&mut *substrate, &*resolved_terrain, id, height);
    if marked {
        mark_entity_put_leaving_discovery(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            bridge_state,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            triggers,
            id,
            context,
        );
    }
}

impl Simulation {
    /// SetHeight's unmarked arm (`0x005F6017..`): [`set_height`] for an
    /// object id. Hover's altitude step (`0x00513E74..0x00513E8C`) clears
    /// `+0x74` around its SetHeight, so it always takes this arm.
    ///
    /// It samples terrain only, as GetHeight ([`current_fly_height`]) does, so
    /// `SetHeight(GetHeight() + n)` round-trips without a map too.
    ///
    /// [`current_fly_height`]: super::air_movement::current_fly_height
    pub(crate) fn set_object_height_unmarked(
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        height: i32,
    ) {
        let Some(entity) = substrate.entities.get_mut(id) else {
            return;
        };
        let on_bridge = entity.on_bridge();
        entity
            .position
            .set_height(on_bridge, height, resolved_terrain.as_ref(), None);
    }
}

/// Object+1C4 (`ObjectClass::GetCell @ 0x005F6A10`) for a live object in the
/// caller's own Cell query: virtual+4C with a null requester
/// ([`super::navcom::object_navigation_coordinate`]), then one lookup.
pub fn entity_navigation_cell_identity(
    entity: &crate::sim::game_entity::GameEntity,
    cells: &NativeCellQuery<'_>,
    rules: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Result<NativeCellIdentity, String> {
    let coordinate = super::navcom::object_navigation_coordinate(
        entity,
        None,
        Some(cells.terrain()),
        rules,
        || Err("a null requester has no coordinate".into()),
    )?;
    Ok(navigation_cell_lookup(coordinate, cells))
}

/// GetCell's tail (`0x005F6A1F..0x005F6A5A`): the XY truncated toward zero to
/// signed cell words, then one Map5657A0 lookup.
fn navigation_cell_lookup(
    coordinate: DriveCoord,
    cells: &NativeCellQuery<'_>,
) -> NativeCellIdentity {
    cells.lookup(((coordinate.x / 256) as i16, (coordinate.y / 256) as i16))
}
