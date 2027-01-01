//! Whether a building may stand on a cell, and on its whole foundation.
//!
//! The one owner of `CellClass::Is_Clear_To_Build @ 0x0047C620` and the
//! foundation walk over it, `BuildingTypeClass::CanPlaceAt @ 0x00464AC0`
//! (vtable `+0xA8`) → `TechnoTypeClass::CanPlaceAt @ 0x00716150`, and of the
//! computer's clearing of a site before it places there
//! (`BuildingTypeClass::Flush_For_Placement @ 0x0045EE70`). Its callers
//! here: player placement (the cursor's per-cell test `0x0047EE93` and the
//! wall fill scan `0x0058886E`), MCV Deploy (`0x007394D2`), TryToDeploy
//! (`0x00738E08`, `0x00739333`) and the building/terrain answers of the live
//! cell-entry query (`BuildingTypeClass::CanPlaceAt`, TerrainType
//! `0x0071C554`).
//!
//! The shared scenario-init / forced-placement bracket `0xA8E7AC` admits
//! immediately when nonzero (`0x0047C632`); ordinary gameplay keeps it clear.
//! The byte
//! at `0xA8E9A0` is set once a game runs, so the object tests are live; the
//! editor byte `0xA8ED6B` is clear, so the cell must lie in the playfield
//! (`Is_Cell_In_Playfield(cell, 1)`, `0x0047C878`) and an overlay the type
//! cannot share rejects it (`0x0047C9A7`).

use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::{OverlayId, OverlayTypeRegistry};
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cheats::debug_flags_for;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::unit_mark_up_raw_cleared;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::locomotor_owner::locomotor_occupation_cleared;
use crate::sim::movement::scatter_cell_contacts;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::occupancy::{CellObjectMember, RawCellKey};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::cell_objects;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::map_cell_in_bounds;

/// CellClass+0x140 bit tested beside `0x400` by both the overlay and the
/// terrain arms: a high bridge over the cell.
const FLAG_HIGH_BRIDGE: u32 = 0x100;
/// CellClass+0x140 bit `0x400`, the bridge body/ramp marker.
const FLAG_BRIDGE_BODY: u32 = 0x400;
/// CellClass+0x124 bits `0x3F`: infantry sub-cells and a vehicle.
const OCCUPATION_INFANTRY_OR_VEHICLE: u8 = 0x3F;
/// Overlay indices the wall arms compare (`0x0047C8B1`, `0x0047C903`):
/// GASAND 0, GAWALL 2 and NAWALL 0x1A in the stock `[OverlayTypes]` list.
pub(crate) const OVERLAY_GASAND: OverlayId = 0;
pub(crate) const OVERLAY_GAWALL: OverlayId = 2;
pub(crate) const OVERLAY_NAWALL: OverlayId = 0x1A;
/// The laser fence overlay a `LaserFence=` type may stand on (`0x0047C961`).
const OVERLAY_LASER_FENCE: OverlayId = 0x7E;
/// The overlay data a wall reaches once damaged (`0x0047C8D4`, `0x0047C926`):
/// the high nibble is the damage stage.
const WALL_DAMAGED_DATA: u8 = 0x10;

/// The SpeedType a building type carries into Is_Clear_To_Build.
/// `BuildingTypeClass::ReadINI` overwrites TechnoType+0x67C with
/// `WaterBound ? Float : -1` after reading (`0x0045FF85..0x0045FFA9`), so a
/// building's own `SpeedType=` line never reaches placement.
pub fn building_speed_type(ty: &ObjectType) -> Option<SpeedType> {
    ty.water_bound.then_some(SpeedType::Float)
}

/// A Unit lifted around a placement test without moving it, as Unit
/// What_Action's self arm lifts its `DeploysInto=` unit
/// (`0x0073FF5C..0x0073FF81`, put back at `0x0073FFC8..0x0073FFD9`): Mark(UP)
/// takes it off its Cell's object list and clears its vehicle bit (0x20)
/// where it is marked, and its locomotor's Mark_All_Occupation_Bits(0)
/// clears the bits its track holds, the next Cell of a driving unit
/// included. The test reads that state instead of writing it.
pub struct LiftedUnit {
    id: u64,
    /// Cells whose ground-plane vehicle bit the lift clears.
    ground_cells: Vec<(u16, u16)>,
}

