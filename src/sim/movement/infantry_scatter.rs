//! `InfantryClass::Scatter @ 0x0051D0D0`: the gates every call shares, the
//! null-coordinate arm and the away-from-a-coordinate arm. The walk both arms
//! end in is the shared Foot one (`scatter_cell`); class entry and navigation
//! keep their owners.
use super::infantry_action::DO_UNDEPLOY;
use super::scatter::{ScatterFlags, mission_permits_scatter};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::infantry_jumpjet_destination::prepare_jumpjet_infantry_destination;
use crate::sim::movement::jumpjet_movement::jumpjet_foot_destination;
use crate::sim::movement::navcom::begin_foot_destination;
use crate::sim::movement::navcom::foot_null_destination;
use crate::sim::movement::navcom::ground_foot_move_to;
use crate::sim::movement::scatter::scatter_nearby_cell;
use crate::sim::movement::scatter_cell::foot_scatter_neighbor;
use crate::sim::movement::teleport_movement::teleport_move_to;
use crate::sim::movement::walk_path::infantry_stop_driver;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::cell_overlay;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::owner_is_human;

/// Whether the Infantry class setter (`0x0051AA40`) is represented for this
/// infantryman: the Foot tail (0x004D965D) dispatches to the active
/// locomotor supplied by the type or a temporary controller.
fn represented_infantry_destination(actor: &crate::sim::game_entity::GameEntity) -> bool {
    actor.category() == crate::map::entities::EntityCategory::Infantry
        && actor
            .locomotor
            .as_ref()
            .is_some_and(|loco| match loco.active_kind() {
                LocomotorKind::Walk
                | LocomotorKind::Drive
                | LocomotorKind::Ship
                | LocomotorKind::Hover
                | LocomotorKind::Mech
                | LocomotorKind::Teleport => true,
                LocomotorKind::Jumpjet => loco.jumpjet_runtime().is_some(),
                _ => false,
            })
}

/// The Doing values of the deploy family, as Scatter (`0x0051D0E3..0x0051D0F5`)
/// and the Infantry setter (`0x0051AA60..0x0051AA7E`) test them.
const DEPLOY_DOINGS: std::ops::RangeInclusive<i32> = 0x1B..=0x1E;

/// How the Infantry setter carries on after its Enter radio arm.
enum EnterRadioArm {
    /// The destination stands (`0x0051AD17`).
    Continue,
    /// The busy destination waits in QueueUpToEnter; Foot's setter takes NULL.
    Queued,
    /// The transport comes to him; the setter returns at once.
    Docking,
}

/// What `InfantryClass::Scatter` reads between its deploy arm and its
/// coordinate test (`0x0051D162..0x0051D220`).
#[derive(Clone, Copy, Debug)]
pub(super) struct InfantryScatterFacts {
    /// Retained Doing `+0x6C4`, read after the deploy arm.
    pub(super) doing: i32,
    /// The active locomotor's `Is_Moving` (`+0x10`).
    pub(super) moving: bool,
    /// The current mission's MissionControl `Scatter=`.
    pub(super) mission_scatter: bool,
    /// Type `Fraidycat=` (`+0xEBF`).
    pub(super) fraidycat: bool,
    /// Techno Target (`+0x2B4`).
    pub(super) has_target: bool,
    /// `[CombatDamage] PlayerScatter` (Rules `+0x17ED`).
    pub(super) player_scatter: bool,
    /// `HasWeaponAbility(SCATTER)` at the current rank.
    pub(super) scatter_ability: bool,
    /// The owner is controlled by a human (`0x0050B730`).
    pub(super) human: bool,
    /// Foot Team `+0x5D4` is set.
    pub(super) in_team: bool,
}

/// `0x0051D16E..0x0051D220`, after the deploy arm. A moving locomotor drops
/// `forced` (`0x0051D172`). An unforced call then needs the mission's
/// `Scatter=`, a Fraidycat type or no Target, and an interruptible Doing
/// (`-1` and 31 skip the table at `0x007EAF7C`). A still-forced call passes;
/// otherwise a human owner without PlayerScatter, SCATTER or no-kidding needs
/// a Team, and every unforced path needs `Fraidycat=`. `None` for a Doing
/// outside the native table.
///
/// Evidence: tools/spatial_oracle/infantry_damage_scatter.{py,json,meta.json}
/// (false/false) and tools/infantry_scatter_oracle.py (true/true).
pub(super) fn infantry_scatter_gates_admit(
    facts: &InfantryScatterFacts,
    flags: ScatterFlags,
) -> Option<bool> {
    let forced = flags.forced && !facts.moving;
    if !forced && (!facts.mission_scatter || (!facts.fraidycat && facts.has_target)) {
        return Some(false);
    }
    if !crate::rules::infantry_sequence::scatter_allowed_by_doing(facts.doing)? {
        return Some(false);
    }
    if forced {
        return Some(true);
    }
    let owner_gated =
        !facts.player_scatter && !facts.scatter_ability && !flags.no_kidding && facts.human;
    Some(facts.fraidycat && !(owner_gated && !facts.in_team))
}

