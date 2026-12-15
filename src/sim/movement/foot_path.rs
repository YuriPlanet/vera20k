//! `FootClass::Find_Path` 0x004D3920, shared by every ground Foot class.
//!
//! The no-queue callers (Walk 0x75AFC5, Drive 0x4B28A3, Ship 0x6A1EF3) arm
//! their own movement timer and then enter this body with `(cell, 0, 0)`.
//! Order: clear one path head (0x4D392A), the zone precheck `+0x2CC`
//! (0x4D397F, Foot 0x4D3810 for both classes), the target `Can_Enter_Cell`
//! redirects (codes 6 and 7 at 0x4D3A92 and 0x4D3CDD), Mark(0), the core
//! search, Mark(1), the `+0x640` rewrite, and on a core failure the PathDelay
//! re-arm, the class receiver `+0x500` and the continuation 0x4D404A..0x4D41F0.
//! Virtual calls reach the receiver's own class: Infantry and Unit differ in
//! `+0x1AC`, `+0x480`, `+0x500` and `+0x3C8`, never in this body.

use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::movement_tick::FootPathRequest;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::mission_data::MissionType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_kernel::{cell_center, native_xy_distance, native_xyz_distance};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::MissionId;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::movement::path_batch::PathBatch;
use crate::sim::movement::path_batch::answered_recursion;
use crate::sim::movement::path_batch::entry_facts;
use crate::sim::movement::path_batch::sync_entry_facts;
use crate::sim::movement::path_batch::take_batched_search;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::walk_path::infantry_stop_driver;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_hierarchy::ThreatPrecheckMemo;
use crate::sim::pathfinding::zone_map::{ZoneGrid, ZoneMap, ZoneQueryCell};
use crate::sim::pathfinding::{CODE2_CHAIN_MAX_HOPS, TrainSearchPose};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::foot_can_enter;
use crate::sim::world::foot_entry_receiver;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_return_cell;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::map_size_diamond;
use crate::sim::world::owner_is_human;
use crate::sim::world::path_grid_snapshot;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::dir_from_facing16;
#[cfg(test)]
use crate::util::fixed_math::SIM_ZERO;

/// Facts the path batch needs when this search returns. Each search
/// records its own observations, including any chosen approach.
#[derive(Clone, Copy, Default)]
struct SearchObservations {
    read_own_cell: bool,
    files: Option<crate::sim::pathfinding::FileApproach>,
}

/// AStar429F54's live Foot +1AC receiver: Infantry 0x0051BF90 or Unit
/// 0x0073F0A0, the one class port behind `Simulation::foot_can_enter`, with
/// the mover's own facts resolved once per search. The fifth native argument
/// is unused by both receivers; direction, signed path height and previous
/// Cell reach the same decision owner used by Walk, Drive/Ship and bridge
/// repair. The raw code drives admission and cost at 0x00429F5A..FED; a
/// code 2 is priced by the chain over the live cell lists
/// ([`Simulation::astar_code2_chain`]).
struct FootSearchEntry<'a> {
    occupancy: &'a OccupancyGrid,
    entities: &'a EntityStore,
    terrain_objects: &'a TerrainObjectStore,
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: Result<crate::sim::world::FootEntryReceiver<'a>, String>,
    /// The batch's kept code-2 chains
    /// ([`crate::sim::world::EntryFacts::code2_chain`]); none for a search
    /// at the Foot's own turn, whose world no other search shares.
    chains: Option<&'a crate::sim::world::EntryFacts>,
    threat_coefficient: crate::util::native_x87::NativeF64Bits,
    markers: super::path_markers::DeferredBridgeMarkerSearch<'a>,
    /// The mover, when Mark0 has not lifted it ([`MoverLift::Emulated`]):
    /// the code-2 chain skips it in cell lists.
    unlisted: Option<u64>,
    /// The unlifted mover's own cell. Lifting it would change any answer
    /// about that cell, so asking one marks the search.
    own_cell: Option<(i16, i16)>,
    /// The own cell's index on a regular terrain, where a real candidate is
    /// at the own cell exactly when it has that index
    /// ([`crate::map::resolved_terrain::ResolvedTerrainGrid::regular_cell_index`]).
    own_index: Option<usize>,
    /// Whether this search asked about the own cell and which approach it chose.
    ///
    /// This and [`Self::previous`] are cells because the search can only
    /// share the entry: A* and path finishing hold the marker overlay that
    /// [`crate::sim::pathfinding::SearchFootEntry::prepare_search_markers`]
    /// lends out of [`Self::markers`] for the whole search while they keep
    /// calling `classify` on the same entry, and the zone precheck, its retry
    /// flood and A* each keep a `&dyn SearchFootEntry` copy of
    /// [`crate::sim::pathfinding::MoverSearchFacts`]. Each search builds its
    /// own entry on the thread that runs it, so no other thread sees them.
    observations: std::cell::Cell<SearchObservations>,
    /// The cell asked from: an expansion asks about up to eight neighbours
    /// from one cell.
    previous: LastRealCell,
    train_pose: Option<TrainSearchPose>,
    corridor_window: Option<u16>,
    corridor_vehicle: Option<(u64, InternedId)>,
    /// Who counts as friendly traffic for a corridor driver.
    friends: (&'a HouseAlliances, &'a StringInterner),
    group: super::path_batch::GroupRoute,
    approach_zones: Option<&'a ZoneMap>,
    /// A Unit whose type is `Passive=`.
    passive_unit: bool,
    /// The path batch's test whether a search with an expansion limit goes
    /// on ([`crate::sim::pathfinding::SearchFootEntry::keeps_searching`]);
    /// none for a search without one, such as the Foot's own.
    keep_searching: Option<&'a dyn Fn(u32) -> bool>,
}

/// The last coordinate whose lookup found a real cell, with that cell. Such
/// a lookup has no side effect, so it is not repeated; one that misses
/// stamps the shared Dummy, so it is made at each ask. A cell for the reason
/// at [`FootSearchEntry::observations`].
#[derive(Default)]
struct LastRealCell(std::cell::Cell<Option<((u16, u16), NativeCellIdentity)>>);

impl LastRealCell {
    /// `terrain`'s cell at `coord`
    /// ([`crate::map::resolved_terrain::ResolvedTerrainGrid::native_cell_identity`]).
    fn lookup(
        &self,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        coord: (u16, u16),
    ) -> NativeCellIdentity {
        if let Some((kept, cell)) = self.0.get()
            && kept == coord
        {
            return cell;
        }
        let cell = terrain.native_cell_identity((coord.0 as i16, coord.1 as i16));
        if let NativeCellIdentity::Real(_) = cell {
            self.0.set(Some((coord, cell)));
        }
        cell
    }
}

/// Whether Mark0 has lifted the searching mover off its cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MoverLift {
    /// Find_Path's own order: Mark0 (0x4D3E11) ran before the search.
    Marked,
    /// A batched path search ([`super::path_batch`]) runs before Mark0,
    /// which unlinks the mover from its cell's lists, clears its raw
    /// occupation bits and vehicle mark there and recalculates that cell.
    /// The search skips the mover in cell lists and reports whether it asked
    /// Can_Enter_Cell about the mover's own cell, whose other state Mark0
    /// changes; the batch drops such an answer.
    Emulated,
}

impl FootSearchEntry<'_> {
    /// Where the vehicle in a cell is heading. `any_friend` also counts
    /// allied players, and a vehicle ordered to an object by that
    /// object's own cell.
    fn corridor_heading(
        &self,
        pos: (u16, u16),
        layer: MovementLayer,
        any_friend: bool,
    ) -> Option<(u16, u16)> {
        use crate::sim::components::NavTargetRef;
        let (id, owner) = self.corridor_vehicle?;
        let (alliances, interner) = self.friends;
        self.occupancy
            .get(pos.0, pos.1)?
            .iter_layer(layer)
            .find_map(|m| {
                if m.entity_id == id || m.is_building {
                    return None;
                }
                // A scan around the driver visits many cells. Find each
                // occupant by its slot, and filter on the category and
                // owner columns.
                let (slot, e) = self.entities.get_with_slot_hint(m.slot, m.entity_id)?;
                if self.entities.category_at(slot) != EntityCategory::Unit {
                    return None;
                }
                let other = self.entities.owner_at(slot);
                if other != owner && !(any_friend && alliances.is_allied(interner, owner, other)) {
                    return None;
                }
                match e.navigation.nav_com() {
                    Some(NavTargetRef::Cell { rx, ry }) => Some((rx, ry)),
                    None => Some(pos),
                    Some(NavTargetRef::Object { id }) if any_friend => {
                        let target = &self.entities.get(id)?.position;
                        Some((target.rx(), target.ry()))
                    }
                    Some(NavTargetRef::Object { .. }) => None,
                }
            })
    }
}

impl crate::sim::pathfinding::SearchFootEntry for FootSearchEntry<'_> {
    fn corridor_window(&self) -> Option<u16> {
        self.corridor_window
    }

    fn corridor_driver(&self) -> bool {
        self.corridor_vehicle.is_some() && self.corridor_window.is_some()
    }

    fn coordinated_departure(&self) -> bool {
        self.group.departing
    }

    fn corridor_peer(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
        self.corridor_heading(pos, layer, false)
    }

    fn corridor_traffic(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
        self.corridor_heading(pos, layer, true)
    }

    fn passage(
        &self,
        grid: &crate::sim::pathfinding::PathGrid,
        start: (u16, u16),
        goal: (u16, u16),
    ) -> Option<crate::sim::pathfinding::Passage> {
        use crate::sim::components::NavTargetRef;
        let (id, owner) = self.corridor_vehicle?;
        if let Some(terrain) = self.terrain
            && let Some(passage) = crate::sim::pathfinding::Passage::for_bridge(
                grid,
                terrain,
                start,
                goal,
                self.corridor_window?,
                self,
                self.approach_zones,
            )
        {
            self.observations.update(|seen| SearchObservations {
                files: passage.files(),
                ..seen
            });
            return Some(passage);
        }
        // A route window may end on the deck or just past a bottleneck.
        // Keep the original file's exit line for the next window, without
        // registering a second merge or restarting its departure timer.
        if let Some(file) = self.group.file
            && let Some(exit) = crate::sim::pathfinding::Passage::leaving(grid, start, goal, file)
        {
            return Some(exit);
        }
        let passage = crate::sim::pathfinding::Passage::for_group(
            grid,
            start,
            goal,
            self.corridor_window?,
            id,
            |(x, y)| {
                self.occupancy
                    .get(x, y)
                    .into_iter()
                    .flat_map(|cell| cell.iter_layer(MovementLayer::Ground))
                    .filter_map(move |member| {
                        if member.is_building || member.entity_id == id {
                            return None;
                        }
                        let peer = self.entities.get(member.entity_id)?;
                        if peer.owner() != owner || peer.category() != EntityCategory::Unit {
                            return None;
                        }
                        let target = match peer.navigation.nav_com() {
                            Some(NavTargetRef::Cell { rx, ry }) => (rx, ry),
                            None => (x, y),
                            _ => return None,
                        };
                        Some((member.entity_id, target))
                    })
            },
        )?;
        self.observations.update(|seen| SearchObservations {
            files: passage.files(),
            ..seen
        });
        Some(passage)
    }

    fn train_pose(&self) -> Option<TrainSearchPose> {
        self.train_pose
    }

    fn classify(&self, query: crate::sim::pathfinding::SearchEntryQuery) -> Result<u8, String> {
        let terrain = self.terrain.ok_or("Foot search requires map cells")?;
        let receiver = self.receiver.as_ref().map_err(Clone::clone)?;
        let previous = query.from.map(|coord| self.previous.lookup(terrain, coord));
        let candidate = match query.candidate {
            crate::sim::pathfinding::SearchEntryCandidate::CopiedCoord(coord) => {
                terrain.native_cell_identity((coord.0 as i16, coord.1 as i16))
            }
            crate::sim::pathfinding::SearchEntryCandidate::RetainedNativeCell(cell) => cell,
        };
        if let Some(own) = self.own_cell
            && let NativeCellIdentity::Real(index) = candidate
        {
            let at_own = self.own_index.map_or_else(
                || terrain.native_cell_coord(candidate) == own,
                |own_index| index == own_index,
            );
            debug_assert_eq!(at_own, terrain.native_cell_coord(candidate) == own);
            if at_own {
                self.observations.update(|seen| SearchObservations {
                    read_own_cell: true,
                    ..seen
                });
            }
        }
        receiver.can_enter(
            candidate,
            InfantryEntryArgs {
                direction: query.direction,
                height: query.path_height,
                previous_cell: previous,
            },
        )
    }

    #[inline]
    fn classify_interior_step(
        &self,
        from: NativeCellIdentity,
        candidate: NativeCellIdentity,
        _from_coord: (u16, u16),
        _candidate_coord: (u16, u16),
        direction: i32,
        path_height: i32,
    ) -> Result<u8, String> {
        let receiver = self.receiver.as_ref().map_err(Clone::clone)?;
        if let (Some(own_index), NativeCellIdentity::Real(index)) = (self.own_index, candidate)
            && index == own_index
        {
            self.observations.update(|seen| SearchObservations {
                read_own_cell: true,
                ..seen
            });
        }
        receiver.can_enter_step(
            candidate,
            InfantryEntryArgs {
                direction,
                height: path_height,
                previous_cell: Some(from),
            },
            true,
        )
    }
    fn hierarchy_house_threat(&self, padded_index: i32) -> Result<i32, String> {
        self.receiver
            .as_ref()
            .map_err(Clone::clone)?
            .hierarchy_house_threat(padded_index)
    }
    fn code2_chain_jams(&self, cell: (u16, u16), layer: MovementLayer) -> Result<bool, String> {
        let walk = || {
            astar_code2_chain(
                self.occupancy,
                self.entities,
                self.terrain_objects,
                self.terrain,
                self.binary_frame,
                cell,
                layer,
                self.unlisted,
            )
        };
        // The kept answers go by real cell index, which on a regular terrain
        // belongs to the cell at `cell` alone.
        let index = self
            .terrain
            .and_then(|terrain| terrain.regular_cell_index((cell.0 as i16, cell.1 as i16)));
        match self.chains.zip(index) {
            Some((chains, index)) => chains.code2_chain(index, layer, self.unlisted, walk),
            None => walk().map(|chain| chain.jams),
        }
    }
    fn prepare_search_markers(
        &self,
    ) -> Result<Option<(u8, &crate::sim::pathfinding::SearchMarkerOverlay)>, String> {
        Ok(Some(self.markers.prepare()))
    }
    fn prepared_search_markers(&self) -> Option<&crate::sim::pathfinding::SearchMarkerOverlay> {
        self.markers.prepared()
    }
    fn is_passive_unit(&self) -> bool {
        self.passive_unit
    }
    fn keeps_searching(&self, expanded: u32) -> bool {
        self.keep_searching
            .is_none_or(|keep_searching| keep_searching(expanded))
    }
    fn bounded_search(&self) -> bool {
        self.keep_searching.is_some()
    }
    fn finishing_threat_coefficient(
        &self,
    ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
        Ok(self.threat_coefficient)
    }
    fn finishing_house_threat(&self, coord: (i16, i16)) -> Result<i32, String> {
        let terrain = self.terrain.ok_or("Foot finishing requires map cells")?;
        //56BCD0 first resolves a Cell, including fixed-stride aliases and
        // shared Dummy replacement. Keep that observable query even when the
        // product cannot depend on House+59F0: signed-i32 * exact +/-0 is zero.
        if self.threat_coefficient.bits() & 0x7fff_ffff_ffff_ffff == 0 {
            let _ = terrain.native_cell_identity(coord);
            Ok(0)
        } else {
            self.receiver
                .as_ref()
                .map_err(Clone::clone)?
                .house_threat(coord)
        }
    }
}