impl LiftedUnit {
    /// [`Self::read`] for unit `id` in `sim`.
    pub fn of(sim: &crate::sim::world::Simulation, id: u64) -> Self {
        Self::read(
            &sim.substrate,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            id,
        )
    }

    pub(crate) fn read(
        substrate: &ObjectSubstrate,
        path_grid: Option<&PathGrid>,
        terrain: Option<&ResolvedTerrainGrid>,
        id: u64,
    ) -> Self {
        let ground_cells = unit_mark_up_raw_cleared(&substrate.entities, path_grid, terrain, id)
            .into_iter()
            .chain(locomotor_occupation_cleared(
                substrate, path_grid, terrain, id,
            ))
            .filter(|&(_, layer)| layer != MovementLayer::Bridge)
            .map(|(at, _)| at)
            .collect();
        Self { id, ground_cells }
    }

    fn clears_ground(&self, cell: (u16, u16)) -> bool {
        self.ground_cells.contains(&cell)
    }
}

impl Simulation {
    /// [`can_place_building_at`] for a test outside the simulation, for no
    /// house, on the canonical cells.
    #[cfg(any(test, feature = "test-support"))]
    pub fn can_place_building_at_for_test(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        origin: (i16, i16),
    ) -> bool {
        can_place_building_at(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules,
            Some(rules.overlay_registry()),
            ty,
            origin,
            None,
            None,
            None,
        )
    }

    /// [`can_place_building_at`] for a test outside the simulation with an
    /// explicit owning house and no overlay registry.
    #[cfg(any(test, feature = "test-support"))]
    pub fn can_place_building_at_for_house_for_test(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        origin: (i16, i16),
        house: Option<InternedId>,
    ) -> bool {
        can_place_building_at(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules,
            None,
            ty,
            origin,
            house,
            None,
            None,
        )
    }
}

/// `BuildingTypeClass::CanPlaceAt @ 0x00464AC0`: a `PlaceAnywhere=` type
/// stands anywhere (`0x00464AC0..0x00464ACC`); otherwise
/// `TechnoTypeClass::CanPlaceAt @ 0x00716150` walks the foundation list from
/// `origin`. `origin == (0, 0)` (`Cell::Empty`, `0x0071615F`) is refused. Every
/// foundation cell is looked up through `MapClass::GetCellAt` (which stamps the
/// shared dummy off the map) and tested — the walk does not stop at the first
/// refusal. The foundation must be clear everywhere, except for a `ToTile=`
/// type, which needs one clear cell (`0x00716260..0x00716280`).
/// Simulation callers use the canonical lookup (`None`); presentation carries
/// its isolated query through this same walk and every nested Cell decision.
/// `lifted` reads the map as it stands while that Unit is lifted for the
/// test ([`LiftedUnit`]).
pub fn can_place_building_at(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    ty: &ObjectType,
    origin: (i16, i16),
    house: Option<InternedId>,
    native_cells: Option<&NativeCellQuery<'_>>,
    lifted: Option<&LiftedUnit>,
) -> bool {
    if ty.place_anywhere {
        return true;
    }
    if origin == (0, 0) {
        return false;
    }
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let canonical = NativeCellQuery::canonical(terrain);
    let cells = native_cells.unwrap_or(&canonical);
    let speed = building_speed_type(ty);
    let mut refused = false;
    let mut admitted = false;
    for (dx, dy) in ty.foundation.cell_offsets() {
        let cell = cells.lookup((origin.0.wrapping_add(dx), origin.1.wrapping_add(dy)));
        if is_clear_to_build(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            resolved_terrain,
            overlays,
            rules,
            registry,
            cell,
            speed,
            Some(ty),
            house,
            Some(cells),
            lifted,
        ) {
            admitted = true;
        } else {
            refused = true;
        }
    }
    if resolved_to_tile(terrain, ty) {
        admitted
    } else {
        !refused
    }
}

