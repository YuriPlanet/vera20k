//! FootAI4DA692..4DA7AA: admitted high-flying sight refresh before Process.
//! Per-viewer clocks preserve the original local-player admission boundary;
//! House/view-cache reconciliation never advances these clocks or emits events.
use super::{FrameEffects, Simulation, UninitContext};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::map::resolved_terrain::{AllocatedCellOrder, ROW_NEIGHBORS};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimStore;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::LifecycleOutput;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::fog_objects::clean_fog;
use crate::sim::world::fog_objects::fog_cell;
use crate::sim::world::gap_generator::refresh_map_callback_gap;
use crate::sim::world::gap_generator::refresh_map_callback_gaps;
use crate::sim::world::lifecycle::leave_techno_discovery;
use crate::sim::world::lifecycle::techno_discovered_by_viewer;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::world_commands::object_deselect;
use crate::sim::world::world_hash::shared_cell_dummy_retained;
use crate::sim::world::world_orders::house_is_human_player;
use crate::sim::{pathfinding::PathGrid, vision};
use std::ops::ControlFlow;

/// The clients on which `HouseClass::IsHumanPlayer @ 0x0050B6F0` passes for
/// a house ([`Simulation::human_player_client_set`]), read as a slice.
#[derive(Debug)]
pub(crate) enum HumanPlayerClients {
    None,
    /// A PlayerPtr mode: only the house's own client.
    Own(InternedId),
    /// Mode zero: every logical client ([`Simulation::fog_viewers`]).
    All(std::sync::Arc<[InternedId]>),
}

impl std::ops::Deref for HumanPlayerClients {
    type Target = [InternedId];

    fn deref(&self) -> &[InternedId] {
        match self {
            Self::None => &[],
            Self::Own(house) => std::slice::from_ref(house),
            Self::All(clients) => clients,
        }
    }
}

/// Within one `HouseClass::Computer_Paranoid @ 0x00501640` call, the maps
/// whose alliance walks may still change something.
///
/// Paranoid runs a Make_Ally or Make_Enemy bracket for each pair of live
/// Houses, and each bracket walks every Techno for every map twice (Map4ADEE0
/// before the write, Map4ADCD0 after). Between brackets only the alliance
/// graph changes, and one map's walks read and write only that map's state
/// and the alliances into it ([`vision::reveal_admits`], the gap gate). So
/// once a bracket leaves a map as it was, with no cell notification, every
/// later bracket leaves it so until an alliance into it changes. Each
/// bracket therefore walks only the maps the last one changed and those
/// whose alliances it changes, journaling ([`vision::FogState::journal`])
/// which of them its walks change; every map ends as native leaves it. A
/// bracket walks every map when the last one left no such record (a call's
/// first bracket, or one after a write beyond the maps), when one of its
/// maps hears cell notifications, or when its live tail may assign targets.
///
/// Off the map, the walks' lookups stamp the shared Dummy cell
/// (`NativeCellQuery::lookup`), and a skipped walk stamps nothing. So while
/// something retains the Dummy ([`Simulation::shared_cell_dummy_retained`]),
/// every bracket walks every map. Otherwise the Dummy's coordinate may end
/// where native's does not, and nothing reads it.
///
/// A bracket that walks every map right after one that journaled every map
/// leaves that journal unused. After such a miss, the brackets that walk
/// every map skip the journal: one after the first miss, twice as many after
/// each next, until a bracket walks fewer maps again. This bounds the
/// journal's cost where the maps never settle, as under a computer's
/// `RevealToAll=` building.
#[derive(Debug, Default)]
pub(crate) struct ParanoidMaps {
    /// The maps the last bracket changed or whose alliances it changed;
    /// `None` until a journaled bracket shows which, or after one that wrote
    /// beyond the maps.
    unsettled: Option<std::collections::BTreeSet<InternedId>>,
    /// Whether something retains the shared Dummy cell, once a journaled
    /// bracket asks; `None` again after a bracket that may change it.
    dummy_retained: Option<bool>,
    /// Whether the last bracket journaled every map.
    learning: bool,
    /// How many more brackets that walk every map skip the journal.
    pause: u32,
    /// Unused journals since a bracket last walked fewer maps.
    misses: u32,
}

impl ParanoidMaps {
    /// A bracket walks fewer maps than every map.
    fn restrict(&mut self) {
        self.learning = false;
        self.misses = 0;
    }

    /// A bracket walks every map; whether it journals them.
    fn walk_every_map(&mut self, quiet: bool) -> bool {
        if std::mem::take(&mut self.learning) {
            // The last bracket's journal went unused.
            self.pause = 1 << self.misses.min(16);
            self.misses += 1;
        }
        if self.pause > 0 {
            self.pause -= 1;
            return false;
        }
        self.learning = quiet;
        quiet
    }
}

/// How one alliance bracket walks ([`crate::sim::world::house_sight::open_alliance_walks`]).
pub(crate) struct AllianceWalks {
    /// The maps both walks visit, in House order; `None` for every map.
    maps: Option<Vec<InternedId>>,
    /// Whether the walks' fog writes are journaled.
    journaled: bool,
    /// The maps whose alliance reads the bracket's write changes.
    edge_maps: std::collections::BTreeSet<InternedId>,
}

impl AllianceWalks {
    /// No map can change: neither walk runs.
    fn skipped(&self) -> bool {
        self.maps.as_ref().is_some_and(Vec::is_empty)
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "shroud_refresh_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "paranoid_walks_tests.rs"]
mod paranoid_walks_tests;

#[cfg(test)]
thread_local! {
    /// Tests turn this on to walk every map in every alliance bracket, the
    /// reference [`ParanoidMaps`]' walks must match.
    static WALK_EVERY_MAP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "reveal_to_all_tests.rs"]
mod reveal_to_all_tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "seat_sight_tests.rs"]
mod seat_sight_tests;

#[path = "house_sight.rs"]
mod house_sight;
#[path = "object_sight.rs"]
mod object_sight;
pub(crate) use house_sight::admit_alliance_sight;
pub(crate) use house_sight::admit_module_seat_sight;
pub(crate) use house_sight::close_alliance_walks;
pub use house_sight::initialize_scenario_sight;
pub(crate) use house_sight::open_alliance_walks;
pub(crate) use house_sight::release_alliance_sight;
pub(crate) use house_sight::rereveal_sight_to_current_house;
pub(crate) use house_sight::reveal_sight_to_current_house;
pub use house_sight::sight_height_grid;
pub(super) use house_sight::update_initial_house_sight;
use house_sight::walk_map_sight;
pub(crate) use object_sight::read_sight_reveal_config;
pub(crate) use object_sight::refresh_object_sight;
pub(crate) use object_sight::refresh_object_sight_border;
use object_sight::refresh_object_sight_border_on;
pub use object_sight::refresh_sight_sources;
use object_sight::release_object_sight_event;
pub use object_sight::release_object_sight_with_context;
pub(crate) use object_sight::reveal_object_sight_on_unlimbo;
pub use object_sight::reveal_uncached_object_sight;
pub use object_sight::sight_reveal_config;
use object_sight::update_object_sight_for_viewers;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use object_sight::update_object_sight_in_view;
pub(crate) use object_sight::update_object_sight_with_context;
use object_sight::walk_source_sight;

/// [`Simulation::sight_height_grid`]'s answer, a handle that borrows nothing
/// from the simulation, so it can cross the reveal's `&mut` calls.
pub struct SightHeights(SightLevels);

enum SightLevels {
    /// `RevealByHeight=no`, or no map to read.
    Flat,
    /// The published path grid's level plane ([`PathGrid::ground_height_grid`]).
    Published(std::sync::Arc<PathGrid>),
    /// The terrain's own cells, before the scenario publishes its navigation.
    Terrain,
}

impl SightHeights {
    /// Where a walk reads its cells' levels, `terrain` being the simulation's
    /// resolved terrain ([`vision::CellLevels`]); none without line of sight.
    pub(crate) fn cell_levels<'a>(
        &'a self,
        terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> Option<vision::CellLevels<'a>> {
        match &self.0 {
            SightLevels::Flat => None,
            SightLevels::Published(grid) => {
                Some(vision::CellLevels::Plane(grid.ground_height_grid()))
            }
            SightLevels::Terrain => terrain.map(vision::CellLevels::Terrain),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct RevealCalls {
    /// `MapClass::RevealArea` entries, including the ones its house gate
    /// rejects before any cell.
    pub map_calls: usize,
    pub walks: Vec<Vec<(u16, u16)>>,
    pub border_scans: Vec<((u16, u16, i32), i32)>,
    /// Actual567DA0 receiver calls, in order.
    pub border_receivers: Vec<(u16, u16)>,
    pub border_ground_after: Vec<i8>,
    pub discovery_queries: std::collections::BTreeSet<(u16, u16)>,
    pub notifications: Vec<((u16, u16), bool)>,
    /// Map578100 receiver calls.
    pub edge_visits: usize,
    pub edge_notifications: Vec<(bool, (u16, u16), bool)>,
    /// [`Simulation::sight_reveal_config`] builds.
    pub settings_reads: usize,
    /// Footprints UpdateReveal derived for a map that admitted its source.
    pub footprints: usize,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static REVEAL_CALLS: std::cell::RefCell<Option<RevealCalls>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn trace_reveal_calls<T>(run: impl FnOnce() -> T) -> (T, RevealCalls) {
    REVEAL_CALLS.with_borrow_mut(|trace| {
        assert!(trace.is_none(), "nested RevealArea traces");
        *trace = Some(RevealCalls::default());
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            REVEAL_CALLS.with_borrow_mut(|trace| *trace = None);
        }
    }
    let reset = Reset;
    let result = run();
    let calls = REVEAL_CALLS.with_borrow_mut(|trace| trace.take().unwrap());
    drop(reset);
    (result, calls)
}

#[cfg(test)]
thread_local! {
    /// Matches the native oracle's explicitly supplied first5865F0 callback,
    /// not a claim that ordinary discovery naturally runs this mutation. It
    /// gets the objects and the fog, what the walk reads and writes; the walk
    /// holds the rest for reading, and a discovery's Tag and opening wait for
    /// the world ([`leave_techno_discovery`]).
    static FIRST_CELL_RECEIVER: std::cell::RefCell<Option<FirstCellReceiver>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
type FirstCellReceiver = Box<dyn FnOnce(&mut EntityStore, &mut FogState)>;

/// Native PlayerPtr names one process's map. The network simulation keeps
/// every human's map in immutable House order; local input identity never
/// selects shared fog. Offline/campaign retains its one current viewpoint.
pub(crate) fn represented_player_maps(
    session: &ScenarioSession,
    houses: &Houses,
) -> Vec<InternedId> {
    each_represented_player_map(session, houses).collect()
}

/// [`Self::represented_player_maps`] without keeping a list, for a
/// caller that only reads between maps.
pub(crate) fn each_represented_player_map<'w>(
    session: &'w ScenarioSession,
    houses: &'w Houses,
) -> impl Iterator<Item = InternedId> + 'w {
    let network = session.execution_topology().is_lockstep();
    let network_maps = network.then(|| network_player_maps(houses));
    let offline_map = (!network).then(|| session.current_house()).flatten();
    network_maps.into_iter().flatten().chain(offline_map)
}

/// The represented maps of a network game, in House order, for a caller
/// that walks them without keeping a list.
pub(super) fn network_player_maps(houses: &Houses) -> impl Iterator<Item = InternedId> + '_ {
    houses
        .in_order()
        .filter(|house| house.is_human())
        .map(|house| house.name())
}

/// The one represented map outside a network game: the current house's.
pub(super) fn offline_player_map(session: &ScenarioSession) -> Option<InternedId> {
    session.current_house()
}

/// The movement step that drops another house's object from the player's
/// selection over the player's shroud: a selected object (`+0x83`) whose
/// owner fails the locomotor's owner test is deselected (vt+0x150) when
/// its Location is shrouded on the player's map (`MapClass::IsShrouded @
/// 0x00586360`, [`vision::point_is_shrouded`]). The fog arm's
/// `MapClass::IsFogged @ 0x005865E0` is `xor al, al; ret 4`, so it never
/// deselects. Without a player house or map nothing is asked.
///
/// Four movement steps run it, each with its own owner test:
/// - Foot's `PerCellProcess` (`0x004D8DA7..0x004D8DF5`), on every Unit
///   and Infantry cell arrival, and Fly's `Horizontal_Step`
///   (`0x004CF55D..0x004CF5EC`) ask `0x0050B6F0`
///   ([`Self::house_is_human_player`]), as does Tunnel's `Process`
///   (`0x007290F6..0x0072918F`);
/// - Jumpjet's `Process` (`0x0054B07D..0x0054B10C`) compares the owner
///   with PlayerPtr (`0x00A83D4C`).
///
/// In skirmish both tests answer alike.
pub(crate) fn deselect_over_player_shroud(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    player_owned: impl FnOnce(
        &EntityStore,
        &ScenarioSession,
        &FogState,
        &FrameChannel<LifecycleOutput>,
        Option<&ResolvedTerrainGrid>,
        InternedId,
    ) -> bool,
) {
    let (Some(player), Some(terrain)) = (session.current_house(), resolved_terrain) else {
        return;
    };
    let Some((entity, status)) = entities
        .get_with_status(id)
        .filter(|(entity, _)| entity.seldom.selection.is_selected())
    else {
        return;
    };
    if player_owned(
        &*entities,
        session,
        fog,
        &*lifecycle_outputs,
        resolved_terrain,
        entity.owner(),
    ) {
        return;
    }
    let location = crate::sim::movement::ground_pose::object_location(
        entity,
        status.on_bridge(),
        Some(terrain),
    );
    let cells = crate::map::resolved_terrain::NativeCellQuery::for_local_input(
        terrain,
        session.execution_topology().is_lockstep(),
    );
    if vision::point_is_shrouded(fog, &cells, player, location) {
        object_deselect(&mut *entities, &mut *lifecycle_outputs, id);
    }
}

/// Map567F70's circle around Action101's waypoint and the represented maps
/// it conceals ([`trigger_conceal_area`]). Action101's world caller
/// (`execute_live_trigger_action`) walks the maps in order:
/// [`Self::conceal_next_map`] conceals one, then the caller runs its
/// Map578100 update ([`Simulation::update_shroud_edges`]) before the next.
pub(crate) struct ConcealArea {
    /// The represented maps not walked yet, in [`represented_player_maps`]
    /// order.
    viewers: std::vec::IntoIter<InternedId>,
    /// The circle's cells ([`vision::conceal_area_cells`]).
    cells: Vec<(u16, u16)>,
}

impl ConcealArea {
    /// The next represented map whose House+240 is still clear, read after
    /// the previous map's Map578100 update, with Map567F70's cell receiver
    /// run on each cell of the circle; a map revealed whole is skipped.
    /// `None` once every map is walked.
    #[must_use = "run the map's Map578100 update (Simulation::update_shroud_edges)"]
    pub(crate) fn conceal_next_map(
        &mut self,
        fog: &mut FogState,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        context: &UninitContext<'_>,
    ) -> Option<InternedId> {
        let viewer = self
            .viewers
            .find(|&viewer| !fog.whole_map_revealed_for_owner(viewer))?;
        for &cell in &self.cells {
            let native_cells = context
                .terrain()
                .or(resolved_terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.conceal_map_cell(viewer, cell, native_cells.as_ref());
        }
        Some(viewer)
    }
}

/// Original Execute1016DE8B7 ->6E1A70 ->567F70 ->578100. Action+90
/// names the waypoint; current Player+240 gates both local conceal and
/// the immediate whole-map update independently of the Trigger House.
/// The signed half-level and bridge100/400 receiver match Action17,
/// while conceal geometry and the complete two-pass sweep stay shared
/// with their own owners. Steam gamemd, executed13 empty-resident
/// controls in tools/spatial_oracle/trigger_conceal_area.json. No own
/// RNG draw, timer or detach; resident callbacks use5865F0's owner.
///
/// This answers 6E1A70's admission and Map567F70's circle: `Break` with
/// Action101's answer when nothing is concealed (false without a
/// represented map or a terrain, true when every map is revealed whole),
/// otherwise the [`ConcealArea`]. Action101's world caller
/// (`execute_live_trigger_action`) conceals it map by map and runs each
/// map's Map578100 update ([`Simulation::update_shroud_edges`]) before
/// the next, then answers true.
pub(crate) fn trigger_conceal_area(
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    map: &WorldMap,
    index: i32,
    context: &UninitContext<'_>,
) -> ControlFlow<bool, ConcealArea> {
    let viewers = represented_player_maps(session, houses);
    if viewers.is_empty() {
        return ControlFlow::Break(false);
    }
    if viewers
        .iter()
        .all(|&viewer| fog.whole_map_revealed_for_owner(viewer))
    {
        return ControlFlow::Break(true);
    }
    let rules = context.rules();
    let cell = session.waypoint_cell(index).unwrap_or((0, 0));
    let coord = {
        let Some(terrain) = context.terrain().or(map.resolved_terrain.as_ref()) else {
            return ControlFlow::Break(false);
        };
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let bridge = cells.flags(cells.lookup(cell)) & 0x100 != 0
            || cells.flags(cells.lookup(cell)) & 0x400 != 0;
        let level =
            i32::from(cells.ground_fields(cells.lookup(cell)).0 as i8) + if bridge { 4 } else { 0 };
        let half = (level / 2) as i16;
        [
            i32::from(cell.0.wrapping_sub(half))
                .wrapping_shl(8)
                .wrapping_add(128),
            i32::from(cell.1.wrapping_sub(half))
                .wrapping_shl(8)
                .wrapping_add(128),
            level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        ]
    };
    let cells = vision::conceal_area_cells(coord, rules.reveal_trigger_radius());
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.walks.push(cells.clone());
        }
    });
    ControlFlow::Continue(ConcealArea {
        viewers: viewers.into_iter(),
        cells,
    })
}

