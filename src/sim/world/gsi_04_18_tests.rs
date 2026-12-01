//! Focused GSI-04.18 persisted-shroud and aggregate SpySat contracts.

use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::components::BuildingUp;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::world::shroud_refresh::reset_shroud_for_owner;
use crate::sim::world::shroud_refresh::reveal_map_for_owner;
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

/// A charged Psychic Reveal for `owner`: Launch case 11 runs only for a
/// charged Super (`+0x6F`, `0x006CD70C`).
fn charge_psychic_reveal(sim: &mut Simulation, owner: InternedId) -> InternedId {
    crate::sim::superweapon::chronosphere_tests::charge_super(sim, owner, "PsychicRevealSpecial")
}

fn insert_structure(
    sim: &mut Simulation,
    stable_id: u64,
    owner: InternedId,
    type_name: &str,
    rx: u16,
) {
    let type_ref = sim.interner.intern(type_name);
    let mut entity = GameEntity::new_at_frame_zero_for_test(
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
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(false);
    // These aggregate/map controls supply already-discovered providers.
    // Controlled campaign Houses require this retained +41B (508FCE).
    entity
        .seldom
        .discovery
        .set_discovered_by_current_house_for_test(true);
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(stable_id + 1));
    sim.substrate.entities.insert(entity);
    sim.add_entity_occupancy(stable_id);
    // Unlimbo's House+0x68 append, which the SpySat scan walks.
    append_house_base_building_for_test(&sim.substrate, &mut sim.houses, stable_id);
}

fn insert_sight_unit(sim: &mut Simulation, stable_id: u64, owner: InternedId, rx: u16, ry: u16) {
    let type_ref = sim.interner.intern("GSI418SIGHT");
    let mut entity = GameEntity::new_at_frame_zero_for_test(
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
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(false);
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(stable_id + 1));
    sim.substrate.entities.insert(entity);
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

fn set_missions(entity: &mut GameEntity, current: MissionId, queued: MissionId) {
    entity.mission.apply_test_fixture(MissionTestFixture {
        current,
        suspended: MissionId::NONE,
        queued,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
}

fn take_centered_cues(rules: &RuleSet, sim: &mut Simulation) -> Vec<String> {
    sim.sound_events
        .take_for_test()
        .into_iter()
        .filter_map(|event| match event {
            SimSoundEvent::VocCentered { sound_id } => Some(sound_id.name_in(rules).to_string()),
            // Canonical UnInit also retires this object's retained loop owner.
            SimSoundEvent::GattlingLoopRelease { .. } => None,
            other => panic!("unexpected uplink output {other:?}"),
        })
        .collect()
}

/// House508F60 calls the registered Rules220/224 cue only after its aggregate
/// map callback and latch change. This exercises the production owners, not
/// individual Building gain/loss notifications.
#[test]
fn gsi_04_18_local_uplink_edges_emit_registered_centered_cues() {
    let (mut sim, mut rules, owner) = fixture();
    sim.session.set_current_house_for_test(Some(owner));
    let references = IniFile::from_str(
        "[AudioVisual]\nSpySatActivationSound=Online\nSpySatDeactivationSound=Offline\n",
    );
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=Online\n1=Offline\n",
    ));
    rules.bind_type_sound_references(&references, &sounds);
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
    assert!(take_centered_cues(&rules, &mut sim).is_empty());
    insert_structure(&mut sim, 1, owner, "GASPYSAT", 6);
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
    assert!(sim.houses[&owner].spy_sat_active() && sim.houses[&owner].map_is_clear());
    assert!(sim.fog.is_cell_revealed(owner, 23, 23));
    assert_eq!(take_centered_cues(&rules, &mut sim), ["Online"]);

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
    insert_structure(&mut sim, 2, owner, "GASPYSAT", 8);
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
    );
    assert!(
        take_centered_cues(&rules, &mut sim).is_empty(),
        "one surviving provider retains the aggregate"
    );

    sim.uninit(2);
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
    assert!(!sim.houses[&owner].spy_sat_active() && !sim.houses[&owner].map_is_clear());
    assert!(!sim.fog.is_cell_revealed(owner, 23, 23));
    assert_eq!(take_centered_cues(&rules, &mut sim), ["Offline"]);
    insert_structure(&mut sim, 3, owner, "GASPYSAT", 10);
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
    assert_eq!(take_centered_cues(&rules, &mut sim), ["Online"]);

    // Shared crate/infiltration map callbacks are not SpySat aggregate edges.
    reset_shroud_for_owner(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        owner,
        &rules,
    );
    reveal_map_for_owner(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        owner,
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
    assert!(take_centered_cues(&rules, &mut sim).is_empty());
}

#[test]
fn gsi_04_18_remote_unbound_and_retained_active_uplinks_are_silent() {
    let (mut sim, mut rules, owner) = fixture();
    let references = IniFile::from_str(
        "[AudioVisual]\nSpySatActivationSound=Online\nSpySatDeactivationSound=Offline\n",
    );
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=Online\n1=Offline\n",
    ));
    rules.bind_type_sound_references(&references, &sounds);
    insert_structure(&mut sim, 1, owner, "GASPYSAT", 6);
    let viewer = sim.interner.intern("OtherHuman");
    sim.houses
        .register(HouseState::new(viewer, 1, None, true, 10_000, 10));
    sim.session.set_current_house_for_test(Some(viewer));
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
        take_centered_cues(&rules, &mut sim).is_empty(),
        "human remote House is not PlayerPtr"
    );
    sim.session.set_current_house_for_test(Some(owner));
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
    assert!(
        take_centered_cues(&rules, &mut sim).is_empty(),
        "retained active state does not replay the gain"
    );

    // Missing fixed-catalog references suppress audio, not map/latch effects.
    let rules = spy_sat_rules();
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
    );
    assert!(!sim.houses[&owner].spy_sat_active());
    insert_structure(&mut sim, 2, owner, "GASPYSAT", 8);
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
    assert!(take_centered_cues(&rules, &mut sim).is_empty());
}