/// Native read-only building footprint admission for a canonical terrain
/// grid. Callers must first check that their viewer has the footprint in
/// sight; this function does not grant any visibility.
/// Unlike the internal placement check this does not accept lifted objects
/// or a noncanonical cell lookup. The ToTile any/all rule remains native.
#[allow(clippy::too_many_arguments)]
pub fn preview_known_building_footprint(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    terrain: &ResolvedTerrainGrid,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    ty: &ObjectType,
    owner: InternedId,
    footprint: &[(u16, u16)],
) -> bool {
    let native_cells = NativeCellQuery::canonical(terrain);
    let speed = building_speed_type(ty);
    let to_tile = resolved_to_tile(terrain, ty);
    let clear = |&(x, y): &(u16, u16)| {
        is_clear_to_build(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            Some(terrain),
            overlays,
            rules,
            registry,
            native_cells.lookup((x as i16, y as i16)),
            speed,
            Some(ty),
            Some(owner),
            Some(&native_cells),
            None,
        )
    };
    // Preserve the old preview's evaluation of every cell (including the
    // canonical dummy lookup), rather than short-circuiting the traversal.
    let mut any = false;
    let mut all = true;
    for cell in footprint {
        let admitted = clear(cell);
        any |= admitted;
        all &= admitted;
    }
    if to_tile { any } else { all }
}

/// `CellClass::Is_Clear_To_Build @ 0x0047C620` for `cell`, `speed` (`None` is
/// -1), the building type (`None` for a TerrainType's test) and the placing
/// house (`None` is null; it matches an unowned wall).
/// A supplied query must be the context that resolved `cell`, so retained
/// Dummy coordinates/ground fields come from that identity without relookup.
/// `lifted` is a Unit its caller lifts around the test ([`LiftedUnit`]).
pub fn is_clear_to_build(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    cell: NativeCellIdentity,
    speed: Option<SpeedType>,
    ty: Option<&ObjectType>,
    house: Option<InternedId>,
    native_cells: Option<&NativeCellQuery<'_>>,
    lifted: Option<&LiftedUnit>,
) -> bool {
    // Original47C632 returns true while the shared A8E7AC bracket is raised.
    // Building440580 still enters449440; the bypass belongs to this cell
    // decision, not to a caller-specific skipping of Building's admission.
    if object_placement_scope_active(object_placement_scope_depth) {
        return true;
    }
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let canonical = NativeCellQuery::canonical(terrain);
    let cells = native_cells.unwrap_or(&canonical);
    if let Some(ty) = ty
        && !objects_admit(
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            rules,
            terrain,
            cell,
            ty,
            house,
            lifted,
        )
    {
        return false;
    }
    if !crate::sim::cell_rect::retained_cell_is_in_playfield(cell, playfield_bounds, cells) {
        return false;
    }
    // Deliberate offline trainer override; object occupancy and bounds above still apply.
    if ty.is_some()
        && house.is_some_and(|house| {
            debug_flags_for(session, debug_tools, houses, house).build_anywhere
        })
    {
        return true;
    }
    let flags = cells.flags(cell);
    let slope = cells.ground_fields(cell).1;
    if let NativeCellIdentity::Real(index) = cell {
        let (rx, ry) = (terrain.cells()[index].rx, terrain.cells()[index].ry);
        if let Some(overlay) = overlays.map(|grid| *grid.cell(rx, ry))
            && let Some(overlay_id) = overlay.overlay_id
        {
            let house_side = house
                .and_then(|id| houses.get(&id))
                .map(|house| house.side_index());
            return overlay_admits(
                rules,
                registry,
                overlay_id,
                overlay.overlay_data,
                overlay.wall_owner,
                ty,
                house,
                house_side,
                flags,
                slope,
            );
        }
    }
    // 0x0047C9CD: the ground itself. A LandType section missing from every
    // rules layer leaves its row as the process started it, 0.0 speeds and
    // not Buildable (`RulesClass::ReadSpeedTypeLandTypeTable @ 0x00674000`
    // skips it); a missing key reads 1.0 or false.
    let land = cells.land_type(cell) as u8;
    let semantics = rules.terrain_rules.semantics_for_land_type(land);
    match speed {
        None => {
            if flags & (FLAG_HIGH_BRIDGE | FLAG_BRIDGE_BODY) != 0 || slope != 0 {
                return false;
            }
            if ty.is_some_and(|ty| ty.naval) {
                // `0x0047CA0F..0x0047CA25`: a Naval type needs a WaterSet tile.
                terrain.native_cell_is_water_set_tile(cell)
            } else {
                semantics.is_some_and(|land| land.buildable)
            }
        }
        // The LandType's float speed for this SpeedType is not 0.0
        // (`0x0047CA4D..0x0047CA6A`).
        Some(speed) => semantics.is_some_and(|land| {
            land.cost_for_speed_type(speed)
                .is_none_or(|cost| !cost.is_zero())
        }),
    }
}