/// What one walk of the code-2 chain read ([`Simulation::astar_code2_chain`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Code2Chain {
    /// Whether the traffic ahead jams.
    pub jams: bool,
    /// The [`Self::name_bit`] of each object the walk followed: the first of
    /// each list it read, after the mover it skips.
    pub named: u64,
    /// Whether every search whose mover the walk did not follow walks the
    /// same: no list it read began with the mover it skips, and no lookup
    /// fell off the map, which stamps the shared Dummy.
    pub shared: bool,
}

impl Code2Chain {
    /// Object `id`'s bit in [`Self::named`], one of 62: a mover whose bit is
    /// clear is not in the chain.
    pub(crate) fn name_bit(id: u64) -> u64 {
        1 << (id % 62)
    }
}

/// The urgency-0 code-2 chain of `AStar_compute_edge_cost @ 0x00429830`
/// (`0x00429886..0x00429984`): whether the traffic ahead of `cell`'s
/// `layer` list jams. It follows the first object of each list:
/// - none clears, and a non-Foot (`+0x14` bit 2 clear) jams;
/// - a Foot with a zero speed fraction (`+0x578`) heads for its path's
///   head word (`+0x5E0`, masked to a direction at `0x004298F1`), and one
///   without a head clears; any other Foot heads along its PrimaryFacing
///   (`+0x388`, `FacingClass::Current`) rounded to eight ways;
/// - it moves to the AdjacentCell (`0x0089F688`) of the Foot's own cell
///   (vt+0x1B8): that cell's bridge list when the cell has a bridge
///   (`+0x140 & 0x100`) and the Foot is on a bridge (`+0x8C`) or its own
///   cell's level (vt+0x1BC, `+0x11B`) is more than two above the cell's,
///   else its ground list. The shared dummy of an off-map cell lists
///   nothing.
///
/// After [`CODE2_CHAIN_MAX_HOPS`] Foots it jams, without testing the list
/// the last one heads for. The lists skip `unlisted`, a mover Mark0 has
/// not lifted yet ([`MoverLift::Emulated`]).
pub fn astar_code2_chain(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    cell: (u16, u16),
    layer: MovementLayer,
    unlisted: Option<u64>,
) -> Result<Code2Chain, String> {
    let terrain = resolved_terrain.ok_or("the code-2 chain requires map cells")?;
    let frame = binary_frame;
    let mut chain = Code2Chain {
        jams: true,
        named: 0,
        shared: true,
    };
    let clears = |chain: Code2Chain| -> Result<Code2Chain, String> {
        Ok(Code2Chain {
            jams: false,
            ..chain
        })
    };
    let mut list = Some((cell, layer));
    for _ in 0..CODE2_CHAIN_MAX_HOPS {
        let Some((cell, layer)) = list else {
            return clears(chain);
        };
        let mut found_entity: Option<(Option<crate::sim::entity_store::EntitySlot>, u64)> = None;
        // Phobos `CellClass_CheckPassability_PassableTerrain` (0x483DDF):
        // an `IsPassable` Terrain object counts as completely passable.
        let terrain_blocks = || {
            terrain_objects
                .id_at_canonical(cell.0, cell.1)
                .is_some_and(|id| {
                    terrain_objects
                        .get(id)
                        .is_none_or(|terrain| !terrain.is_passable())
                })
        };
        if let Some(cell_occ) = occupancy.get(cell.0, cell.1) {
            for occ in cell_occ.iter_layer(layer) {
                // Native Ground cell-list order: non-building entities ->
                // ground terrain objects -> building entities. A terrain
                // object is no Foot and jams the chain before any trailing
                // building is reached or recorded in `chain.named`.
                if occ.is_building && layer == MovementLayer::Ground && terrain_blocks() {
                    return Ok(chain);
                }
                if Some(occ.entity_id) == unlisted {
                    chain.shared = false;
                    continue;
                }
                found_entity = Some((occ.slot, occ.entity_id));
                break;
            }
        }
        let Some((slot_hint, id)) = found_entity else {
            // No entity preceded it on the Ground layer; a terrain object is
            // no Foot and jams the chain.
            if layer == MovementLayer::Ground && terrain_blocks() {
                return Ok(chain);
            }
            return clears(chain);
        };
        chain.named |= Code2Chain::name_bit(id);
        let (slot, foot) = entities
            .get_with_slot_hint(slot_hint, id)
            .ok_or("a cell list names a retired object")?;
        if !foot.category().is_foot() {
            return Ok(chain);
        }
        let direction = if !foot.foot_speed.speed_fraction_is_positive() {
            let Some(word) = foot.navigation.path_replay().first_direction() else {
                return clears(chain);
            };
            word & 7
        } else {
            dir_from_facing16(entities.body_facing_current_at(slot, frame))
        };
        let (dx, dy) = DIRECTION_DELTAS[usize::from(direction)];
        let own = (foot.position.rx() as i16, foot.position.ry() as i16);
        let next = terrain
            .native_cell_identity((own.0.wrapping_add(dx as i16), own.1.wrapping_add(dy as i16)));
        let level = |cell| i32::from(terrain.native_cell_ground_fields(cell).0 as i8);
        let bridge = terrain.native_cell_flags(next) & 0x100 != 0
            && (entities.status_at(slot).on_bridge() || {
                let own_cell = terrain.native_cell_identity(own);
                chain.shared &= matches!(own_cell, NativeCellIdentity::Real(_));
                level(own_cell) - level(next) > 2
            });
        list = match next {
            NativeCellIdentity::Real(_) => {
                let (x, y) = terrain.native_cell_coord(next);
                let layer = if bridge {
                    MovementLayer::Bridge
                } else {
                    MovementLayer::Ground
                };
                Some(((x as u16, y as u16), layer))
            }
            NativeCellIdentity::Dummy => {
                chain.shared = false;
                None
            }
        };
    }
    Ok(chain)
}

/// Values retained by Foot4D3810 after its virtual+4C and+320 calls. Both
/// packed coordinates are local copies; they do not alias CellClass Dummy.
struct FootZoneQuery {
    source: DriveCoord,
    current: DriveCoord,
    destination: (i16, i16),
    movement_zone: MovementZone,
    on_bridge: bool,
    in_tube: bool,
    allow_destination_fringe: bool,
}

fn query_foot_zone(
    cells: &NativeCellQuery<'_>,
    zones: &ZoneGrid,
    bounds: PlayfieldBounds,
    size: (i32, i32),
    query: &FootZoneQuery,
) -> Result<bool, String> {
    //4D38DB reads the destination's raw structural bit before +BC. The
    //earlier +320 return remains on the native stack as CanReach argument6.
    let destination_bridge = cells.flags(cells.lookup(query.destination)) & 0x100 != 0;
    let source_bridge = ground_pose::navigation_should_be_on_bridge(
        cells,
        query.source,
        query.current,
        query.on_bridge,
        query.in_tube,
    )?;
    zones
        .can_reach_native(
            cells,
            ZoneQueryCell::Copied(((query.source.x / 256) as i16, (query.source.y / 256) as i16)),
            ZoneQueryCell::Copied(query.destination),
            query.movement_zone,
            source_bridge,
            destination_bridge,
            query.allow_destination_fringe,
            bounds,
            size,
        )
        .ok_or_else(|| "Foot precheck requires native zone topology".into())
}

pub use vera20k_sim_world::sim::movement::state::coord_cell;

/// `max(|dx|, |dy|)` over packed cell words, the shape at 0x4D3B7D..0x4D3BBD
/// and 0x4D404A..0x4D40A4.
pub(super) fn chebyshev(a: (i16, i16), b: (i16, i16)) -> i32 {
    (i32::from(a.0) - i32::from(b.0))
        .abs()
        .max((i32::from(a.1) - i32::from(b.1)).abs())
}

/// Table 0x007E8BF0, indexed by `Type+0x5B4` at 0x4D3AC3 and 0x4D3D25: the
/// MovementZone row `Find_Path` hands FNPC and GetZoneID (13 dwords read from
/// the binary: 0,0,0,5,5,5,6,7,7,9,10,11,0).
fn find_path_search_zone(zone: MovementZone) -> Option<MovementZone> {
    Some(match zone {
        MovementZone::Normal
        | MovementZone::Crusher
        | MovementZone::Destroyer
        | MovementZone::CrusherAll => MovementZone::Normal,
        MovementZone::AmphibiousDestroyer
        | MovementZone::AmphibiousCrusher
        | MovementZone::Amphibious => MovementZone::Amphibious,
        MovementZone::Subterranean => MovementZone::Subterranean,
        MovementZone::Infantry | MovementZone::InfantryDestroyer => MovementZone::Infantry,
        MovementZone::Fly => MovementZone::Fly,
        MovementZone::Water => MovementZone::Water,
        MovementZone::WaterBeach => MovementZone::WaterBeach,
        MovementZone::Invalid => return None,
    })
}

/// Why the core search produced no route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CoreRefusal {
    /// AStar42C900 returned NULL: the raw-label entry reject 42CB22 or an
    /// exhausted cell search.
    Native,
    /// A VERA-only adapter refused where native has no counterpart.
    VeraOnly(&'static str),
}

/// The result of one `FootClass::Find_Path` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindPathResult {
    /// A route of at least one direction was copied into Foot+5E0. AStar
    /// never returns a zero-cost route: a goal in the start cell is NULL
    /// (0x429BF3..0x429C0A), so 0x4D3E52..0x4D3E5F always copies.
    Route,
    /// The precheck refused (0x4D3989, before Mark, AStar or +500), or the
    /// core returned NULL and the PathDelay re-arm, the class receiver +500
    /// and the continuation 0x4D404A..0x4D41F0 have run.
    Failed,
}