impl Simulation {
    /// Logic55B29A/55B2AD's admission is outside the578100 owner: Action101
    /// invokes that same complete update immediately, at any frame. Each
    /// represented viewer has its own native map plane and notification
    /// history; another viewer's pending state never supplies this one.
    pub fn tick_pending_shroud_conceal(&mut self, mut context: UninitContext<'_>) {
        if (self.session.binary_frame() as i32) % 120 != 0 {
            return;
        }
        // These scans can synchronously raise discovery Tags. HashMap order
        // must never choose their cross-House effects or RNG order. Match the
        // retained House registry; fixture-only planes have stable ID order.
        let mut viewers: Vec<_> = self
            .houses
            .order()
            .iter()
            .copied()
            .filter(|owner| self.fog.by_owner().contains_key(owner))
            .collect();
        let mut extra: Vec<_> = self
            .fog
            .by_owner()
            .keys()
            .copied()
            .filter(|owner| !self.houses.order().contains(owner))
            .collect();
        extra.sort_unstable();
        viewers.extend(extra);
        for viewer in viewers {
            if computer_seat_map(&self.session, &self.houses, viewer) {
                // A module seat's map takes the same update, but its
                // changes notify nothing ([`fog_viewers`]) and its lookups
                // leave the Dummy alone ([`seat_map_walk`]).
                let _seat = seat_map_walk(
                    &self.session,
                    &self.houses,
                    context.terrain().or(self.map.resolved_terrain.as_ref()),
                    viewer,
                );
                self.update_shroud_edges_notifying(viewer, context.reborrow(), &mut |_, _, _| {});
            } else {
                self.update_shroud_edges(viewer, context.reborrow());
            }
        }
    }

    /// Map578100's two complete allocated passes. A synchronous discovery
    /// may modify shroud or reset the shared cursor; do not retain a cursor,
    /// Cell snapshot or visibility borrow across its callback.
    ///
    /// On a regular terrain ([`AllocatedCellOrder`]) each pass visits only the
    /// cells the viewer's map lists as changed ([`vision::ListedEdgeCells`]),
    /// in walk order: the walk's other cells neither change nor notify. It
    /// leaves the shared cursor and the canonical Dummy as the complete walk
    /// does, and falls back to that walk when a callback moves the cursor.
    /// Tests visiting every cell take the complete walk.
    ///
    /// Action101's world caller (`execute_live_trigger_action`) runs it for
    /// each map [`ConcealArea::conceal_next_map`] conceals, and
    /// [`Self::tick_pending_shroud_conceal`] for every map on each 120th
    /// frame.
    pub fn update_shroud_edges(
        &mut self,
        viewer: crate::sim::intern::InternedId,
        context: UninitContext<'_>,
    ) {
        self.update_shroud_edges_notifying(viewer, context, &mut |sim, notify, context| {
            notify_cell_change(
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                notify.cell,
                viewer,
                notify.fresh,
                context.reborrow(),
            );
        });
    }