/// What `BuildingTypeClass::Flush_For_Placement @ 0x0045EE70` answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flush {
    /// 0: nothing stands in the way, or the origin is (0, 0).
    Clear,
    /// 1: allied units stand in the way and were told to leave, or are
    /// leaving already.
    Scattered,
    /// 2: something that will not leave stands in the way.
    Blocked,
}

/// `BuildingTypeClass::Flush_For_Placement @ 0x0045EE70` for `ty` at `origin`
/// and the placing `house`: over the foundation cells on the map
/// (`MapClass::In_Bounds`), an overlay blocks (a `WallTower=` type may stand
/// on GAWALL, `0x0045EF11..0x0045EF26`), and so does the cell's first object
/// (`+0xE4`) when it is a Terrain object, a building that refuses the upgrade
/// (`0x00452670` skips an admitted host), or a unit whose house is
/// not allied to `house`. Any other unit counts as told to leave; unless it
/// is heading elsewhere already (a NavCom other than its own cell,
/// `0x0045EF9D..0x0045EFDF`), its cell is scattered
/// (`CellClass::Scatter_Objects @ 0x00481670` with a null source, forced, on
/// the ground list). The scan stops at the first blocker. A receiver error
/// (malformed live state) is logged and leaves that receiver in place.
/// Sim-scale deviation (notes wait for the world caller): the Scatters apply
/// after the scan, in cell order, where gamemd makes each before it reads
/// the next cell; a Scatter changes only its own cell's units, which the scan
/// has passed.
pub(crate) fn flush_for_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    ty: &ObjectType,
    origin: (i16, i16),
    house: InternedId,
) -> Flush {
    if origin == (0, 0) {
        return Flush::Clear;
    }
    let wall_tower = rules
        .general
        .building_types
        .wall_tower
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id));
    let mut scattered = false;
    for (dx, dy) in ty.foundation.cell_offsets() {
        let cell = (origin.0.wrapping_add(dx), origin.1.wrapping_add(dy));
        if !map_cell_in_bounds(playfield_bounds, playfield_size_height, cell) {
            continue;
        }
        let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
            continue;
        };
        let overlay = overlays.and_then(|grid| grid.cell(rx, ry).overlay_id);
        if overlay.is_some_and(|overlay| !(wall_tower && overlay == OVERLAY_GAWALL)) {
            return Flush::Blocked;
        }
        let Some(first) = cell_objects(occupancy, terrain_objects, (rx, ry), MovementLayer::Ground)
            .find(|member| {
                !matches!(member, CellObjectMember::Terrain(_))
                    || buildable_terrain_bits_at(terrain_objects, rules, interner, rx, ry).is_none()
            })
        else {
            continue;
        };
        let CellObjectMember::Entity(id) = first else {
            return Flush::Blocked;
        };
        let Some(object) = entities.get(id) else {
            continue;
        };
        let allied = alliances.is_allied(interner, object.owner(), house);
        if object.category().is_structure() {
            // Flush45EF68..45EF7B skips this host, then scans the remaining
            // foundation cells. Overlay admission above still applies.
            if crate::sim::building_upgrades::can_install_building_upgrade_with_alliances(
                entities, interner, id, ty, house, rules, houses, alliances,
            ) {
                continue;
            }
            return Flush::Blocked;
        }
        if !allied {
            return Flush::Blocked;
        }
        scattered = true;
        let own_cell =
            crate::sim::components::NavTargetRef::cell(object.position.rx(), object.position.ry());
        if object
            .navigation
            .nav_com()
            .is_some_and(|nav_com| nav_com != own_cell)
        {
            continue;
        }
        scatter_cell_contacts(
            occupancy,
            entities,
            &mut *call_follow_ups,
            interner,
            houses,
            cell,
            false,
            crate::sim::movement::CellScatter::Insist,
            rules,
        );
    }
    if scattered {
        Flush::Scattered
    } else {
        Flush::Clear
    }
}

