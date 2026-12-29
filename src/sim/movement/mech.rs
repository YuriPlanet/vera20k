//! The Unit's Mech locomotor uses the shared Foot route, a cell-centred
//! head and a turning hull. UnitClass owns any transit after direction 8.

use super::ground_pose;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::track_host::leave_crate_pickup;
use crate::sim::movement::walk_host::run_walk_boundary;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_overlay;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::util::fixed_math::SIM_ONE;

/// Mech 0x005B17B0 (fresh step and arrival).
/// It unmarks the old head, asks the crate at the requested coordinate,
/// then marks the admitted head or the unit's own location.
pub(crate) fn mech_set_head(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    requested: Option<DriveCoord>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Mech head owner")?;
    let mut coord = requested.filter(|c| *c != super::foot_coordinate::NULL_COORD);
    if let Some(c) = coord.as_mut() {
        let terrain = resolved_terrain
            .as_ref()
            .ok_or("Mech head requires map cells")?;
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let ground = ground_pose::ground_surface_z_at(
            [c.x, c.y],
            false,
            Some(terrain),
            path_grid_slot.as_deref(),
        )
        .unwrap_or(0);
        let cell = cells.lookup_world(c.x, c.y);
        let height = ground_pose::position_world_coord(&actor.position).z;
        c.z = if cells.flags(cell) & 0x100 != 0
            && height > ground.wrapping_add(3 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
        {
            ground.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        } else {
            ground
        };
    }
    if let Some(old) = actor.locomotor.as_ref().and_then(|l| l.step_head()) {
        Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            old,
            false,
            rules.ares_form(),
        );
    }
    let cell = super::foot_path::coord_cell(coord.unwrap_or(super::foot_coordinate::NULL_COORD));
    // 0x005B1894: the crate question, left for the world (sim-scale
    // deviation: native's false answer dropped the head).
    leave_crate_pickup(
        playfield_bounds,
        playfield_size_height,
        &mut substrate.call_follow_ups,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        overlays,
        id,
        cell,
        registry,
    );
    let Some((actor, status)) = substrate.entities.get_mut_with_status(id) else {
        return Ok(false);
    };
    let head = coord.filter(|_| !status.in_limbo());
    if let Some(loco) = actor.locomotor.as_mut() {
        loco.set_step_head(head);
    }
    if status.in_limbo() && !status.is_object_alive() {
        return Ok(false);
    }
    let mark = head.unwrap_or_else(|| ground_pose::position_world_coord(&actor.position));
    Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        mark,
        true,
        rules.ares_form(),
    );
    Ok(head.is_some())
}

/// 0x005B0FBF..0x005B108A (fresh head), 0x005B1396..0x005B1472
/// (after arrival). Only the wall overlay at index zero arms the slowdown.
pub(super) fn mech_crush_ahead(
    entities: &mut EntityStore,
    interner: &StringInterner,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(actor) = entities.get(id) else {
        return;
    };
    let Some(&direction) = actor
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
    else {
        return;
    };
    let Some(delta) = crate::util::direction::direction_delta(direction) else {
        return;
    };
    let cell = (
        actor.position.rx().wrapping_add_signed(delta.0 as i16),
        actor.position.ry().wrapping_add_signed(delta.1 as i16),
    );
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
        .lookup((cell.0 as i16, cell.1 as i16));
    if cell_overlay(resolved_terrain.as_ref(), overlays, cell).overlay_id != Some(0) {
        return;
    }
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return;
    };
    if !crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), object) {
        return;
    }
    let tilt = object.tilts_when_crushes;
    if let Some(actor) = entities.get_mut(id) {
        actor.foot_speed.arm_crush_slowdown();
    }
    if tilt {
        entities.set_vel_forwards_native(
            id,
            crate::util::native_x87::NativeF32Bits::from_bits(0xbc23_d70a),
        );
    }
}

/// What Mech ProcessMovement's head did ([`process_mech_head`]);
/// either way Process returns.
pub(crate) enum MechHead {
    /// It waited for a turning hull or paid one step.
    Paid,
    /// The walk step to this head completed: the caller runs it
    /// ([`Simulation::run_completed_walk_step`]).
    Completed(DriveCoord),
}