/// How the suspended Process continues after its no-queue request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FootPathOutcome {
    /// Head selection continues in the same Process invocation
    /// (Walk after 0x75AFC5, Drive 0x4B32A1, Ship 0x6A28F1).
    Resume,
    /// Process_Movement returned. The Drive/Ship outer Process still calls
    /// Process_Track (0x4B0AAA / 0x6A0173); Walk has no further call.
    Returned,
    /// The Foot is gone after Find_Path (Drive/Ship out byte, 0x4B28BE /
    /// 0x6A1F0E): nothing else runs for it this call.
    Deleted,
}

impl Simulation {
    /// Shared Foot+68A sound guard read by Walk75B085 and the Drive/Ship
    /// failure callers. The constructor clears it; native Load can retain a
    /// nonzero byte. No gameplay arming writer is established. Original
    /// 750920 receives Rules ScoldSound, centered pan0x2000, volume1 and0.
    /// Clearing is caller-owned: Drive4B3AC9/Ship6A3118 can recurse before
    /// their later clear. Evidence: tools/spatial_oracle/foot_scold_latch.
    /// The sound channel is written only by the sound (`util::forked`).
    pub(crate) fn play_foot_path_scold(
        substrate: &ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(actor) = substrate.entities.get(id) else {
            return;
        };
        if actor.navigation.path_runtime().scold_latch_raw() != 0
            && let Some(sound_id) = rules.general.scold_sound.as_deref()
        {
            sound_events.emit(crate::sim::world::SimSoundEvent::VocCentered {
                sound_id: rules.sound_name(sound_id),
            });
        }
    }
}

/// Admit a suspended Walk no-queue request (Walk75AFC5, continuation
/// 0x75AFD3): true when it runs now, which the caller does
/// ([`Simulation::run_walk_path_request`]); false when it waits, returning.
/// Drive/Ship requests are made inside their Process_Movement
/// (`track_fresh`).
pub(crate) fn foot_path_request_runs(
    substrate: &mut ObjectSubstrate,
    path_batch_slot: &mut Option<PathBatch>,
    map: &WorldMap,
    request: &mut FootPathRequest,
) -> Result<bool, String> {
    // A batched request waits for the next frame's batch as if the +640
    // timer still ran (`path_batch`, a sim-scale deviation): 75AF4B..75AF66
    // calls the owner's vt+0x548 and returns. A request for the Foot's own
    // cell never waits and searches here in native order; admission retry
    // recursions wait in the batch and resume with the retry spent when
    // answered.
    // its request takes the answer, as the recursion runs.
    let resumes_recursion = answered_recursion(path_batch_slot.as_ref(), request.entity_id)
        == Some(super::path_batch::WaitingRequest::RetryRecursion);
    let waiting = if request.walk_retry_spent() {
        super::path_batch::WaitingRequest::RetryRecursion
    } else {
        super::path_batch::WaitingRequest::NoQueue
    };
    if Simulation::defer_path_search(
        path_batch_slot,
        &map.resolved_terrain,
        &map.overlay_grid,
        &substrate.entities,
        request.entity_id,
        waiting,
    ) {
        substrate.walk_owner_clear_doing(request.entity_id)?;
        return Ok(false);
    }
    if resumes_recursion {
        request.spend_walk_retry();
    }
    Ok(true)
}