/// The type-specific object tests before the playfield test
/// (`0x0047C638..0x0047C866`).
/// Phobos `CanBeBuiltOn` reduced to the raw occupation bits a buildable
/// Terrain object owns in one cell. `None` means no live object or the type
/// refuses placement.
fn buildable_terrain_bits_at(
    terrain_objects: &TerrainObjectStore,
    rules: &RuleSet,
    interner: &StringInterner,
    rx: u16,
    ry: u16,
) -> Option<u8> {
    if !rules.phobos() {
        return None;
    }
    // `CellClass_CanThisExistHere_IgnoreSomething` walks the full FirstObject
    // chain, so a second, non-buildable Terrain still refuses the cell even
    // when the head type is buildable. The returned mask is the OR of the live
    // buildable members' occupy bits; `Some(0)` remains a valid passable+
    // buildable cell.
    let mut bits = 0u8;
    let mut found = false;
    for id in terrain_objects.members_at((rx, ry)) {
        let Some(object) = terrain_objects.get(id).filter(|object| object.is_live()) else {
            continue;
        };
        found = true;
        let terrain_type =
            rules.terrain_object_type_case_insensitive(interner.resolve(object.type_ref()))?;
        if !terrain_type.can_be_built_on(
            rules.general.tibtree_can_be_built_on,
            rules.general.terrain_can_be_built_on,
        ) {
            return None;
        }
        bits |= crate::sim::terrain_object::terrain_raw_occupation_mask(object.occupation_bits());
    }
    found.then_some(bits)
}

fn objects_admit(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: &RuleSet,
    terrain: &ResolvedTerrainGrid,
    cell: NativeCellIdentity,
    ty: &ObjectType,
    house: Option<InternedId>,
    lifted: Option<&LiftedUnit>,
) -> bool {
    let lifted_id = lifted.map(|lifted| lifted.id);
    let members: Vec<CellObjectMember> = match cell {
        NativeCellIdentity::Real(index) => {
            let cell = &terrain.cells()[index];
            cell_objects(
                occupancy,
                terrain_objects,
                (cell.rx, cell.ry),
                MovementLayer::Ground,
            )
            .filter(|member| Some(*member) != lifted_id.map(CellObjectMember::Entity))
            .collect()
        }
        // The shared dummy carries no object list.
        NativeCellIdentity::Dummy => Vec::new(),
    };
    let lifted_bits = match (lifted, cell) {
        (Some(lifted), NativeCellIdentity::Real(index))
            if lifted.clears_ground((terrain.cells()[index].rx, terrain.cells()[index].ry)) =>
        {
            crate::sim::occupancy::VEHICLE_OCCUPATION_BIT
        }
        _ => 0,
    };
    let category = |member: &CellObjectMember| match *member {
        CellObjectMember::Entity(id) => entities.get(id).map(|e| e.category()),
        CellObjectMember::Terrain(_) => None,
    };
    let is_terrain = |member: &CellObjectMember| matches!(member, CellObjectMember::Terrain(_));
    // Phobos `CanBeBuiltOn` (MapClass_IsAreaFree 0x586780): a buildable
    // Terrain does not block the placement, and the finite terrain bits it
    // set in the raw plane are not part of the building's clearance test.
    // `Some(0)` is meaningful: a passable buildable Terrain has no occupy bit
    // left but must still be admitted.
    let buildable_terrain_bits = match cell {
        NativeCellIdentity::Real(index) => buildable_terrain_bits_at(
            terrain_objects,
            rules,
            interner,
            terrain.cells()[index].rx,
            terrain.cells()[index].ry,
        ),
        NativeCellIdentity::Dummy => None,
    };
    let occupation_clear = || {
        let key = RawCellKey::from_native(terrain, cell);
        raw_occupation.bits_at(key, MovementLayer::Ground)
            & !lifted_bits
            & !buildable_terrain_bits.unwrap_or(0)
            & OCCUPATION_INFANTRY_OR_VEHICLE
            == 0
    };
    let terrain_allowed =
        |member: &CellObjectMember| is_terrain(member) && buildable_terrain_bits.is_some();
    if ty.laser_fence {
        // 0x0047C640..0x0047C69E: no Building, then no Terrain, in the list.
        !members.iter().any(|member| {
            category(member).is_some_and(|c| c.is_structure())
                || (is_terrain(member) && !terrain_allowed(member))
        })
    } else if ty.laser_fence_post || ty.gate {
        // 0x0047C7C8..0x0047C851: the first Aircraft in the list, else the
        // nearest Techno, else the first Terrain. Only a LaserFence building
        // of the placing house may share the cell.
        let aircraft = members
            .iter()
            .find(|member| category(member).is_some_and(|c| c.is_aircraft()))
            .copied();
        let blocker = aircraft
            .or_else(|| {
                let NativeCellIdentity::Real(index) = cell else {
                    return None;
                };
                let cell = &terrain.cells()[index];
                nearest_cell_object(
                    occupancy,
                    entities,
                    (cell.rx, cell.ry),
                    MovementLayer::Ground,
                    lifted_id,
                )
                .map(CellObjectMember::Entity)
            })
            .or_else(|| {
                members
                    .iter()
                    .find(|member| is_terrain(member) && !terrain_allowed(member))
                    .copied()
            });
        match blocker {
            None => occupation_clear(),
            Some(CellObjectMember::Entity(id)) => {
                entities.get(id).is_some_and(|e| {
                    e.category().is_structure()
                        && interner
                            .object_type(e.type_ref(), rules)
                            .is_some_and(|blocker| blocker.laser_fence)
                        && Some(e.owner()) == house
                }) && occupation_clear()
            }
            Some(CellObjectMember::Terrain(_)) => false,
        }
    } else if resolved_to_tile(terrain, ty) {
        // 0x0047C76B..0x0047C7C3: a valid current tile must be Morphable,
        // and no Building may stand in the list.
        // The ToTile name resolved through the resident tile registry this
        // query reads, so it answers.
        let tile = terrain.native_cell_tile_index(cell);
        terrain.tile_allows_morph_placement(tile) == Ok(true)
            && !members
                .iter()
                .any(|member| category(member).is_some_and(|c| c.is_structure()))
    } else {
        // 0x0047C701..0x0047C866: no Aircraft, no Techno at all (Find_Nearest
        // answers one whenever the list holds any), no Terrain, and neither
        // infantry nor a vehicle holds the cell's occupation bits.
        members.iter().all(terrain_allowed) && occupation_clear()
    }
}

