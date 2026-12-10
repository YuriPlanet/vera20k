//! A reinforcement member's side of its arrival: the stores the placement
//! of a TeamType's reinforcements makes on the objects it constructed
//! (CreateMembers `0x0065DD30`, the Chrono placement `0x0065EC30..0x0065F29F`).
//! Which members arrive, where, and the team they fill stay with the team
//! scripts.
//!
//! ## Dependency rules
//! - Part of sim/: each store goes through the object's own owner.

use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::miner::CargoBale;
use crate::sim::movement::teleport_movement::ChronoWarp;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::intern::StringInterner;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;

/// A TeamType's `VeteranLevel=` on a constructed member: 2 is veteran,
/// 3 elite, 0 rookie; any other value leaves the member as constructed.
/// Panics for a member that was not constructed.
pub(crate) fn set_reinforcement_veteran_level(entities: &mut EntityStore, member: u64, level: i32) {
    let entity = entities.get_mut(member).expect("constructed member");
    match level {
        0 => entity.veterancy.set_rookie(),
        2 => entity.veterancy.set_veteran(),
        3 => entity.veterancy.set_elite(),
        _ => {}
    }
}

/// Marks a constructed carrier (the Droppod plane, an air transport with an
/// Unload script) so its mission is the only one it takes. Panics for a
/// carrier that was not constructed.
pub(crate) fn mark_reinforcement_carrier(entities: &mut EntityStore, carrier: u64) {
    entities
        .get_mut(carrier)
        .expect("constructed carrier")
        .seldom
        .mission_only
        .mark();
}

/// The round a Chrono reinforcement member gives up before its landing
/// search. Panics for a member that was not constructed as a Foot.
pub(crate) fn chrono_reinforcement_spend_ammo(entities: &mut EntityStore, member: u64) {
    entities
        .get_mut(member)
        .expect("constructed member")
        .ammo_mut()
        .expect("concrete Foot constructor retains Ammo")
        .add(-1);
}

/// The placed member's Teleport piggyback, before its Move_To
/// ([`Simulation::teleport_move_to`]). Panics for a member that is not
/// placed.
pub(crate) fn chrono_reinforcement_begin(
    entities: &mut EntityStore,
    binary_frame: u32,
    member: u64,
) {
    entities
        .get_mut(member)
        .expect("placed reinforcement member")
        .locomotor
        .as_mut()
        .expect("a placed Foot has its constructed locomotor")
        .begin_piggyback(LocomotorKind::Teleport, binary_frame);
}

/// Arms the member's warp in to `coord` after its Move_To, with
/// `[General] ChronoReinfDelay=`. Panics unless
/// [`chrono_reinforcement_begin`] ran for it.
pub(crate) fn chrono_reinforcement_arm(
    entities: &mut EntityStore,
    binary_frame: u32,
    member: u64,
    coord: DriveCoord,
    rules: &RuleSet,
) {
    let entity = entities
        .get_mut(member)
        .expect("placed reinforcement member");
    entity
        .locomotor
        .as_mut()
        .expect("a placed Foot has its constructed locomotor")
        .teleport_runtime_mut()
        .expect("begin_piggyback installed the Teleport locomotor")
        .arm_chrono(ChronoWarp::reinforcement(coord, binary_frame));
    entity
        .seldom
        .chrono_warp_delay
        .store(rules.general.chrono_reinf_delay);
}

/// `0x0065F29F`: publishes pending state 3 on the member's armed warp,
/// after its Mark(0) and before it commences. Panics unless
/// [`chrono_reinforcement_arm`] ran for it.
pub(crate) fn chrono_reinforcement_publish(entities: &mut EntityStore, member: u64) {
    entities
        .get_mut(member)
        .expect("placed reinforcement member")
        .locomotor
        .as_mut()
        .expect("a placed Foot has its constructed locomotor")
        .teleport_runtime_mut()
        .expect("begin_piggyback installed the Teleport locomotor")
        .chrono_mut()
        .expect("arm_chrono armed the reinforcement warp")
        .set_pending_state(3);
}