impl Simulation {
    /// FootClass::Find_Path @ 0x004D3920 for a locomotor request or a
    /// linked car's destination, including Drive/Ship's one-word extension.
    pub fn foot_find_path(
        &mut self,
        request: &FootPathRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<FindPathResult, String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();
        #[cfg(test)]
        if let Some(path) = super::fresh_oracle_seam::supplied_path(
            (request.destination.x / 256, request.destination.y / 256),
            request.urgency,
        ) {
            use super::fresh_oracle_seam::SuppliedPath;
            let queue = self
                .substrate
                .entities
                .get_mut(id)
                .ok_or("retired Find_Path requester")?
                .navigation
                .path_replay_mut();
            match path {
                SuppliedPath::FoundUnchanged => return Ok(FindPathResult::Route),
                SuppliedPath::Found(words) => {
                    queue.set_directions_for_test(words);
                    queue.set_cursor_for_test(0);
                    return Ok(FindPathResult::Route);
                }
                SuppliedPath::Failed => return Ok(FindPathResult::Failed),
                SuppliedPath::CoreNull => super::fresh_oracle_seam::arm_core_null(),
            }
        }
        // FootClass::Find_Path @ 0x004D3920 clears Path[0] at 4D393A
        // only with a zero prefix. Refusal at 4D3989 clears it either way.
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Find_Path requester")?;
        if !request.retain_head {
            actor.clear_live_path_head();
        }
        let Some(answer) = find_path_target_answer(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            request.destination,
            rules,
        )?
        else {
            self.substrate.clear_path_head(id);
            return Ok(FindPathResult::Failed);
        };
        let goal = find_path_goal_for_answer(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            request.destination,
            answer,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        let goal = goal?;
        match self.search_foot_path(request, goal, rules, registry, frame_effects)? {
            Ok(()) => Ok(FindPathResult::Route),
            Err(refusal) => {
                if let CoreRefusal::VeraOnly(reason) = refusal {
                    //Residual: a VERA-only search refusal (the compatibility
                    //zone graph, a hierarchy cell without native topology)
                    //has no native counterpart; it takes the native NULL-core
                    //continuation below instead of aborting the frame.
                    //Trigger: a goal or corridor those adapters refuse.
                    //Effect: the Foot stops (Guard/AreaGuard) where
                    //AStar42C900 might have routed.
                    log::debug!("Find_Path core: VERA-only refusal {reason} for {id}");
                }
                //4D4016..4D4041 arms PathDelay (Rules+1760 scaled, ftol), then
                //4D4044 calls the class receiver +500 BEFORE the continuation
                //and before the outer caller reads the retained destination.
                self.substrate
                    .entities
                    .get_mut(id)
                    .ok_or("retired Find_Path core receiver")?
                    .navigation
                    .path_runtime_mut()
                    .start_movement(frame, rules.general.path_delay_ticks());
                // A temporary traffic refusal during a re-path shouldn't
                // discard a distant formation order. The normal delay above
                // still applies, as do the entry checks on the next search.
                if rules.general.astar_corridor
                    && request.urgency != 0
                    && matches!(refusal, CoreRefusal::Native)
                    && self.path_batch.as_ref().is_some_and(|batch| {
                        self.substrate.entities.get(id).is_some_and(|actor| {
                            batch.pending_slot(&self.substrate.entities, actor, frame)
                        })
                    })
                {
                    return Ok(FindPathResult::Failed);
                }
                let answer = foot_stop_driver(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &*self.team_script_vm,
                    &self.houses,
                    self.map.zone_grid.as_ref(),
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    self.map.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                answer?;
                let failure = finish_find_path_failure(
                    self.object_placement_scope_depth(),
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.session,
                    &mut *self.team_script_vm,
                    &self.houses,
                    &mut self.trigger_runtime,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    goal,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                failure?;
                Ok(FindPathResult::Failed)
            }
        }
    }

    /// The applier's call of [`find_path_failure_tail`]
    /// ([`CallFollowUp::FindPathFailureTail`](crate::sim::world::CallFollowUp::FindPathFailureTail)),
    /// out of line: its owners would widen the applier's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn find_path_failure_tail(
        &mut self,
        id: u64,
        left_team: bool,
        rules: &RuleSet,
    ) -> Result<(), String> {
        find_path_failure_tail(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            left_team,
            rules,
        )
    }

    /// Shared virtual `+0x500` receiver, called by FindPath4D4044,
    /// Infantry FireAt and first-Limbo4DB2FB. Infantry
    /// 0x0051DAF0 performs Do_Action and the current-cell answer before Foot
    /// 0x4D55C0; the Unit's and the Aircraft's slot IS 0x4D55C0, which only
    /// calls the active locomotor's Stop_Moving (+0x48,
    /// [`crate::sim::movement::navcom::locomotor_stop_moving`]).
    pub(crate) fn foot_stop_driver(&mut self, id: u64, rules: &RuleSet) -> Result<(), String> {
        foot_stop_driver(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

/// Shared virtual `+0x500` receiver, called by FindPath4D4044,
/// Infantry FireAt and first-Limbo4DB2FB. Infantry
/// 0x0051DAF0 performs Do_Action and the current-cell answer before Foot
/// 0x4D55C0; the Unit's and the Aircraft's slot IS 0x4D55C0, which only
/// calls the active locomotor's Stop_Moving (+0x48,
/// [`crate::sim::movement::navcom::locomotor_stop_moving`]).
pub(crate) fn foot_stop_driver(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Foot Stop_Driver receiver")?;
    match actor.category() {
        EntityCategory::Infantry => infantry_stop_driver(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        ),
        EntityCategory::Unit | EntityCategory::Aircraft => locomotor_stop_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        ),
        EntityCategory::Structure => {
            Err("Foot +0x500 receiver for this class is not represented".into())
        }
    }
}

impl Simulation {
    /// Mark0, the core search, Mark1 and the +640 rewrite; a found route is
    /// installed with its 0x4D4003 reference cell. Search refusals return
    /// through the inner `Err`; an unavailable PathGrid stops the frame.
    fn search_foot_path(
        &mut self,
        request: &FootPathRequest,
        goal: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Result<(), CoreRefusal>, String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();
        if self.map.path_grid.is_none() {
            return Err("Find_Path core requires PathGrid; no native failure inferred".into());
        }
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            id,
            rules,
            registry,
        );
        // 4D3E17..4D3E2C: target redirection and Mark0 may have changed Path[0].
        if !request.retain_head {
            self.substrate.clear_path_head(id);
        }
        #[cfg(any(test, feature = "test-support"))]
        self.export_bridge_engineer_entry_inputs(id, rules, "mark0");
        let searched = match take_batched_search(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &*self.team_script_vm,
            &mut self.path_batch,
            self.map.resolved_terrain.as_ref(),
            request,
            goal,
            rules,
        ) {
            Some(searched) => searched,
            None => {
                //The blocker plane must see Mark0, including the actor's
                //removal: the kept plane follows it through the touch log
                //instead of a whole-world rebuild per request.
                let snapshot = path_grid_snapshot(&self.map.path_grid);
                let grid = snapshot.as_deref().expect("checked above");
                self.movement_pass_cache.blocker_plane(
                    &mut self.substrate.entities,
                    grid,
                    self.map.resolved_terrain.as_ref(),
                    &self.terrain_objects,
                    self.map.overlay_grid.as_ref(),
                    &self.interner,
                    rules,
                );
                //The search reads one unchanged world after Mark0, as a path
                //batch's searches read theirs, so it syncs the kept entry
                //facts incrementally (VERA-only; the answers are the same).
                //It walks its code-2 chains itself.
                let playfield_bounds = self.playfield_bounds();
                sync_entry_facts(
                    &mut self.substrate.entities,
                    &mut self.substrate.occupancy,
                    &mut self.substrate.raw_cell_occupation,
                    &self.terrain_objects,
                    &mut self.path_batch,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    playfield_bounds,
                    self.session.binary_frame(),
                    rules,
                    false,
                );
                let counts = self.movement_pass_cache.current_blocker_plane();
                //The track_fresh_response oracle substitutes the whole AStar
                //core 0x4CBBA0 for a CoreNull row, so no +1AC call happens
                //inside it; the replay must not run the search that would
                //consume those answers.
                #[cfg(test)]
                let core_null = super::fresh_oracle_seam::take_core_null();
                #[cfg(not(test))]
                let core_null = false;
                if core_null {
                    Err(super::movement_path::MovePathFailure::Search(
                crate::sim::pathfinding::zone_search::PathSearchFailure::CellSearchExhausted,
            ))
                } else {
                    let playfield_bounds = self.playfield_bounds();
                    let placement_depth = self.object_placement_scope_depth();
                    let threat_memo = self.map.zone_grid.as_ref().and_then(|zones| {
                        let coeff = foot_path_threat_coefficient(
                            &self.substrate.entities,
                            &*self.team_script_vm,
                            id,
                        );
                        if !crate::sim::pathfinding::zone_hierarchy::is_active_threat_coefficient(
                            coeff,
                        ) {
                            return None;
                        }
                        let actor = self.substrate.entities.get(id)?;
                        let owner = actor.owner();
                        let threat_gen = self
                            .houses
                            .get(&owner)
                            .map_or(0, |h| h.spatial_threat_generation());
                        let key = (
                            owner,
                            threat_gen,
                            request.snapshot().movement_zone,
                            coeff.bits(),
                        );
                        Some(
                            self.approach_threat_memos
                                .memo_for(zones.hierarchy_generation(), key),
                        )
                    });
                    foot_core_search(
                        playfield_bounds,
                        placement_depth,
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.substrate.slave_managers,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &self.fog,
                        &self.house_alliances,
                        &*self.team_script_vm,
                        &self.houses,
                        self.map.zone_grid.as_ref(),
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        request,
                        goal,
                        rules,
                        grid,
                        counts,
                        MoverLift::Marked,
                        super::path_batch::GroupRoute::for_unit(self.path_batch.as_ref(), id),
                        entry_facts(&self.path_batch),
                        threat_memo,
                        None,
                    )
                    .0
                }
            }
        };
        // A Wasm module's `PathFound` (`ext_modules::paths`) at the adoption,
        // whichever search answered: it may replace the route or refuse one.
        let searched = if request.retain_head {
            searched
        } else {
            use super::movement_path::MovePathFailure as Failure;
            use crate::sim::pathfinding::zone_search::PathSearchFailure as Search;
            let native = match &searched {
                Ok(directions) => Some(Some(directions.as_slice())),
                Err(Failure::Search(Search::NativeEntryRejected | Search::CellSearchExhausted)) => {
                    Some(None)
                }
                Err(_) => None,
            };
            let module_route = native.and_then(|native| {
                let ask = crate::sim::ext_modules::path_found_ask(
                    &self.trigger_runtime,
                    &self.substrate.entities,
                    id,
                    goal,
                    native,
                )?;
                let decided = self.decide(rules, ask);
                crate::sim::ext_modules::path_found_answer(
                    &self.substrate.entities,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    native,
                    decided,
                )
            });
            match module_route {
                Some(Some(directions)) => Ok(directions),
                Some(None) => Err(Failure::Search(Search::CellSearchExhausted)),
                None => searched,
            }
        };
        //4D3E82..3E9F copies a successful route before Mark1's callbacks.
        if let Ok(directions) = &searched {
            let actor = self
                .substrate
                .entities
                .get_mut(id)
                .ok_or("retired Find_Path direction receiver")?;
            actor
                .navigation
                .path_replay_mut()
                .install_directions(directions, request.retain_head);
        }
        //4D3EAC restores Mark1 before the timer and follower continuation.
        foot_mark_put(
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
            rules,
            registry,
        );
        if let Err(super::movement_path::MovePathFailure::Search(
            crate::sim::pathfinding::zone_search::PathSearchFailure::CellEntryUnavailable(cause),
        )) = &searched
        {
            return Err(cause.clone());
        }
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Find_Path core receiver")?;
        //4D3EB2..3ECA: +640 = (Frame, 0) on success and failure alike.
        actor.navigation.path_runtime_mut().start_movement(frame, 0);
        use super::movement_path::MovePathFailure;
        use crate::sim::pathfinding::zone_search::PathSearchFailure as Search;
        // 4D3EF7..4D3F22 takes the full result's last step, even if the
        // copy window truncated it. A failed append can still have a head:
        // native selects word 0 of its unwritten search output in that case.
        // Use the retained head for a deterministic trailing destination,
        // before the ordinary failed-search stop reaches the cars.
        let last = match &searched {
            Ok(directions) => directions.last().map(|&word| word as u8),
            Err(_) if request.retain_head => actor.navigation.path_replay().first_direction(),
            _ => None,
        };
        if let Some(last) = last {
            self.continue_unit_follower_paths(request, goal, last, rules, registry, frame_effects)?;
        }
        match searched {
            Ok(_) => {
                //4D3FF0..4003 queries the live initiator's current Cell
                //only after every follower destination/search callback.
                let actor = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .ok_or("Find_Path initiator retired during follower callbacks")?;
                let current = (actor.position.rx() as i16, actor.position.ry() as i16);
                actor.navigation.path_replay_mut().rebase(current);
                Ok(Ok(()))
            }
            Err(MovePathFailure::Search(
                Search::NativeEntryRejected | Search::CellSearchExhausted,
            )) => Ok(Err(CoreRefusal::Native)),
            Err(MovePathFailure::Search(Search::MissingHierarchyCell)) => {
                Ok(Err(CoreRefusal::VeraOnly("MissingHierarchyCell")))
            }
            Err(MovePathFailure::Search(Search::CompatibilityZoneRejected)) => {
                Ok(Err(CoreRefusal::VeraOnly("CompatibilityZoneRejected")))
            }
            Err(MovePathFailure::UnrepresentedPrefix) => {
                Ok(Err(CoreRefusal::VeraOnly("unrepresented train prefix")))
            }
            Err(MovePathFailure::MissingGrid) => {
                Err("Find_Path core requires PathGrid; no native failure inferred".into())
            }
            Err(MovePathFailure::Search(Search::CellEntryUnavailable(cause))) => Err(cause),
            Err(MovePathFailure::Search(Search::Stopped)) => {
                Err("Find_Path's own search stopped; only batched searches stop".into())
            }
        }
    }

    /// FootClass::Find_Path @ 0x004D3920's Unit follower continuation,
    /// 0x004D3ECD..0x004D3FE1 (original instructions). It routes successive
    /// peers behind the requested/redirected endpoint through the ordinary
    /// queue, destination and Find_Path owners. IsTrain and House do not
    /// gate this branch; a marked follower does not propagate recursively.
    fn continue_unit_follower_paths(
        &mut self,
        request: &FootPathRequest,
        goal: DriveCoord,
        last_direction: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let actor = self
            .substrate
            .entities
            .get(request.entity_id)
            .ok_or("retired Find_Path follower initiator")?;
        if actor.category() != EntityCategory::Unit
            || actor.navigation.path_replay().first_direction().is_none()
            || actor.is_unit_follower()
        {
            return Ok(());
        }
        let Some(first) = actor.unit_follower() else {
            return Ok(());
        };
        let mut next = Some(first);
        let mut destination = coord_cell(goal);
        let reverse = crate::util::direction::opposite_direction(last_direction & 7)
            .expect("masked path direction");
        let mut visited = std::collections::BTreeSet::from([request.entity_id]);
        //A malformed graph can retain false follower bytes on every edge,
        //causing nested Find_Path calls before the outer loop revisits an
        //identity. Check only this admitted traversal, without forbidding
        //cycles at map admission/save or adding a persistent graph cache.
        //gamemd's loop at 4D3ECD never ends on such a cycle (a hang). VERA
        //carries on: the mover keeps its own path and no follower is routed,
        //since a walk cut at the repeat could still nest without end.
        let mut probe = next;
        while let Some(id) = probe {
            if !visited.insert(id) {
                log::warn!(
                    "Unit {} heads a cyclic FOLLOWS chain (repeats at {id}); its followers are not routed",
                    request.entity_id
                );
                return Ok(());
            }
            let peer = self
                .substrate
                .entities
                .get(id)
                .filter(|peer| peer.category() == EntityCategory::Unit)
                .ok_or("Find_Path follower reference names a missing Unit")?;
            probe = peer.unit_follower();
        }
        visited.clear();
        visited.insert(request.entity_id);
        while let Some(id) = next {
            //The native loop never ends on a cycle that callbacks linked
            //during this walk; VERA ends the chain at the repeat.
            if !visited.insert(id) {
                log::warn!("Unit follower chain closed on {id} during its walk; ended there");
                break;
            }
            destination = {
                let cells = NativeCellQuery::canonical(
                    self.map
                        .resolved_terrain
                        .as_ref()
                        .ok_or("Find_Path followers require map cells")?,
                );
                let cell = cells.lookup(destination);
                cells.coord(cells.neighbor(cell, usize::from(reverse)))
            };
            let nav = self
                .substrate
                .entities
                .get(id)
                .ok_or("Find_Path follower reference names a retired Unit")?
                .navigation
                .nav_com();
            let already_routed = match nav {
                Some(nav) => {
                    coord_cell(super::navcom::nav_target_coordinate(
                        nav,
                        None,
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.terrain_objects,
                        self.map.resolved_terrain.as_ref(),
                        Some((rules, &self.interner)),
                    )?) == destination
                }
                None => false,
            };
            if !already_routed {
                let (entity, mut hot) = self
                    .substrate
                    .entities
                    .hot_slot_mut(id)
                    .ok_or("retired Find_Path follower queue receiver")?;
                crate::sim::mission::authority::queue_entity_mission_deferred(
                    entity,
                    hot.mission_mut(),
                    MissionId::from_known(MissionType::Move),
                );
                let redirected = redirect_find_path_destination(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    id,
                    destination,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                redirected?;
                let peer_request = FootPathRequest::track(
                    &self.substrate.entities,
                    id,
                    DriveCoord::from(cell_center(destination.into(), 0)),
                    0,
                    self.playfield_bounds(),
                )
                .ok_or("retired Find_Path follower search receiver")?;
                //4D3FD9 ignores the child's AL, then reads its live next
                //pointer after callbacks, including failure cleanup.
                let _ = self.foot_find_path(&peer_request, rules, registry, frame_effects)?;
            }
            next = self
                .substrate
                .entities
                .get(id)
                .ok_or("Find_Path follower retired during its callbacks")?
                .unit_follower();
        }
        Ok(())
    }
}

/// The core search (AStar 0x0042C900 with its bridge markers and both
/// finishing passes) for `request` toward `goal` on the current world,
/// reading the blocker counts `counts` and the kept entry `facts`
/// ([`Simulation::empty_entry_facts`]). The flag says whether an
/// [`MoverLift::Emulated`] search asked about the mover's own cell. A mover
/// fact it reads needs its place in a batched answer's key
/// (`path_batch::FootSearchKey`).
pub(super) fn foot_core_search(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    request: &FootPathRequest,
    goal: DriveCoord,
    rules: &RuleSet,
    grid: &crate::sim::pathfinding::PathGrid,
    counts: &crate::sim::pathfinding::BlockerNeighborCounts,
    lift: MoverLift,
    group: super::path_batch::GroupRoute,
    facts: Option<&crate::sim::world::EntryFacts>,
    threat_memo: Option<&ThreatPrecheckMemo>,
    keep_searching: Option<&dyn Fn(u32) -> bool>,
) -> (
    Result<Vec<i32>, super::movement_path::MovePathFailure>,
    bool,
    Option<crate::sim::pathfinding::FileApproach>,
) {
    let id = request.entity_id;
    let frame = session.binary_frame();
    // Original42ACF0 runs at429C1A after FootMark0 (4D3E11), before
    // reconstruction and both finishing passes. Reuse its one marker
    // owner against the live ordered peer lists/raw bytes here; the
    // returned overlay stays alive through the finishing passes and is
    // discarded on success or failure before FootMark1.
    let mover_peer = super::path_markers::bridge_marker_peer(entities, id, rules, interner);
    let marker_context = super::path_markers::DeferredBridgeMarker {
        mover_id: id,
        mover: mover_peer.as_ref(),
        rules,
        interner,
        grid,
        terrain: resolved_terrain,
        playfield_bounds,
    }
    .reading(entities, raw_occupation);
    let (actor, actor_status) = entities.get_with_status(id).expect("live path requester");
    let body_facing_current = entities.body_facing_current(id, frame).unwrap_or(0);
    let own_cell = (actor.position.rx(), actor.position.ry());
    let unlisted = (lift == MoverLift::Emulated).then_some(id);
    let marker_search = marker_context.defer_search(
        occupancy,
        id,
        own_cell,
        body_facing_current,
        actor_status.on_bridge(),
        request.urgency,
        unlisted,
    );
    // A requester outside Infantry and Unit has no receiver, so its
    // search fails at the first class question.
    let object = interner.object_type(actor.type_ref(), rules);
    let is_train = object.is_some_and(|object| object.is_train);
    let threat_coefficient = foot_path_threat_coefficient(entities, teams, id);
    let entry = FootSearchEntry {
        occupancy,
        entities,
        terrain_objects,
        terrain: resolved_terrain,
        binary_frame: session.binary_frame(),
        markers: marker_search,
        receiver: foot_entry_receiver(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain,
            overlays,
            ares_firestorm,
            id,
            rules,
            facts,
        ),
        chains: facts.filter(|_| lift == MoverLift::Emulated),
        threat_coefficient,
        // Trains have directional rail constraints. A team avoiding threats
        // relies on the coarse route to keep it out of dangerous zones.
        // A leader with followers needs the final direction of the whole trip.
        corridor_window: (rules.general.astar_corridor
            && !is_train
            && actor.unit_follower().is_none()
            && !crate::sim::pathfinding::zone_hierarchy::is_active_threat_coefficient(
                threat_coefficient,
            ))
        .then_some(crate::sim::components::FIND_PATH_WINDOW_WORDS as u16),
        group,
        approach_zones: if rules.general.astar_corridor && grid.has_structural_bridges() {
            zone_grid.and_then(|zones| zones.map_for(request.snapshot().movement_zone))
        } else {
            None
        },
        corridor_vehicle: (rules.general.astar_corridor
            && actor.category() == EntityCategory::Unit
            && object
                .is_some_and(|ty| matches!(ty.speed_type, SpeedType::Track | SpeedType::Wheel)))
        .then_some((id, actor.owner())),
        unlisted,
        own_cell: unlisted.map(|_| (own_cell.0 as i16, own_cell.1 as i16)),
        own_index: unlisted
            .and(resolved_terrain)
            .and_then(|terrain| terrain.regular_cell_index((own_cell.0 as i16, own_cell.1 as i16))),
        observations: std::cell::Cell::new(SearchObservations::default()),
        previous: LastRealCell::default(),
        train_pose: is_train.then(|| TrainSearchPose {
            facing_octant: dir_from_facing16(body_facing_current),
            level: ground_pose::position_world_coord(&actor.position).z
                / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        }),
        passive_unit: actor.category() == EntityCategory::Unit
            && object.is_some_and(|object| object.passive),
        keep_searching,
        friends: (alliances, interner),
    };
    let searched = request.search_with(
        goal,
        entities,
        super::PathfindingContext {
            path_grid: Some(grid),
            zone_grid,
            resolved_terrain,
            playfield_bounds,
            blocker_neighbor_counts: Some(counts),
        },
        &entry,
        foot_search_allows_hierarchy(
            playfield_bounds,
            entities,
            session,
            teams,
            resolved_terrain,
            request,
            is_train,
        ),
        threat_memo,
    );
    // A route through a parked row can repeatedly send the driver
    // around the same end of the row. At the formation, let the normal
    // blocked-path retry run if the requested space has no entrance.
    let searched = if entry.corridor_vehicle.is_some()
        && entry.corridor_window.is_some()
        && !request.retain_head
        && !entities.on_bridge(actor.stable_id())
        && !resolved_terrain.is_some_and(|t| t.has_tubes())
        && super::path_batch::corridor_move(entities, actor)
        && entities.attack_target_of(actor.stable_id()).is_none()
        && let Ok(directions) = &searched
        && super::path_batch::formation_arrival::parking_detour(
            grid,
            own_cell,
            ((goal.x / 256) as u16, (goal.y / 256) as u16),
            directions,
            |(x, y)| {
                occupancy.get(x, y).is_some_and(|c| {
                    c.iter_layer(MovementLayer::Ground).any(|p| {
                        !p.is_building
                            && p.entity_id != id
                            && entities.get(p.entity_id).is_some_and(|e| {
                                e.owner() == actor.owner()
                                    && e.category() == EntityCategory::Unit
                                    && e.navigation.nav_com().is_none()
                                    && entities
                                        .mission(p.entity_id)
                                        .is_some_and(|m| m.queued() == MissionId::NONE)
                                    && e.navigation.path_replay().first_direction().is_none()
                            })
                    })
                })
            },
        ) {
        Err(super::movement_path::MovePathFailure::Search(
            crate::sim::pathfinding::zone_search::PathSearchFailure::CellSearchExhausted,
        ))
    } else {
        searched
    };
    let seen = entry.observations.get();
    (searched, seen.read_own_cell, seen.files)
}

/// The mover's terms of AStar's allowHS (`0x0042CACC..0x0042CAEC`): the
/// snapshot's TechnoClass+0x3D5 byte, then Foot+0x320
/// ([`Self::foot_allows_outside_playfield`]). A mover allowed to leave the
/// map takes the plain cell A*, past the zone refusal and the corridor.
/// At 0x0042CACC a train bypasses the hierarchy even before the
/// playfield byte is read.
pub(crate) fn foot_search_allows_hierarchy(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    request: &FootPathRequest,
    is_train: bool,
) -> bool {
    !is_train
        && request.snapshot().allow_zone_hierarchy
        && !foot_allows_outside_playfield(
            playfield_bounds,
            entities,
            session,
            teams,
            terrain,
            request.entity_id,
            is_train,
        )
        .expect("live path requester")
}

/// The live Foot's threat coefficient for its searches (Foot 0x4DC760),
/// with its Team's AvoidThreats.
pub(super) fn foot_path_threat_coefficient(
    entities: &EntityStore,
    teams: &dyn TeamRoster,
    id: u64,
) -> crate::util::native_x87::NativeF64Bits {
    entities
        .get(id)
        .expect("live Foot")
        .navigation
        .path_threat_coefficient_for_team(teams.member_avoids_threats(id))
}

/// Drive+65, which the idle mode's END test reads: the Drive's +B4 clears it
/// and its +B8 sets it (`0x4B4BE0`, `0x4B4BF0`); another locomotor keeps its own.
fn store_drive_end_permission(entities: &mut EntityStore, id: u64, permitted: bool) {
    if let Some(loco) = entities
        .get_mut(id)
        .filter(|actor| {
            actor
                .locomotor
                .as_ref()
                .is_some_and(|loco| loco.active_kind() == LocomotorKind::Drive)
        })
        .and_then(|actor| actor.locomotor.as_mut())
    {
        loco.store_drive_end_permission(permitted);
    }
}

/// `Find_Path` failure continuation 0x4D404A..0x4D41F0 after the receiver:
/// a target within one cell (Chebyshev over the `+9C` cell) returns unless
/// the target cell is structural while the actor is off a bridge
/// (0x4D40AB..0x4D40D4); otherwise Team detachment, then the rest
/// ([`Simulation::find_path_failure_tail`]): `SetDestination(NULL,1)`
/// (+0x480: Infantry 0x51AA40, Unit 0x741970), `Assign_Target(NULL)`
/// (+0x3C8: Infantry 0x51B1F0, Unit Techno 0x6FCDB0), then the
/// House 0x50B730 split: human -> `Queue_Mission(Guard=5, 0)` (0x4D41D6),
/// nonhuman -> `Queue_Mission(AreaGuard=11, 0)` and, with GameMode != 0,
/// its own House's post (`Find_Passable_Cell_Near_Unit` 0x500200,
/// [`house_return_cell`]) -> `SetDestination(cell, 1)`. The rest is left for
/// the world caller ([`crate::sim::world::CallFollowUp::FindPathFailureTail`]),
/// behind what the team detachment left.
pub(crate) fn finish_find_path_failure(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    teams: &mut dyn TeamRoster,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    goal: DriveCoord,
) -> Result<(), String> {
    let (actor, actor_status) = entities
        .get_with_status(id)
        .ok_or("retired failed Find_Path actor")?;
    let current = coord_cell(ground_pose::position_world_coord(&actor.position));
    //[ESP+0x1fac] at the tail's depth is the target parameter slot, the same
    //slot the code-6/7 redirects rewrote as [ESP+0x1fb0] one push deeper
    //(0x4D3CD1, 0x4D3E03) and Run_AStar read as its destination: a redirected
    //search that still fails measures against the redirected cell.
    let target = ((goal.x / 256) as i16, (goal.y / 256) as i16);
    if chebyshev(current, target) <= 1 {
        if actor_status.on_bridge() {
            return Ok(());
        }
        let terrain = resolved_terrain.ok_or("Find_Path failure requires map cells")?;
        let cells = NativeCellQuery::canonical(terrain);
        if cells.flags(cells.lookup(target)) & 0x100 == 0 {
            return Ok(());
        }
    }
    let left_team = teams.team_for_member(id).is_some();
    if left_team {
        //0x4D40DA..0x4D4134: the actor leaves its team (Remove_Member
        //0x6EA870, idle order included) between its locomotor's +B4 and
        //+B8, which clear and set Drive+65 (0x4B4BE0/0x4B4BF0), so the
        //idle mode's END test refuses a piggybacked Drive. Ship's pair
        //(0x6A4210/0x6A4220) writes its own +65, which VERA's Ship END
        //does not read; Walk's (0x4B6650/0x4B6660) are empty.
        store_drive_end_permission(entities, id, false);
        crate::sim::teams::leave_team(
            object_placement_scope_depth,
            entities,
            call_follow_ups,
            session,
            &mut *teams,
            houses,
            triggers,
            id,
            false,
        );
    }
    // The idle and the team's tail that Remove_Member left come before the
    // rest, so the rest waits behind them.
    call_follow_ups.push(crate::sim::world::CallFollowUp::FindPathFailureTail { id, left_team });
    Ok(())
}

impl Simulation {
    /// [`finish_find_path_failure`] for a fixture, which as the world caller
    /// applies what it leaves.
    #[cfg(any(test, feature = "test-support"))]
    pub fn finish_find_path_failure_for_test(
        &mut self,
        id: u64,
        goal: DriveCoord,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let failure = finish_find_path_failure(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            &mut *self.team_script_vm,
            &self.houses,
            &mut self.trigger_runtime,
            self.map.resolved_terrain.as_ref(),
            id,
            goal,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        failure
    }
}

/// The rest of the `Find_Path` failure continuation, from `0x4D4134`
/// ([`finish_find_path_failure`], which leaves it as a note,
/// [`crate::sim::world::CallFollowUp::FindPathFailureTail`]): an actor
/// that `left_team` gets Drive+65 set again (its locomotor's +B8), then
/// `SetDestination(NULL,1)`, `Assign_Target(NULL)`, the queued mission and
/// a nonhuman actor's post.
pub(crate) fn find_path_failure_tail(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    left_team: bool,
    rules: &RuleSet,
) -> Result<(), String> {
    if left_team {
        store_drive_end_permission(&mut substrate.entities, id, true);
    }
    let owner = substrate
        .entities
        .get(id)
        .ok_or("retired failed Find_Path actor")?
        .owner();
    //0x4D413A: the class SetDestination(NULL, true): Infantry 0x51AA40 ->
    //Foot 0x4D94B0 -> Walk 0x75ADA0, or Unit 0x741970 -> Foot 0x4D94B0 ->
    //Drive 0x4AFE00 / Ship 0x69F510.
    assign_null_destination(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope.depth(),
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        houses,
        map.zone_grid.as_ref(),
        &map.path_grid,
        &map.resolved_terrain,
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        ares_firestorm,
        ares_tunnels,
        triggers,
        id,
        rules,
    );
    // Sim-scale deviation (notes wait for the world caller): the null
    // setter's notes and Assign_Target(NULL) apply, in that order, after
    // the queued mission and the post's search below (0x4D4149..0x4D41D6)
    // and before the post. Of them only a Wasm `DeployAllowed` deploy
    // reads what those change, and only a Boris airstrike's attack cell
    // draws after the search instead of before it.
    //4D4149 dispatches the concrete target setter, including an owned
    //Airstrike's cancellation before its TarCom changes.
    crate::sim::mission::authority::leave_target_represented(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        &*interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        None,
        rules,
        false,
    )
    .map_err(|_| "retired failed Find_Path actor")?;
    let human = owner_is_human(session, houses, owner);
    let mission = if human {
        MissionType::Guard
    } else {
        MissionType::AreaGuard
    };
    let now = session.binary_frame();
    // Queue's own guards decide; with commence 0 only a missing receiver
    // fails, and that receiver was just resolved.
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        &*interner,
        houses,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        id,
        MissionId::from_known(mission),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    //0x4D4174..0x4D41C2: with GameMode ([0xA8B238]) nonzero, a nonhuman
    //actor asks its own House (ecx = +0x21C) for a post, House500200 at
    //0x4D4189, and unless that is the zero Cell (0x8B3D88) is sent there:
    //SetDestination(cell, 1) through vt+0x480.
    if !human
        && session.game_mode_nonzero()
        && let Some((rx, ry)) = house_return_cell(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            terrain_objects,
            &mut *rng,
            houses,
            map.zone_grid.as_ref(),
            map.path_grid.as_deref(),
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            session.binary_frame(),
            owner,
            id,
            rules.ra2(),
        )
    {
        crate::sim::mission::authority::leave_destination_represented(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            id,
            Some(crate::sim::components::NavTargetRef::cell(rx, ry)),
            rules,
            false,
        )
        .map_err(|cause| format!("Find_Path failure post: {cause}"))?;
    }
    Ok(())
}

/// `Find_Path` 0x4D3920 up to its redirect, without effects: the +2CC
/// zone precheck, `None` when it refuses (0x4D3989..0x4D399C), then the
/// target's `Can_Enter_Cell` answer (the class +0x1AC with facing -1,
/// level -1, no source and flag 1, 0x4D3A6F..0x4D3A8C), which selects the
/// redirect ([`Self::find_path_goal_for_answer`]).
pub(super) fn find_path_target_answer(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    destination: DriveCoord,
    rules: &RuleSet,
) -> Result<Option<u8>, String> {
    if !foot_path_zone_precheck(
        playfield_bounds,
        playfield_size_height,
        entities,
        interner,
        session,
        teams,
        zone_grid,
        resolved_terrain,
        id,
        destination,
        rules,
    )? {
        return Ok(None);
    }
    let terrain = resolved_terrain.ok_or("Find_Path goal requires map cells")?;
    let target = ((destination.x / 256) as i16, (destination.y / 256) as i16);
    let cell = terrain.native_cell_identity(target);
    foot_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        id,
        cell,
        InfantryEntryArgs::REPAIR,
        rules,
    )
    .map(Some)
}

impl Simulation {
    /// The redirect selection of 0x4D3A92..0x4D3E0A for an already computed
    /// raw target `Can_Enter_Cell` code: 6 and 7 have arms, every other code
    /// keeps the target. A redirect's `SetDestination(cell, 1)` runs before
    /// the search. As the world caller, it applies what the redirect leaves.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn find_path_goal_for_answer(
        &mut self,
        id: u64,
        destination: DriveCoord,
        answer: u8,
        rules: &RuleSet,
    ) -> Result<DriveCoord, String> {
        let goal = find_path_goal_for_answer(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            destination,
            answer,
            rules,
        );
        self.apply_call_follow_ups_for_test(rules);
        goal
    }
}

/// The redirect selection of 0x4D3A92..0x4D3E0A for an already computed
/// raw target `Can_Enter_Cell` code: 6 and 7 have arms, every other code
/// keeps the target. A redirect's `SetDestination(cell, 1)` runs before
/// the search.
pub(crate) fn find_path_goal_for_answer(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    destination: DriveCoord,
    answer: u8,
    rules: &RuleSet,
) -> Result<DriveCoord, String> {
    let Some(near) = find_path_redirect(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        session.binary_frame(),
        id,
        destination,
        answer,
        rules,
    )?
    else {
        return Ok(destination);
    };
    let redirected = redirect_find_path_destination(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        near,
        rules,
    );
    redirected?;
    Ok(DriveCoord::from(cell_center(near.into(), 0)))
}

/// The cell [`Self::find_path_goal_for_answer`] retargets the search to,
/// if its code-6 or code-7 arm redirects. For non-trains, code 6
/// beyond CloseEnough (Rules+1718; a Team member reads Stray +171C or
/// RelaxedStray +1720 through 0x6F03B0) asks FNPC for a cell near the
/// target, accepts it only when it lies closer to the target than the
/// actor (0x4D3C39) and `EstimateZoneCost` 0x42D170 admits it (at most
/// Chebyshev plus 6). Code 7 with a Building in the target cell
/// (0x47C520) redirects unconditionally, to cell (0,0) when FNPC finds
/// no cell.
pub(crate) fn find_path_redirect(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    destination: DriveCoord,
    answer: u8,
    rules: &RuleSet,
) -> Result<Option<(i16, i16)>, String> {
    let target = ((destination.x / 256) as i16, (destination.y / 256) as i16);
    let cell = resolved_terrain
        .ok_or("Find_Path goal requires map cells")?
        .native_cell_identity(target);
    match answer {
        6 => {
            let actor = entities.get(id).ok_or("retired Find_Path goal actor")?;
            // A friendly vehicle on the far side can leave before we
            // arrive. Retain the requested slot during a long approach.
            // Admission and final short-distance stops still apply.
            if rules.general.astar_corridor
                && actor.category() == EntityCategory::Unit
                && super::path_batch::corridor_move(entities, actor)
                && actor.unit_follower().is_none()
                && !entities.on_bridge(actor.stable_id())
                && actor
                    .position
                    .rx()
                    .abs_diff(target.0 as u16)
                    .max(actor.position.ry().abs_diff(target.1 as u16))
                    > 8
                && occupancy
                    .get(target.0 as u16, target.1 as u16)
                    .is_some_and(|cell| {
                        cell.iter_layer(MovementLayer::Ground).any(|p| {
                            !p.is_building
                                && p.entity_id != id
                                && entities.get(p.entity_id).is_some_and(|e| {
                                    e.owner() == actor.owner()
                                        && e.category() == EntityCategory::Unit
                                })
                        })
                    })
            {
                return Ok(None);
            }
            //0x4D3A30..0x4D3A57: a team member keeps a target within its
            //team's stray (TeamClass::Get_Stray 0x6F03B0), anyone else
            //within CloseEnough.
            let keep_within = match teams.team_of(id) {
                Some(team_id) => teams.team_stray(team_id, rules),
                None => rules.general.close_enough,
            };
            //0x4D3944..0x4D3A2B: |+48 coordinate - target centre| with z.
            let coord = ground_pose::position_world_coord(&actor.position);
            let centre = cell_center(target.into(), 0);
            let distance =
                native_xyz_distance(coord.x - centre.x, coord.y - centre.y, coord.z - centre.z);
            // 4D3A9B..4D3AA7: a train keeps its occupied destination
            // even when it is farther away than the stop distance.
            if distance <= keep_within
                || interner
                    .object_type(actor.type_ref(), rules)
                    .is_some_and(|object| object.is_train)
            {
                return Ok(None);
            }
            let Some(near) = find_path_nearby_cell(
                playfield_bounds,
                playfield_size_height,
                occupancy,
                raw_occupation,
                entities,
                interner,
                terrain_objects,
                zone_grid,
                path_grid,
                resolved_terrain,
                overlays,
                binary_frame,
                id,
                target,
                rules,
            )?
            else {
                //0x4D3BC2: an invalid (0,0) FNPC cell keeps the target.
                return Ok(None);
            };
            //0x4D3BDD..0x4D3C3D: the FNPC cell must lie closer to the target
            //than the actor does (both x87 lepton distances, ftol).
            let near_centre = cell_center(near.into(), 0);
            let between = native_xy_distance(centre.x - near_centre.x, centre.y - near_centre.y);
            if between >= distance {
                return Ok(None);
            }
            // 4D3C54..4D3C9C reads target flags before nearby flags,
            // then passes those two copied booleans to EstimateZoneCost.
            let terrain = resolved_terrain.unwrap();
            let cells = NativeCellQuery::canonical(terrain);
            let target_bridge = cells.flags(cells.lookup(target)) & 0x100 != 0;
            let near_bridge = cells.flags(cells.lookup(near)) & 0x100 != 0;
            let cost = estimate_zone_cost(
                playfield_bounds,
                entities,
                interner,
                teams,
                houses,
                zone_grid,
                resolved_terrain,
                id,
                near,
                target,
                near_bridge,
                target_bridge,
                rules,
                None,
            )?;
            let direct = (i32::from(near.0) - i32::from(target.0))
                .abs()
                .max((i32::from(near.1) - i32::from(target.1)).abs());
            if cost > direct + 6 {
                return Ok(None);
            }
            Ok(Some(near))
        }
        7 => {
            //4D3CDD..CF4 only enters the code7 FNPC arm when the
            //target's ground object list contains a Building. A hard
            //answer without that Building still reaches the core goal.
            let coord = resolved_terrain.unwrap().native_cell_coord(cell);
            if occupancy
                .first_building_on_layer(
                    coord.0 as u16,
                    coord.1 as u16,
                    super::locomotor::MovementLayer::Ground,
                )
                .is_none()
            {
                return Ok(None);
            }
            //0x4D3DD8..0x4D3E03 sets and searches the FNPC result without
            //code 6's invalid-cell test (0x4D3BBD..0x4D3BD7). An FNPC that
            //finds nothing answers the zero Cell (0x56E79A..0x56E7AA reads
            //0xABD480), so SetDestination and the search go to cell (0,0).
            let near = find_path_nearby_cell(
                playfield_bounds,
                playfield_size_height,
                occupancy,
                raw_occupation,
                entities,
                interner,
                terrain_objects,
                zone_grid,
                path_grid,
                resolved_terrain,
                overlays,
                binary_frame,
                id,
                target,
                rules,
            )?
            .unwrap_or((0, 0));
            Ok(Some(near))
        }
        _ => Ok(None),
    }
}

/// FNPC 0x56DC20 as `Find_Path` calls it (0x4D3B0A..0x4D3B76 and
/// 0x4D3D6C..0x4D3DD8): seed = target cell, Type+67C speed, zone =
/// GetZoneID(current cell, table row, OnBridge), the table row, OnBridge,
/// footprint 1x1, height check on, independent burrow flag when Type+D2C
/// and the original destination passes486FF0, no occupancy check, bridge
/// cells allowed, nearest to the actor's current cell.
fn find_path_nearby_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    target: (i16, i16),
    rules: &RuleSet,
) -> Result<Option<(i16, i16)>, String> {
    let (actor, actor_status) = entities
        .get_with_status(id)
        .ok_or("retired FNPC requester")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Find_Path FNPC requires the mover type")?;
    let Some(zone) = find_path_search_zone(object.movement_zone) else {
        // Find_Path indexes table 0x7E8BF0 with the raw MovementZone row
        // (0x4D3AC3). Row -1 reads the dword before the table instead of
        // a search row; gamemd has no defined answer there and VERA will
        // not emulate that out-of-bounds read. Treat it as FNPC finding no
        // cell: Find_Path's callers already handle the zero answer, so an
        // invalid MovementZone from external data cannot abort the frame.
        log::debug!(
            "Find_Path FNPC: entity {id} has invalid MovementZone {:?}; no nearby cell",
            object.movement_zone
        );
        return Ok(None);
    };
    let terrain = resolved_terrain.ok_or("Find_Path FNPC requires map cells")?;
    let zones = zone_grid.ok_or("Find_Path FNPC requires zone topology")?;
    map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("Find_Path FNPC requires original Map Size")?;
    let current = coord_cell(ground_pose::position_world_coord(&actor.position));
    let current = (i32::from(current.0), i32::from(current.1));
    // Find_Path4D3AEE/4D3D50 tests the original destination, not the
    // replacement candidates. Its answer becomes FNPC's tenth argument.
    let require_burrowable = object.movement_zone == MovementZone::Subterranean && {
        let cells = NativeCellQuery::canonical(terrain);
        let target = cells.lookup(target);
        crate::sim::cell_rect::cell_allows_burrowing(
            &cells,
            target,
            playfield_bounds,
            Some(crate::sim::cell_rect::BurrowingContents {
                occupancy,
                terrain_objects: terrain_objects.cell_index(),
            }),
        )
    };
    let required_zone_id = zones.get_zone_id_native(
        terrain,
        (current.0 as u16, current.1 as u16),
        zone,
        actor_status.on_bridge(),
    );
    Ok(nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        (i32::from(target.0), i32::from(target.1)),
        NearbyArgs {
            check_height: true,
            require_burrowable,
            target_cell: Some(current),
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: object.speed_type,
                    required_zone_id,
                    movement_zone: zone,
                    bridge_aware_zone: actor_status.on_bridge(),
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|cell| *cell != (0, 0))
    .map(|cell| (cell.0 as i16, cell.1 as i16)))
}

/// `PathfinderClass::EstimateZoneCost` 0x42D170, shared by Find_Path and
/// Approach_Target. Those callers pass a Foot and movement override-1,
/// so its type supplies the movement row. Unit746000 instead requests
/// Normal explicitly. The caller owns its cost limit.
///
/// The two CellStruct arguments and bridge booleans are already copied
/// inputs. The body retains both GetCell results before projecting either
/// one through 583180, preserving real aliases and shared-Dummy ordering.
/// Evidence: tools/spatial_oracle/fv_cell_attack/{pursuit,zone_cost}.json.
/// No RNG, timer, destination or detach effect belongs to this function.
/// A caller asking repeatedly for one Foot within one House threat passes
/// a `memo` that answers the threat-weighted precheck's repeated searches.
pub fn estimate_zone_cost(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    start: (i16, i16),
    goal: (i16, i16),
    start_bridge: bool,
    goal_bridge: bool,
    rules: &RuleSet,
    memo: Option<&ThreatPrecheckMemo>,
) -> Result<i32, String> {
    estimate_zone_cost_in(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        terrain,
        id,
        ZoneQueryCell::Copied(start),
        ZoneQueryCell::Copied(goal),
        start_bridge,
        goal_bridge,
        rules,
        None,
        memo,
    )
}

/// The same native query with the caller's actual CellStruct arguments.
/// Patrol also passes retained Cell+24 pointers. Resolve each at its own
/// read: the second lookup and the bridge helpers may restamp Dummy,
/// including before the original arguments are reread for distances.
/// The bridge booleans are copied inputs, not live Cell flag queries.
/// A movement override supplies42D170's explicit row; None is native-1.
pub(crate) fn estimate_zone_cost_in_query(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    start: ZoneQueryCell,
    goal: ZoneQueryCell,
    start_bridge: bool,
    goal_bridge: bool,
    rules: &RuleSet,
    movement_override: Option<MovementZone>,
) -> Result<i32, String> {
    estimate_zone_cost_in(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        terrain,
        id,
        start,
        goal,
        start_bridge,
        goal_bridge,
        rules,
        movement_override,
        None,
    )
}

fn estimate_zone_cost_in(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    start: ZoneQueryCell,
    goal: ZoneQueryCell,
    start_bridge: bool,
    goal_bridge: bool,
    rules: &RuleSet,
    movement_override: Option<MovementZone>,
    memo: Option<&ThreatPrecheckMemo>,
) -> Result<i32, String> {
    use crate::sim::pathfinding::zone_build::find_high_bridge_record_index;
    use crate::sim::pathfinding::zone_hierarchy::{
        ZonePrecheckExclusions, ZonePrecheckOutcome, ZonePrecheckThreat, zone_precheck_flat,
        zone_precheck_flat_memoized,
    };
    use crate::sim::pathfinding::zone_search::native_path_entry::live_hierarchy_projection;

    let actor = entities.get(id).ok_or("retired zone-cost requester")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("EstimateZoneCost requires the mover type")?;
    let terrain = resolved_terrain.ok_or("EstimateZoneCost requires map cells")?;
    let zones = zone_grid.ok_or("EstimateZoneCost requires zone topology")?;
    let cells = NativeCellQuery::canonical(terrain);
    let start_cell = cells.lookup(start.coord(&cells)); //42D1A1
    let goal_cell = cells.lookup(goal.coord(&cells)); //42D1B2, after start's lookup
    let start_projection = live_hierarchy_projection(
        &cells,
        zones.bridge_records(),
        start_cell,
        start_bridge,
        playfield_bounds,
    )?;
    let goal_projection = live_hierarchy_projection(
        &cells,
        zones.bridge_records(),
        goal_cell,
        goal_bridge,
        playfield_bounds,
    )?;
    let movement_zone = movement_override.unwrap_or(object.movement_zone);
    let hierarchy = zones
        .hierarchy_for(movement_zone)
        .ok_or("EstimateZoneCost requires the native movement row")?;
    let start_zone = zones
        .hierarchy_zone_at_native(0, start_projection)
        .ok_or("EstimateZoneCost requires the projected source zone")?;
    let goal_zone = zones
        .hierarchy_zone_at_native(0, goal_projection)
        .ok_or("EstimateZoneCost requires the projected destination zone")?;
    // 42D182 clears this operation's exclusion vectors before precheck.
    let coefficient = actor
        .navigation
        .path_threat_coefficient_for_team(teams.member_avoids_threats(id));
    let threat_lookup = |index| {
        houses
            .get(&actor.owner())
            .ok_or("EstimateZoneCost threat requires a live House")?
            .spatial_threat_at_padded_index(index)
    };
    let threat = ZonePrecheckThreat::new(coefficient, &threat_lookup);
    let outcome = match memo {
        Some(memo) => zone_precheck_flat_memoized(
            hierarchy,
            start_zone,
            goal_zone,
            movement_zone,
            threat,
            memo,
        )?,
        None => zone_precheck_flat(
            hierarchy,
            start_zone,
            goal_zone,
            movement_zone,
            &ZonePrecheckExclusions::default(),
            Some(threat),
        )?,
    };
    let ZonePrecheckOutcome::Passed(path) = outcome else {
        return Ok(i32::MAX);
    };
    let packed = |cell: (i16, i16)| (cell.0 as u16, cell.1 as u16);
    let signed = |cell: (u16, u16)| (cell.0 as i16, cell.1 as i16);
    let direct = chebyshev(start.coord(&cells), goal.coord(&cells));
    let fine_path = path.route(0);
    let count = fine_path.len();
    let mut cost = 2 * (count as i32 - 1);

    if goal_bridge {
        if start_bridge {
            // Both copied bridge booleans true: the same nonnegative
            // high-record index bypasses every bridge-distance term.
            let goal_record = find_high_bridge_record_index(
                zones.bridge_records(),
                0,
                packed(goal.coord(&cells)),
                3,
            );
            let start_record = find_high_bridge_record_index(
                zones.bridge_records(),
                0,
                packed(start.coord(&cells)),
                3,
            );
            if goal_record.is_some() && goal_record == start_record {
                return Ok(direct);
            }
        }
        let mut adjacent = (0, 0);
        if count >= 4 {
            adjacent = zones.bridge_cell_for_hierarchy_zone(
                terrain,
                packed(goal.coord(&cells)),
                0,
                fine_path[count - 2],
                playfield_bounds,
            )?;
        }
        if adjacent == (0, 0) {
            adjacent = zones.bridge_cell_for_hierarchy_zone(
                terrain,
                packed(goal.coord(&cells)),
                0,
                fine_path[count - 1],
                playfield_bounds,
            )?;
        }
        if adjacent == (0, 0) {
            adjacent = goal_projection;
        }
        if adjacent != (0, 0) {
            cost += chebyshev(goal.coord(&cells), signed(adjacent));
        }
    }
    if start_bridge {
        let mut adjacent = (0, 0);
        if count >= 4 {
            adjacent = zones.bridge_cell_for_hierarchy_zone(
                terrain,
                packed(start.coord(&cells)),
                0,
                fine_path[1],
                playfield_bounds,
            )?;
        }
        if adjacent == (0, 0) {
            adjacent = zones.bridge_cell_for_hierarchy_zone(
                terrain,
                packed(start.coord(&cells)),
                0,
                fine_path[0],
                playfield_bounds,
            )?;
        }
        if adjacent == (0, 0) {
            adjacent = start_projection;
        }
        if adjacent != (0, 0) {
            cost += chebyshev(start.coord(&cells), signed(adjacent));
        }
    };
    Ok(cost.max(direct))
}

/// `SetDestination(GetCell(cell), 1)` from inside `Find_Path` (0x4D3CC7,
/// 0x4D3DF9): the class setter vt+0x480 an order reaches
/// ([`Simulation::assign_destination_represented`]; Infantry 0x51AA40 ->
/// Walk 0x75ACB0, Unit 0x741970 -> Drive 0x4AFD40 / Ship 0x69F450), which
/// installs NavCom and the locomotor destination without a search of its
/// own.
fn redirect_find_path_destination(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    cell: (i16, i16),
    rules: &RuleSet,
) -> Result<(), String> {
    //0x4D3CBF, 0x4D3DF1 and 0x4D3FBB pass Map[cell] (0x5657A0) to
    //vt+0x480: a cell with no allocation stamps the shared Dummy, whose
    //coordinate the setter's Move_To then reads.
    if let Some(terrain) = resolved_terrain {
        terrain.native_cell_identity(cell);
    }
    let requested = crate::sim::components::NavTargetRef::cell(cell.0 as u16, cell.1 as u16);
    leave_destination_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        resolved_terrain,
        overlays,
        id,
        Some(requested),
        rules,
        false,
    )
    .map_err(|cause| format!("Find_Path redirect: {cause}"))
}

/// Foot+320/4DA1D0, shared by class admission and the path-zone precheck.
/// Read retained3D5/3D4 and effective mission; fresh bounds or locomotor
/// state cannot reconstruct these inputs. An in-playfield train returns
/// true at 0x004DA1EB..0x004DA1F3 before the mission and Team gates.
/// Original complete-call evidence: tools/spatial_oracle/unit_entry_boundary.
pub fn foot_allows_outside_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    is_train: bool,
) -> Result<bool, String> {
    let (actor, hot) = entities
        .get_with_hot(id)
        .ok_or("missing Foot edge receiver")?;
    Ok(actor_allows_outside_playfield(
        playfield_bounds,
        actor,
        hot.status(),
        hot.mission(),
        session,
        teams,
        terrain,
        id,
        is_train,
    ))
}