#[test]
fn gsi_04_18_spy_sat_candidate_is_independent_of_low_or_offline_power() {
    let (mut sim, rules, owner) = fixture();
    insert_structure(&mut sim, 1, owner, "GASPYSAT", 6);
    let power = sim
        .power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default();
    power.set_is_low_power_for_test(true);
    power.start_blackout(sim.session.binary_frame(), 30);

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
    assert!(sim.houses[&owner].map_is_clear());
    assert!(sim.fog.is_cell_revealed(owner, 23, 23));
}

#[test]
fn gsi_04_18_sale_waits_for_the_next_house_rung_before_reshrouding() {
    let (mut sim, mut rules, owner) = fixture();
    rules.set_buildup_control_for_test("GASPYSAT", [0, 25, 2]);
    insert_structure(&mut sim, 1, owner, "GASPYSAT", 6);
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
    assert!(sim.fog.is_cell_revealed(owner, 23, 23));

    assert!(crate::sim::production::sell_building_now_for_test(
        &mut sim, &rules, 1
    ));
    assert!(sim.houses[&owner].spy_sat_active());
    assert!(sim.houses[&owner].map_is_clear());
    assert!(
        sim.fog.is_cell_revealed(owner, 23, 23),
        "EventClass sale must not bypass the earlier House-rung aggregate scan"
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
    assert!(!sim.houses[&owner].spy_sat_active());
    assert!(!sim.houses[&owner].map_is_clear());
    assert!(!sim.fog.is_cell_revealed(owner, 23, 23));
}

#[test]
fn gsi_04_18_first_warping_candidate_blocks_later_uplink_but_selling_is_skipped() {
    let (mut sim, rules, owner) = fixture();
    insert_structure(&mut sim, 1, owner, "GASPYSAT", 6);
    insert_structure(&mut sim, 2, owner, "GASPYSAT", 8);
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .install_building_up(BuildingUp::completing_in_ticks(20, 0), 0);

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
    assert!(sim.houses[&owner].map_is_clear());

    // BeingWarpedOut (`+0x270`): a Temporal chain's head.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(2));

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
    assert!(!sim.houses[&owner].map_is_clear());

    let selling = MissionId::from_known(MissionType::Selling);
    set_missions(
        sim.substrate.entities.get_mut(1).unwrap(),
        MissionId::NONE,
        selling,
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
    assert!(
        sim.houses[&owner].spy_sat_active(),
        "queued Selling skips the first uplink, and BuildingUp does not exclude the second"
    );

    set_missions(
        sim.substrate.entities.get_mut(1).unwrap(),
        selling,
        MissionId::NONE,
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
    assert!(
        sim.houses[&owner].spy_sat_active(),
        "current Selling also skips to the later eligible uplink"
    );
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
    crate::sim::vision::apply_gap_generators(
        &mut sim.fog,
        &sim.house_alliances,
        &[(gapper, 12, 12, 3)],
        &sim.interner,
    );
    assert_ne!(sim.state_hash(), revealed_hash);
}

#[test]
fn shroud_current_sight_world_collector_and_native_frame_restore() {
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, rules, owner) = fixture();
    let gapper = sim.interner.intern("Soviet");
    insert_structure(&mut sim, 1, gapper, "GAGAP", 12);
    sim.visit_building_operational(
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
        .get_mut(2)
        .unwrap()
        .lifecycle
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
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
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
fn shroud_current_sight_new_generator_identity_consumes_pending() {
    let (mut sim, rules, owner) = fixture();
    let gapper = sim.interner.intern("Soviet");
    insert_structure(&mut sim, 1, gapper, "GAGAP", 12);
    sim.visit_building_operational(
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
        .get_mut(2)
        .unwrap()
        .lifecycle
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
    assert!(
        sim.fog.is_cell_revealed(owner, 12, 12),
        "same generator is materialized twice, not activated twice"
    );
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "gap-admissions", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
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
    assert!(
        restored.fog.is_cell_revealed(owner, 12, 12),
        "restored admission must not become a fresh native write"
    );
    // Same owner/geometry, different stable identity: replacement is a new write.
    restored.uninit(1);
    insert_structure(&mut restored, 3, gapper, "GAGAP", 12);
    restored.visit_building_operational(
        3,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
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
    assert!(!restored.fog.is_cell_revealed(owner, 12, 12));
}

#[test]
fn shroud_current_sight_psychic_under_existing_gap_waits_for_native_boundary() {
    let (mut sim, rules, owner) = fixture();
    let gapper = sim.interner.intern("Soviet");
    let sw = charge_psychic_reveal(&mut sim, owner);
    sim.fog.reveal_all_for_owner(owner);
    insert_structure(&mut sim, 1, gapper, "GAGAP", 12);
    sim.visit_building_operational(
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
    assert!(!sim.fog.is_cell_revealed(owner, 12, 12));
    assert!(crate::sim::superweapon::psychic_reveal::launch(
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
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.super_weapons,
        &sim.trigger_runtime,
        &rules,
        owner,
        12,
        12,
        sw
    ));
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
    assert!(sim.fog.is_cell_revealed(owner, 12, 12));
    assert!(!sim.fog.is_cell_gap_covered(owner, 12, 12));
    sim.session.set_binary_frame_for_test(119);
    sim.advance_tick(&[], None, None, None, 67);
    assert!(sim.fog.is_cell_revealed(owner, 12, 12));
    sim.advance_tick(&[], None, None, None, 67);
    assert!(!sim.fog.is_cell_revealed(owner, 12, 12));
}

#[test]
fn shroud_current_sight_fresh_direct_allied_psychic_reaches_authoritative_view() {
    let (mut sim, rules, a) = fixture();
    let b = sim.interner.intern("Alliance");
    let c = sim.interner.intern("Soviet");
    let gapper = sim.interner.intern("Neutral");
    let sw = charge_psychic_reveal(&mut sim, a);
    charge_psychic_reveal(&mut sim, b);
    for (left, right) in [
        ("AMERICANS", "ALLIANCE"),
        ("ALLIANCE", "AMERICANS"),
        ("ALLIANCE", "SOVIET"),
        ("SOVIET", "ALLIANCE"),
    ] {
        sim.house_alliances_mut_for_test()
            .entry(left.into())
            .or_default()
            .insert(right.into());
    }
    // Match the production alliance authority and its fog projection.
    for owner in [a, b, c] {
        sim.fog.reveal_all_for_owner(owner);
    }
    insert_structure(&mut sim, 1, gapper, "GAGAP", 12);
    sim.visit_building_operational(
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
    assert!(!sim.fog.is_cell_revealed(a, 12, 12));
    assert!(crate::sim::superweapon::psychic_reveal::launch(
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
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.super_weapons,
        &sim.trigger_runtime,
        &rules,
        a,
        12,
        12,
        sw
    ));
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
    assert!(sim.fog.is_cell_revealed(b, 12, 12));
    assert!(
        !sim.fog.is_cell_revealed(c, 12, 12),
        "A's fresh reveal may reach B, never B's ally C"
    );
    assert!(crate::sim::superweapon::psychic_reveal::launch(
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
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.super_weapons,
        &sim.trigger_runtime,
        &rules,
        b,
        12,
        12,
        sw
    ));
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
    assert!(
        sim.fog.is_cell_revealed(a, 12, 12),
        "fresh direct ally mapping opens the current gap"
    );
    assert!(!sim.fog.is_cell_gap_covered(a, 12, 12));
    sim.fog.flush_pending_gap_conceal(120);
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
    );
    assert!(!sim.fog.is_cell_revealed(a, 12, 12));
    assert!(crate::sim::superweapon::psychic_reveal::launch(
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
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.super_weapons,
        &sim.trigger_runtime,
        &rules,
        b,
        12,
        12,
        sw
    ));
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
    assert!(
        sim.fog.is_cell_revealed(a, 12, 12),
        "fresh direct ally mapping also reaches retained post-gap knowledge authority"
    );
}

#[test]
fn shroud_current_sight_psychic_never_gapped_and_mixed_views_are_nontransitive() {
    for with_gap in [false, true] {
        let (mut sim, rules, a) = fixture();
        let b = sim.interner.intern("Alliance");
        let c = sim.interner.intern("Soviet");
        let gapper = sim.interner.intern("Neutral");
        // Each compared view is a human player's client map.
        for house in [b, c] {
            sim.houses
                .register(HouseState::new(house, 0, None, true, 0, 10));
        }
        let sw = charge_psychic_reveal(&mut sim, a);
        for (left, right) in [
            ("AMERICANS", "ALLIANCE"),
            ("ALLIANCE", "AMERICANS"),
            ("ALLIANCE", "SOVIET"),
            ("SOVIET", "ALLIANCE"),
        ] {
            sim.house_alliances_mut_for_test()
                .entry(left.into())
                .or_default()
                .insert(right.into());
        }
        // Match the production alliance authority and its fog projection.
        for owner in [a, b, c] {
            sim.fog.mark_visible_for_owner(owner, 0, 0);
        }
        if with_gap {
            insert_structure(&mut sim, 1, gapper, "GAGAP", 12);
            sim.visit_building_operational(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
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
        assert!(crate::sim::superweapon::psychic_reveal::launch(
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
            &mut sim.sound_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.super_weapons,
            &sim.trigger_runtime,
            &rules,
            a,
            16,
            12,
            sw
        ));
        for _ in 0..3 {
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
            for x in [12, 20] {
                assert!(sim.fog.is_cell_revealed(b, x, 12));
                assert!(sim.fog.is_cell_visible(b, x, 12));
            }
            for x in [12, 20] {
                assert!(
                    !sim.fog.is_cell_revealed(c, x, 12),
                    "with_gap={with_gap},cell={x}: derived B knowledge is never a fresh B source"
                );
                assert!(!sim.fog.is_cell_visible(c, x, 12));
            }
        }
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "viewer-knowledge", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        assert!(!restored.fog.is_cell_revealed(c, 20, 12));
        assert!(restored.fog.is_cell_revealed(b, 20, 12));
    }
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
        let entity = sim.substrate.entities.get_mut(2).unwrap();
        entity.set_in_playfield(true);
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
    sim.visit_building_operational(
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
        .get_mut(2)
        .unwrap()
        .lifecycle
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
    sim.visit_building_operational(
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
        .get_mut(2)
        .unwrap()
        .lifecycle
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
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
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
    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        vec![2],
    );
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
    *sim.playfield_bounds = Some(crate::sim::arena_fixture::OPEN_PLAYFIELD);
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
        .get_mut(2)
        .unwrap()
        .lifecycle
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
        let entity = sim.substrate.entities.get_mut(2).unwrap();
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.set_in_playfield(true);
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
        sim.visit_building_operational(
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
            .get_mut(source)
            .unwrap()
            .lifecycle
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
        sim.visit_building_operational(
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
            .get_mut(source)
            .unwrap()
            .lifecycle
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
        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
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
            .get_mut(4)
            .unwrap()
            .lifecycle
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
        sim.visit_building_operational(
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
        *sim.fog = save_codec::deserialize(&bytes).unwrap();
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
    reveal_map_for_owner(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        viewer,
        &rules,
    );
    assert!(sim.houses[&viewer].map_is_clear());
    assert!(sim.fog.is_cell_revealed(viewer, 23, 23));

    reset_shroud_for_owner(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        viewer,
        &rules,
    );

    assert!(!sim.houses[&viewer].map_is_clear());
    assert!(!sim.fog.is_cell_revealed(viewer, 23, 23));
    assert!(sim.fog.is_cell_visible(viewer, 4, 4), "its own unit");
    assert!(
        sim.fog.is_cell_visible(viewer, 18, 12),
        "its ally's building"
    );
}

/// Reveal `0x00577D90` stores `+0x241` for any house but changes only
/// PlayerPtr's shroud (`0x00577DB6..0x00577DC0`): a computer house's map
/// reveal sets its byte and opens no plane; the player's reveals its map.
#[test]
fn a_computer_houses_map_reveal_opens_no_plane() {
    let (mut sim, rules, owner) = fixture();
    let computer = sim.interner.intern("Soviet");
    sim.houses
        .register(HouseState::new(computer, 1, None, false, 0, 10));
    reveal_map_for_owner(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        computer,
        &rules,
    );
    assert!(sim.houses[&computer].map_is_clear());
    assert!(!sim.fog.by_owner().contains_key(&computer));
    reveal_map_for_owner(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        owner,
        &rules,
    );
    assert!(sim.fog.is_cell_revealed(owner, 23, 23));
}