/// The overlay arm (`0x0047C88D..0x0047C9C7`). `wall_owner` is the House that
/// Cell+0x50 names, if any.
fn overlay_admits(
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    overlay_id: OverlayId,
    overlay_data: u8,
    wall_owner: Option<InternedId>,
    ty: Option<&ObjectType>,
    house: Option<InternedId>,
    house_side: Option<i32>,
    flags: u32,
    slope: u8,
) -> bool {
    let ares = rules.ares_form();
    if npatch_gate_on_wall(
        rules,
        registry,
        overlay_id,
        overlay_data,
        wall_owner,
        ty,
        house,
        house_side,
    ) {
        return true;
    }
    if ares
        && ares_gate_on_wall(
            rules,
            registry,
            overlay_id,
            overlay_data,
            wall_owner,
            ty,
            house,
        )
    {
        return true;
    }
    let Some(ty) = ty else {
        return false;
    };
    if !ares {
        let damaged = || own_damaged_wall(registry, ty, overlay_id, overlay_data);
        let gates = &rules.general.building_types;
        if matches!(overlay_id, OVERLAY_GASAND | OVERLAY_GAWALL)
            && (damaged() || gates.stands_on_gdi_wall(&ty.id))
            && wall_owner == house
        {
            return true;
        }
        if overlay_id == OVERLAY_NAWALL
            && (damaged() || gates.stands_on_nod_wall(&ty.id))
            && wall_owner == house
        {
            return true;
        }
    }
    // A LaserFence type on the fence overlay or on ore
    // (`OverlayToTiberiumIndex @ 0x005FDD20` != -1).
    if ty.laser_fence
        && (overlay_id == OVERLAY_LASER_FENCE
            || registry.is_some_and(|registry| {
                match registry.tiberium_type_for_overlay(&rules.tiberium_types, overlay_id) {
                    Ok(class) => class.is_some(),
                    Err(error) => {
                        // Safe admission refusal: malformed resource state
                        // must not become permission to stamp a building.
                        log::warn!("Cannot admit LaserFence over overlay {overlay_id}: {error}");
                        false
                    }
                }
            }))
    {
        return flags & (FLAG_HIGH_BRIDGE | FLAG_BRIDGE_BODY) == 0 && slope == 0;
    }
    false
}