impl Simulation {
    /// `InfantryClass::Scatter`'s gates before its coordinate
    /// (`0x0051D0DD..0x0051D220`). A deploy-family Doing takes
    /// `Do_Action(Undeploy, 0, 0)` (`0x0051D103..0x0051D10D`) when forced and
    /// no-kidding, then continues; otherwise a human owner refuses it
    /// (`0x0051D115..0x0051D148`). Then [`infantry_scatter_gates_admit`] on
    /// the Doing the action left. Nothing here draws RNG.
    ///
    #[cfg(any(test, feature = "test-support"))]
    pub fn infantry_scatter_admitted_for_test(
        &mut self,
        id: u64,
        flags: ScatterFlags,
        rules: &RuleSet,
    ) -> Result<bool, String> {
        infantry_scatter_admitted(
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
            flags,
            rules,
        )
    }
}

/// `InfantryClass::Scatter`'s gates before its coordinate
/// (`0x0051D0DD..0x0051D220`). A deploy-family Doing takes
/// `Do_Action(Undeploy, 0, 0)` (`0x0051D103..0x0051D10D`) when forced and
/// no-kidding, then continues; otherwise a human owner refuses it
/// (`0x0051D115..0x0051D148`). Then [`infantry_scatter_gates_admit`] on
/// the Doing the action left. Nothing here draws RNG.
///
pub(super) fn infantry_scatter_admitted(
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
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    flags: ScatterFlags,
    rules: &RuleSet,
) -> Result<bool, String> {
    let (infantry, status) = substrate
        .entities
        .get_with_status(id)
        .ok_or("Scatter lost its infantryman")?;
    // Ares InfantryClass_Scatter1004CC60 (hook51D0DD): a Deactivated
    // infantryman returns before the Doing test.
    if rules.ares_form() && status.is_offline() {
        return Ok(false);
    }
    let doing = infantry
        .mission_leaf
        .as_infantry()
        .ok_or("Scatter requires an Infantry Doing")?
        .doing();
    let human = owner_is_human(session, houses, infantry.owner());
    if DEPLOY_DOINGS.contains(&doing) {
        if flags.forced && flags.no_kidding {
            infantry_do_action(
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
                DO_UNDEPLOY,
                false,
                rules,
            )?;
        } else if human {
            return Ok(false);
        }
    }
    let (infantry, hot) = substrate
        .entities
        .get_with_hot(id)
        .ok_or("Scatter lost its infantryman")?;
    let object = entity_object_type(&*interner, infantry, rules)
        .ok_or("Scatter requires an Infantry type")?;
    // Is_Moving only matters to a forced call; the query has no effect.
    let moving = flags.forced
        && super::motion_query::is_moving(infantry)
            .ok_or("Scatter requires an active locomotor Is_Moving")?;
    let facts = InfantryScatterFacts {
        doing: infantry
            .mission_leaf
            .as_infantry()
            .ok_or("Scatter requires an Infantry Doing")?
            .doing(),
        moving,
        mission_scatter: mission_permits_scatter(hot.mission(), rules),
        fraidycat: object.fraidycat,
        has_target: hot.attack_target().target().is_some(),
        player_scatter: rules.general.player_scatter,
        scatter_ability: crate::sim::combat::veterancy::has_weapon_ability(
            infantry.veterancy.rank_kind(),
            object,
            crate::rules::object_type::Ability::Scatter,
        ),
        human,
        in_team: teams.team_for_member(id).is_some(),
    };
    infantry_scatter_gates_admit(&facts, flags)
        .ok_or_else(|| String::from("Scatter has an invalid Doing"))
}