/// Mech ProcessMovement 0x005B01C0 waits for a turning hull before even
/// requesting a path. With a head, 0x005B118B..0x005B178E pays one step.
/// With no head it falls through to the shared fresh/retry path (`None`).
#[must_use = "run a completed step (run_completed_walk_step)"]
pub(crate) fn process_mech_head(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    map: &mut WorldMap,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<MechHead> {
    let actor = substrate.entities.get(id)?;
    let loco = actor
        .locomotor
        .as_ref()
        .filter(|l| l.active_kind() == LocomotorKind::Mech)?;
    let frame = session.binary_frame();
    if substrate
        .entities
        .body_facing(id)
        .is_some_and(|facing| facing.is_rotating(frame))
    {
        return Some(MechHead::Paid);
    }
    let head = loco.step_head()?;
    let adjusted = super::foot_speed::adjusted_speed(
        actor,
        interner.object_type(actor.type_ref(), rules),
        rules.general.veteran_speed,
        houses,
    );
    let current_speed = rules.phobos().then(|| {
        super::foot_speed::owner_current_speed_from_native_fraction(
            adjusted,
            actor.foot_speed.native_applied_fraction(),
            actor.effect_speed_multiplier(),
        )
    });
    if super::movement_step::completed_walk_head(&actor.position, &actor.locomotor, current_speed)
        .is_some()
    {
        return Some(MechHead::Completed(head));
    }
    let current = ground_pose::position_world_coord(&actor.position);
    let Some((actor, body_facing)) = substrate.entities.get_mut_with_body_facing(id) else {
        return Some(MechHead::Paid);
    };
    actor.foot_speed.set_speed_fraction(SIM_ONE);
    let speed = super::foot_speed::owner_current_speed_from_native_fraction(
        adjusted,
        actor.foot_speed.native_applied_fraction(),
        actor.effect_speed_multiplier(),
    );
    let facing = crate::util::direction_tables::facing16_from_delta(
        head.x.wrapping_sub(current.x),
        head.y.wrapping_sub(current.y),
    );
    super::drive_do_turn(body_facing, facing, frame);
    if body_facing.is_rotating(frame) {
        return Some(MechHead::Paid);
    }
    if substrate.entities.foot_occupation_enabled(id) {
        Simulation::object_raw_receiver_at(
            substrate,
            &map.path_grid,
            &map.resolved_terrain,
            id,
            current,
            false,
            rules.ares_form(),
        );
        substrate.entities.suspend_foot_occupation(id);
        if let Some(actor) = substrate.entities.get_mut(id) {
            actor.navigation.path_runtime_mut().clear_blockage();
        }
    }
    let [x, y] =
        crate::util::native_trig::facing_step_world_xy([current.x, current.y], facing, speed);
    let step = DriveCoord { x, y, z: current.z };
    if super::foot_path::coord_cell(current) != super::foot_path::coord_cell(step) {
        run_walk_boundary(
            playfield_bounds,
            object_placement_scope.depth(),
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            &mut map.zone_grid,
            &mut map.path_grid,
            &map.structure_navigation_cells,
            &mut map.resolved_terrain,
            &mut map.overlay_grid,
            power_states,
            triggers,
            id,
            step,
            rules,
            registry,
        );
    } else {
        let marked = substrate.replace_foot_marked_byte(id, false);
        ground_pose::foot_set_location(&mut substrate.entities, id, step, rules, interner);
        if let Some((actor, status)) = substrate.entities.get_mut_with_status(id) {
            actor.position.set_height(
                status.on_bridge(),
                0,
                map.resolved_terrain.as_ref(),
                map.path_grid.as_deref(),
            );
            actor.navigation.path_runtime_mut().clear_scold_latch();
        }
        substrate.replace_foot_marked_byte(id, marked);
    }
    Some(MechHead::Paid)
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::occupancy::VEHICLE_OCCUPATION_BIT;
    use crate::sim::world::FrameEffects;

    const MECH_RULES: &str = "[VehicleTypes]\n0=MECH\n[MECH]\nStrength=400\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\nLocomotor={55D141B8-DB94-11D1-AC98-006008055BB5}\n";

    /// 5B17B0 reserves the fresh head; +78 (5B01A0) subsequently stores
    /// exact XYZ with no crate or raw occupation callback.
    #[test]
    fn a_forced_mech_head_preserves_height_and_the_fresh_step_reservation() {
        let (mut sim, rules, registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules(MECH_RULES);
        let id = sim
            .spawn_object("MECH", "Americans", 15, 15, 64, &rules)
            .unwrap();
        let initial = DriveCoord::cell(16, 15, 0);
        mech_set_head(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            id,
            Some(initial),
            &rules,
            Some(&registry),
        )
        .unwrap();
        let mut forced = DriveCoord::cell(17, 15, 570);
        forced.x += 37;
        crate::sim::movement::walk_head::foot_force_immediate_destination(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            &sim.trigger_runtime,
            id,
            Some(forced),
            &rules,
            Some(&registry),
        )
        .unwrap();
        let actor = sim.substrate.entities.get(id).unwrap();
        assert_eq!(actor.locomotor.as_ref().unwrap().step_head(), Some(forced));
        assert_ne!(
            sim.substrate.raw_cell_occupation.ground_bits(16, 15) & VEHICLE_OCCUPATION_BIT,
            0
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(17, 15) & VEHICLE_OCCUPATION_BIT,
            0
        );
    }
    /// Foot Limbo 4DB324 dispatches Mech Mark_All_Occupation_Bits 5B1A50.
    #[test]
    fn removing_a_mech_releases_the_reserved_cell_ahead() {
        let (mut sim, rules, registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules(MECH_RULES);
        let id = sim
            .spawn_object("MECH", "Americans", 15, 15, 0, &rules)
            .unwrap();
        let mut effects = FrameEffects::default();
        assert!(sim.set_unit_destination(
            id,
            crate::sim::components::NavTargetRef::cell(17, 15),
            &rules,
            true,
            &mut effects
        ));
        mech_set_head(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            id,
            Some(DriveCoord::cell(16, 15, 0)),
            &rules,
            Some(&registry),
        )
        .unwrap();
        assert_ne!(
            sim.substrate.raw_cell_occupation.ground_bits(16, 15) & VEHICLE_OCCUPATION_BIT,
            0
        );
        sim.techno_limbo_with_rules(id, &rules);
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(16, 15) & VEHICLE_OCCUPATION_BIT,
            0
        );
    }
}
