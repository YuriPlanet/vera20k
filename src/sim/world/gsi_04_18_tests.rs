//! Focused GSI-04.18 persisted-shroud and aggregate SpySat contracts.

use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::shroud_refresh::update_object_sight_in_view;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::reconcile_active_vision_structures;
use crate::sim::world::sim_frame_upkeep::refresh_fog;
use crate::util::save_codec;

fn spy_sat_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=GASPYSAT\n1=GAGAP\n\
         [GASPYSAT]\nName=Spy Satellite\nSpySat=yes\nPowered=yes\nPower=-100\n\
         Strength=100\nCost=1000\nFoundation=1x1\n\
         [GAGAP]\nName=Gap Generator\nGapGenerator=yes\nGapRadiusInCells=3\n\
         Powered=yes\nPower=-100\nStrength=100\nCost=1000\nFoundation=1x1\n\
         [CombatDamage]\nPsychicRevealRadius=15\n",
    );
    RuleSet::from_ini(&ini).expect("GSI-04.18 rules")
}

fn fixture() -> (Simulation, RuleSet, InternedId) {
    let mut sim = Simulation::with_seed(0x418);
    sim.fog.set_width_for_test(24);
    sim.fog.set_height_for_test(24);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 10_000, 10));
    (sim, spy_sat_rules(), owner)
}

fn insert_structure(
    sim: &mut Simulation,
    stable_id: u64,
    owner: InternedId,
    type_name: &str,
    rx: u16,
) {
    let type_ref = sim.interner.intern(type_name);
    let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
        stable_id,
        rx,
        12,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    // These aggregate/map controls supply already-discovered providers.
    // Controlled campaign Houses require this retained +41B (508FCE).
    entity
        .seldom
        .discovery
        .set_discovered_by_current_house_for_test(true);
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(stable_id + 1));
    sim.substrate.entities.insert_pair((entity, hot));
    {
        let status = sim
            .substrate
            .entities
            .status_mut_for_test(stable_id)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status.lifecycle_mut_for_test().set_cell_marked_for_test(false);
    }
    sim.add_entity_occupancy(stable_id);
    // Unlimbo's House+0x68 append, which the SpySat scan walks.
    append_house_base_building_for_test(&sim.substrate, &mut sim.houses, stable_id);
}

fn insert_sight_unit(sim: &mut Simulation, stable_id: u64, owner: InternedId, rx: u16, ry: u16) {
    let type_ref = sim.interner.intern("GSI418SIGHT");
    let entity = GameEntity::new_at_frame_zero_for_test(
        stable_id,
        rx,
        ry,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Unit,
        0,
        3,
        false,
    );
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(stable_id + 1));
    sim.substrate.entities.insert_pair(entity);
    {
        let status = sim
            .substrate
            .entities
            .status_mut_for_test(stable_id)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status.lifecycle_mut_for_test().set_cell_marked_for_test(false);
    }
    sim.add_entity_occupancy(stable_id);
}

/// The sight reveal of the Unlimbo an inserted fixture stands for
/// (`0x006F6D27`), through the sight owner.
fn reveal_inserted_sight(sim: &mut Simulation, stable_id: u64) {
    update_object_sight_in_view(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        stable_id,
        0,
        None,
        &vision::VisionConfig::default(),
        None,
        UninitContext::default(),
    );
}

#[test]
fn spy_sat_passes_require_both_match_fog_and_an_opted_in_ruleset() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let (mut sim, stock, _) = fixture();
    let extended = RuleSet::from_ini(&IniFile::from_str("[General]\nSpySatPasses=yes\n")).unwrap();
    assert!(extended.general.spy_sat_passes && !stock.general.spy_sat_passes);
    for mode in [
        ScenarioGameMode::Skirmish,
        ScenarioGameMode::Lan,
        ScenarioGameMode::Wol,
        ScenarioGameMode::Campaign,
    ] {
        sim.session.set_game_mode(mode);
        sim.session.game_options_mut_for_test().fog_of_war = false;
        assert!(!sim.session.uses_spy_sat_passes(&extended));
        sim.session.game_options_mut_for_test().fog_of_war = true;
        assert!(!sim.session.uses_spy_sat_passes(&stock));
        assert_eq!(
            sim.session.uses_spy_sat_passes(&extended),
            mode != ScenarioGameMode::Campaign
        );
    }
}