/// BuildingType+0xE54 `ToOverlay=` is this overlay (compared by OverlayType
/// index) and the overlay data has reached the damaged stage.
fn own_damaged_wall(
    registry: Option<&OverlayTypeRegistry>,
    ty: &ObjectType,
    overlay_id: OverlayId,
    overlay_data: u8,
) -> bool {
    overlay_data >= WALL_DAMAGED_DATA
        && ty
            .to_overlay
            .as_deref()
            .and_then(|name| registry?.id_for_name(name))
            == Some(overlay_id)
}

/// NPatch `OverlayWalls=` side arms: the same house's wall overlay accepts
/// that Side's `SideGateOne/Two=` types, and a damaged wall of the matching
/// overlay may be rebuilt. `OverlayWalls` entries index the Side, so a fifth
/// and later Side uses its own entry.
fn npatch_gate_on_wall(
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    overlay_id: OverlayId,
    overlay_data: u8,
    wall_owner: Option<InternedId>,
    ty: Option<&ObjectType>,
    house: Option<InternedId>,
    house_side: Option<i32>,
) -> bool {
    if !rules.npatch() || house != wall_owner {
        return false;
    }
    let Some(ty) = ty else {
        return false;
    };
    let Some(side) = house_side
        .filter(|side| *side >= 2)
        .and_then(|side| usize::try_from(side).ok())
    else {
        return false;
    };
    let gates = &rules.general.building_types;
    if overlay_id != gates.wall_overlay_for_side(side) {
        return false;
    }
    own_damaged_wall(registry, ty, overlay_id, overlay_data)
        || gates.stands_on_side_wall(side, &ty.id)
}

/// Ares 3.0 CellClass_CanThisExistHere_GateOnWall `10015780` (hook
/// `0x0047C8AB`), in place of the two stock wall arms
/// (`0x0047C8B1..0x0047C94D`). The placing house must own the wall first;
/// then a `Gate=` type stands on any `Wall=yes` overlay, and a type whose
/// `ToOverlay=` is the overlay on its damaged stage stands on any overlay
/// index, not only GASAND, GAWALL and NAWALL. Otherwise the stock type lists
/// decide, compared as Rules pointers: a null `ty` (a TerrainType's test)
/// matches an unset `[General]` entry. A refusal continues at the laser
/// fence arm (`0x0047C94F`).
fn ares_gate_on_wall(
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    overlay_id: OverlayId,
    overlay_data: u8,
    wall_owner: Option<InternedId>,
    ty: Option<&ObjectType>,
    house: Option<InternedId>,
) -> bool {
    if house != wall_owner {
        return false;
    }
    if let Some(ty) = ty {
        let wall = registry
            .and_then(|registry| registry.flags(overlay_id))
            .is_some_and(|flags| flags.wall);
        if (ty.gate && wall) || own_damaged_wall(registry, ty, overlay_id, overlay_data) {
            return true;
        }
    }
    let is = |name: &Option<String>| match (name.as_deref(), ty) {
        (None, None) => true,
        (Some(name), Some(ty)) => name.eq_ignore_ascii_case(&ty.id),
        _ => false,
    };
    let types = &rules.general.building_types;
    match overlay_id {
        OVERLAY_GASAND | OVERLAY_GAWALL => {
            [&types.wall_tower, &types.gdi_gate_one, &types.gdi_gate_two]
                .into_iter()
                .any(is)
        }
        OVERLAY_NAWALL => [&types.nod_gate_one, &types.nod_gate_two]
            .into_iter()
            .any(is),
        _ => false,
    }
}

/// BuildingType+0xE58: `ToTile=` resolves (`0x00465CC0` → `0x00544CE0`) only
/// when the theater registers that tile name. A terrain without a resident
/// tile registry registers none.
pub fn resolved_to_tile(terrain: &ResolvedTerrainGrid, ty: &ObjectType) -> bool {
    ty.to_tile.as_deref().is_some_and(|name| {
        terrain
            .resolve_registered_tile_name(name)
            .ok()
            .flatten()
            .is_some()
    })
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "build_site_tests.rs"]
mod tests;