    /// [`Self::update_shroud_edges`] with `notify` receiving each change
    /// synchronously, as CellChangeNotify does.
    fn update_shroud_edges_notifying(
        &mut self,
        viewer: crate::sim::intern::InternedId,
        mut context: UninitContext<'_>,
        notify: &mut dyn FnMut(&mut Self, vision::MapCellNotification, &mut UninitContext<'_>),
    ) {
        let order = map_size_diamond(self.playfield_bounds(), self.playfield_size_height())
            .filter(|_| !vision::visit_every_cell())
            .and_then(|(width, _)| {
                let terrain = context.terrain().or(self.map.resolved_terrain.as_ref())?;
                Some((
                    terrain.allocated_cell_order(width)?,
                    (terrain.width(), terrain.height()),
                ))
            });
        for refresh in [false, true] {
            match &order {
                Some((order, terrain_size)) => {
                    let listed = self.fog.take_edge_cells(viewer, refresh, *terrain_size);
                    let every = listed.is_none();
                    self.walk_edge_cells(
                        viewer,
                        refresh,
                        order,
                        listed,
                        context.reborrow(),
                        notify,
                    );
                    self.fog.finish_edge_walk(viewer);
                    if refresh && every {
                        self.fog.complete_edge_cells(viewer);
                    }
                }
                None => {
                    self.fog.untrack_edge_cells(viewer);
                    let mut cells = allocated_map_cells(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.fog,
                        self.map.resolved_terrain.as_ref(),
                        &mut self.map.native_allocated_cell_cursor,
                        &context,
                    );
                    while let Some(cell) = next_allocated_map_cell_of(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.map.resolved_terrain.as_ref(),
                        &mut self.map.native_allocated_cell_cursor,
                        &mut cells,
                        &context,
                    ) {
                        if let Some(change) = Self::visit_edge_cell(
                            &mut self.fog,
                            &self.map.resolved_terrain,
                            viewer,
                            cell,
                            refresh,
                            context.reborrow(),
                        ) {
                            notify(self, change, &mut context);
                        }
                    }
                }
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some((order, _)) = &order
            && let Some(terrain) = context.terrain().or(self.map.resolved_terrain.as_ref())
        {
            let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
            let missing = order.missing_neighbors_through(u32::MAX);
            for rank in 0..order.len() {
                let beside_dummy = missing
                    .binary_search_by_key(&rank, |&(rank, _)| rank)
                    .is_ok();
                self.fog
                    .assert_edge_cell_tracked(viewer, order.cell(rank), beside_dummy, &cells);
            }
        }
    }

    /// One Map578100 receiver: the sweep's, or with `refresh` the ground-frame
    /// refresh's.
    fn visit_edge_cell(
        fog: &mut FogState,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        viewer: crate::sim::intern::InternedId,
        cell: (u16, u16),
        refresh: bool,
        context: UninitContext<'_>,
    ) -> Option<vision::MapCellNotification> {
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.edge_visits += 1;
            }
        });
        let cells = context
            .terrain()
            .or(resolved_terrain.as_ref())
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let change = if refresh {
            fog.refresh_map_cell_ground_frame(viewer, cell, cells.as_ref())
        } else {
            fog.sweep_pending_map_cell(viewer, cell, cells.as_ref())
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Some(change) = &change {
            REVEAL_CALLS.with_borrow_mut(|trace| {
                if let Some(trace) = trace {
                    trace
                        .edge_notifications
                        .push((refresh, change.cell, change.fresh));
                }
            });
        }
        change
    }

    /// One Map578100 pass over `order`'s cells in walk order: the `listed`
    /// ones (for a refresh with their neighbours, whose frames read them), or
    /// every cell. Before each notification the shared cursor and the Dummy
    /// hold what the complete walk leaves there, and cells the callback lists
    /// later in the walk join this pass.
    fn walk_edge_cells(
        &mut self,
        viewer: crate::sim::intern::InternedId,
        refresh: bool,
        order: &AllocatedCellOrder,
        listed: Option<vision::ListedEdgeCells>,
        mut context: UninitContext<'_>,
        notify: &mut dyn FnMut(&mut Self, vision::MapCellNotification, &mut UninitContext<'_>),
    ) {
        let mut ranks = RankSet::new(order.len());
        match listed {
            None => ranks.fill(order.len()),
            Some(listed) => ranks.add_listed(order, &listed, refresh, 0),
        }
        let mut notified = None;
        while let Some(rank) = ranks.pop() {
            let Some(change) = Self::visit_edge_cell(
                &mut self.fog,
                &self.map.resolved_terrain,
                viewer,
                order.cell(rank),
                refresh,
                context.reborrow(),
            ) else {
                continue;
            };
            if refresh {
                restamp_edge_dummy(
                    &self.fog,
                    self.map.resolved_terrain.as_ref(),
                    viewer,
                    order,
                    notified,
                    rank,
                    context.reborrow(),
                );
            }
            let cursor = order.cursor_after(rank);
            self.map.native_allocated_cell_cursor = Some(cursor);
            let mark = self.fog.edge_cells_listed(viewer, refresh);
            notify(self, change, &mut context);
            notified = Some(rank);
            if self.map.native_allocated_cell_cursor != Some(cursor) {
                // A nested walk moved the shared cursor: the complete walk
                // goes on from there, and the cells it may skip wait for
                // the next update.
                let rest: Vec<_> = ranks.drain().map(|rank| order.cell(rank)).collect();
                self.fog.relist_edge_cells(viewer, refresh, rest);
                while let Some(cell) = next_allocated_map_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.map.resolved_terrain.as_ref(),
                    &mut self.map.native_allocated_cell_cursor,
                    &context,
                ) {
                    if let Some(change) = Self::visit_edge_cell(
                        &mut self.fog,
                        &self.map.resolved_terrain,
                        viewer,
                        cell,
                        refresh,
                        context.reborrow(),
                    ) {
                        notify(self, change, &mut context);
                    }
                }
                return;
            }
            let since = self.fog.edge_cells_since(viewer, refresh, mark);
            ranks.add_listed(order, &since, refresh, rank + 1);
        }
        if refresh && let Some(last) = order.len().checked_sub(1) {
            restamp_edge_dummy(
                &self.fog,
                self.map.resolved_terrain.as_ref(),
                viewer,
                order,
                notified,
                last,
                context,
            );
        }
        self.map.native_allocated_cell_cursor = Some(order.end());
    }
}

/// Leave the canonical Dummy as the complete refresh walk's lookups leave
/// it once it has visited `through`: stamped by the last unallocated
/// neighbour of the last cell after `after` whose frame reads its
/// neighbours. Without such a cell the walk stamped nothing since `after`.
fn restamp_edge_dummy(
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    viewer: crate::sim::intern::InternedId,
    order: &AllocatedCellOrder,
    after: Option<u32>,
    through: u32,
    context: UninitContext<'_>,
) {
    let Some(terrain) = context.terrain().or(resolved_terrain) else {
        return;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    for &(rank, missing) in order.missing_neighbors_through(through).iter().rev() {
        if after.is_some_and(|after| rank <= after) {
            return;
        }
        let cell = order.cell(rank);
        if fog.ground_frame_reads_neighbors(viewer, cell, Some(&cells)) {
            let (dx, dy) = ROW_NEIGHBORS[7 - missing.leading_zeros() as usize];
            cells.lookup((
                (cell.0 as i16).wrapping_add(dx),
                (cell.1 as i16).wrapping_add(dy),
            ));
            return;
        }
    }
}

impl Simulation {
    /// Original `TActionClass::RevealAroundWaypoint 0x006E0FE0`, called by
    /// Execute17 at6DE34E. This uses TAction+90 and PlayerPtr, independently
    /// of the trigger's House and the trailing+44 camera waypoint. The
    /// signed level includes Map5657A0's short-circuit bridge100/400 gate;
    /// the truncating half-level subtraction wraps as a signed WORD before
    /// RevealArea5678E0 applies its own Z shift. Executed controls/readers:
    /// tools/spatial_oracle/trigger_action_values.{py,json,meta.json}.
    /// Ledger: no RNG draws, timer writes or detach calls. A negative radius
    /// natively indexes before the count table; VERA maps no cells (retail9).
    pub fn trigger_reveal_at_waypoint(&mut self, index: i32, context: UninitContext<'_>) -> bool {
        trigger_reveal_at_waypoint(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            &self.map.path_grid,
            self.map.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            index,
            context,
        )
    }
}

/// Original `TActionClass::RevealAroundWaypoint 0x006E0FE0`, called by
/// Execute17 at6DE34E. This uses TAction+90 and PlayerPtr, independently
/// of the trigger's House and the trailing+44 camera waypoint. The
/// signed level includes Map5657A0's short-circuit bridge100/400 gate;
/// the truncating half-level subtraction wraps as a signed WORD before
/// RevealArea5678E0 applies its own Z shift. Executed controls/readers:
/// tools/spatial_oracle/trigger_action_values.{py,json,meta.json}.
/// Ledger: no RNG draws, timer writes or detach calls. A negative radius
/// natively indexes before the count table; VERA maps no cells (retail9).
pub fn trigger_reveal_at_waypoint(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    index: i32,
    mut context: UninitContext<'_>,
) -> bool {
    let rules = context.rules();
    let viewers = represented_player_maps(session, &*houses);
    if viewers.is_empty() {
        return false;
    }
    let viewers: Vec<_> = viewers
        .into_iter()
        .filter(|&viewer| !fog.whole_map_revealed_for_owner(viewer))
        .collect();
    if viewers.is_empty() {
        return true;
    }
    let Some(cell) = session.waypoint_cell(index) else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let bridge = cells.flags(cells.lookup(cell)) & 0x100 != 0
        || cells.flags(cells.lookup(cell)) & 0x400 != 0;
    // The third packed-cell query is separate even when a bridge flag
    // short-circuits the second one. Missing cells stamp the shared Dummy.
    let level =
        i32::from(cells.ground_fields(cells.lookup(cell)).0 as i8) + if bridge { 4 } else { 0 };
    let half_level = (level / 2) as i16;
    let center = (
        cell.0.wrapping_sub(half_level) as u16,
        cell.1.wrapping_sub(half_level) as u16,
    );
    let z = level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
    let radius = rules.reveal_trigger_radius().clamp(0, i32::from(u16::MAX)) as u16;
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let height_grid = sight_height_grid(&*fog, path_grid_slot, resolved_terrain, &config);
    // Outline/unreveal/arg6 are zero and by-height is one. Native final0
    // followed by final1 leaves knowledge with no sustained sight source.
    for viewer in viewers {
        for final_pass in [false, true] {
            let _ = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                &[viewer],
                center,
                z,
                radius,
                Some(&height_grid),
                final_pass,
                &config,
                context.reborrow(),
                crate::sim::vision::MapRevealProjection::Transient,
                session.current_house(),
            );
        }
    }
    true
}

impl Simulation {
    /// Original RevealZone6E11C0, Execute18 at6DE37B: +90 selects a Crusher
    /// raw zone, then local578850/578710 members reveal literal-radius2 pairs
    /// through the shared5678E0 knowledge/discovery owner. PlayerPtr is read
    /// at entry and before each pass, independently of the trigger House.
    /// Executed synthetic controls: tools/spatial_oracle/trigger_reveal_zone.
    /// No own RNG, timer or detach; occupied discovery/Tag effects retain
    /// their existing owners. Retail topology and aircraft drawing parity
    /// are not established by these empty-cell controls.
    pub(crate) fn trigger_reveal_zone_at_waypoint(
        &mut self,
        index: i32,
        context: UninitContext<'_>,
    ) -> bool {
        trigger_reveal_zone_at_waypoint(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            self.map.resolved_terrain.as_ref(),
            &mut self.map.native_local_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            index,
            context,
        )
    }
}

/// Original RevealZone6E11C0, Execute18 at6DE37B: +90 selects a Crusher
/// raw zone, then local578850/578710 members reveal literal-radius2 pairs
/// through the shared5678E0 knowledge/discovery owner. PlayerPtr is read
/// at entry and before each pass, independently of the trigger House.
/// Executed synthetic controls: tools/spatial_oracle/trigger_reveal_zone.
/// No own RNG, timer or detach; occupied discovery/Tag effects retain
/// their existing owners. Retail topology and aircraft drawing parity
/// are not established by these empty-cell controls.
pub(crate) fn trigger_reveal_zone_at_waypoint(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_local_cell_cursor_slot: &mut Option<crate::map::resolved_terrain::NativeLocalCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    index: i32,
    mut context: UninitContext<'_>,
) -> bool {
    use crate::map::resolved_terrain::{NativeCellQuery, NativeLocalCellCursor};
    use crate::rules::locomotor_type::MovementZone;

    let viewers = represented_player_maps(session, &*houses);
    if viewers.is_empty() {
        return false;
    }
    let network = session.execution_topology().is_lockstep();
    let viewers: Vec<_> = viewers
        .into_iter()
        .filter(|&viewer| !fog.whole_map_revealed_for_owner(viewer))
        .collect();
    if viewers.is_empty() {
        return true;
    }
    let rules = context.rules();
    let (Some(waypoint), Some(bounds)) = (session.waypoint_cell(index), playfield_bounds) else {
        return false;
    };
    let target_zone = {
        let (Some(terrain), Some(zones)) = (context.terrain().or(resolved_terrain), zone_grid)
        else {
            return false;
        };
        let query = NativeCellQuery::canonical(terrain);
        let Some(zone) = zones.get_zone_id_native_in_query(
            terrain,
            (waypoint.0 as u16, waypoint.1 as u16),
            MovementZone::Crusher,
            false,
            Some(&query),
        ) else {
            return false;
        };
        zone
    };
    *native_local_cell_cursor_slot = Some(NativeLocalCellCursor::reset(bounds));
    let mut height_source = (*path_grid_slot).clone();
    let mut height_grid = sight_height_grid(
        &*fog,
        path_grid_slot,
        resolved_terrain,
        &sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules),
    );
    loop {
        // No borrow/cursor snapshot spans a reveal callback. A nested18
        // resets this same cursor; a nested40 changes the next bounds.
        let identity = {
            let (Some(terrain), Some(bounds), Some(cursor)) = (
                context.terrain().or(resolved_terrain),
                playfield_bounds,
                native_local_cell_cursor_slot.as_mut(),
            ) else {
                return false;
            };
            cursor.next_in_query(bounds, &NativeCellQuery::canonical(terrain))
        };
        let Some(identity) = identity else {
            return true;
        };
        let half_level = {
            let (Some(terrain), Some(zones)) = (context.terrain().or(resolved_terrain), zone_grid)
            else {
                return false;
            };
            let query = NativeCellQuery::canonical(terrain);
            let coord = query.coord(identity);
            let Some(zone) = zones.get_zone_id_native_in_query(
                terrain,
                (coord.0 as u16, coord.1 as u16),
                MovementZone::Crusher,
                false,
                Some(&query),
            ) else {
                return false;
            };
            if zone != target_zone {
                continue;
            }
            i32::from(query.ground_fields(identity).0 as i8) / 2
        };
        let quarter_level = (half_level / 2) as i16;
        for final_pass in [false, true] {
            //6E12B1/6E12B4 reread retained Cell+24 after final0; an
            // intervening miss may have changed a retained Dummy's XY.
            // ESI/EDI retain half/quarter, even if its level changed.
            let center = {
                let Some(terrain) = context.terrain().or(resolved_terrain) else {
                    return false;
                };
                let coord = NativeCellQuery::canonical(terrain).coord(identity);
                (
                    coord.0.wrapping_sub(quarter_level) as u16,
                    coord.1.wrapping_sub(quarter_level) as u16,
                )
            };
            let current_viewer;
            let active_viewers = if network {
                viewers.as_slice()
            } else {
                let Some(viewer) = session.current_house() else {
                    return false;
                };
                current_viewer = [viewer];
                current_viewer.as_slice()
            };
            let config =
                sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
            // Navigation publishes a new immutable Arc when heights
            // change. Reuse its snapshot across small radius2 passes;
            // a synchronous discovery callback can republish it, so
            // invalidate before the very next pass, not just next tick.
            let same_heights = match (&height_source, path_grid_slot) {
                (Some(before), Some(current)) => std::sync::Arc::ptr_eq(before, current),
                (None, None) => true,
                _ => false,
            };
            if !same_heights {
                height_grid = sight_height_grid(&*fog, path_grid_slot, resolved_terrain, &config);
                height_source = (*path_grid_slot).clone();
            }
            for &viewer in active_viewers {
                let _ = reveal_area(
                    object_placement_scope_depth,
                    occupancy,
                    entities,
                    discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    houses,
                    resolved_terrain,
                    dirty_cells,
                    power_states,
                    triggers,
                    &[viewer],
                    center,
                    half_level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
                    2,
                    Some(&height_grid),
                    final_pass,
                    &config,
                    context.reborrow(),
                    crate::sim::vision::MapRevealProjection::Transient,
                    session.current_house(),
                );
            }
        }
    }
}