#[test]
fn spy_sat_passes_share_one_orbit_and_drop_with_the_last_working_uplink() {
    use crate::map::playfield::PlayfieldBounds;
    use crate::sim::scenario_session::ScenarioGameMode;

    let (mut sim, mut rules, owner) = fixture();
    rules.general.spy_sat_passes = true;
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    sim.session.game_options_mut_for_test().fog_of_war = true;
    sim.session.set_current_house_for_test(Some(owner));
    sim.session.set_total_sim_ms_for_test(13_000);
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds {
        base: 12,
        off_fc: 0,
        off_100: 0,
        off_104: 12,
        off_108: 10,
    }));
    let other = sim.interner.intern("Other");
    for viewer in [owner, other] {
        sim.fog.set_ground_bits_for_test(viewer, 12, 12, 0x08);
    }
    let refresh = |sim: &mut Simulation| {
        sim.prepare_match_fog_view("Americans", &rules);
        sim.fog.satellite_pass(owner)
    };
    assert_eq!(refresh(&mut sim), None);
    insert_structure(&mut sim, 1, owner, "GASPYSAT", 4);
    reconcile_active_vision_structures(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
    );
    assert!(!sim.houses[&owner].spy_sat_active());
    assert!(!sim.fog.whole_map_revealed_for_owner(owner));
    let hash = sim.state_hash();
    let scan = refresh(&mut sim).expect("a powered uplink");
    assert!(sim.fog.is_cell_visible(owner, 12, 12));
    assert!(!sim.fog.is_cell_visible(other, 12, 12));
    assert!(!sim.fog.is_cell_revealed(owner, 11, 12));
    assert_eq!(sim.state_hash(), hash);
    let copy = sim.fog.presentation_copy(Some(owner), Default::default());
    assert_eq!(copy.satellite_pass(owner), Some(scan));
    let switched = sim.fog.presentation_copy(Some(other), copy);
    assert_eq!(switched.satellite_pass(other), None);
    assert!(!switched.is_cell_visible(other, 12, 12));
    assert_eq!(refresh(&mut sim), Some(scan));
    sim.session.set_total_sim_ms_for_test(17_000);
    refresh(&mut sim);
    assert!(!sim.fog.is_cell_visible(owner, 12, 12));
    assert!(sim.fog.is_cell_revealed(owner, 12, 12));
    sim.session.set_total_sim_ms_for_test(13_000);
    insert_structure(&mut sim, 2, owner, "GASPYSAT", 6);
    assert_eq!(refresh(&mut sim), Some(scan));
    sim.power_states
        .house_mut(owner)
        .set_total_drain_for_test(100);
    assert_eq!(refresh(&mut sim), None);
    assert!(!sim.fog.is_cell_visible(owner, 12, 12));
    sim.power_states
        .house_mut(owner)
        .set_total_output_for_test(100);
    assert_eq!(refresh(&mut sim), Some(scan));
    vision::publish_gap_generator_event(
        &mut sim.fog,
        &sim.house_alliances,
        owner,
        vision::GapGeneratorSource {
            stable_id: 0,
            owner: other,
            rx: 12,
            ry: 12,
            radius: 3,
        },
        true,
        false,
        &sim.interner,
        &Default::default(),
    );
    assert_eq!(sim.fog.unit_fog_light(owner, 12, 12), 0);
    for id in [1, 2] {
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);
        assert_eq!(refresh(&mut sim), (id == 1).then_some(scan));
    }
}

#[test]
fn gsi_04_18_spy_sat_latch_and_persisted_fog_are_hash_authority() {
    let (mut sim, _rules, owner) = fixture();
    let baseline = sim.state_hash();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_spy_sat_active_for_test(true);
    let latch_hash = sim.state_hash();
    assert_ne!(latch_hash, baseline);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_spy_sat_active_for_test(false);
    assert_eq!(sim.state_hash(), baseline);

    sim.fog.reveal_all_for_owner(owner);
    let revealed_hash = sim.state_hash();
    let gapper = sim.interner.intern("Soviet");
    crate::sim::vision::publish_gap_generator_event(
        &mut sim.fog,
        &sim.house_alliances,
        owner,
        crate::sim::vision::GapGeneratorSource {
            stable_id: 0,
            owner: gapper,
            rx: 12,
            ry: 12,
            radius: 3,
        },
        true,
        false,
        &sim.interner,
        &Default::default(),
    );
    assert_ne!(sim.state_hash(), revealed_hash);
}