/// [`foot_allows_outside_playfield`] for `id`'s entity, already looked up.
fn actor_allows_outside_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    actor: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    mission: crate::sim::mission::MissionCom,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    is_train: bool,
) -> bool {
    if !status.in_playfield() {
        return false;
    }
    if is_train || actor.is_mission_only() || mission.effective().raw() == 4 {
        return true;
    }
    teams.member_team_is_moving_outside_playfield(playfield_bounds, session, terrain, id)
}

/// `FootClass::IsInSameZoneAs @ 0x004DBA50` (vt+0x2C4): the target's
/// coordinate for this mover (its vt+0x4C with the mover as requester,
/// `0x004DBA63`), cut to its cell toward zero, whose centre at height 0
/// takes the zone pre-check ([`Self::foot_path_zone_precheck`],
/// vt+0x2CC at `0x004DBAB8`).
pub(crate) fn foot_is_in_same_zone_as(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    target: crate::sim::combat::TargetKind,
    rules: &RuleSet,
) -> Result<bool, String> {
    let coord = super::navcom::nav_target_coordinate(
        target.into(),
        Some(id),
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        Some((rules, interner)),
    )?;
    let centre = DriveCoord::from(cell_center(coord_cell(coord).into(), 0));
    foot_path_zone_precheck(
        playfield_bounds,
        playfield_size_height,
        entities,
        interner,
        session,
        teams,
        zone_grid,
        terrain,
        id,
        centre,
        rules,
    )
}