/// Talk70F120's Map5673A0(2,Player,0,0,0,1,1): uncached4A9CA0
/// final0 plus its border. Shared geometry/cache/discovery owners; no RNG.
pub(crate) fn reveal_talk_bubble_actor(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    actor: u64,
    mut context: UninitContext<'_>,
) {
    let Some((entity, status)) = entities.get_with_status(actor) else {
        return;
    };
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        context.terrain().or(resolved_terrain.as_ref()),
    );
    let config = sight_reveal_config(
        playfield_bounds,
        playfield_size_height,
        &*houses,
        context.rules(),
    );
    //70F15B passesS28=true:56772E..5677AF also gates the existing
    //signed terrain-height query on General.RevealByHeight.
    let heights = sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
    let viewers = represented_player_maps(session, &*houses);
    let cell = ((coord.x / 256) as u16, (coord.y / 256) as u16);
    for viewer in viewers {
        if let Some(origin) = reveal_area(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            resolved_terrain.as_ref(),
            dirty_cells,
            power_states,
            triggers,
            &[viewer],
            cell,
            coord.z,
            2,
            Some(&heights),
            false,
            &config,
            context.reborrow(),
            vision::MapRevealProjection::UncachedConditional,
            Some(viewer),
        ) {
            crate::sim::world::Simulation::refresh_sight_border(
                &mut *fog,
                resolved_terrain,
                viewer,
                origin,
                config.area_border_radius(2),
                context.reborrow(),
            );
        }
    }
}

impl Simulation {
    /// Original MapClass::RevealArea5678E0, ordinary no-outline/no-unreveal
    /// route. Geometry stays with the shared native spiral/height owner;
    /// MapCell4A9CA0 publishes each write and its synchronous discovery
    /// before the next spiral cell. A final0/final1 pair retains knowledge
    /// without a sustained sight source. Executed controls live in
    /// tools/spatial_oracle/trigger_action_values and reveal_area.
    pub(crate) fn reveal_area(
        &mut self,
        viewers: &[crate::sim::intern::InternedId],
        cell: (u16, u16),
        z: i32,
        radius: u16,
        line_of_sight: Option<&SightHeights>,
        final_pass: bool,
        config: &vision::VisionConfig,
        context: UninitContext<'_>,
        projection: vision::MapRevealProjection,
        notification_viewer: Option<crate::sim::intern::InternedId>,
    ) -> Option<(u16, u16, i32)> {
        reveal_area(
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            viewers,
            cell,
            z,
            radius,
            line_of_sight,
            final_pass,
            config,
            context,
            projection,
            notification_viewer,
        )
    }
}

/// Original MapClass::RevealArea5678E0, ordinary no-outline/no-unreveal
/// route. Geometry stays with the shared native spiral/height owner;
/// MapCell4A9CA0 publishes each write and its synchronous discovery
/// before the next spiral cell. A final0/final1 pair retains knowledge
/// without a sustained sight source. Executed controls live in
/// tools/spatial_oracle/trigger_action_values and reveal_area.
pub fn reveal_area(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewers: &[crate::sim::intern::InternedId],
    cell: (u16, u16),
    z: i32,
    radius: u16,
    line_of_sight: Option<&SightHeights>,
    final_pass: bool,
    config: &vision::VisionConfig,
    mut context: UninitContext<'_>,
    projection: vision::MapRevealProjection,
    notification_viewer: Option<crate::sim::intern::InternedId>,
) -> Option<(u16, u16, i32)> {
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.map_calls += 1;
        }
    });
    // `0x00567AB0..0x00567B12` rejects the source's House and returns at
    // `0x00567D88`: the call happens but nothing is collected or walked.
    if projection == vision::MapRevealProjection::Rejected {
        return None;
    }
    // Original5678E0 resolves/substitutes its House once at567AB4..567B12,
    // before the loop (backedge567D82→567B2A). Map5673A0 shares this gate
    // at567570..5675D0. Its admitted House is passed through4A9D88/8D
    // and586687/690 to virtual198; callbacks do not requery PlayerPtr.
    // Keep every logical plane's projection, but only this event-entry
    // native player admission may deliver gameplay notifications. A
    // projected AI/other plane is not another native client callback.
    let notification_viewer = notification_viewer.filter(|viewer| viewers.contains(viewer));
    let network = session.execution_topology().is_lockstep();
    let local_origin = config.area_origin(cell, radius, z);
    // The fog's buffer, lent for this walk: receivers below may reveal
    // again, and a nested walk takes its own.
    let mut cells = fog.take_reveal_cells();
    config.extend_area_cells(
        &mut cells,
        cell,
        radius,
        z,
        line_of_sight.and_then(|heights| heights.cell_levels(terrain)),
        (fog.width(), fog.height()),
    );
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.walks.push(cells.clone());
        }
    });
    for &viewer in viewers {
        let _seat = seat_map_walk(session, &*houses, context.terrain().or(terrain), viewer);
        let notify_view = reveal_notifies_viewer(session, &*houses, viewer, notification_viewer);
        if projection == vision::MapRevealProjection::Source
            && !session.game_options().fog_of_war
            && !notify_view
        {
            // No receiver hears this plane: walk it in one go.
            let native_cells = context
                .terrain()
                .or(terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.reveal_source_map_cells(viewer, &cells, final_pass, native_cells.as_ref());
            continue;
        }
        for &cell in &cells {
            apply_reveal_map_cell(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                viewer,
                cell,
                final_pass,
                projection,
                notify_view,
                context.reborrow(),
            );
        }
    }
    fog.restore_reveal_cells(cells);
    //5673A0's native House rejection567570..5D0 skips its border too.
    //Keep the admitted local XYZ captured before any synchronous callback;
    //a logical other-viewer projection is not another admitted native call.
    // VERA-only: a Wasm module seat's map takes its borders in every
    // topology, as a represented map does online.
    local_origin.filter(|_| {
        (network && !viewers.is_empty())
            || notification_viewer.is_some()
            || viewers.iter().any(|&viewer| houses.is_module_seat(viewer))
    })
}

/// Whether a reveal's MapCell4A9CA0 discovery notification reaches
/// `viewer`'s plane: in a network game every human plane, since each
/// peer is its own player's native client; otherwise only the admitted
/// local player's.
pub fn reveal_notifies_viewer(
    session: &ScenarioSession,
    houses: &Houses,
    viewer: InternedId,
    notification_viewer: Option<InternedId>,
) -> bool {
    if session.execution_topology().is_lockstep() {
        houses.get(&viewer).is_some_and(|house| house.is_human())
    } else {
        // VERA-only: a Wasm module seat's map notifies nothing, also when
        // a caller admits it as the notification viewer (fire disclosure,
        // a RevealToAll walk).
        notification_viewer == Some(viewer) && !computer_seat_map(session, houses, viewer)
    }
}

/// MapCell4A9CA0 after the range/House gates, including its synchronous
/// discovery notification. Ares PsychicReveal calls this same leaf
/// (100694D0) once for each admitted cell in each pass.
pub(crate) fn apply_reveal_map_cell(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewer: InternedId,
    cell: (u16, u16),
    final_pass: bool,
    projection: vision::MapRevealProjection,
    notify_view: bool,
    mut context: UninitContext<'_>,
) {
    {
        let native_cells = context
            .terrain()
            .or(terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        fog.clear_pending_fog(viewer, cell, native_cells.as_ref());
    }
    if projection == vision::MapRevealProjection::FogProtect {
        // Ares ground units cancel pending regrowth without revealing
        // a cell that has already gone back under fog.
        if context.rules().ares() {
            return;
        }
        let admitted = {
            let native_cells = context
                .terrain()
                .or(terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.admits_fog_reveal(viewer, cell, native_cells.as_ref())
        };
        if admitted {
            reveal_fog_map_cell(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                viewer,
                cell,
                notify_view,
                context,
            );
        }
        return;
    }
    let notify = {
        let native_cells = context
            .terrain()
            .or(terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        if matches!(
            projection,
            vision::MapRevealProjection::UncachedConditional | vision::MapRevealProjection::Fire
        ) && fog.map_cell_fully_known(viewer, cell, native_cells.as_ref())
        {
            return;
        }
        fog.reveal_map_cell(viewer, cell, final_pass, native_cells.as_ref(), projection)
    };
    if let Some(notify) = notify {
        if notify_view {
            notify_cell_change(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                notify.cell,
                viewer,
                notify.fresh,
                context.reborrow(),
            );
        }
        if notify.clean_fog {
            clean_fog(
                occupancy,
                &*entities,
                session,
                &mut *fog,
                terrain,
                viewer,
                notify.cell,
                context,
            );
        }
    }
}

/// Original CellChangeNotify5865F0..5866BA: seven height-admitted
/// diagonal cells, one nearest ground Techno per cell in native linked
/// order, then its virtual+198. It does not scan every resident.
/// Fresh knowledge marks radar pixels for repaint (6565A0);
/// rendering owns the pixel/surface clipping. No RNG, timer or detach.
pub(crate) fn notify_cell_change(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    cell: (u16, u16),
    viewer: crate::sim::intern::InternedId,
    fresh: bool,
    context: UninitContext<'_>,
) {
    // Its receivers reach state beyond the viewer's map.
    fog.note_shared_write();
    #[cfg(test)]
    {
        let receiver = FIRST_CELL_RECEIVER.with_borrow_mut(Option::take);
        if let Some(receiver) = receiver {
            receiver(&mut *entities, &mut *fog);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.notifications.push((cell, fresh));
        }
    });
    for rung in 0..7i16 {
        let diagonal = (
            (cell.0 as i16).wrapping_add(rung),
            (cell.1 as i16).wrapping_add(rung),
        );
        let candidate = {
            let Some(terrain) = context.terrain().or(resolved_terrain) else {
                continue;
            };
            let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let identity = query.lookup(diagonal);
            let level = i16::from(query.ground_fields(identity).0 as i8);
            if level < 2 * rung - 1 || level > 2 * rung + 1 {
                continue;
            }
            let coord = query.coord(identity);
            (coord.0 as u16, coord.1 as u16)
        };
        if fresh {
            dirty_cells.mark_radar_visibility(viewer, candidate);
        }
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.discovery_queries.insert(candidate);
            }
        });
        if let Some(id) = nearest_cell_object(
            occupancy,
            &*entities,
            candidate,
            crate::sim::movement::locomotor::MovementLayer::Ground,
            None,
        ) {
            leave_techno_discovery(
                object_placement_scope_depth,
                entities,
                discovery_follow_ups,
                interner,
                session,
                houses,
                power_states,
                triggers,
                id,
                viewer,
                context.rules(),
                0,
            );
        }
    }
}

impl Simulation {
    /// `MapClass::RevealEntireMap @ 0x00577F30` for `house`. `None` is the
    /// native NULL that `Read_Scenario` passes for `Shroud=no`
    /// (`0x006849E7`); `MPlayer_Defeated` passes the defeated local house
    /// (`0x004FC20F`).
    /// - A named house's map-clear byte (`+0x241`) is set (`0x00577F48`).
    /// - Only the current house (`PlayerPtr`) or NULL goes on
    ///   (`0x00577F4F..0x00577F63`). Once per House+240
    ///   ([`vision::FogState::admit_whole_map_reveal`]), every allocated cell
    ///   in `CellIterator_Init @ 0x00578350` / `Next @ 0x00578290` order is
    ///   revealed to the current house ([`vision::FogState::reveal_cell`]),
    ///   each change notifying its cell ([`notify_cell_change`]) before
    ///   the next cell.
    /// - GameMode 3 and 4 skip three cells (`0x00577F72..0x00578041`) when a
    ///   session object answers false; VERA has no session object (as in
    ///   [`vision::collect_reveal_cells`]).
    /// - The full radar refresh (`0x00657CE0`) and the redraw request
    ///   (`0x004F42F0`) reach the client through the radar visibility marks.
    ///
    /// Unlike [`Self::reveal_map_for_owner`] it writes no shroud counter and
    /// releases no sight or gap. No RNG draw, timer write or detach.
    pub fn reveal_entire_map(
        &mut self,
        house: Option<crate::sim::intern::InternedId>,
        context: UninitContext<'_>,
    ) {
        reveal_entire_map(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            house,
            context,
        )
    }
}