#[test]
fn shroud_current_sight_world_collector_and_native_frame_restore() {
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, rules, owner) = fixture();
    let gapper = sim.interner.intern("Soviet");
    insert_structure(&mut sim, 1, gapper, "GAGAP", 12);
    sim.visit_building_operational_for_test(
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    insert_sight_unit(&mut sim, 2, owner, 12, 12);
    reveal_inserted_sight(&mut sim, 1);
    reveal_inserted_sight(&mut sim, 2);
    refresh_fog(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &vision::VisionConfig::default(),
        &rules,
    );
    reconcile_active_vision_structures(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
    );
    assert!(sim.fog.is_cell_visible(owner, 12, 12));
    assert!(!sim.fog.is_cell_gap_covered(owner, 12, 12));
    // Actual entity-source departure occurs after an early frame120 sweep:
    // the frame's object work Limbos the source, whose ReReveal leaves.
    sim.session.set_binary_frame_for_test(120);
    sim.advance_tick(&[], None, None, None, 67);
    release_object_sight_with_context(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        2,
        UninitContext::default(),
    );
    sim.substrate
        .entities
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    assert!(
        sim.fog.is_cell_revealed(owner, 12, 12),
        "current-pass departure waits for the next boundary"
    );
    reconcile_active_vision_structures(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
    );
    sim.uninit(1);
    reconcile_active_vision_structures(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
    ); // pending survives generator removal
    // Native Scenario deserialization resets only this RNG to Seed(0).
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "shroud-current-sight", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    assert_eq!(restored.state_hash(), hash);
    restored.restore_after_snapshot_load().unwrap();
    restored.session.set_binary_frame_for_test(239);
    restored.advance_tick(&[], None, None, None, 67);
    assert!(restored.fog.is_cell_revealed(owner, 12, 12));
    restored.advance_tick(&[], None, None, None, 67);
    assert!(
        !restored.fog.is_cell_revealed(owner, 12, 12),
        "frame240 consumes persisted pending conceal before object work"
    );
}