/// Original Foot+2CC4D3810. Its MZ==-1 and Cell(0,0) exits precede
/// navigation, Team, map and source-bridge queries.
pub fn foot_path_zone_precheck(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    destination: DriveCoord,
    rules: &RuleSet,
) -> Result<bool, String> {
    let (actor, core, mission) = entities
        .get_with_core_and_mission(id)
        .ok_or("missing Foot precheck actor")?;
    precheck_for_actor(
        playfield_bounds,
        playfield_size_height,
        interner,
        session,
        teams,
        zone_grid,
        terrain,
        id,
        actor,
        core.status(),
        *mission,
        destination,
        rules,
    )
}

/// Track planning already has a resolved actor and its current status and
/// mission. It needs no store access or copy of the other hot columns.
pub(super) fn precheck_for_actor(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    actor: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    mission: crate::sim::mission::MissionCom,
    destination: DriveCoord,
    rules: &RuleSet,
) -> Result<bool, String> {
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("missing Foot precheck type")?;
    if object.movement_zone == MovementZone::Invalid {
        return Ok(true);
    }
    if coord_cell(destination) == (0, 0) {
        return Ok(false);
    }
    actor_can_reach_navigation_cell(
        playfield_bounds,
        playfield_size_height,
        session,
        teams,
        zone_grid,
        terrain,
        id,
        actor,
        status,
        mission,
        object,
        destination,
    )
}