impl Simulation {
    /// `InfantryClass::Scatter` with a null coordinate (`0x0051D2D9..`):
    /// - the fallback direction first ([`null_start_direction`], with its
    ///   one draw);
    /// - then the nearby passable cell. When found: `SetDestination(cell, 1)`
    ///   and the locomotor's Process at once (`0x0051D43F..0x0051D478`);
    /// - otherwise the eight neighbours from that direction, then
    ///   `Queue_Mission(Move)` and `SetDestination(cell, 1)`
    ///   (`0x0051D487..0x0051D6E0`), with no Process.
    ///
    /// Evidence: tools/spatial_oracle/hut_scatter (found cell) and the null
    /// rows of tools/spatial_oracle/infantry_source_scatter (NullCell answer)
    /// execute the original body.
    ///
    /// [`null_start_direction`]: super::scatter_cell::null_start_direction
    ///
    /// Answers whether the immediate Process changed bridge state.
    pub(super) fn infantry_scatter_null(
        &mut self,
        id: u64,
        flags: ScatterFlags,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let admitted = infantry_scatter_admitted(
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
            flags,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !admitted? {
            return Ok(false);
        }
        let infantry = self
            .substrate
            .entities
            .get(id)
            .ok_or("Scatter lost its infantryman")?;
        let coord = super::foot_coordinate::current_coordinate(infantry);
        let start = super::scatter_cell::null_start_direction(
            (coord.x, coord.y),
            self.substrate
                .entities
                .body_facing_current(id, self.session.binary_frame())
                .unwrap_or(0),
            &mut self.scenario_rng,
        );
        if let Some(cell) = scatter_nearby_cell(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.map.zone_grid.as_ref(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        ) {
            return self.infantry_scatter_destination(
                id,
                cell,
                rules,
                registry,
                true,
                frame_effects,
            );
        }
        let Some(destination) = foot_scatter_neighbor(
            self.playfield_bounds(),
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
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            start,
            rules,
        )?
        else {
            return Ok(false);
        };
        if let Some((infantry, mut hot)) = self.substrate.entities.hot_slot_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                infantry,
                hot.mission_mut(),
                MissionId::from_known(MissionType::Move),
            );
        }
        self.infantry_scatter_destination(id, destination, rules, registry, false, frame_effects)
    }

    /// `InfantryClass::Scatter` with a real coordinate, after
    /// [`infantry_scatter_admitted`]: the away arm
    /// (`0x0051D226..0x0051D2D4`, `0x0051D487..0x0051D6E0`). A found neighbour
    /// takes `Queue_Mission(Move, 0)` and `SetDestination(cell, 1)`; no
    /// locomotor Process runs on this arm. DeploySlaves passes the owner's
    /// centre with (1,1) (`0x006B0667`); the garrison eject passes the
    /// building's centre; the Infantry damage receiver passes its source's
    /// Location with (0,0) (`0x00518C56`); `Scatter_Objects` passes its
    /// caller's coordinate through [`Self::scatter`].
    pub(crate) fn infantry_scatter_from(
        &mut self,
        id: u64,
        source: (i32, i32),
        flags: ScatterFlags,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let admitted = infantry_scatter_admitted(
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
            flags,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !admitted? {
            return Ok(());
        }
        let Some(destination) = select_infantry_scatter_away_from(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            source,
            rules,
        )?
        else {
            return Ok(());
        };
        if let Some((entity, mut hot)) = self.substrate.entities.hot_slot_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                hot.mission_mut(),
                MissionId::from_known(MissionType::Move),
            );
        }
        self.infantry_scatter_destination(id, destination, rules, registry, false, frame_effects)
            .map(|_| ())
    }
}

/// The away-from-a-coordinate direction of `InfantryClass::Scatter`
/// (`0x0051D258..0x0051D2D4`): the heading away from `source` rounded to
/// an octant plus `RandomRanged(0, 4) - 2`, then the shared Foot walk
/// ([`Self::foot_scatter_neighbor`]).
fn select_infantry_scatter_away_from(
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
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    source: (i32, i32),
    rules: &RuleSet,
) -> Result<Option<(u16, u16)>, String> {
    let Some(infantry) = entities.get(id) else {
        return Ok(None);
    };
    let current = super::foot_coordinate::current_coordinate(infantry);
    let start = super::scatter_cell::source_start_direction(
        (current.x, current.y),
        source,
        super::scatter_cell::OctantJitter::Infantry,
        &mut *rng,
    );
    foot_scatter_neighbor(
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
        terrain,
        overlays,
        ares_firestorm,
        id,
        start,
        rules,
    )
}