#[test]
fn shroud_current_sight_live_foot_timer_keeps_viewer_histories_and_snapshot() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
    use crate::sim::timer::CdTimer;
    let (mut sim, rules, a) = fixture();
    let b = sim.interner.intern("Alliance");
    let c = sim.interner.intern("Third");
    let reverse = sim.interner.intern("ReverseOnly");
    // Each viewer whose history is compared is a human player's client map.
    for house in [b, c, reverse] {
        sim.houses
            .register(HouseState::new(house, 0, None, true, 0, 10));
    }
    sim.house_alliances_mut_for_test()
        .entry("REVERSEONLY".into())
        .or_default()
        .insert("AMERICANS".into());
    let gapper = sim.interner.intern("Soviet");
    for (left, right) in [("Americans", "Alliance"), ("Alliance", "Americans")] {
        sim.house_alliances_mut_for_test()
            .entry(left.to_ascii_uppercase())
            .or_default()
            .insert(right.to_ascii_uppercase());
    }
    sim.fog.reveal_all_for_owner(b);
    sim.fog.reveal_all_for_owner(c);
    sim.fog.reveal_all_for_owner(reverse);
    insert_sight_unit(&mut sim, 2, a, 13, 13);
    {
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(2)
            .unwrap();
        status.set_in_playfield_for_test(true);
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
        loco.set_layer_for_test(MovementLayer::Air);
        // Keep the admitted high-flight height through the actual Process below.

        let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
        let mut flight = runtime.flight();
        // The kernel flies toward its own retained target height.
        flight.set_target_height_for_test(208);
        *runtime = runtime
            .clone()
            .with_phase_for_test(
                crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
            )
            .with_flight_for_test(flight);
        entity.locomotor = Some(loco);
    }
    Simulation::set_object_height_unmarked(&mut sim.substrate, &sim.map.resolved_terrain, 2, 208);
    update_object_sight_in_view(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        2,
        0,
        None,
        &vision::VisionConfig::default(),
        None,
        UninitContext::default(),
    );
    refresh_fog(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &vision::VisionConfig::default(),
        &rules,
    );
    insert_structure(&mut sim, 1, gapper, "GAGAP", 12);
    sim.visit_building_operational_for_test(
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    reconcile_active_vision_structures(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
    );
    // The fixture models native ReReveal before leaving, not a frame
    // discovering an absent source and inventing its lifecycle event.
    release_object_sight_with_context(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        2,
        UninitContext::default(),
    );
    sim.substrate
        .entities
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    refresh_fog(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &vision::VisionConfig::default(),
        &rules,
    );
    insert_structure(&mut sim, 3, gapper, "GAGAP", 12);
    sim.visit_building_operational_for_test(
        3,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    reconcile_active_vision_structures(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
    );
    sim.substrate
        .entities
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    // Re-entry is an explicit UpdateReveal event. Unchanged frames may
    // not resurrect a retained inactive250 cache.
    update_object_sight_in_view(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        2,
        0,
        None,
        &vision::VisionConfig::default(),
        None,
        UninitContext::default(),
    );
    refresh_fog(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &vision::VisionConfig::default(),
        &rules,
    );
    {
        let clocks = &mut sim
            .substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .sight_refresh_timers;
        clocks.reload(a, 104);
        clocks.reload(b, 119);
    }
    // Native Scenario deserialization resets only this RNG to Seed(0).
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash = sim.state_hash();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "foot-sight-timer", 0);
    let mut sim = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    assert_eq!(sim.state_hash(), hash);
    // Passive House and restore cannot consume either clock.
    reconcile_active_vision_structures(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .sight_refresh_timers
            .timer(a),
        CdTimer::started(104, 15)
    );
    sim.session.set_binary_frame_for_test(119);
    sim.set_logic_order_for_test(vec![2]);
    sim.advance_live_object_pass(
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .expect("fixture frame must complete");
    let clocks = &sim
        .substrate
        .entities
        .get(2)
        .unwrap()
        .seldom
        .sight_refresh_timers;
    assert_eq!(clocks.timer(a), CdTimer::started(119, 15));
    assert_eq!(clocks.timer(b), CdTimer::started(119, 15));
    assert_eq!(
        clocks.last_height(a),
        208,
        "only the due viewer sampled height"
    );
    assert_eq!(
        clocks.last_height(b),
        0,
        "the other viewer retains constructor264"
    );
    assert_eq!(clocks.last_height(c), 0);
    assert_eq!(clocks.last_height(reverse), 0);
    assert!(
        !clocks.has_timer_for_test(c),
        "nonallied viewer never borrows another viewer's countdown"
    );
    assert!(
        !clocks.has_timer_for_test(reverse),
        "reverse-only alliance must not consume source-house timer gate"
    );
    sim.fog.flush_pending_gap_conceal(120);
    assert!(
        sim.fog.is_cell_revealed(a, 12, 12),
        "due same-footprint release/admit canceled pending before frame120"
    );
    assert!(
        !sim.fog.is_cell_revealed(b, 12, 12),
        "not-due viewer retains original pending and conceals"
    );
    assert!(
        !sim.fog.is_cell_revealed(reverse, 12, 12),
        "reverse-only viewer's pending is not canceled by the timer event"
    );
    // A newly direct allied viewer still has its constructor-equivalent due
    // timer, even though other viewers reloaded on this same binary frame.
    for (left, right) in [("Americans", "Third"), ("Third", "Americans")] {
        sim.house_alliances_mut_for_test()
            .entry(left.to_ascii_uppercase())
            .or_default()
            .insert(right.to_ascii_uppercase());
    }
    let runtime = sim
        .substrate
        .entities
        .get_mut(2)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .jumpjet_runtime_mut()
        .unwrap();
    *runtime = runtime.clone().with_phase_for_test(
        crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
    );
    sim.refresh_high_flying_sight_before_process(
        2,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .sight_refresh_timers
            .timer(c),
        CdTimer::started(119, 15)
    );
    let clocks = &sim
        .substrate
        .entities
        .get(2)
        .unwrap()
        .seldom
        .sight_refresh_timers;
    // Process advanced the physical height after a's earlier sight visit.
    // The newly allied client samples that current height, not a's history.
    assert_eq!(clocks.last_height(c), 213);
    assert_eq!(clocks.last_height(a), 208);
    assert_eq!(clocks.last_height(b), 0);
    // The refresh admits the new ally's client map at that current height.
    let admission = sim
        .fog
        .sight_admission(2, c)
        .expect("the ally's map is admitted");
    assert!(admission.latched);
    assert_eq!(admission.origin, (13, 13, 213));
}

#[test]
fn shroud_current_sight_live_refresh_gates_preserve_or_reload_native_timer() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
    use crate::sim::timer::CdTimer;
    use crate::util::fixed_math::SimFixed;
    let (mut sim, _rules, owner) = fixture();
    // A live map: the reveal leaves test the stored playfield byte.
    sim.playfield_bounds = Some(crate::sim::arena_fixture::OPEN_PLAYFIELD);
    insert_sight_unit(&mut sim, 2, owner, 13, 13);
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Fly);
    loco.set_layer_for_test(MovementLayer::Air);
    loco.fly_runtime_mut()
        .unwrap()
        .set_current_speed_for_test(SimFixed::from_num(1));
    sim.substrate.entities.get_mut(2).unwrap().locomotor = Some(loco);
    Simulation::set_object_height_unmarked(&mut sim.substrate, &sim.map.resolved_terrain, 2, 207);
    sim.session.set_binary_frame_for_test(119);
    sim.refresh_high_flying_sight_before_process(
        2,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .sight_refresh_timers
            .timer(owner),
        CdTimer::started(0, 0),
        "height below208 rejects without touching the clock"
    );
    {
        let loco = sim
            .substrate
            .entities
            .get_mut(2)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        loco.fly_runtime_mut()
            .unwrap()
            .set_current_speed_for_test(SimFixed::from_num(0));
    }
    Simulation::set_object_height_unmarked(&mut sim.substrate, &sim.map.resolved_terrain, 2, 208);
    sim.refresh_high_flying_sight_before_process(
        2,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .sight_refresh_timers
            .timer(owner),
        CdTimer::started(0, 0),
        "Fly current speed zero rejects; commanded speed is irrelevant"
    );
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap()
        .set_current_speed_for_test(SimFixed::from_num(-1));
    // Membership is false: the admitted FootAI event calls leaves which reject,
    // then still reloads15. Native moving compares !=0, so negative speed admits.
    sim.refresh_high_flying_sight_before_process(
        2,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .sight_refresh_timers
            .timer(owner),
        CdTimer::started(119, 15)
    );
    assert!(sim.fog.sight_admissions_for_test().is_empty());
    sim.substrate
        .entities
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    sim.session.set_binary_frame_for_test(134);
    sim.refresh_high_flying_sight_before_process(
        2,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .sight_refresh_timers
            .timer(owner),
        CdTimer::started(119, 15),
        "temporary limbo preserves the due clock"
    );
    {
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(2)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status.set_in_playfield_for_test(true);
        entity.seldom.sight.stamp_type_sight(-1);
    }
    sim.refresh_high_flying_sight_before_process(
        2,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .sight_refresh_timers
            .timer(owner),
        CdTimer::started(134, 15)
    );
    assert!(
        sim.fog.sight_admissions_for_test()[&(2, owner)]
            .cells
            .is_empty(),
        "a nonzero negative Type Sight still admits the source latch"
    );
}