/// `MapClass::RevealEntireMap @ 0x00577F30` for `house`. `None` is the
/// native NULL that `Read_Scenario` passes for `Shroud=no`
/// (`0x006849E7`); `MPlayer_Defeated` passes the defeated local house
/// (`0x004FC20F`).
/// - A named house's map-clear byte (`+0x241`) is set (`0x00577F48`).
/// - Only the current house (`PlayerPtr`) or NULL goes on
///   (`0x00577F4F..0x00577F63`). Once per House+240
///   ([`vision::FogState::admit_whole_map_reveal`]), every allocated cell
///   in `CellIterator_Init @ 0x00578350` / `Next @ 0x00578290` order is
///   revealed to the current house ([`vision::FogState::reveal_cell`]),
///   each change notifying its cell ([`notify_cell_change`]) before
///   the next cell.
/// - GameMode 3 and 4 skip three cells (`0x00577F72..0x00578041`) when a
///   session object answers false; VERA has no session object (as in
///   [`vision::collect_reveal_cells`]).
/// - The full radar refresh (`0x00657CE0`) and the redraw request
///   (`0x004F42F0`) reach the client through the radar visibility marks.
///
/// Unlike [`Self::reveal_map_for_owner`] it writes no shroud counter and
/// releases no sight or gap. No RNG draw, timer write or detach.
pub fn reveal_entire_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    house: Option<crate::sim::intern::InternedId>,
    mut context: UninitContext<'_>,
) {
    if let Some(state) = house.and_then(|house| houses.get_mut(&house)) {
        state.mark_map_clear();
    }
    if session.execution_topology().is_lockstep() {
        // Map577F4F admits PlayerPtr or NULL. VERA retains each human's
        // map, so a named human updates that same map on every peer;
        // NULL (Shroud=no) updates every represented human in House order.
        // Source: original gamemd.exe577F30..57807A.
        let viewers: Vec<_> = houses
            .order()
            .iter()
            .copied()
            .filter(|viewer| {
                house.is_none_or(|house| house == *viewer)
                    && houses.get(viewer).is_some_and(|state| state.is_human())
            })
            .collect();
        for viewer in viewers {
            if fog.admit_whole_map_reveal(viewer) {
                reveal_allocated_map_cells(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    occupancy,
                    entities,
                    discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    houses,
                    terrain,
                    native_allocated_cell_cursor_slot,
                    dirty_cells,
                    power_states,
                    triggers,
                    false,
                    Some(viewer),
                    context.reborrow(),
                );
                fog.refresh_radar(viewer);
            }
        }
    } else {
        let Some(player) = session.current_house() else {
            return;
        };
        if house.is_some_and(|house| house != player) || !fog.admit_whole_map_reveal(player) {
            return;
        }
        reveal_allocated_map_cells(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            false,
            None,
            context,
        );
        fog.refresh_radar(player);
    }
}

impl Simulation {
    /// Execute16 at6DE3A8: local House240 gate/set,578350/578290, then
    ///653810->Display4A9890 per allocated cell and final redraw. House241,
    /// sight/gap counters and sustained sources are untouched. Current
    /// PlayerPtr is reread for every receiver after synchronous callbacks.
    pub(crate) fn trigger_reveal_entire_map(&mut self, context: UninitContext<'_>) -> bool {
        trigger_reveal_entire_map(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            context,
        )
    }
}

/// Execute16 at6DE3A8: local House240 gate/set,578350/578290, then
///653810->Display4A9890 per allocated cell and final redraw. House241,
/// sight/gap counters and sustained sources are untouched. Current
/// PlayerPtr is reread for every receiver after synchronous callbacks.
pub(crate) fn trigger_reveal_entire_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) -> bool {
    let network = session.execution_topology().is_lockstep();
    let viewers = represented_player_maps(session, &*houses);
    if viewers.is_empty()
        || viewers
            .iter()
            .all(|&viewer| fog.whole_map_revealed_for_owner(viewer))
    {
        return false;
    }
    if context.terrain().or(terrain).is_none()
        || map_size_diamond(playfield_bounds, playfield_size_height).is_none()
    {
        return false;
    }
    for viewer in viewers {
        if fog.admit_whole_map_reveal(viewer) {
            reveal_allocated_map_cells(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                native_allocated_cell_cursor_slot,
                dirty_cells,
                power_states,
                triggers,
                true,
                network.then_some(viewer),
                context.reborrow(),
            );
        }
    }
    true
}

/// The simulation's one578350/578290 traversal host.16 and577F30 use
///different cell receivers; neither precollects cells before callbacks.
///Nested simulation reveals reset this same cursor, not an outer copy.
fn reveal_allocated_map_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    forced: bool,
    represented_viewer: Option<InternedId>,
    mut context: UninitContext<'_>,
) {
    let mut cells = allocated_map_cells(
        playfield_bounds,
        playfield_size_height,
        &*fog,
        terrain,
        native_allocated_cell_cursor_slot,
        &context,
    );
    while let Some(cell) = next_allocated_map_cell_of(
        playfield_bounds,
        playfield_size_height,
        terrain,
        native_allocated_cell_cursor_slot,
        &mut cells,
        &context,
    ) {
        reveal_allocated_map_cell(
            object_placement_scope_depth,
            occupancy,
            &mut *entities,
            &mut *discovery_follow_ups,
            interner,
            session,
            &mut *fog,
            &mut *houses,
            terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            cell,
            forced,
            represented_viewer,
            context.reborrow(),
        );
    }
}

/// Starts a walk over the allocated cells: the shared Reset/Next cursor
/// (`0x00578350`), or the explicit synthetic-fixture fallback, which claims
/// no native map or shared cursor without Size fields. Each cell's work
/// runs between two [`next_allocated_map_cell_of`] steps, so it may
/// move the shared cursor the next step reads.
pub(crate) fn allocated_map_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    context: &UninitContext<'_>,
) -> AllocatedMapCells {
    if reset_allocated_map_cell_cursor(
        playfield_bounds,
        playfield_size_height,
        &mut *native_allocated_cell_cursor_slot,
    ) {
        return AllocatedMapCells::Native;
    }
    let cells: Vec<(u16, u16)> = match context.terrain().or(resolved_terrain) {
        Some(terrain) => terrain.iter().map(|cell| (cell.rx, cell.ry)).collect(),
        None => fog.rectangular_cells(),
    };
    AllocatedMapCells::Listed(cells.into_iter())
}

/// The next cell of a walk [`allocated_map_cells`] started.
pub(crate) fn next_allocated_map_cell_of(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    walk: &mut AllocatedMapCells,
    context: &UninitContext<'_>,
) -> Option<(u16, u16)> {
    match walk {
        AllocatedMapCells::Native => next_allocated_map_cell(
            playfield_bounds,
            playfield_size_height,
            terrain,
            &mut *native_allocated_cell_cursor_slot,
            context,
        ),
        AllocatedMapCells::Listed(cells) => cells.next(),
    }
}

/// A walk over the allocated cells ([`allocated_map_cells`]).
pub(crate) enum AllocatedMapCells {
    /// The shared native cursor, read again at each step.
    Native,
    /// A synthetic fixture's cells, in terrain order.
    Listed(std::vec::IntoIter<(u16, u16)>),
}

pub(super) fn reset_allocated_map_cell_cursor(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
) -> bool {
    let Some((width, _)) = map_size_diamond(playfield_bounds, playfield_size_height) else {
        return false;
    };
    *native_allocated_cell_cursor_slot =
        Some(crate::map::resolved_terrain::NativeAllocatedCellCursor::reset(width));
    true
}

/// No simulation borrow spans a cell receiver. Native next578290 reads
/// the shared cursor after callbacks, including an inner completed scan.
pub(super) fn next_allocated_map_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    context: &UninitContext<'_>,
) -> Option<(u16, u16)> {
    let (width, _) = map_size_diamond(playfield_bounds, playfield_size_height)?;
    let terrain = context.terrain().or(resolved_terrain)?;
    let identity = native_allocated_cell_cursor_slot
        .as_mut()?
        .next_in_terrain(terrain, width)?;
    let coord = terrain.native_cell_coord(identity);
    Some((coord.0 as u16, coord.1 as u16))
}

fn reveal_allocated_map_cell(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    cell: (u16, u16),
    forced: bool,
    represented_viewer: Option<InternedId>,
    mut context: UninitContext<'_>,
) {
    // Campaign/offline preserves the native per-cell PlayerPtr reread.
    // A network projection keeps the explicitly admitted House viewpoint;
    // another client's input identity cannot select this plane.
    let Some(player) = represented_viewer.or_else(|| session.current_house()) else {
        return;
    };
    let notify = {
        let cells = context
            .terrain()
            .or(terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        if forced {
            fog.reveal_forced_map_cell(player, cell, cells.as_ref())
        } else {
            fog.reveal_cell(player, cell, cells.as_ref())
        }
    };
    if let Some(notify) = notify {
        notify_cell_change(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            notify.cell,
            player,
            notify.fresh,
            context.reborrow(),
        );
        if notify.clean_fog {
            clean_fog(
                occupancy,
                &*entities,
                session,
                &mut *fog,
                terrain,
                player,
                notify.cell,
                context,
            );
        }
    }
}

impl Simulation {
    /// `MapClass::Reveal @ 0x00577D90` for `owner`: it sets the house's
    /// map-clear byte (`+0x241`, `0x00577DB0`), then explores every allocated
    /// cell ([`transition_house_map`]). A Spy Satellite coming online
    /// and the Reveal crate call it.
    pub(crate) fn reveal_map_for_owner(
        &mut self,
        owner: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) {
        reveal_map_for_owner(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            rules,
        )
    }
}

/// `MapClass::Reveal @ 0x00577D90` for `owner`: it sets the house's
/// map-clear byte (`+0x241`, `0x00577DB0`), then explores every allocated
/// cell ([`transition_house_map`]). A Spy Satellite coming online
/// and the Reveal crate call it.
pub(crate) fn reveal_map_for_owner(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    transition_house_map(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        native_allocated_cell_cursor_slot,
        dirty_cells,
        power_states,
        triggers,
        owner,
        vision::MapTransition::Reveal,
        rules,
    );
}

impl Simulation {
    /// `MapClass::Reset_Shroud @ 0x00577AB0` for `owner`: it clears the
    /// house's map-clear byte (`+0x241`, `0x00577ACA`), then shrouds every
    /// allocated cell again ([`transition_house_map`]). The last Spy
    /// Satellite going offline, the Darkness crate and a spy in a radar
    /// building call it.
    pub(crate) fn reset_shroud_for_owner(
        &mut self,
        owner: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) {
        reset_shroud_for_owner(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            rules,
        )
    }
}

/// `MapClass::Reset_Shroud @ 0x00577AB0` for `owner`: it clears the
/// house's map-clear byte (`+0x241`, `0x00577ACA`), then shrouds every
/// allocated cell again ([`transition_house_map`]). The last Spy
/// Satellite going offline, the Darkness crate and a spy in a radar
/// building call it.
pub(crate) fn reset_shroud_for_owner(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    transition_house_map(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        native_allocated_cell_cursor_slot,
        dirty_cells,
        power_states,
        triggers,
        owner,
        vision::MapTransition::ResetShroud,
        rules,
    );
}

impl Simulation {
    /// Whole-map fixture setup for a loaded world. Unlike FogState's
    /// footprint-only adapters, this keeps live Techno release/admission and
    /// the House map-clear state with their production owners.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_explored_for_test(
        &mut self,
        owner: crate::sim::intern::InternedId,
        explored: bool,
        rules: &RuleSet,
    ) {
        set_map_explored_for_test(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            explored,
            rules,
        )
    }
}

/// Whole-map fixture setup for a loaded world. Unlike FogState's
/// footprint-only adapters, this keeps live Techno release/admission and
/// the House map-clear state with their production owners.
#[cfg(any(test, feature = "test-support"))]
pub fn set_map_explored_for_test(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    explored: bool,
    rules: &RuleSet,
) {
    if explored {
        reveal_map_for_owner(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            owner,
            rules,
        );
    } else {
        reset_shroud_for_owner(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            owner,
            rules,
        );
    }
}

impl Simulation {
    /// Execute51 -> Map577C90. Its nonnull House loses241 even when it is
    /// not PlayerPtr; only null/current Player changes the local map. The
    /// allocated-cell receiver leaves487690 counters rather than overwriting
    /// them as577AB0 does. Steam gamemd,577C90..577D89.
    pub(crate) fn trigger_reshroud_map(
        &mut self,
        incoming: Option<crate::sim::intern::InternedId>,
        rules: &RuleSet,
    ) {
        trigger_reshroud_map(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            incoming,
            rules,
        )
    }
}

/// Execute51 -> Map577C90. Its nonnull House loses241 even when it is
/// not PlayerPtr; only null/current Player changes the local map. The
/// allocated-cell receiver leaves487690 counters rather than overwriting
/// them as577AB0 does. Steam gamemd,577C90..577D89.
pub(crate) fn trigger_reshroud_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    incoming: Option<crate::sim::intern::InternedId>,
    rules: &RuleSet,
) {
    if let Some(owner) = incoming.and_then(|owner| houses.get_mut(&owner)) {
        owner.mark_map_shrouded();
    }
    for player in represented_player_maps(session, &*houses) {
        if incoming.is_none_or(|owner| owner == player) {
            transition_house_map(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                session,
                fog,
                alliances,
                houses,
                reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                native_allocated_cell_cursor_slot,
                dirty_cells,
                power_states,
                triggers,
                player,
                vision::MapTransition::Reshroud,
                rules,
            );
        }
    }
}