/// A placed Chrono reinforcement member's Teleport piggyback
/// ([`chrono_reinforcement_begin`]) and its Move_To to `coord`
/// (`0x0065EC30`, [`teleport_move_to`]). The calls the Move_To left wait for
/// the world caller; [`chrono_reinforcement_arm`] follows them.
///
/// [`teleport_move_to`]: crate::sim::movement::teleport_movement::teleport_move_to
pub(crate) fn chrono_reinforcement_move_to(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    session: &crate::sim::scenario_session::ScenarioSession,
    debug_tools: &crate::sim::world::DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &dyn crate::sim::teams::TeamRoster,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&crate::sim::pathfinding::zone_map::ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    ares_tunnels: &crate::sim::ares_tunnel::AresTunnels,
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    member: u64,
    coord: DriveCoord,
    rules: &RuleSet,
    is_harvester: bool,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    chrono_reinforcement_begin(&mut substrate.entities, session.binary_frame(), member);
    crate::sim::movement::teleport_movement::teleport_move_to(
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
        ares_tunnels,
        triggers,
        member,
        coord,
        rules,
        is_harvester,
        registry,
    )
}

/// `0x0065F281..0x0065F29F` for one warped member: Mark(0), pending state 3
/// on its armed warp ([`chrono_reinforcement_publish`]), then `Commence` at
/// `frame`.
pub(crate) fn chrono_reinforcement_commence(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    map: &mut WorldMap,
    member: u64,
    frame: u32,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    crate::sim::movement::foot_mark::foot_mark_remove(
        playfield_bounds,
        substrate,
        interner,
        lifecycle_test_events,
        &mut map.zone_grid,
        &mut map.path_grid,
        &map.structure_navigation_cells,
        &mut map.resolved_terrain,
        &mut map.overlay_grid,
        member,
        rules,
        registry,
    );
    chrono_reinforcement_publish(&mut substrate.entities, member);
    let _ = substrate.mission_commence_exact(member, frame);
}

/// The stores above for code that holds the whole world.
impl Simulation {
    /// StorageClass::AddAmount (`0x006C9690`) for a constructed member: the
    /// Full reinforcement fill (CreateMembers `0x0065DE7B`).
    pub fn fill_reinforcement_storage(&mut self, member: u64, bale: CargoBale, amount: u16) {
        self.substrate.add_storage_bales(member, bale, amount)
    }

    /// [`set_reinforcement_veteran_level`] over this world.
    pub fn set_reinforcement_veteran_level(&mut self, member: u64, level: i32) {
        set_reinforcement_veteran_level(&mut self.substrate.entities, member, level)
    }

    /// [`mark_reinforcement_carrier`] over this world.
    pub fn mark_reinforcement_carrier(&mut self, carrier: u64) {
        mark_reinforcement_carrier(&mut self.substrate.entities, carrier)
    }

    /// [`chrono_reinforcement_spend_ammo`] over this world.
    pub fn chrono_reinforcement_spend_ammo(&mut self, member: u64) {
        chrono_reinforcement_spend_ammo(&mut self.substrate.entities, member)
    }

    /// [`chrono_reinforcement_move_to`] over this world.
    pub fn chrono_reinforcement_move_to(
        &mut self,
        member: u64,
        coord: DriveCoord,
        rules: &RuleSet,
        is_harvester: bool,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Result<bool, String> {
        chrono_reinforcement_move_to(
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
            &self.ares_tunnels,
            &self.trigger_runtime,
            member,
            coord,
            rules,
            is_harvester,
            registry,
        )
    }

    /// [`chrono_reinforcement_arm`] over this world.
    pub fn chrono_reinforcement_arm(&mut self, member: u64, coord: DriveCoord, rules: &RuleSet) {
        chrono_reinforcement_arm(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            member,
            coord,
            rules,
        )
    }

    /// [`chrono_reinforcement_commence`] over this world.
    pub fn chrono_reinforcement_commence(
        &mut self,
        member: u64,
        frame: u32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        chrono_reinforcement_commence(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map,
            member,
            frame,
            rules,
            registry,
        )
    }
}