#[test]
fn shroud_current_sight_spy_sat_event_preserves_registration_order_and_restore() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/shroud_current_sight.json",
    ))
    .unwrap();
    for gap_first in [false, true] {
        let (mut sim, rules, owner) = fixture();
        sim.session.set_current_house_for_test(Some(owner));
        let gapper = sim.interner.intern("Soviet");
        let (source, first_gap) = if gap_first { (2, 1) } else { (1, 2) };
        insert_sight_unit(&mut sim, source, owner, 12, 12);
        // The supplied reveal/release history represents the native current
        // player's discovered source (4ADCD0's50B6F0/+41B Human arm).
        sim.substrate
            .entities
            .get_mut(source)
            .unwrap()
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(true);
        update_object_sight_in_view(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            source,
            0,
            None,
            &vision::VisionConfig::default(),
            None,
            UninitContext::default(),
        );
        refresh_fog(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &vision::VisionConfig::default(),
            &rules,
        );
        insert_structure(&mut sim, first_gap, gapper, "GAGAP", 12);
        sim.visit_building_operational_for_test(
            first_gap,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        reconcile_active_vision_structures(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
        );
        // The fixture models native ReReveal before leaving, not a frame
        // discovering an absent source and inventing its lifecycle event.
        release_object_sight_with_context(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            source,
            UninitContext::default(),
        );
        sim.substrate
            .entities
            .status_mut_for_test(source)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);
        refresh_fog(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &vision::VisionConfig::default(),
            &rules,
        );
        insert_structure(&mut sim, 3, gapper, "GAGAP", 12);
        sim.visit_building_operational_for_test(
            3,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        reconcile_active_vision_structures(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
        );
        sim.substrate
            .entities
            .status_mut_for_test(source)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        // Re-entry is an explicit UpdateReveal event. Unchanged frames may
        // not resurrect a retained inactive250 cache.
        update_object_sight_in_view(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            source,
            0,
            None,
            &vision::VisionConfig::default(),
            None,
            UninitContext::default(),
        );
        refresh_fog(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &vision::VisionConfig::default(),
            &rules,
        );
        // Actual House transition invokes the map bracket before577A changes.
        // This uplink's own sight is outside the observed cell.
        insert_structure(&mut sim, 4, owner, "GASPYSAT", 2);
        reconcile_active_vision_structures(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
        );
        assert!(sim.houses[&owner].spy_sat_active());
        assert!(
            !sim.fog.whole_map_revealed_for_owner(owner),
            "successful gap readmission clears House240 after the map reveal; SpySat577A stays active"
        );
        let case_name = if gap_first {
            "spysat_gap_before_source"
        } else {
            "spysat_source_before_gaps"
        };
        let expected = native["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"] == case_name)
            .unwrap()["observations"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["shrouded"]
            .as_u64()
            .unwrap()
            == 0;
        sim.fog.flush_pending_gap_conceal(120);
        assert_eq!(
            sim.fog.is_cell_revealed(owner, 12, 12),
            expected,
            "original {case_name}"
        );
        for _ in 0..2 {
            reconcile_active_vision_structures(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &mut sim.map.native_allocated_cell_cursor,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                &rules,
            );
            assert_eq!(
                sim.fog.is_cell_revealed(owner, 12, 12),
                expected,
                "repeat House is not another577D90 map event"
            );
        }
        // Native Scenario deserialization resets only this RNG to Seed(0).
        sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let hash = sim.state_hash();
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "spysat-map-latch", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        assert_eq!(restored.state_hash(), hash);
        restored.restore_after_snapshot_load().unwrap();
        reconcile_active_vision_structures(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.sound_events,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.map.path_grid,
            &restored.map.resolved_terrain,
            &mut restored.map.native_allocated_cell_cursor,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            &rules,
        );
        assert_eq!(
            restored.fog.is_cell_revealed(owner, 12, 12),
            expected,
            "restore retains Map240 and cannot replay activation"
        );
        restored
            .substrate
            .entities
            .status_mut_for_test(4)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);
        reconcile_active_vision_structures(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.sound_events,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.map.path_grid,
            &restored.map.resolved_terrain,
            &mut restored.map.native_allocated_cell_cursor,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            &rules,
        );
        assert!(!restored.houses[&owner].spy_sat_active());
        assert!(!restored.fog.whole_map_revealed_for_owner(owner));
        assert!(
            !restored.fog.is_cell_revealed(owner, 23, 23),
            "actual loss executes reset; passive House did not"
        );
    }
}