impl Simulation {
    /// `MapClass::Reset_Shroud @ 0x00577BB0` with no House, as team script
    /// action 35 calls it (`0x006E9B6B`). With no House it writes no
    /// House+241 and logs (`0x00577BE9`), then on the current player's map
    /// clears every allocated cell's mapped bits without touching its shroud
    /// or gap counters ([`vision::FogState::store_cleared_map`]); unlike
    /// `0x00577AB0` it releases no sight or gap first.
    /// `RefreshTechnoShroud @ 0x004ADFF0(0, 0)` then re-sees around the
    /// player's discovered objects, as after [`grow_shroud`], and only
    /// then is PlayerPtr's House+240 cleared (`0x00577C6F`). As for a NULL
    /// [`Self::reveal_entire_map`], a network game does this on every
    /// represented player's map, in House order. The radar refresh
    /// (`0x00657CE0`) and redraw (`vt+0x38`) are presentation. No RNG draw,
    /// timer write or detach.
    pub fn reset_shroud_keeping_counters(&mut self, context: UninitContext<'_>) {
        reset_shroud_keeping_counters(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.display,
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &mut self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            context,
        )
    }
}

/// `MapClass::Reset_Shroud @ 0x00577BB0` with no House, as team script
/// action 35 calls it (`0x006E9B6B`). With no House it writes no
/// House+241 and logs (`0x00577BE9`), then on the current player's map
/// clears every allocated cell's mapped bits without touching its shroud
/// or gap counters ([`vision::FogState::store_cleared_map`]); unlike
/// `0x00577AB0` it releases no sight or gap first.
/// `RefreshTechnoShroud @ 0x004ADFF0(0, 0)` then re-sees around the
/// player's discovered objects, as after [`grow_shroud`], and only
/// then is PlayerPtr's House+240 cleared (`0x00577C6F`). As for a NULL
/// [`Self::reveal_entire_map`], a network game does this on every
/// represented player's map, in House order. The radar refresh
/// (`0x00657CE0`) and redraw (`vt+0x38`) are presentation. No RNG draw,
/// timer write or detach.
pub(crate) fn reset_shroud_keeping_counters(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) {
    let viewers = represented_player_maps(session, &*houses);
    let mut cells = Vec::new();
    let mut walk = allocated_map_cells(
        playfield_bounds,
        playfield_size_height,
        &*fog,
        resolved_terrain.as_ref(),
        native_allocated_cell_cursor_slot,
        &context,
    );
    while let Some(cell) = next_allocated_map_cell_of(
        playfield_bounds,
        playfield_size_height,
        resolved_terrain.as_ref(),
        native_allocated_cell_cursor_slot,
        &mut walk,
        &context,
    ) {
        cells.push(cell);
    }
    for &viewer in &viewers {
        fog.store_cleared_map(viewer, cells.clone());
    }
    if session.execution_topology().is_lockstep() {
        for &viewer in &viewers {
            refresh_techno_shroud(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                display,
                occupancy,
                &mut *entities,
                &mut *discovery_follow_ups,
                interner,
                session,
                &mut *fog,
                alliances,
                &mut *houses,
                &mut *reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                &mut *dirty_cells,
                &mut *power_states,
                triggers,
                false,
                false,
                Some(viewer),
                context.reborrow(),
            );
        }
    } else {
        refresh_techno_shroud(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            display,
            occupancy,
            &mut *entities,
            &mut *discovery_follow_ups,
            interner,
            session,
            &mut *fog,
            alliances,
            &mut *houses,
            &mut *reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            false,
            false,
            None,
            context,
        );
    }
    for viewer in viewers {
        fog.invalidate_whole_map_reveal_for_owner(viewer);
        fog.refresh_radar(viewer);
    }
}

/// LogicClass::AI55B20B..55B27B, before the pending-shroud/fog rungs.
/// gamemd.exe tests ShroudGrow and ordered nonzero ShroudRate, then the
/// Scenario timer; neither FogOfWar nor a mode/editor flag gates it.
pub(super) fn tick_shroud_growth(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    context: UninitContext<'_>,
) {
    let rules = &context.rules().general;
    let rate = f64::from_bits(rules.shroud_rate.bits());
    if !rules.shroud_grow
        || rate == 0.0
        || rate.is_nan()
        || !session.poll_shroud_growth(rules.shroud_growth_interval_frames())
    {
        return;
    }
    grow_shroud(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        display,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        &*session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
    );
}

/// DisplayClass::GrowShroud4ACAC0, shared by Logic55B27B and
/// Execute31 at6DE2B5, then4ADFF0(0,0). The cell passes
/// leave sight admissions/House240/241 alone. The Ground display vector
/// 8A0394 is re-read after each See callback, whose discovery can raise
/// Tags. AbstractFlags14/1 admits every GameEntity, with no Alive90 gate.
pub(crate) fn grow_shroud(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) {
    let viewers = represented_player_maps(session, &*houses);
    if let Some(size) = map_size_diamond(playfield_bounds, playfield_size_height) {
        let cells = context
            .terrain()
            .or(resolved_terrain.as_ref())
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        for &viewer in &viewers {
            fog.grow_shroud(viewer, size, cells.as_ref());
        }
    }
    if session.execution_topology().is_lockstep() {
        for viewer in viewers {
            refresh_techno_shroud(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                display,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                alliances,
                houses,
                reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                false,
                false,
                Some(viewer),
                context.reborrow(),
            );
        }
    } else {
        refresh_techno_shroud(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            display,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            false,
            false,
            None,
            context,
        );
    }
}

/// Shared DisplayClass::RefreshTechnoShroud4ADFF0 Ground-vector visitor.
fn refresh_techno_shroud(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    skip_buildings: bool,
    reveal_fog: bool,
    only_viewer: Option<crate::sim::intern::InternedId>,
    mut context: UninitContext<'_>,
) {
    let rules = context.rules();
    let mut ordinal = 0;
    while let Some(id) = display
        .members(super::display_layers::DisplayLayer::GROUND)
        .get(ordinal)
        .copied()
    {
        let arguments = entities.get(id).and_then(|entity| {
            let building = entity.category() == EntityCategory::Structure;
            if skip_buildings && building {
                return None;
            }
            // House50B6F0 compares against the explicit viewer when
            // supplied; a campaign still asks the two House flags.
            let human = only_viewer.map_or_else(
                || house_is_human_player(session, &*houses, entity.owner()),
                |viewer| {
                    super::ControlProjection::for_native_view(session, &*houses)
                        .native_player_on(entity.owner(), Some(viewer))
                },
            );
            if human {
                // RESIDUAL (dormant in stock play, which leaves FogOfWar off): `0x004ADFF0`
                // admits a human object by its discovered byte (Techno+0x41B); outside
                // network games the fog regrowth pass asks whether its sight is latched.
                let discovered = only_viewer.map_or_else(
                    || entity.seldom.discovery.discovered_by_current_house(),
                    |viewer| {
                        if session.execution_topology().is_lockstep() {
                            techno_discovered_by_viewer(&*entities, session, &*houses, id, viewer)
                        } else {
                            fog.sight_is_latched(id, viewer)
                        }
                    },
                );
                discovered.then_some((false, reveal_fog))
            } else if building
                && rules.general.ally_reveal
                && only_viewer
                    .or(session.current_house())
                    .is_some_and(|viewer| alliances.is_allied(interner, entity.owner(), viewer))
            {
                Some((reveal_fog, false))
            } else {
                None
            }
        });
        if let Some((incremental, skip_reveal)) = arguments {
            reveal_uncached_object_sight(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                alliances,
                houses,
                reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                id,
                incremental,
                skip_reveal,
                only_viewer,
                context.reborrow(),
            );
        }
        ordinal += 1;
    }
    //6DA7D0/virtual38(1) mark presentation dirty. Fog's existing
    //ground-change tracking and view publication consume those writes.
}

/// Logic55B2B2..55B326: after pending shroud, before lighting/ore/AI.
/// The timer reload precedes callbacks; no RNG draw or object detach.
pub(super) fn tick_fog_regrowth(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    anims: &AnimStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &mut ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) {
    let rate = f64::from_bits(context.rules().general.fog_rate.bits());
    if !session.game_options().fog_of_war
        || rate == 0.0
        || rate.is_nan()
        || !session.poll_fog_regrowth(context.rules().general.fog_regrowth_interval_frames())
    {
        return;
    }
    // Native holds one local viewer. VERA retains each human's plane
    // in stable House order, so selecting a different local player cannot
    // alter shared fog hashes, snapshot IDs or the timer's effects.
    for &viewer in fog_viewers(&*session, &*houses, &*reveal_viewers).iter() {
        let _seat = seat_map_walk(
            &*session,
            &*houses,
            context.terrain().or(resolved_terrain.as_ref()),
            viewer,
        );
        let mut walk = allocated_map_cells(
            playfield_bounds,
            playfield_size_height,
            &*fog,
            resolved_terrain.as_ref(),
            native_allocated_cell_cursor_slot,
            &context,
        );
        while let Some(cell) = next_allocated_map_cell_of(
            playfield_bounds,
            playfield_size_height,
            resolved_terrain.as_ref(),
            native_allocated_cell_cursor_slot,
            &mut walk,
            &context,
        ) {
            let cells = context
                .terrain()
                .or(resolved_terrain.as_ref())
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.mark_pending_fog(viewer, cell, cells.as_ref());
        }
        refresh_techno_shroud(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            display,
            occupancy,
            &mut *entities,
            &mut *discovery_follow_ups,
            interner,
            &*session,
            &mut *fog,
            alliances,
            &mut *houses,
            &mut *reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            false,
            true,
            Some(viewer),
            context.reborrow(),
        );
        let mut walk = allocated_map_cells(
            playfield_bounds,
            playfield_size_height,
            &*fog,
            resolved_terrain.as_ref(),
            native_allocated_cell_cursor_slot,
            &context,
        );
        while let Some(cell) = next_allocated_map_cell_of(
            playfield_bounds,
            playfield_size_height,
            resolved_terrain.as_ref(),
            native_allocated_cell_cursor_slot,
            &mut walk,
            &context,
        ) {
            let pending = {
                let cells = context
                    .terrain()
                    .or(resolved_terrain.as_ref())
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                fog.take_pending_fog(viewer, cell, cells.as_ref())
            };
            if pending {
                regrow_fog_at_cell(
                    playfield_bounds,
                    playfield_size_height,
                    occupancy,
                    &mut *entities,
                    anims,
                    interner,
                    type_tech_levels,
                    terrain_objects,
                    &*session,
                    &mut *fog,
                    &mut *lifecycle_outputs,
                    resolved_terrain.as_ref(),
                    viewer,
                    cell,
                    context.reborrow(),
                );
            }
        }
    }
}

/// The logical clients: the represented human maps in a network game, else
/// the current House and every human one, in House order; then each Wasm
/// module seat (RFC 0001 6i, [`Houses::module_seats`]) not already among
/// them, in House order. The object pass asks them for every sight event, so it
/// remembers them ([`vision::RevealViewers::begin`]); debug builds check
/// each answer against a fresh read.
///
/// VERA-only: a module seat is a computer House a module plays as a
/// player would, so its map takes every write a player's map takes, under
/// the same House gates. Its cell changes notify nothing: discovery and
/// its Tags stay with the human maps ([`reveal_notifies_viewer`],
/// [`represented_player_maps`]). Without a module claim the list is the
/// native one.
pub(crate) fn fog_viewers(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
) -> std::sync::Arc<[crate::sim::intern::InternedId]> {
    let Some(clients) = reveal_viewers.pass_clients() else {
        return read_fog_viewers(session, houses).into();
    };
    debug_assert!(
        !crate::sim::touch_log::live_read_check_enabled()
            || *clients == *read_fog_viewers(session, houses),
        "the client maps changed during the object pass"
    );
    clients
}

pub(crate) fn read_fog_viewers(
    session: &ScenarioSession,
    houses: &Houses,
) -> Vec<crate::sim::intern::InternedId> {
    let mut viewers = if session.execution_topology().is_lockstep() {
        represented_player_maps(session, houses)
    } else {
        let current = session.current_house();
        let mut viewers: Vec<_> = houses
            .order()
            .iter()
            .copied()
            .filter(|house| Some(*house) == current || owner_is_human(session, houses, *house))
            .collect();
        if let Some(current) = current
            && !viewers.contains(&current)
        {
            viewers.push(current);
        }
        viewers
    };
    add_module_seats(&mut viewers, houses);
    viewers
}