impl Simulation {
    /// Scatter's `SetDestination(cell, 1)` (`vt+0x480`): the Infantry setter
    /// (`0x0051AA40`) for a Walk, Teleport or Jumpjet man. `process_now` runs
    /// the active locomotor's Process at once, as the found-cell arm does for
    /// every locomotor (`0x0051D45B..0x0051D478`).
    fn infantry_scatter_destination(
        &mut self,
        id: u64,
        cell: (u16, u16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        process_now: bool,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let infantry = self
            .substrate
            .entities
            .get(id)
            .ok_or("Scatter lost its infantryman")?;
        let kind = infantry.locomotor.as_ref().map(|loco| loco.active_kind());
        self.assign_infantry_destination(
            id,
            NavTargetRef::cell(cell.0, cell.1),
            rules,
            registry,
            frame_effects,
        )?;
        if !process_now
            || !matches!(
                kind,
                Some(LocomotorKind::Walk | LocomotorKind::Teleport | LocomotorKind::Jumpjet)
            )
        {
            return Ok(false);
        }
        // 0x0051D478 is an immediate locomotor invocation, without another
        // object AI, mission timer, global animation tick or frame-tail
        // deletion.
        #[cfg(any(test, feature = "test-support"))]
        if answered_process::answer(id) {
            return Ok(false);
        }
        if kind == Some(LocomotorKind::Walk) && self.path_grid().is_none() {
            return Err(String::from("Scatter Process requires navigation"));
        }
        let outcome = self
            .process_active_locomotor(
                id,
                rules,
                &mut crate::sim::world::ObjectAiCtx {
                    overlay_registry: registry,
                    effects: frame_effects.reborrow(),
                    ..Default::default()
                },
            )
            .map_err(|error| format!("Scatter Process failed: {error:?}"))?;
        Ok(outcome.bridge_state_changed())
    }
}

/// Test-only answer for the immediate locomotor Process (`0x0051D478`), for
/// replays of oracles that answer the Walk Process slot (`0x0075AC80`) as
/// not moving: while installed, each Process is recorded and its body does
/// not run.
#[cfg(any(test, feature = "test-support"))] // shared by test groups and crates
pub mod answered_process {
    use std::cell::RefCell;

    thread_local! {
        static PROCESSED: RefCell<Option<Vec<u64>>> = const { RefCell::new(None) };
    }

    pub fn install() {
        PROCESSED.with(|seam| *seam.borrow_mut() = Some(Vec::new()));
    }

    /// The objects whose Process was answered, in call order.
    pub fn finish() -> Vec<u64> {
        PROCESSED.with(|seam| seam.borrow_mut().take().unwrap_or_default())
    }

    pub(super) fn answer(id: u64) -> bool {
        PROCESSED.with(|seam| {
            seam.borrow_mut()
                .as_mut()
                .map(|processed| processed.push(id))
                .is_some()
        })
    }
}

/// The Infantry setter's first test (`0x0051AA49..0x0051AA7E`): a human
/// owner's (`0x0050B730`) infantryman whose Doing is in the deploy family
/// refuses the destination before any write.
fn infantry_setter_refuses(
    session: &ScenarioSession,
    houses: &Houses,
    actor: &crate::sim::game_entity::GameEntity,
) -> bool {
    owner_is_human(session, houses, actor.owner())
        && actor
            .mission_leaf
            .as_infantry()
            .is_some_and(|leaf| DEPLOY_DOINGS.contains(&leaf.doing()))
}

/// Whether the non-null Infantry51AA40 destination owner represents this
/// receiver. This checks port coverage, not native admission.
pub(crate) fn infantry_setter_receiver(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|actor| {
        entity_object_type(interner, actor, rules).is_some()
            && represented_infantry_destination(actor)
    })
}

/// Pure dependency availability for the represented 51AA40 owner below.
/// This neither evaluates4834A0 admission nor performs its Dummy lookup;
/// the caller can validate a transaction before the actual class call.
pub(crate) fn infantry_destination_inputs_available(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    requested: NavTargetRef,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::rules::locomotor_type::LocomotorKind;

    let Some(actor) = entities.get(id) else {
        return false;
    };
    if entity_object_type(interner, actor, rules).is_none() {
        return false;
    }
    if !represented_infantry_destination(actor) || actor.infantry.is_none() {
        return false;
    }
    if actor.mission_leaf.as_infantry().is_none() {
        return false;
    }
    if infantry_setter_refuses(session, houses, actor) {
        return true;
    }
    // Non-cell +4C projections read retained state only. The shared Foot
    // owner validates active Tube/Jumpjet payloads; Building's owner
    // validates its type and, for a Bunker, the requester. Cell+4C cannot
    // return an error and is left to the actual call's lookup order.
    if !matches!(requested, NavTargetRef::Cell { .. })
        && super::navcom::nav_target_coordinate(
            requested,
            Some(id),
            entities,
            voxel_anims,
            terrain_objects,
            resolved_terrain,
            Some((rules, interner)),
        )
        .is_err()
    {
        return false;
    }
    let loco = actor.locomotor.as_ref().expect("represented receiver");
    // Every represented Teleport request reaches its native resolver,
    // including the first request before IsMoving becomes true.
    if loco.active_kind() == LocomotorKind::Teleport {
        let Some(terrain) = resolved_terrain else {
            return false;
        };
        let Ok(point) = super::navcom::nav_target_coordinate(
            requested,
            Some(id),
            entities,
            voxel_anims,
            terrain_objects,
            resolved_terrain,
            Some((rules, interner)),
        ) else {
            return false;
        };
        let (rx, ry) = ((point.x / 256) as i16, (point.y / 256) as i16);
        //718B70 reaches51BF90 at the selected target, or at NULL XYZ
        //after slot refusal. Check only retained input availability here;
        //canonical Dummy lookup, admission and RNG keep their native order.
        for (x, y) in [(rx, ry), (0, 0)] {
            let cell = terrain
                .native_fixed_cell_index(x, y)
                .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real);
            let overlay = cell_overlay(resolved_terrain, overlays, cell).overlay_id;
            if overlay.is_some_and(|id| registry.and_then(|r| r.flags(id)).is_none()) {
                return false;
            }
        }
    }
    let Some(moving) = super::motion_query::is_moving(actor) else {
        return false;
    };
    // 51ABA2 asks the current Cell, which needs only the map cells.
    !moving || resolved_terrain.is_some()
}