#[test]
fn shroud_current_sight_spy_sat_replays_allied_buildings_but_not_mobile_admissions() {
    for building in [false, true] {
        let (mut sim, rules, viewer) = fixture();
        let ally = sim.interner.intern("Alliance");
        let hostile = sim.interner.intern("Soviet");
        sim.house_alliances_mut_for_test()
            .entry("ALLIANCE".into())
            .or_default()
            .insert("AMERICANS".into());
        sim.house_alliances_mut_for_test()
            .entry("AMERICANS".into())
            .or_default()
            .insert("ALLIANCE".into());
        sim.fog.mark_visible_for_owner(viewer, 0, 0);
        if building {
            insert_structure(&mut sim, 1, ally, "GSI418SIGHT", 12);
        } else {
            insert_sight_unit(&mut sim, 1, ally, 12, 12);
        }
        reveal_inserted_sight(&mut sim, 1);
        refresh_fog(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &vision::VisionConfig::default(),
            &rules,
        );
        let admission = sim.fog.sight_admissions_for_test()[&(1, viewer)].clone();
        insert_structure(&mut sim, 2, hostile, "GAGAP", 12);
        sim.visit_building_operational_for_test(
            2,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        reconcile_active_vision_structures(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
        );
        assert!(sim.fog.is_cell_visible(viewer, 12, 12));
        insert_structure(&mut sim, 3, viewer, "GASPYSAT", 2);
        reconcile_active_vision_structures(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
        );
        //4ADEE0/4ADCD0 replay the directional allied Building arm only.
        //Untouched mobile latch survives, but577D90 overwrote its raw counter;
        //the later Gap callback therefore conceals that viewer's cell.
        assert_eq!(sim.fog.is_cell_revealed(viewer, 12, 12), building);
        assert_eq!(sim.fog.sight_admissions_for_test()[&(1, viewer)], admission);
        for _ in 0..2 {
            refresh_fog(
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &mut sim.reveal_viewers,
                &sim.map.path_grid,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                &vision::VisionConfig::default(),
                &rules,
            );
            reconcile_active_vision_structures(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &mut sim.map.native_allocated_cell_cursor,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                &rules,
            );
            assert_eq!(
                sim.fog.is_cell_revealed(viewer, 12, 12),
                building,
                "unchanged allied mobile admission must not reopen after the bulk overwrite"
            );
            assert_eq!(sim.fog.is_cell_visible(viewer, 12, 12), building);
        }
        let bytes = save_codec::serialize(&sim.fog).unwrap();
        sim.fog = save_codec::deserialize(&bytes).unwrap();
        refresh_fog(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &vision::VisionConfig::default(),
            &rules,
        );
        reconcile_active_vision_structures(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
        );
        assert_eq!(sim.fog.is_cell_revealed(viewer, 12, 12), building);
        assert_eq!(sim.fog.sight_admissions_for_test()[&(1, viewer)], admission);
    }
}

/// `MapClass::Reset_Shroud @ 0x00577AB0`, as the Darkness crate and a spy in
/// a radar building ask it, runs the same callbacks as the Spy Satellite's
/// loss. The house's own objects and its allies' buildings see again, the
/// rest of the map is shrouded, and the map-clear byte is cleared.
#[test]
fn reset_shroud_replays_own_sight_and_allied_buildings() {
    let (mut sim, rules, viewer) = fixture();
    sim.session.set_current_house_for_test(Some(viewer));
    let ally = sim.interner.intern("Alliance");
    sim.house_alliances_mut_for_test()
        .entry("ALLIANCE".into())
        .or_default()
        .insert("AMERICANS".into());
    sim.house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("ALLIANCE".into());
    insert_sight_unit(&mut sim, 1, viewer, 4, 4);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .discovery
        .set_discovered_by_current_house_for_test(true);
    insert_structure(&mut sim, 2, ally, "GSI418SIGHT", 18);
    reveal_inserted_sight(&mut sim, 1);
    reveal_inserted_sight(&mut sim, 2);
    refresh_fog(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &vision::VisionConfig::default(),
        &rules,
    );
    assert!(sim.fog.is_cell_visible(viewer, 18, 12));
    sim.house_maps().set_explored(viewer, true, &rules);
    assert!(sim.houses[&viewer].map_is_clear());
    assert!(sim.fog.is_cell_revealed(viewer, 23, 23));

    sim.house_maps().set_explored(viewer, false, &rules);

    assert!(!sim.houses[&viewer].map_is_clear());
    assert!(!sim.fog.is_cell_revealed(viewer, 23, 23));
    assert!(sim.fog.is_cell_visible(viewer, 4, 4), "its own unit");
    assert!(
        sim.fog.is_cell_visible(viewer, 18, 12),
        "its ally's building"
    );
}