/// Whether `viewer`'s map is a Wasm module seat's (VERA-only,
/// [`fog_viewers`]), none of whose cell changes notify. A represented
/// player's map ([`each_represented_player_map`]) is the player's, whoever
/// controls the House. Online the represented maps are the human Houses,
/// the same on every peer, so every peer gives the same answer; the local
/// House decides it only offline.
pub(crate) fn computer_seat_map(
    session: &ScenarioSession,
    houses: &Houses,
    viewer: InternedId,
) -> bool {
    houses.is_module_seat(viewer)
        && !each_represented_player_map(session, houses).any(|map| map == viewer)
}

/// VERA-only: held across one walk of `viewer`'s map when it is a Wasm
/// module seat's ([`computer_seat_map`]). Its lookups off the map then stamp
/// a copy of the shared Dummy cell's coordinate private to the walk
/// ([`crate::map::resolved_terrain::SharedCellDummy::detach`]), so the
/// Dummy that a projectile, a team script or a bridge anchor may hold, whose
/// coordinate feeds range, orders and impact, ends where it would without
/// the seat: a seat's map never changes the match (RFC 0001 6i). A
/// player's map stamps the Dummy as native does. `terrain` is the grid the
/// walk queries (`context.terrain()` before the world's).
#[must_use = "the walk is private only while the run is held"]
pub(crate) fn seat_map_walk(
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    viewer: InternedId,
) -> Option<crate::map::resolved_terrain::DetachedRun> {
    if !computer_seat_map(session, houses, viewer) {
        return None;
    }
    terrain.map(ResolvedTerrainGrid::detach_cell_dummy)
}

/// Append each module seat ([`Houses::module_seats`]) `viewers` does not
/// hold yet, in House order.
pub(crate) fn add_module_seats(viewers: &mut Vec<InternedId>, houses: &Houses) {
    for &seat in houses.module_seats() {
        if !viewers.contains(&seat) {
            viewers.push(seat);
        }
    }
}

/// The logical clients ([`Self::fog_viewers`]) on which
/// `HouseClass::IsHumanPlayer @ 0x0050B6F0` passes for `house`, each
/// asking with its own PlayerPtr. A
/// nonzero mode's clients are its human houses, and its PlayerPtr test
/// (`0x0050B716`) passes only on `house`'s own. Mode zero reads `house`'s
/// human and PlayerControl flags (`+0x1EC`, `+0x1ED`), so a campaign
/// PlayerControl house passes on the player's client too.
///
/// The answer owns no copy of the client list (inside the object pass the
/// list is the pass's own), so a caller may reveal through `&mut self`
/// while it walks it: a shot's RevealOnFire asks it per shot at a human
/// player's object.
pub(crate) fn human_player_client_set(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    house: InternedId,
) -> HumanPlayerClients {
    let control = super::ControlProjection::for_native_view(session, houses);
    if control.uses_player_pointer() {
        // VERA-only: a module seat is the player of its own map.
        if owner_is_human(session, houses, house) || houses.is_module_seat(house) {
            HumanPlayerClients::Own(house)
        } else {
            HumanPlayerClients::None
        }
    } else if control.native_player_on(house, None) {
        let clients = fog_viewers(session, houses, reveal_viewers);
        if houses.module_seats().is_empty() {
            HumanPlayerClients::All(clients)
        } else {
            // The seats' maps are not this player's clients.
            HumanPlayerClients::All(
                clients
                    .iter()
                    .copied()
                    .filter(|&client| !houses.is_module_seat(client))
                    .collect(),
            )
        }
    } else if houses.is_module_seat(house) {
        HumanPlayerClients::Own(house)
    } else {
        HumanPlayerClients::None
    }
}

/// An owned list: it is built, not stored (offline, the current house
/// moved first), and its callers reveal through `&mut self` while they
/// walk it. [`Self::any_notified_fog_client`] asks it without building it.
fn fog_clients_current_first(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
) -> Vec<crate::sim::intern::InternedId> {
    if session.execution_topology().is_lockstep() {
        let mut clients = represented_player_maps(session, houses);
        add_module_seats(&mut clients, houses);
        return clients;
    }
    let mut clients = fog_viewers(session, houses, reveal_viewers).to_vec();
    if let Some(current) = session.current_house() {
        clients.retain(|&viewer| viewer != current);
        clients.insert(0, current);
    }
    clients
}

/// Whether `admits` holds for one of [`Self::fog_clients_current_first`]
/// whose map hears cell notifications: a Wasm module seat's map
/// ([`computer_seat_map`]) hears none, so it is left out.
fn any_notified_fog_client(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    mut admits: impl FnMut(&InternedId) -> bool,
) -> bool {
    if session.execution_topology().is_lockstep() {
        return each_represented_player_map(session, houses).any(|house| admits(&house));
    }
    session.current_house().iter().any(&mut admits)
        || fog_viewers(session, houses, reveal_viewers)
            .iter()
            .filter(|&&viewer| !computer_seat_map(session, houses, viewer))
            .any(admits)
}

/// RegrowFogAtCell4ACC50, with an explicit DFS stack preserving its
/// neighbor and postorder FogCell calls without depending on host stack size.
/// Residual: native480243 rendering also stores Cell121. After a
/// Reshroud577D30 clear, a viewed cell can therefore suppress stale-edge
/// recursion which an offscreen cell retains. VERA keeps this cache in
/// simulation so camera/render frequency cannot alter deterministic state;
/// a stock campaign-visible consequence has not been established.
fn regrow_fog_at_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    viewer: crate::sim::intern::InternedId,
    cell: (u16, u16),
    mut context: UninitContext<'_>,
) {
    let in_bounds = |cell: (u16, u16)| {
        map_size_diamond(playfield_bounds, playfield_size_height).map_or(
            cell.0 < fog.width() && cell.1 < fog.height(),
            |(w, h)| {
                crate::map::playfield::size_diamond_contains(w, h, (cell.0 as i16, cell.1 as i16))
            },
        )
    };
    if !in_bounds(cell) {
        return;
    }
    let terrain = context.terrain();
    let begin = |fog: &mut FogState, resolved_terrain: Option<&ResolvedTerrainGrid>, cell| {
        let cells = terrain
            .or(resolved_terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        fog.begin_fog_regrowth_cell(viewer, cell, cells.as_ref())
    };
    let mut stack = vec![(cell, 0usize, begin(fog, resolved_terrain, cell))];
    while let Some((current, ordinal, _)) = stack.last_mut() {
        if *ordinal == 8 {
            let (current, _, was_known) = stack.pop().unwrap();
            if was_known {
                fog_cell(
                    playfield_bounds,
                    playfield_size_height,
                    occupancy,
                    entities,
                    anims,
                    interner,
                    type_tech_levels,
                    terrain_objects,
                    session,
                    fog,
                    lifecycle_outputs,
                    resolved_terrain,
                    viewer,
                    current,
                    context.reborrow(),
                );
            }
            continue;
        }
        let (dx, dy) = crate::map::resolved_terrain::ROW_NEIGHBORS[*ordinal];
        *ordinal += 1;
        let next = (
            (current.0 as i16).wrapping_add(dx) as u16,
            (current.1 as i16).wrapping_add(dy) as u16,
        );
        let recurse = {
            let cells = context
                .terrain()
                .or(resolved_terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.refresh_regrown_fog_neighbor(viewer, next, cells.as_ref())
        };
        let in_bounds = map_size_diamond(playfield_bounds, playfield_size_height).map_or(
            next.0 < fog.width() && next.1 < fog.height(),
            |(w, h)| {
                crate::map::playfield::size_diamond_contains(w, h, (next.0 as i16, next.1 as i16))
            },
        );
        if recurse && in_bounds {
            stack.push((next, 0, begin(fog, resolved_terrain, next)));
        }
    }
}

impl Simulation {
    /// Full_Init687C63 ->5866C0 freezes never-mapped cells after map setup.
    pub fn initialize_fog_of_war(&mut self, context: UninitContext<'_>) {
        initialize_fog_of_war(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            &self.reveal_viewers,
            self.map.resolved_terrain.as_ref(),
            &mut self.map.native_allocated_cell_cursor,
            context,
        )
    }
}

/// Full_Init687C63 ->5866C0 freezes never-mapped cells after map setup.
pub(crate) fn initialize_fog_of_war(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    mut context: UninitContext<'_>,
) {
    if !session.game_options().fog_of_war {
        return;
    }
    for &viewer in fog_viewers(session, houses, reveal_viewers).iter() {
        let _seat = seat_map_walk(session, houses, context.terrain().or(terrain), viewer);
        let mut walk = allocated_map_cells(
            playfield_bounds,
            playfield_size_height,
            &*fog,
            terrain,
            native_allocated_cell_cursor_slot,
            &context,
        );
        while let Some(cell) = next_allocated_map_cell_of(
            playfield_bounds,
            playfield_size_height,
            terrain,
            native_allocated_cell_cursor_slot,
            &mut walk,
            &context,
        ) {
            let initialized = {
                let cells = context
                    .terrain()
                    .or(terrain)
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                fog.fog_cell_initialized(viewer, cell, cells.as_ref())
            };
            if !initialized {
                fog_cell(
                    playfield_bounds,
                    playfield_size_height,
                    occupancy,
                    &mut *entities,
                    anims,
                    interner,
                    type_tech_levels,
                    terrain_objects,
                    session,
                    &mut *fog,
                    &mut *lifecycle_outputs,
                    terrain,
                    viewer,
                    cell,
                    context.reborrow(),
                );
            }
        }
    }
}

/// RevealFogCell4A9DD0 updates only the fog channel, then notifies and
/// cleans remembered objects. Ground knowledge and counters are retained.
fn reveal_fog_map_cell(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewer: crate::sim::intern::InternedId,
    cell: (u16, u16),
    notify_viewer: bool,
    mut context: UninitContext<'_>,
) {
    let notify = {
        let cells = context
            .terrain()
            .or(terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        fog.begin_fog_reveal(viewer, cell, cells.as_ref())
    };
    for (dx, dy) in crate::map::resolved_terrain::ROW_NEIGHBORS {
        let next = (
            (cell.0 as i16).wrapping_add(dx) as u16,
            (cell.1 as i16).wrapping_add(dy) as u16,
        );
        let recurse = {
            let cells = context
                .terrain()
                .or(terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.propagate_map_cell_edge(viewer, next, true, cells.as_ref())
        };
        if recurse {
            reveal_fog_map_cell(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                viewer,
                next,
                notify_viewer,
                context.reborrow(),
            );
        }
    }
    if let Some(notify) = notify {
        if notify_viewer {
            notify_cell_change(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                notify.cell,
                viewer,
                notify.fresh,
                context.reborrow(),
            );
        }
        if notify.clean_fog {
            clean_fog(
                occupancy,
                &*entities,
                session,
                &mut *fog,
                terrain,
                viewer,
                notify.cell,
                context,
            );
        }
    }
}

/// The bulk store that `Reveal` and `Reset_Shroud` share. It is bracketed
/// by `0x004ADEE0` (each callback object releases its sight and gap on
/// `owner`'s map) and `0x004ADCD0` (each re-admits them, in registration
/// order, its gap as it is now). Gap removal reads the house's Spy
/// Satellite byte (`+0x577A`), which its caller changes only afterwards.
/// The map-clear byte (`+0x241`) is written whatever the map does. A
/// reveal is skipped once the map is revealed (`+0x240`); a reset never
/// is. Natively only `PlayerPtr`'s shroud changes: after the `+0x241`
/// store, `0x00577DB6..0x00577DC0` and `0x00577AD0..0x00577ADA` leave
/// for any other house. VERA keeps one plane per represented client, so a
/// computer house's transition stops there.
fn transition_house_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    transition: vision::MapTransition,
    rules: &RuleSet,
) {
    let reset = transition != vision::MapTransition::Reveal;
    //577AB0/577D90 store241 before both bracket callbacks. Reshroud
    //577C90 does so only for its nonnull incoming House, already handled
    //by trigger_reshroud_map; the null path must retain Player241.
    if transition != vision::MapTransition::Reshroud
        && let Some(house) = houses.get_mut(&owner)
    {
        if reset {
            house.mark_map_shrouded();
        } else {
            house.mark_map_clear();
        }
    }
    if !fog_viewers(session, &*houses, reveal_viewers).contains(&owner)
        || !fog.begin_map_transition(owner, transition)
    {
        return;
    }
    let mut context = UninitContext::new(rules);
    // MapClass::Reveal577D90, Reset_Shroud577AB0 and Reshroud577C90
    // call the SAME live4ADEE0/4ADCD0 visitors as diplomacy. Source:
    // original gamemd instructions. Each visitor snapshots its count,
    // then reloads the next Techno slot after synchronous callbacks.
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context.reborrow(),
        true,
        Some(&[owner]),
        false,
    );
    // Native initializes578350's allocated cursor AFTER pre-release.
    // These scalar cell stores dispatch no occupied-object callbacks.
    let cells = if reset_allocated_map_cell_cursor(
        playfield_bounds,
        playfield_size_height,
        &mut *native_allocated_cell_cursor_slot,
    ) {
        let mut cells = Vec::new();
        while let Some(cell) = next_allocated_map_cell(
            playfield_bounds,
            playfield_size_height,
            resolved_terrain.as_ref(),
            &mut *native_allocated_cell_cursor_slot,
            &context,
        ) {
            cells.push(cell);
        }
        cells
    } else {
        resolved_terrain.as_ref().map_or_else(
            || fog.rectangular_cells(),
            |terrain| terrain.iter().map(|cell| (cell.rx, cell.ry)).collect(),
        )
    };
    fog.store_map_transition(owner, cells, transition);
    // VERA, Fix Original Gameplay Bugs in a FogOfWar game
    // (docs/en/original-bug-fixes.md): the bulk stores neither thaw nor
    // stamp, so the original leaves every building a reveal exposes frozen
    // and lets none freeze again after a reset.
    let fixes_fog = session.game_options().fog_of_war && rules.fixes_original_bugs();
    if fixes_fog && reset {
        // Before the sight walk below, whose reveals clean the cells in view.
        fog.stamp_unmapped_objects_fogged(owner);
    }
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
        false,
        Some(&[owner]),
        false,
    );
    if fixes_fog && transition == vision::MapTransition::Reveal {
        // Reveal577D90 leaves the whole map visible for `owner`, so every
        // picture its fog froze has to go, and so does every Cell140 object
        // stamp: `CleanFog` never runs here because the bulk store above
        // dispatches no occupied-object callbacks. Left in place, the freeze
        // keeps `IsFogged` refusing ProcessClickCoords (a neutral oil derrick
        // cannot be captured) and keeps the frozen picture in place of the
        // live one, which drops its animation slots.
        fog.thaw_all_fogged_objects(owner);
    }
    if reset {
        //577B8B/577D72 clear240 AFTER post-admission and nested Tags.
        fog.invalidate_whole_map_reveal_for_owner(owner);
    }
    // Map577AB0, 577C90 and 577D90 all finish a completed walk with RefreshRadar.
    fog.refresh_radar(owner);
}

impl Simulation {
    /// Explicit footprint/cell fixture adapter with no live Techno registry.
    /// Production map transitions use walk_map_sight's native receiver gates.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn transition_whole_map_with_gap_reentry(
        &mut self,
        owner: crate::sim::intern::InternedId,
        cells: Vec<(u16, u16)>,
        transition: vision::MapTransition,
        _old_spy_sat_active: bool,
        sources: &std::collections::BTreeMap<u64, Option<vision::SightAdmission>>,
        gap_reentry: Option<&[vision::GapGeneratorSource]>,
        alternates: &std::collections::BTreeMap<u64, vision::SightAdmission>,
        config: &vision::VisionConfig,
        context: UninitContext<'_>,
    ) {
        transition_whole_map_with_gap_reentry(
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.map.path_grid,
            self.map.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            cells,
            transition,
            _old_spy_sat_active,
            sources,
            gap_reentry,
            alternates,
            config,
            context,
        )
    }
}