impl Simulation {
    /// The Infantry class setter `vt+0x480(target, 1)` (`0x0051AA40`) for a
    /// ground, Teleport or Jumpjet infantryman: Infantry51AA40 -> Foot4D94B0 ->
    /// the active locomotor's Move_To (Walk75ACB0, Teleport `0x00718100`, or
    /// Jumpjet through [`crate::sim::movement::jumpjet_movement::jumpjet_foot_destination`]; the setter never
    /// reads `Teleporter=`). Every represented Infantry destination comes
    /// here: Scatter (`0x0051D6E0`), the slave manager's sends, team scripts,
    /// orders, the mission effects, the Jumpjet host's own re-targets and
    /// FindPath's redirect callbacks. In order:
    /// - a human owner's deploy Doing refuses before any write
    ///   (`0x0051AA49..0x0051AA7E`);
    /// - a `JumpJet=` type (`+0xD94`) whose destination's GetCoords (`+0x48`)
    ///   lies in his own cell returns before any write
    ///   (`0x0051AA84..0x0051AB2E`, [`Self::jumpjet_destination_in_own_cell`]);
    /// - the mutual `+0x2A8` link clears (`0x0051AB34`); only the dormant
    ///   `DirectRocker=` warhead raises it, and VERA keeps none;
    /// - while the locomotor `Is_Moving` and his cell passes `0x004834A0`,
    ///   Stop_Driver (`0x0051ABD1`) runs: for a `JumpJet=` type always, for
    ///   another unless he is on Attack with this NavCom already;
    /// - the human same-reference prone DoAction7 (`0x0051ABD7..0x0051AC1F`)
    ///   uses the existing action owner;
    /// - on Enter (current or queued) without a radio contact the path head
    ///   stays and a Techno destination runs the Enter radio arm
    ///   ([`Self::infantry_enter_radio_arm`], `0x0051AC25..0x0051AD0F`), which
    ///   may end the call; otherwise the path head clears (`0x0051AD11`);
    /// - Foot's setter (`0x0051B1D2`).
    ///
    /// Non-cell targets retain their reference and read the receiver's +4C
    /// navigation coordinate, including a Foot's committed head. No Process
    /// runs until the ordinary object turn.
    /// Native comparisons: infantry_scatter_destination.{py,json,meta.json}
    /// and anytown_damage/foot_missions.{py,json,meta.json}; ordinary original
    /// input/event/class reissues are in walk_first_path.json `gi_reissue`.
    /// The two `JumpJet=` arms were read from the instructions, not executed.
    ///
    /// RESIDUAL: the composed `JumpJet=` re-order has not been executed
    /// natively. Its Scenario draws are Stop_Driver's Jumpjet Stop
    /// (`0x0054B4D0`: FNPC, then its own Move_To's placement through
    /// `0x0054D6D0`/`0x004ACA10`), then the order's Move_To placement
    /// (`0x0054B1C0`). Each leaf runs against the original
    /// in `jumpjet_coordinates`; their order is the call order `0x0051ABD1`
    /// then `0x0051B1D2`, and the arm's two tests are the Walk-checked
    /// `0x004834A0` port and the Jumpjet `Is_Moving` the same corpus pins.
    /// Trigger: a re-order of a flying Rocketeer, a cruise re-target or a
    /// team's BalloonHover resend. Effect if misread: the Scenario stream
    /// shifts for every later draw. Frequency: most orders to an airborne
    /// Rocketeer. Risk: RNG drift against native, not a visible movement
    /// difference.
    ///
    /// For a JumpJet type the Walk/Jumpjet choice and its navigation list
    /// are owned by [`Self::prepare_jumpjet_infantry_destination`].
    ///
    /// Returns false for the other unmigrated class setters.
    /// DirectRocker reciprocal links, retained fire particles and the
    /// Unit-produced +6AC latch still lack their production owners here.
    pub(crate) fn assign_infantry_destination(
        &mut self,
        id: u64,
        requested: NavTargetRef,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("Infantry destination lost actor")?;
        let object = entity_object_type(&self.interner, actor, rules)
            .ok_or("Infantry destination requires type")?;
        if !represented_infantry_destination(actor) {
            return Ok(false);
        }
        if infantry_setter_refuses(&self.session, &self.houses, actor) {
            return Ok(true);
        }
        let jumpjet_type = object.jumpjet;
        if jumpjet_type
            && jumpjet_destination_in_own_cell(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                actor,
                requested,
            )
        {
            return Ok(true);
        }
        let hover_attack = object.hover_attack;
        let human = owner_is_human(&self.session, &self.houses, actor.owner());
        if !infantry_destination_inputs_available(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            requested,
            rules,
            registry,
        ) {
            return Err("Infantry destination requires available class inputs".into());
        }
        let speed_type = object.speed_type;
        let type_allows_up = !object.fraidycat && !object.cyborg;
        let moving = super::motion_query::is_moving(actor) == Some(true);
        // 51ABA2 invokes the shared Cell leaf BEFORE the JumpJet and
        // Attack/same-NavCom tests. The current physical coordinate owns this
        // lookup.
        if moving
            && infantry_destination_current_cell_clear(
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                self.map.zone_grid.as_ref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                id,
                speed_type,
            )?
        {
            let (actor, hot) = self.substrate.entities.get_with_hot(id).unwrap();
            if jumpjet_type
                || hot.mission().current().raw() != 1
                // Infantry51ABC4 compares the retained NavCom pointer.
                || !actor.navigation.nav_com().is_some_and(|nav| nav.same_pointer(requested, self.map.resolved_terrain.as_ref()))
            {
                let answer = infantry_stop_driver(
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
            }
        }
        // 51ABD7..51AC1F: the human same-reference prone request is an
        // unforced DoAction(Up,0,0), before the class path-head write. Its
        // sequence/action admission remains with the sole Do_Action owner.
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("destination lost infantry after Stop_Driver")?;
        if human
            && type_allows_up
            // Infantry51ABEA compares the same allocation before DoAction.
            && actor.navigation.nav_com().is_some_and(|nav| nav.same_pointer(requested, self.map.resolved_terrain.as_ref()))
            && actor
                .infantry
                .as_ref()
                .is_some_and(|state| state.is_prone())
        {
            let answer = infantry_do_action(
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
                7,
                false,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            answer?;
        }
        // 51AC25..51AC4B decides on the state before the arm's HELLO.
        let (actor, hot) = self
            .substrate
            .entities
            .hot_slot_mut(id)
            .ok_or("destination lost infantry after DoAction")?;
        let mission = hot.mission();
        let enter_radio_arm = super::movement_commands::enter_without_contact(actor, mission);
        super::movement_commands::clear_destination_path_head(actor, mission);
        let techno_target = match requested {
            NavTargetRef::Object { id: target } => {
                crate::sim::radio::as_techno(&self.substrate.entities, target)
            }
            NavTargetRef::Cell { .. } => None,
        };
        if let Some(target) = techno_target.filter(|_| enter_radio_arm) {
            match self.infantry_enter_radio_arm(id, target, rules, frame_effects) {
                EnterRadioArm::Continue => {}
                // 51ACB1..51ACC5: Foot's setter takes NULL (51B1D2).
                EnterRadioArm::Queued => {
                    foot_null_destination(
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
                    return Ok(true);
                }
                // 51ACF7: no Foot setter at all.
                EnterRadioArm::Docking => return Ok(true),
            }
        }
        let requested = if jumpjet_type {
            let Some(target) = prepare_jumpjet_infantry_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                self.map.resolved_terrain.as_ref(),
                id,
                requested,
                hover_attack,
                rules,
            )?
            else {
                foot_null_destination(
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
                return Ok(true);
            };
            target
        } else {
            requested
        };
        let admitted = begin_foot_destination(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            id,
            true,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !admitted {
            return Ok(true);
        }
        let Some(kind) = self
            .entities()
            .get(id)
            .and_then(|actor| actor.locomotor.as_ref())
            .map(|loco| loco.active_kind())
        else {
            return Ok(false);
        };
        match kind {
            LocomotorKind::Teleport => {
                // Foot tail: NavCom, then Teleport Move_To, then the accepted
                // timers whatever it answered (`0x004D96C2..0x004D9707`).
                let frame = self.session.binary_frame();
                let actor = self.substrate.entities.get_mut(id).unwrap();
                super::navcom::publish_nav_com(actor, requested);
                // Infantry51AA40 -> Foot4D94B0 samples destination +4C before
                // Teleport718100. An Enter carries the vehicle, not a Cell alias.
                // Original object coordinate/resolver controls:
                // infantry_teleport_destination.json transport_rows.
                let point = super::navcom::nav_target_coordinate(
                    requested,
                    Some(id),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )?;
                let accepted = teleport_move_to(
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
                    id,
                    point,
                    rules,
                    false,
                    registry,
                )?;
                self.apply_call_follow_ups(rules, frame_effects);
                let actor = self.substrate.entities.get_mut(id).unwrap();
                super::movement_commands::accept_destination_timing(
                    super::DestinationTiming::from_rules(frame, rules),
                    actor,
                );
                Ok(accepted)
            }
            LocomotorKind::Jumpjet => Ok(jumpjet_foot_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &mut self.scenario_rng,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                id,
                requested,
                rules,
            )),
            _ => {
                let coord = super::navcom::nav_target_coordinate(
                    requested,
                    Some(id),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )?;
                if ground_foot_move_to(
                    &mut self.substrate.entities,
                    &self.map,
                    self.session.binary_frame(),
                    id,
                    requested,
                    coord,
                ) {
                    self.hover_move_to_path_step(id, rules, frame_effects)
                        .map_err(|error| error.cause)?;
                }
                if let Some(actor) = self.substrate.entities.get_mut(id) {
                    super::movement_commands::accept_destination_timing(
                        super::DestinationTiming::from_rules(self.session.binary_frame(), rules),
                        actor,
                    );
                }
                Ok(true)
            }
        }
    }

    /// The Infantry setter's Enter radio arm (`0x0051AC51..0x0051AD0F`), for
    /// a Techno destination (`As_Techno @ 0x0040DD70`) while he is on Enter
    /// without a radio contact:
    /// - a destination in radio contact with anyone (`0x0065AE30`) that is a
    ///   Unit or a Building becomes his pending entry (QueueUpToEnter
    ///   `+0x500`) with the ArchiveTarget cleared, and Foot's setter takes
    ///   NULL (`0x0051AC6D..0x0051ACC5`); any other busy Techno becomes the
    ///   ArchiveTarget and the destination stands (`0x0051ACCA`);
    /// - a free one is sent HELLO and, answered ROGER, DOCKING through the
    ///   new contact: a DOCKING answer ends the setter before Foot's setter,
    ///   ROGER carries on, anything else breaks the contact
    ///   (`0x0051ACD4..0x0051AD0F`).
    fn infantry_enter_radio_arm(
        &mut self,
        id: u64,
        target: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> EnterRadioArm {
        use crate::map::entities::EntityCategory;
        use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
        let busy = self
            .substrate
            .entities
            .get(target)
            .map(|target| (!target.seldom.radio_contacts.is_empty(), target.category()));
        if let Some((true, category)) = busy {
            let Some(actor) = self.substrate.entities.get_mut(id) else {
                return EnterRadioArm::Continue;
            };
            if matches!(category, EntityCategory::Unit | EntityCategory::Structure) {
                let note = actor.note_names();
                actor.install_pending_entry(target, note);
                actor.set_archive_target(None);
                return EnterRadioArm::Queued;
            }
            actor.set_archive_target(Some(crate::sim::combat::TargetKind::Entity(target)));
            return EnterRadioArm::Continue;
        }
        if crate::sim::radio::transmit(
            self,
            id,
            target,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
            frame_effects,
        ) != RadioResponse::Roger
        {
            return EnterRadioArm::Continue;
        }
        match crate::sim::radio::transmit_to_contact(
            self,
            id,
            RadioMessage::CanDock,
            rules,
            frame_effects,
        ) {
            RadioResponse::Docking => EnterRadioArm::Docking,
            RadioResponse::Roger => EnterRadioArm::Continue,
            _ => {
                crate::sim::radio::transmit_to_contact(
                    self,
                    id,
                    RadioMessage::Break,
                    rules,
                    frame_effects,
                );
                EnterRadioArm::Continue
            }
        }
    }
}

/// The Infantry setter's JumpJet own-cell test (`0x0051AA84..0x0051AB2E`):
/// his GetCoords (`+0x48`) and the destination's, each truncated to its
/// cell (signed leptons / 256, `0x0042D470`), name the same cell. A Cell
/// answers its centre, an object its own GetCoords.
fn jumpjet_destination_in_own_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    actor: &crate::sim::game_entity::GameEntity,
    requested: NavTargetRef,
) -> bool {
    let terrain = resolved_terrain;
    let cells = terrain.map(NativeCellQuery::canonical);
    let here = super::ground_pose::object_get_coords(
        actor,
        entities.on_bridge(actor.stable_id()),
        terrain,
    );
    let Some(there) = super::ground_pose::target_get_coords(
        crate::sim::combat::TargetKind::from(requested),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    ) else {
        return false;
    };
    let cell = |coord: crate::sim::components::DriveCoord| (coord.x / 256, coord.y / 256);
    cell(here) == cell(there)
}

impl Simulation {
    /// The Infantry class setter `vt+0x480(NULL, 1)` (`0x0051AA40`), every
    /// infantryman's whatever his locomotor:
    /// - a human owner's deploy action (Doing 27..30) refuses before any
    ///   write (`0x0051AA49..0x0051AA7E`), and the call answers false;
    /// - the mutual `+0x2A8` link (`0x0051AB34`) clears; only the dormant
    ///   `DirectRocker=` warhead raises it, and VERA keeps none;
    /// - the path head clears unless an Enter lacks a radio contact
    ///   (`0x0051AC25..0x0051AD17`, `clear_destination_path_head`);
    /// - Foot's null arm follows (`0x0051B1D2`,
    ///   [`crate::sim::movement::navcom::foot_null_destination`]): Walk's Stop (`0x0075ADA0`) keeps
    ///   a paid head and consumes a pending Deploy through owner +0x54C, a
    ///   moving Jumpjet's re-targets the cell under him, a Teleport's drops
    ///   an armed warp.
    ///
    /// NavQueue is not touched. The Jumpjet Stop's failed search uses the
    /// caller's overlay registry for synchronous damage. Walk's virtual class
    /// callers dispatch through [`assign_null_destination`](crate::sim::movement::track_path::assign_null_destination).
    #[cfg(test)]
    pub(crate) fn set_infantry_null_destination(&mut self, id: u64, rules: &RuleSet) -> bool {
        set_infantry_null_destination(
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

/// The Infantry class setter `vt+0x480(NULL, 1)` (`0x0051AA40`), every
/// infantryman's whatever his locomotor:
/// - a human owner's deploy action (Doing 27..30) refuses before any
///   write (`0x0051AA49..0x0051AA7E`), and the call answers false;
/// - the mutual `+0x2A8` link (`0x0051AB34`) clears; only the dormant
///   `DirectRocker=` warhead raises it, and VERA keeps none;
/// - the path head clears unless an Enter lacks a radio contact
///   (`0x0051AC25..0x0051AD17`, `clear_destination_path_head`);
/// - Foot's null arm follows (`0x0051B1D2`,
///   [`crate::sim::movement::navcom::foot_null_destination`]): Walk's Stop (`0x0075ADA0`) keeps
///   a paid head and consumes a pending Deploy through owner +0x54C, a
///   moving Jumpjet's re-targets the cell under him, a Teleport's drops
///   an armed warp.
///
/// NavQueue is not touched. The Jumpjet Stop's failed search uses the
/// caller's overlay registry for synchronous damage. Walk's virtual class
/// callers dispatch through [`assign_null_destination`](crate::sim::movement::track_path::assign_null_destination).
pub(crate) fn set_infantry_null_destination(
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
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = substrate.entities.get(id) else {
        return false;
    };
    if infantry_setter_refuses(session, houses, actor) {
        return false;
    }
    let (actor, hot) = substrate
        .entities
        .hot_slot_mut(id)
        .expect("same setter actor");
    let mission = hot.mission();
    super::movement_commands::clear_destination_path_head(actor, mission);
    foot_null_destination(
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
    );
    true
}

/// [`check_cell_passability`](crate::sim::cell_rect::check_cell_passability)
/// with (SpeedType, 1, 0, -1, Normal, -1, 1) on the Cell of his GetCoords
/// (`0x0051AB73..0x0051ABA7`). This is not Infantry CanEnter: the five
/// infantry bits are ignored, vehicles kept, a structural bridge selects
/// its deck, and every wall refuses.
fn infantry_destination_current_cell_clear(
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    speed: crate::rules::locomotor_type::SpeedType,
) -> Result<bool, String> {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::cell_rect::{CellPassabilityArgs, canonical_cell_ref, check_cell_passability};
    let actor = entities.get(id).ok_or("scatter lost current cell owner")?;
    let coord = super::foot_coordinate::current_coordinate(actor);
    let terrain = resolved_terrain.ok_or("scatter setter requires map cells")?;
    let cell = terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16));
    Ok(check_cell_passability(
        &canonical_cell_ref(terrain, cell),
        CellPassabilityArgs {
            speed_type: speed,
            ignore_infantry: true,
            ignore_vehicles: false,
            zone: None,
            movement_zone: MovementZone::Normal,
            level: None,
            is_bridge: true,
        },
        &cell_passability_map(raw_occupation, zone_grid, resolved_terrain, overlays),
    )
    .admits())
}

#[cfg(all(test, tests_sim_movement))]
#[path = "infantry_scatter_tests.rs"]
mod tests;