/// Shared Foot navigation/layer producers followed by Map56D100. The
/// direct Walk75B163 caller has neither Foot4D3810's invalid-MZ bypass
/// nor its null-cell rejection; those remain in the wrapper above.
pub(crate) fn foot_can_reach_navigation_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    destination: DriveCoord,
    rules: &RuleSet,
) -> Result<bool, String> {
    let (actor, core, mission) = entities
        .get_with_core_and_mission(id)
        .ok_or("missing Foot navigation reachability actor")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("missing Foot navigation reachability type")?;
    actor_can_reach_navigation_cell(
        playfield_bounds,
        playfield_size_height,
        session,
        teams,
        zone_grid,
        resolved_terrain,
        id,
        actor,
        core.status(),
        *mission,
        object,
        destination,
    )
}

/// [`foot_can_reach_navigation_cell`] for `id`'s entity and type, already
/// looked up.
fn actor_can_reach_navigation_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    actor: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    mission: crate::sim::mission::MissionCom,
    object: &crate::rules::object_type::ObjectType,
    destination: DriveCoord,
) -> Result<bool, String> {
    let destination = coord_cell(destination);
    let source = super::foot_coordinate::navigation_coordinate(actor, resolved_terrain)?;
    let allow_destination_fringe = actor_allows_outside_playfield(
        playfield_bounds,
        actor,
        status,
        mission,
        session,
        teams,
        resolved_terrain,
        id,
        object.is_train,
    );
    let terrain = resolved_terrain.ok_or("Foot precheck requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let zones = zone_grid.ok_or("Foot precheck requires zone topology")?;
    let bounds = playfield_bounds.ok_or("Foot precheck requires playfield bounds")?;
    let size = map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("Foot precheck requires original Map Size")?;
    query_foot_zone(
        &cells,
        zones,
        bounds,
        size,
        &FootZoneQuery {
            source,
            current: ground_pose::position_world_coord(&actor.position),
            destination,
            movement_zone: object.movement_zone,
            on_bridge: status.on_bridge(),
            in_tube: actor.active_tube().is_some(),
            allow_destination_fringe,
        },
    )
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// Optional evidence export at the real Foot Mark0/AStar boundary. Reads
    /// retained fields directly: no extra Map queries or altered actor state.
    pub(crate) fn export_bridge_engineer_entry_inputs(
        &self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        boundary: &str,
    ) {
        use crate::sim::movement::locomotor::MovementLayer::{Bridge, Ground};
        use serde_json::json;
        let Some(path) = std::env::var_os("VERA20K_BRIDGE_ZONE_EXPORT") else {
            return;
        };
        let Some(actor) = self.entities().get(id) else {
            return;
        };
        if self.interner.resolve(actor.type_ref()) != "ENGINEER"
            || ![(66, 76), (67, 75)].contains(&(actor.position.rx(), actor.position.ry()))
        {
            return;
        }
        let terrain = self.map.resolved_terrain.as_ref().unwrap();
        let entities: Vec<_> = self
            .entities()
            .values()
            .filter(|e| {
                e.stable_id() == id
                    || ((64..=70).contains(&e.position.rx())
                        && (72..=78).contains(&e.position.ry()))
            })
            .map(|e| {
                json!({"id":e.stable_id(),"type_name":self.interner.resolve(e.type_ref()),
                    "owner_name":self.interner.resolve(e.owner()),"entity":e,
                    "team_present":self.team_script_vm.team_for_member(e.stable_id()).is_some(),
                    "type":format!("{:?}",self.interner.object_type(e.type_ref(), rules)),
                })
            })
            .collect();
        let mut cells = Vec::new();
        for y in 72..=78 {
            for x in 64..=70 {
                let c = terrain.cell(x, y).unwrap();
                let ground: Vec<_> = self
                    .substrate
                    .occupancy
                    .cell_objects(
                        x,
                        y,
                        Ground,
                        self.terrain_objects.cell_index().get(&(x, y)).copied(),
                    )
                    .map(|o| format!("{o:?}"))
                    .collect();
                let deck: Vec<_> = self
                    .substrate
                    .occupancy
                    .cell_objects(x, y, Bridge, None)
                    .map(|o| format!("{o:?}"))
                    .collect();
                cells.push(json!({"coord":[x,y],"level":c.level,"slope":c.slope_type,
                    "land":c.land_type,"tile":c.final_tile_index,"subtile":c.final_sub_tile,
                    "zone_type":c.zone_type,"bridge_facts":c.bridge_facts,
                    "ground_list":ground,"deck_list":deck,
                    "ground_bits":self.substrate.raw_cell_occupation.ground_bits(x,y),
                    "deck_bits":self.substrate.raw_cell_occupation.deck_bits(x,y),
                    "ground_owner":self.substrate.raw_cell_occupation.occupant_at(crate::sim::occupancy::RawCellKey::Real(x,y),Ground).1,
                    "deck_owner":self.substrate.raw_cell_occupation.occupant_at(crate::sim::occupancy::RawCellKey::Real(x,y),Bridge).1,
                    "full_cell_debug":format!("{c:?}"),
                }));
            }
        }
        let bounds = self.playfield_bounds().unwrap();
        let output = json!({"boundary":boundary, "actor":id,
            "tick":self.session.tick(),"binary_frame":self.session.binary_frame(),
            "native_size":[bounds.base,self.playfield_size_height().unwrap()],
            "local_size":[bounds.off_fc,bounds.off_100,bounds.off_104,bounds.off_108],
            "entities":entities,"cells":cells,"dummy":format!("{:?}",terrain.shared_cell_dummy().snapshot()),
        });
        serde_json::to_writer(
            std::fs::File::create(
                std::path::PathBuf::from(path)
                    .with_extension(format!("{boundary}-{}.json", self.session.binary_frame())),
            )
            .unwrap(),
            &output,
        )
        .unwrap();
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    /// A lookup that found a real cell is kept; one that missed is made
    /// again, stamping the shared Dummy at each ask.
    #[test]
    fn only_a_lookup_that_found_a_real_cell_is_kept() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let mut terrain = test_grid(4, 4, test_flat_cell);
        let hole = (3, 3);
        let allocated: Vec<_> = (0..4)
            .flat_map(|y| (0..4).map(move |x| (x, y)))
            .filter(|&cell| cell != hole)
            .collect();
        terrain.test_set_native_allocated_cells(&allocated);
        let dummy = terrain.shared_cell_dummy();
        let last = LastRealCell::default();
        let real = terrain.native_cell_identity((1, 2));
        assert!(matches!(real, NativeCellIdentity::Real(_)));
        assert_eq!(last.lookup(&terrain, (1, 2)), real);
        assert_eq!(last.lookup(&terrain, (1, 2)), real);
        for _ in 0..2 {
            dummy.stamp_coord(-5, -6);
            assert_eq!(last.lookup(&terrain, hole), NativeCellIdentity::Dummy);
            assert_eq!(dummy.snapshot().coord, (3, 3), "the miss stamps again");
        }
    }

    #[test]
    fn signed_lepton_cell_conversion_truncates_toward_zero() {
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(2624), 10);
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(255), 0);
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(-1), 0);
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(-256), -1);
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(-257), -1);
    }

    #[test]
    fn search_zone_table_matches_0x7e8bf0() {
        let rows = [
            (MovementZone::Normal, MovementZone::Normal),
            (MovementZone::Destroyer, MovementZone::Normal),
            (MovementZone::AmphibiousDestroyer, MovementZone::Amphibious),
            (MovementZone::Amphibious, MovementZone::Amphibious),
            (MovementZone::Subterranean, MovementZone::Subterranean),
            (MovementZone::Infantry, MovementZone::Infantry),
            (MovementZone::InfantryDestroyer, MovementZone::Infantry),
            (MovementZone::Fly, MovementZone::Fly),
            (MovementZone::Water, MovementZone::Water),
            (MovementZone::WaterBeach, MovementZone::WaterBeach),
            (MovementZone::CrusherAll, MovementZone::Normal),
        ];
        for (zone, row) in rows {
            assert_eq!(find_path_search_zone(zone), Some(row), "{zone:?}");
        }
        assert_eq!(find_path_search_zone(MovementZone::Invalid), None);
    }

    /// The original indexes table 0x7E8BF0 with the raw MovementZone row. An
    /// invalid parser result is row -1 there, which reads the dword before the
    /// table rather than producing a search row. VERA has no
    /// native answer to reproduce, so FNPC treats that as finding no cell and
    /// Find_Path's redirect continues instead of aborting the frame.
    #[test]
    fn fnpc_treats_an_invalid_movement_zone_as_no_nearby_cell() {
        let (mut sim, rules, _registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=SAPCX\n[SAPCX]\nStrength=100\nSpeed=6\nSpeedType=Track\nMovementZone=Subterrannean\nLocomotor={4A582743-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let id = sim
            .spawn_object("SAPCX", "Americans", 3, 3, 0, &rules)
            .unwrap();
        // 10 cells east and 7 south is beyond CloseEnough, so the code-6 arm
        // reaches FNPC.
        let destination = DriveCoord::cell(13, 10, 0);
        let answer = find_path_redirect(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            id,
            destination,
            6,
            &rules,
        );
        assert!(
            answer.is_ok(),
            "an invalid MovementZone must not abort Find_Path: {answer:?}"
        );
        assert_eq!(
            answer.unwrap(),
            None,
            "FNPC's no-cell answer keeps the original target"
        );
        let request = FootPathRequest::track(
            &sim.substrate.entities,
            id,
            destination,
            0,
            sim.playfield_bounds(),
        )
        .expect("track request");
        let found = sim.foot_find_path(
            &request,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            found.is_ok(),
            "an invalid MovementZone must not abort foot_find_path: {found:?}"
        );
    }

    /// AStar_main_loop 0x00429C87..0x00429D25 precloses the rear three
    /// neighbouring cells for the entire search. Even on open ground a
    /// train cannot circle around and enter the cell just behind its start.
    #[test]
    fn a_train_can_route_ahead_but_not_into_the_cell_at_its_tail() {
        let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=ENGINE\n[ENGINE]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nIsTrain=yes\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let id = sim
            .spawn_object("ENGINE", "Americans", 15, 15, 0, &rules)
            .unwrap();
        let frame = sim.session.binary_frame();
        sim.substrate
            .entities
            .body_facing_mut_for_test(id)
            .unwrap()
            .snap(0x4000, frame);
        for (x, reachable) in [(16, true), (14, false)] {
            let goal = DriveCoord::cell(x, 15, 0);
            let request = FootPathRequest::track(
                &sim.substrate.entities,
                id,
                goal,
                0,
                sim.playfield_bounds(),
            )
            .unwrap();
            let found = sim
                .search_foot_path(
                    &request,
                    goal,
                    &rules,
                    Some(&registry),
                    &mut FrameEffects::default(),
                )
                .unwrap();
            assert_eq!(
                found.is_ok(),
                reachable,
                "east-facing train going to {x},15"
            );
        }
    }

    /// The failure arm's House split (`0x004D4156..0x004D41C2`): a human's
    /// Foot queues Guard and stays. A computer's queues Area Guard and, in a
    /// nonzero game mode, is sent to the post its own House draws
    /// (House500200 at `0x004D4189`, two Scenario draws); in game mode 0 it
    /// stays and draws nothing.
    #[test]
    fn a_failed_search_sends_a_computer_foot_to_its_house_post() {
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::MissionDispatchTimer;
        use crate::sim::mission::state::MissionTestFixture;

        for (human, skirmish) in [(true, true), (false, false), (false, true)] {
            let world = || {
                let (mut sim, rules, registry) =
                    crate::sim::world::entry_test_fixture::fixture_with_rules(
                        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
                    );
                sim.session.set_game_mode(
                    crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(skirmish),
                );
                let owner = sim.intern("Americans");
                let mut house =
                    crate::sim::house_state::HouseState::new(owner, 0, None, human, 0, 10);
                house.set_base_center_for_test(Some((16, 16)));
                sim.houses.register(house);
                let id = sim
                    .spawn_object("MTNK", "Americans", 13, 15, 0, &rules)
                    .unwrap();
                sim.substrate
                    .entities
                    .mission_mut_for_test(id)
                    .unwrap()
                    .apply_test_fixture(MissionTestFixture {
                        current: MissionId::from_known(MissionType::Move),
                        suspended: MissionId::NONE,
                        queued: MissionId::NONE,
                        movement_bypass_latch: 0,
                        handler_state: 0,
                        mission_start_frame: 0,
                        ai_counter: 0,
                        dispatch_timer: MissionDispatchTimer::at_frame(0),
                    });
                (sim, rules, registry, id)
            };
            let (mut twin, _, _, twin_id) = world();
            let owner = twin.substrate.entities.get(twin_id).unwrap().owner();
            let post = crate::sim::world::house_return_cell(
                twin.playfield_bounds(),
                twin.playfield_size_height(),
                &twin.substrate.occupancy,
                &twin.substrate.raw_cell_occupation,
                &twin.substrate.entities,
                &twin.terrain_objects,
                &mut twin.scenario_rng,
                &twin.houses,
                twin.map.zone_grid.as_ref(),
                twin.map.path_grid.as_deref(),
                twin.map.resolved_terrain.as_ref(),
                twin.map.overlay_grid.as_ref(),
                twin.session.binary_frame(),
                owner,
                twin_id,
                false,
            )
            .expect("a post near the base");
            let (mut sim, rules, _, id) = world();
            sim.finish_find_path_failure_for_test(
                id,
                DriveCoord::cell(28, 28, 0),
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
            let sent = !human && skirmish;
            let e = sim.substrate.entities.get(id).unwrap();
            let mission = sim.substrate.entities.mission(id).unwrap();
            assert_eq!(
                mission.queued().known(),
                Some(if human {
                    MissionType::Guard
                } else {
                    MissionType::AreaGuard
                }),
                "human {human}, skirmish {skirmish}"
            );
            assert_eq!(
                e.navigation.nav_com(),
                sent.then(|| NavTargetRef::cell(post.0, post.1)),
                "human {human}, skirmish {skirmish}"
            );
            assert_eq!(
                crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                    == crate::sim::world::rng_state(
                        &twin.scenario_rng,
                        &twin.main_rng,
                        &twin.mapgen_rng
                    ),
                sent,
                "only the post draws: human {human}, skirmish {skirmish}"
            );
        }
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_path_marker_integration_tests.rs"]
mod marker_integration_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_path_code2_chain_tests.rs"]
mod code2_chain_tests;