/// Explicit footprint/cell fixture adapter with no live Techno registry.
/// Production map transitions use walk_map_sight's native receiver gates.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn transition_whole_map_with_gap_reentry(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    cells: Vec<(u16, u16)>,
    transition: vision::MapTransition,
    _old_spy_sat_active: bool,
    sources: &std::collections::BTreeMap<u64, Option<vision::SightAdmission>>,
    gap_reentry: Option<&[vision::GapGeneratorSource]>,
    alternates: &std::collections::BTreeMap<u64, vision::SightAdmission>,
    config: &vision::VisionConfig,
    mut context: UninitContext<'_>,
) {
    assert!(entities.is_empty(), "footprint-only map fixture");
    let Some(plan) =
        fog.prepare_map_transition(owner, transition, sources, gap_reentry, alternates)
    else {
        return;
    };
    for &id in &plan.ids {
        if plan.held.contains(&id) {
            release_object_sight_event(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                alliances,
                houses,
                path_grid_slot,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                id,
                &[owner],
                config,
                context.reborrow(),
                session.current_house(),
            );
        }
        for &gap in plan.gaps.get(&id).into_iter().flatten() {
            fog.remove_map_transition_gap(owner, gap, _old_spy_sat_active);
        }
    }
    fog.store_map_transition(owner, cells, transition);
    for id in plan.ids {
        if plan.held.contains(&id)
            && let Some(Some(source)) = sources.get(&id)
        {
            fog.retain_sight_admission(id, owner, source.clone(), false);
            let heights = sight_height_grid(&*fog, path_grid_slot, terrain, config);
            walk_source_sight(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                owner,
                source,
                false,
                config,
                Some(&heights),
                context.reborrow(),
                session.current_house(),
            );
        }
        if let Some(source) = alternates.get(&id) {
            if !fog.holds_alternate_sight(id, owner) {
                fog.retain_sight_admission(id, owner, source.clone(), true);
            }
            let heights = sight_height_grid(&*fog, path_grid_slot, terrain, config);
            walk_source_sight(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                owner,
                source,
                false,
                config,
                Some(&heights),
                context.reborrow(),
                session.current_house(),
            );
        }
        for &gap in plan.reentry.get(&id).into_iter().flatten() {
            fog.reenter_map_transition_gap(owner, gap);
        }
    }
    if transition != vision::MapTransition::Reveal {
        fog.invalidate_whole_map_reveal_for_owner(owner);
    }
}

impl Simulation {
    /// Whether the ally brackets visit `entity` at all
    /// (`MapClass::ParanoidRevealAll @ 0x004ADEE0`,
    /// `MapClass::ParanoidUnrevealAll @ 0x004ADCD0`): both walk the Techno
    /// array and skip only a null slot and an object in limbo (`+0x81`,
    /// `0x004ADF08`, `0x004ADCFB`), with no IsAlive test. VERA's dying mark
    /// sits only on objects whose UnInit native has already run (its Limbo,
    /// or the SHP death sequence that stands for it, [`vision::holds_sight`]),
    /// so they are skipped too.
    fn in_ally_bracket_walk(status: crate::sim::entity_store::HotStatus) -> bool {
        !status.in_limbo() && !status.is_dying()
    }
}

impl Simulation {
    #[cfg(test)]
    pub(super) fn refresh_high_flying_sight_before_process(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        refresh_high_flying_sight_before_process(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &mut self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            rules,
            effects,
        )
    }
}

pub(super) fn refresh_high_flying_sight_before_process(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let frame = session.binary_frame();
    let Some((slot, entity)) = entities.get_in_hot_slot(stable_id) else {
        return;
    };
    let status = entities.status_at(slot);
    if status.is_dying()
        || status.in_limbo()
        || !matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        )
        || !crate::sim::movement::motion_query::is_moving_now(
            entity,
            entities.body_facing_at(slot),
            crate::sim::movement::SpeedRules::new(rules, interner, &*houses),
            frame,
        )
    {
        return;
    }
    let high = crate::sim::movement::air_movement::is_high_flying(
        entity,
        status,
        resolved_terrain.as_ref(),
        Some((rules, interner)),
    );
    if !high {
        return;
    }
    //4DA6B4 loads SOURCE House before4F9A50; reverse-only alliance
    //does not admit this event or mutate this viewer's countdown.
    let clients = fog_viewers(session, &*houses, &*reveal_viewers);
    let viewers = reveal_viewers.allied(alliances.as_map(), entity.owner(), interner, &clients);
    let due: Vec<_> = viewers
        .iter()
        .copied()
        .filter(|&viewer| {
            entity
                .seldom
                .sight_refresh_timers
                .timer(viewer)
                .expired(frame as i32)
        })
        .collect();
    if due.is_empty() {
        return;
    }
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    //The two leaves reload their own receiver after synchronous discovery.
    let mut context = UninitContext::new(rules).with_effects(effects);
    release_object_sight_event(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        path_grid_slot,
        resolved_terrain.as_ref(),
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        &due,
        &config,
        context.reborrow(),
        session.current_house(),
    );
    let heights = sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
    update_object_sight_for_viewers(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        resolved_terrain.as_ref(),
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        0,
        &due,
        &config,
        Some(&heights),
        context.reborrow(),
    );
    for viewer in due {
        let Some((entity, status)) = entities.get_with_status(stable_id) else {
            break;
        };
        let terrain = context.terrain().or(resolved_terrain.as_ref());
        let _seat = seat_map_walk(session, &*houses, terrain, viewer);
        // Foot4DA710..4DA77B rereads height, current XYZ and cached260
        // after both sight callbacks, even if UpdateReveal refused sight.
        let height = crate::sim::movement::air_movement::current_fly_height(
            entity,
            status.on_bridge(),
            terrain,
        );
        let radius = fog
            .source_sight(stable_id, viewer)
            .map_or(0, |source| source.radius);
        let (outer, inner) = vision::moving_sight_border(radius, context.rules().ares());
        let changed_height = height != entity.seldom.sight_refresh_timers.last_height(viewer);
        let origin = (
            entity.position.rx(),
            entity.position.ry(),
            crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                status.on_bridge(),
                terrain,
            ),
        );
        crate::sim::world::Simulation::refresh_sight_border_range(
            &mut *fog,
            resolved_terrain,
            viewer,
            origin,
            outer,
            if changed_height { 0 } else { inner },
            context.reborrow(),
        );
        let Some((entity, status)) = entities.get_with_status(stable_id) else {
            break;
        };
        //4DA784..4DA7AA samples relative height again after the border's
        //canonical cell queries, stores264, then reloads the countdown.
        let height = crate::sim::movement::air_movement::current_fly_height(
            entity,
            status.on_bridge(),
            context.terrain().or(resolved_terrain.as_ref()),
        );
        let now = session.binary_frame();
        let clocks = &mut entities
            .get_mut(stable_id)
            .unwrap()
            .seldom
            .sight_refresh_timers;
        clocks.set_last_height(viewer, height);
        clocks.reload(viewer, now);
    }
}

/// Walk ranks still to visit, taken in ascending order.
struct RankSet {
    words: Vec<u64>,
    /// No word before this one holds a rank.
    first: usize,
}

impl RankSet {
    fn new(len: u32) -> Self {
        Self {
            words: vec![0; (len as usize).div_ceil(64)],
            first: 0,
        }
    }

    fn insert(&mut self, rank: u32) {
        let word = rank as usize / 64;
        self.words[word] |= 1 << (rank % 64);
        self.first = self.first.min(word);
    }

    /// Every rank below `len`.
    fn fill(&mut self, len: u32) {
        self.words.fill(u64::MAX);
        if let Some(last) = self.words.last_mut()
            && len % 64 != 0
        {
            *last = (1 << (len % 64)) - 1;
        }
        self.first = 0;
    }

    /// The ranks a pass visits for `listed`, from `from` on: each listed cell
    /// and, for a refresh, the cells whose frames read it, and every cell
    /// beside the Dummy when its ground changed.
    fn add_listed(
        &mut self,
        order: &AllocatedCellOrder,
        listed: &vision::ListedEdgeCells,
        refresh: bool,
        from: u32,
    ) {
        let mut add = |cell: (i32, i32)| {
            if let Some(rank) = order.rank(cell).filter(|&rank| rank >= from) {
                self.insert(rank);
            }
        };
        for &(x, y) in &listed.cells {
            let (x, y) = (i32::from(x), i32::from(y));
            add((x, y));
            if refresh {
                for (dx, dy) in ROW_NEIGHBORS {
                    add((x + i32::from(dx), y + i32::from(dy)));
                }
            }
        }
        if refresh && listed.beside_dummy {
            for &(rank, _) in order.missing_neighbors_through(u32::MAX) {
                if rank >= from {
                    self.insert(rank);
                }
            }
        }
    }

    fn pop(&mut self) -> Option<u32> {
        while let Some(word) = self.words.get_mut(self.first) {
            if *word == 0 {
                self.first += 1;
                continue;
            }
            let bit = word.trailing_zeros();
            *word &= *word - 1;
            return Some(self.first as u32 * 64 + bit);
        }
        None
    }

    fn drain(&mut self) -> impl Iterator<Item = u32> + '_ {
        std::iter::from_fn(|| self.pop())
    }
}
