//! Original-backed operational publication through the actual world owners.
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
use crate::sim::vision;
use crate::sim::world::gap_generator::gap_operational_state;
use crate::sim::world::shroud_refresh::admit_alliance_sight;
use crate::sim::world::shroud_refresh::release_alliance_sight;
use crate::sim::world::shroud_refresh::reset_shroud_for_owner;
use crate::sim::world::shroud_refresh::reveal_map_for_owner;
use crate::sim::world::shroud_refresh::update_object_sight_in_view;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::reconcile_active_vision_structures;
use crate::sim::world::sim_frame_upkeep::refresh_fog;
use crate::sim::{combat::Health, game_entity::GameEntity, house_state::HouseState};

fn fixture() -> (Simulation, RuleSet, InternedId, InternedId, InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n0=SIGHT\n[AircraftTypes]\n\
         [BuildingTypes]\n0=GAGAP\n1=POWER\n2=GASPYSAT\n\
         [Warheads]\n0=WH\n[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Clear]\nBuildable=yes\n\
         [SIGHT]\nStrength=100\nSight=3\nSpeed=0\n\
         [GAGAP]\nGapGenerator=yes\nGapRadiusInCells=10\nPowered=yes\nPower=-100\nStrength=100\nFoundation=1x1\n\
         [POWER]\nPower=200\nStrength=100\nFoundation=1x1\n\
         [GASPYSAT]\nSpySat=yes\nStrength=100\nFoundation=1x1\n",
    )).unwrap();
    let mut sim = Simulation::with_seed(0x143);
    sim.fog.set_width_for_test(32);
    sim.fog.set_height_for_test(32);
    let a = sim.interner.intern("Americans");
    let b = sim.interner.intern("Soviet");
    let c = sim.interner.intern("Third");
    for owner in [a, b, c] {
        sim.houses.register(HouseState::new(
            owner,
            owner.index() as u8,
            None,
            true,
            10_000,
            10,
        ));
    }
    (sim, rules, a, b, c)
}

fn insert(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    owner: InternedId,
    name: &str,
    x: u16,
    y: u16,
) {
    let kind = if name == "SIGHT" {
        EntityCategory::Unit
    } else {
        EntityCategory::Structure
    };
    let ty = sim.interner.intern(name);
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        id,
        x,
        y,
        0,
        0,
        owner,
        Health::new(100),
        ty,
        kind,
        0,
        3,
        false,
    );
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(false);
    entity.set_in_playfield(true);
    if name == "SIGHT" {
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
        loco.set_layer_for_test(MovementLayer::Air);
        entity.position.set_exact_z_leptons_for_test(Some(208));

        // The kernel target height is left unset on purpose: the corpus outcome
        // below holds only while the kernel is not holding the unit at 208.
        let runtime = loco.jumpjet_runtime_mut().expect("jumpjet runtime");
        *runtime = runtime.clone().with_phase_for_test(
            crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD,
        );
        entity.locomotor = Some(loco);
    }
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(id + 1));
    sim.substrate.entities.insert(entity);
    // Building Unlimbo's House+0x68 append, which the SpySat scan walks.
    if kind == EntityCategory::Structure {
        append_house_base_building_for_test(&sim.substrate, &mut sim.houses, id);
    }
    // Occupancy can discover a Building immediately on a revealed cell, so
    // bind the same Rules that its Type registry lookup requires.
    let _ = sim.mark_entity_put(id, UninitContext::new(rules));
    if kind == EntityCategory::Structure {
        // Supply a discovered Building prior for these operational/map controls;
        // the actual campaign discovery admission is tested separately.
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(true);
    }
}

fn power(sim: &mut Simulation, rules: &RuleSet) {
    crate::sim::power_system::tick_power_states(
        &mut sim.power_states,
        &mut sim.substrate.entities,
        rules,
        &sim.interner,
        sim.session.binary_frame(),
    );
}

fn damage(sim: &mut Simulation, rules: &RuleSet, id: u64, amount: i32) {
    let wh = sim.interner.intern("WH");
    sim.commit_direct_damage_receiver(
        rules,
        None,
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            amount,
            0,
            0,
            None,
            wh,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
        &mut crate::sim::world::FrameEffects::default(),
    );
}

fn refresh(sim: &mut Simulation, rules: &RuleSet) {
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
        rules,
    );
}

fn defeat_local_viewer(
    sim: &mut Simulation,
    rules: &RuleSet,
    defeated: InternedId,
    alive: InternedId,
    gap_owner: InternedId,
) {
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().short_game = false;
    sim.session.set_current_house_for_test(Some(defeated));
    sim.session.set_binary_frame_for_test(1);
    for (owner, buildings, units) in [(defeated, 0, 0), (alive, 0, 1), (gap_owner, 2, 1)] {
        let house = sim.houses.get_mut(&owner).unwrap();
        house
            .tracking_mut_for_test()
            .set_buildings_for_test(buildings);
        house
            .tracking_mut_for_test()
            .set_active_units_for_test(units);
    }
    sim.check_defeat(Some(rules), None);
    assert!(sim.houses[&defeated].is_defeated());
    assert!(!sim.houses[&alive].is_defeated());
    assert!(!sim.houses[&gap_owner].is_defeated());
    assert!(sim.fog.whole_map_revealed_for_owner(defeated));
}

#[test]
fn defeated_gap_viewer_keeps_old_counter_and_suppresses_new_hostile_gaps() {
    let (mut sim, rules, defeated, alive, gap_owner) = fixture();
    let gap_count = |sim: &Simulation, viewer, cell: (u16, u16)| {
        let index = usize::from(cell.1) * usize::from(sim.fog.width()) + usize::from(cell.0);
        sim.fog.by_owner()[&viewer].shroud_knowledge_raw()[index].gap_counter()
    };

    insert(&mut sim, &rules, 1, gap_owner, "GAGAP", 12, 12);
    insert(&mut sim, &rules, 2, gap_owner, "POWER", 16, 12);
    insert(&mut sim, &rules, 4, alive, "SIGHT", 30, 30);
    insert(&mut sim, &rules, 5, gap_owner, "SIGHT", 29, 29);
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 1);
    assert_eq!(gap_count(&sim, alive, (12, 12)), 1);

    defeat_local_viewer(&mut sim, &rules, defeated, alive, gap_owner);
    assert!(sim.fog.has_ground_bits(defeated, 12, 12));
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 1);

    assert!(sim.go_building_offline(1, &rules, &mut FrameEffects::default()));
    // GoOffline removes immediately; Building Update samples the off edge
    // before the following online edge can publish another CreateGap.
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert_eq!(sim.fog.gap_sources()[&defeated].len(), 1);
    assert!(sim.fog.gap_sources()[&alive].is_empty());
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 1);
    assert_eq!(gap_count(&sim, alive, (12, 12)), 0);
    assert!(sim.fog.has_ground_bits(defeated, 12, 12));
    assert!(!sim.fog.has_ground_bits(alive, 12, 12));

    assert!(sim.go_building_online(1, &rules, &mut FrameEffects::default()));
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 1);
    assert_eq!(gap_count(&sim, alive, (12, 12)), 1);

    insert(&mut sim, &rules, 3, gap_owner, "GAGAP", 20, 20);
    power(&mut sim, &rules);
    sim.visit_building_operational(3, &rules, None, &mut FrameEffects::default());
    refresh(&mut sim, &rules);
    assert_eq!(gap_count(&sim, defeated, (20, 20)), 0);
    assert_eq!(gap_count(&sim, alive, (20, 20)), 1);
    assert!(!sim.fog.is_cell_gap_covered(defeated, 20, 20));
    assert!(sim.fog.is_cell_gap_covered(alive, 20, 20));
    assert!(sim.fog.has_ground_bits(defeated, 20, 20));
    assert!(!sim.fog.has_ground_bits(alive, 20, 20));
}

#[test]
fn defeated_gap_viewer_does_not_reenter_hostile_gap_after_shroud_reset() {
    let (mut sim, rules, defeated, alive, gap_owner) = fixture();
    let gap_count = |sim: &Simulation, viewer, cell: (u16, u16)| {
        let index = usize::from(cell.1) * usize::from(sim.fog.width()) + usize::from(cell.0);
        sim.fog.by_owner()[&viewer].shroud_knowledge_raw()[index].gap_counter()
    };

    insert(&mut sim, &rules, 1, gap_owner, "GAGAP", 12, 12);
    insert(&mut sim, &rules, 2, gap_owner, "POWER", 16, 12);
    insert(&mut sim, &rules, 3, alive, "SIGHT", 30, 30);
    insert(&mut sim, &rules, 4, gap_owner, "SIGHT", 29, 29);
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 1);
    assert_eq!(gap_count(&sim, alive, (12, 12)), 1);

    defeat_local_viewer(&mut sim, &rules, defeated, alive, gap_owner);
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 1);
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
        defeated,
        &rules,
    );

    assert_eq!(gap_count(&sim, defeated, (12, 12)), 0);
    assert_eq!(gap_count(&sim, alive, (12, 12)), 1);
    assert!(
        sim.fog
            .gap_sources()
            .get(&defeated)
            .is_none_or(|sources| sources.is_empty())
    );
    assert_eq!(sim.fog.gap_sources()[&alive].len(), 1);
}

/// A viewer already defeated when an enemy gap first goes operational is
/// never shrouded: CreateGap `0x006FB2E3..0x006FB2F1` reads PlayerPtr+0x1F5
/// and jumps to the friendly `0x006FB3C1` leaf, which the per-frame
/// materialization projects as fog. The power cycle must not write the
/// hostile +0x134 counter and must leave no lingering fog after the off
/// edge; a live viewer under the same generator is shrouded as before.
#[test]
fn defeated_viewer_fogs_hostile_gap_through_power_cycle_without_shroud() {
    let (mut sim, rules, defeated, alive, gap_owner) = fixture();
    let gap_count = |sim: &Simulation, viewer, cell: (u16, u16)| {
        let index = usize::from(cell.1) * usize::from(sim.fog.width()) + usize::from(cell.0);
        sim.fog.by_owner()[&viewer].shroud_knowledge_raw()[index].gap_counter()
    };

    // The surviving House's unit, which Ares HasBeenDefeated10024990 (hook
    // 0x4F8EBD) requires behind its nonzero unit total.
    insert(&mut sim, &rules, 4, alive, "SIGHT", 30, 30);
    defeat_local_viewer(&mut sim, &rules, defeated, alive, gap_owner);

    insert(&mut sim, &rules, 1, gap_owner, "GAGAP", 12, 12);
    insert(&mut sim, &rules, 2, gap_owner, "POWER", 16, 12);
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    refresh(&mut sim, &rules);

    assert!(sim.fog.is_cell_gap_fog(defeated, 12, 12));
    assert!(!sim.fog.is_cell_gap_covered(defeated, 12, 12));
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 0);
    // Reveal577D90/Reset577AB0 preserve +13C, while their callbacks remove
    // and re-add the gap through the same event owner.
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
        defeated,
        &rules,
    );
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
        defeated,
        &rules,
    );
    refresh(&mut sim, &rules);
    assert!(sim.fog.is_cell_gap_fog(defeated, 12, 12));
    assert!(
        sim.fog
            .gap_sources()
            .get(&defeated)
            .is_none_or(|sources| sources.is_empty())
    );
    assert!(sim.fog.is_cell_gap_covered(alive, 12, 12));
    assert!(!sim.fog.is_cell_gap_fog(alive, 12, 12));

    // Powered off: the bulk clear+reproject drops the friendly fog too.
    assert!(sim.go_building_offline(1, &rules, &mut FrameEffects::default()));
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    refresh(&mut sim, &rules);
    assert!(!sim.fog.is_cell_gap_fog(defeated, 12, 12));
    assert!(!sim.fog.is_cell_gap_covered(defeated, 12, 12));
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 0);
    assert!(!sim.fog.is_cell_gap_covered(alive, 12, 12));

    // Powered on again: fog returns, still no hostile shroud write.
    assert!(sim.go_building_online(1, &rules, &mut FrameEffects::default()));
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    refresh(&mut sim, &rules);
    assert!(sim.fog.is_cell_gap_fog(defeated, 12, 12));
    assert!(!sim.fog.is_cell_gap_covered(defeated, 12, 12));
    assert_eq!(gap_count(&sim, defeated, (12, 12)), 0);
    assert!(sim.fog.is_cell_gap_covered(alive, 12, 12));
}

/// CreateGap6FB408/DestroyGap6FB6F1 update Cell+13C at each event, while
/// defeat4FC0B0 -> RevealEntireMap577F30 does not replay either event.
#[test]
fn defeat_does_not_reclassify_an_active_hostile_gap() {
    let (mut sim, rules, viewer, alive, gap_owner) = fixture();
    insert(&mut sim, &rules, 1, gap_owner, "GAGAP", 12, 12);
    insert(&mut sim, &rules, 2, gap_owner, "POWER", 16, 12);
    // The surviving House's unit, which Ares HasBeenDefeated10024990 (hook
    // 0x4F8EBD) requires behind its nonzero unit total.
    insert(&mut sim, &rules, 4, alive, "SIGHT", 30, 30);
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert!(!sim.fog.is_cell_gap_fog(viewer, 12, 12));

    defeat_local_viewer(&mut sim, &rules, viewer, alive, gap_owner);
    refresh(&mut sim, &rules);
    assert!(sim.fog.has_ground_bits(viewer, 12, 12));
    assert!(
        !sim.fog.is_cell_gap_fog(viewer, 12, 12),
        "defeat reveals the map without creating a friendly gap deposit"
    );

    // The current defeated predicate sends this removal through the friendly
    // decrement, even though its activation wrote the hostile counter.
    assert!(sim.go_building_offline(1, &rules, &mut FrameEffects::default()));
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    refresh(&mut sim, &rules);
    assert!(!sim.fog.is_cell_gap_fog(viewer, 12, 12));

    let hash = sim.state_hash();
    let bytes = crate::util::save_codec::serialize(&sim.fog).unwrap();
    *sim.fog = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        sim.state_hash(),
        hash,
        "negative fog counters survive restoration"
    );
    let cell = usize::from(sim.fog.width()) * 12 + 12;
    assert_eq!(
        sim.fog.by_owner()[&viewer].shroud_knowledge_raw()[cell].friendly_gap_counter(),
        -1
    );

    // A second, overlapping activation cancels the retained -1; IsFogged's
    // signed >0 test (58652E..586536) still leaves the footprint bright.
    insert(&mut sim, &rules, 3, gap_owner, "GAGAP", 12, 12);
    power(&mut sim, &rules);
    sim.visit_building_operational(3, &rules, None, &mut FrameEffects::default());
    refresh(&mut sim, &rules);
    assert!(!sim.fog.is_cell_gap_fog(viewer, 12, 12));

    assert!(sim.go_building_online(1, &rules, &mut FrameEffects::default()));
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    refresh(&mut sim, &rules);
    assert!(sim.fog.is_cell_gap_fog(viewer, 12, 12));
}

/// The sight reveal of the Unlimbo `insert` stands for (`0x006F6D27`),
/// through the sight owner.
fn reveal_inserted_sight(sim: &mut Simulation, rules: &RuleSet, id: u64) {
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
        id,
        0,
        None,
        &vision::VisionConfig::default(),
        None,
        UninitContext::new(rules),
    );
}

#[test]
fn explicit_power_off_removes_gap_before_the_operational_visit_and_on_defers_add() {
    let (mut sim, rules, a, b, _) = fixture();
    insert(&mut sim, &rules, 1, a, "GAGAP", 12, 12);
    insert(&mut sim, &rules, 2, a, "POWER", 16, 12);
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert!(sim.fog.is_cell_gap_covered(b, 12, 12));
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(sim.go_building_offline(1, &rules, &mut FrameEffects::default()));
    assert!(
        !sim.fog.is_cell_gap_covered(b, 12, 12),
        "DisableStuff4524E9 removes immediately"
    );
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert!(sim.go_building_online(1, &rules, &mut FrameEffects::default()));
    assert!(
        !sim.fog.is_cell_gap_covered(b, 12, 12),
        "GoOnline has no gap-add callback"
    );
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert!(sim.fog.is_cell_gap_covered(b, 12, 12));
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

#[test]
fn gap_operational_original_gate_and_native_order_corpus() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/gap_admission.json",
    ))
    .unwrap();
    let (mut sim, rules, _, owner, _) = fixture();
    insert(&mut sim, &rules, 1, owner, "GAGAP", 12, 12);
    for case in corpus["operational"].as_array().unwrap() {
        let v = &case["inputs"];
        // Remaining raw inputs have no represented ordinary stock producer.
        if v["has_power"] != 1
            || v["special_state"] != 0
            || v["disabled_count"] != 0
            || v["health"].as_i64().unwrap() < 0
            || v["needs_engineer"] != 0
            || v["powered"] != 1
        {
            continue;
        }
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity
            .health
            .set_for_test(i32::try_from(v["health"].as_i64().unwrap()).unwrap());
        entity
            .mission
            .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
                current: crate::sim::mission::MissionId::from_raw(
                    v["current_mission"].as_i64().unwrap() as i32,
                ),
                queued: crate::sim::mission::MissionId::from_raw(
                    v["queued_mission"].as_i64().unwrap() as i32,
                ),
                suspended: crate::sim::mission::MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
            });
        let power = sim
            .power_states
            .map_mut_for_test()
            .entry(owner)
            .or_default();
        power.set_total_output_for_test(v["output"].as_i64().unwrap() as i32);
        power.set_total_drain_for_test(v["drain"].as_i64().unwrap() as i32);
        power.set_is_low_power_for_test(!power.has_full_power());
        assert_eq!(
            gap_operational_state(
                &sim.substrate.entities,
                &sim.interner,
                &sim.power_states,
                sim.session.binary_frame(),
                1,
                &rules
            )
            .unwrap()
            .0,
            case["admitted"] == 1,
            "{}",
            case["name"]
        );
    }
}

/// Shared simulation fixture for the rendering boundary's consumer check.
/// All event-order and snapshot assertions remain owned by the simulation.
pub fn gap_operational_power_loss_views() -> Vec<(
    crate::sim::vision::FogState,
    crate::sim::intern::InternedId,
    bool,
)> {
    let (mut sim, rules, viewer, first, last) = fixture();
    insert(&mut sim, &rules, 40, first, "POWER", 2, 2);
    insert(&mut sim, &rules, 50, last, "POWER", 2, 25);
    insert(&mut sim, &rules, 10, viewer, "SIGHT", 13, 13);
    for id in [40, 50, 10] {
        reveal_inserted_sight(&mut sim, &rules, id); // original reveal
    }
    refresh(&mut sim, &rules);
    insert(&mut sim, &rules, 20, first, "GAGAP", 10, 12);
    power(&mut sim, &rules);
    sim.visit_building_operational(
        20,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ); // gap
    sim.techno_limbo_with_rules(10, &rules); // leave, with its stored sight
    insert(&mut sim, &rules, 30, last, "GAGAP", 14, 12);
    power(&mut sim, &rules);
    sim.visit_building_operational(
        30,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ); // second gap
    assert!(matches!(sim.reveal(10), RevealOutcome::Revealed { .. }));
    // A Reveal without a map commits no exact Z (`unlimbo_z`); SetHeight puts
    // the jumpjet back at 208, the high-flight threshold.
    sim.set_object_height(
        10,
        208,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    refresh(&mut sim, &rules); // real return, not a raw counter assignment
    damage(&mut sim, &rules, 40, 75);
    assert_eq!(sim.substrate.entities.get(40).unwrap().health.current(), 25);
    power(&mut sim, &rules);
    sim.visit_building_operational(
        20,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ); // remove first gap
    sim.fog.flush_pending_gap_conceal(120);
    assert!(!sim.fog.is_cell_revealed(viewer, 12, 12));

    // Actual nonlethal ReceiveDamage followed by aggregate power assessment.
    // House reconciliation must retain the deposit until its Building turn.
    sim.session.set_binary_frame_for_test(238);
    damage(&mut sim, &rules, 50, 75);
    power(&mut sim, &rules);
    assert!(sim.power_states[&last].is_low_power());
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
        sim.substrate
            .entities
            .get(30)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&viewer]
            .active()
    );
    assert!(!sim.fog.is_cell_revealed(viewer, 12, 12));
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0); // native Scenario load reset
    let before = sim.state_hash();
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "gap-power-order", 0);
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/gap_admission.json",
    ))
    .unwrap();
    let mut views = Vec::new();
    for (case, order) in corpus["order"]
        .as_array()
        .unwrap()
        .iter()
        .zip([vec![10, 30], vec![30, 10]])
    {
        let mut live = crate::sim::snapshot::GameSnapshot::load(&saved)
            .unwrap()
            .sim;
        assert_eq!(live.state_hash(), before);
        live.restore_after_snapshot_load().unwrap();
        assert_eq!(live.state_hash(), before);
        reconcile_active_vision_structures(
            live.playfield_bounds(),
            live.playfield_size_height(),
            live.object_placement_scope_depth(),
            &mut live.substrate,
            &live.interner,
            &live.session,
            &mut live.fog,
            &live.house_alliances,
            &mut live.sound_events,
            &mut live.houses,
            &live.reveal_viewers,
            &live.map.path_grid,
            &live.map.resolved_terrain,
            &mut live.map.native_allocated_cell_cursor,
            &mut live.dirty_cells,
            &mut live.power_states,
            &live.trigger_runtime,
            &rules,
        );
        live.session.set_binary_frame_for_test(239);
        let runtime = live
            .substrate
            .entities
            .get_mut(10)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .jumpjet_runtime_mut()
            .unwrap();
        *runtime = runtime.clone().with_phase_for_test(
            crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
        );
        set_logic_order_for_test(
            &mut live.substrate,
            &mut live.terrain_objects,
            &mut live.projectiles,
            &mut live.waves,
            live.map.smudge_grid.as_ref(),
            order,
        );
        live.advance_live_object_pass(
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
        assert_eq!(
            live.substrate
                .entities
                .get(10)
                .unwrap()
                .seldom
                .sight_refresh_timers
                .timer(viewer),
            crate::sim::timer::CdTimer::started(239, 15)
        );
        reconcile_active_vision_structures(
            live.playfield_bounds(),
            live.playfield_size_height(),
            live.object_placement_scope_depth(),
            &mut live.substrate,
            &live.interner,
            &live.session,
            &mut live.fog,
            &live.house_alliances,
            &mut live.sound_events,
            &mut live.houses,
            &live.reveal_viewers,
            &live.map.path_grid,
            &live.map.resolved_terrain,
            &mut live.map.native_allocated_cell_cursor,
            &mut live.dirty_cells,
            &mut live.power_states,
            &live.trigger_runtime,
            &rules,
        );
        live.session.set_binary_frame_for_test(240);
        live.advance_tick(&[], Some(&rules), None, None, 67);
        let shrouded = case["observations"].as_array().unwrap().last().unwrap()["shrouded"] == 1;
        assert_eq!(
            !live.fog.is_cell_revealed(viewer, 12, 12),
            shrouded,
            "{}",
            case["name"]
        );
        views.push((live.fog.into_inner(), viewer, shrouded));
    }
    views
}

#[test]
fn gap_operational_spy_sat_rechecks_live_candidates_per_viewer() {
    let (mut sim, rules, a, owner, b) = fixture();
    insert(&mut sim, &rules, 1, owner, "GAGAP", 12, 12);
    sim.visit_building_operational(
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    power(&mut sim, &rules); // newly low, before another Building turn
    insert(&mut sim, &rules, 2, a, "GASPYSAT", 1, 1);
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
    let gap = &sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .building
        .gap_generator;
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .building
            .building_last_operational
            .is_operational()
    );
    assert!(!gap.viewers()[&a].active());
    assert!(gap.viewers()[&b].active());
    assert!(
        gap.viewers()[&owner].active(),
        "friendly269 is independent of hostile receipts"
    );
    assert!(
        sim.fog
            .gap_sources()
            .get(&a)
            .is_none_or(|sources| sources.is_empty())
    );
    assert_eq!(sim.fog.gap_sources()[&b].len(), 1);

    // This viewer's inactive generator must still be called by a live bracket
    //after power restores, even while6C8 remains true and no receipt exists.
    insert(&mut sim, &rules, 3, owner, "POWER", 25, 25);
    power(&mut sim, &rules);
    sim.uninit(2); // actual loss invokes the reset bracket at House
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
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&a]
            .active()
    );
    assert_eq!(sim.fog.gap_sources()[&a].len(), 1);
}

#[test]
fn spy_sat_gap_reentry_and_removal_publish_the_native_ground_bits() {
    let (mut sim, rules, viewer, owner, _) = fixture();
    insert(&mut sim, &rules, 1, owner, "GAGAP", 12, 12);
    insert(&mut sim, &rules, 2, owner, "POWER", 16, 12);
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    insert(&mut sim, &rules, 3, viewer, "GASPYSAT", 1, 1);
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
    let ground =
        |sim: &Simulation| sim.fog.by_owner()[&viewer].ground_flags_raw()[12 * 32 + 12] & 0x18;
    assert!(!sim.fog.is_cell_revealed(viewer, 12, 12));
    assert_eq!(ground(&sim), 0);

    assert!(sim.go_building_offline(1, &rules, &mut FrameEffects::default()));
    assert!(sim.fog.is_cell_revealed(viewer, 12, 12));
    assert_eq!(ground(&sim), 0x18);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert!(sim.go_building_online(1, &rules, &mut FrameEffects::default()));
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert!(!sim.fog.is_cell_revealed(viewer, 12, 12));
    assert_eq!(ground(&sim), 0);
}

/// A lost Spy Sat's gap re-entry asks from the generator's house whether the
/// viewer is its ally, as the add does (`0x006FB2CF`): the viewer's own
/// one-way alliance with it still takes the gap.
#[test]
fn spy_sat_gap_reentry_asks_the_generators_house_about_the_viewer() {
    for (asker, other, receipts) in [("SOVIET", "AMERICANS", 0), ("AMERICANS", "SOVIET", 1)] {
        let (mut sim, rules, a, owner, _) = fixture();
        *sim.house_alliances_mut_for_test() =
            HouseAllianceMap::from([(asker.into(), [other.into()].into())]);
        insert(&mut sim, &rules, 1, owner, "GAGAP", 12, 12);
        sim.visit_building_operational(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        power(&mut sim, &rules);
        insert(&mut sim, &rules, 2, a, "GASPYSAT", 1, 1);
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
        insert(&mut sim, &rules, 3, owner, "POWER", 25, 25);
        power(&mut sim, &rules);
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
        assert_eq!(
            sim.fog
                .gap_sources()
                .get(&a)
                .map_or(0, |sources| sources.len()),
            receipts,
            "{asker} allies {other}"
        );
    }
}

#[test]
fn gap_operational_owner_change_reveals_sight_before_new_gap_and_death_removes() {
    let (mut sim, rules, a, owner, _) = fixture();
    // The capturer has power to spare. Its Added_To_Game counts the gap's
    // drain at once (0x00502B48..0x00502B52), before the operational recheck
    // that re-adds the gap (0x00448C3E..0x00448C60).
    insert(&mut sim, &rules, 2, a, "POWER", 25, 25);
    power(&mut sim, &rules);
    insert(&mut sim, &rules, 1, owner, "GAGAP", 12, 12);
    refresh(&mut sim, &rules);
    sim.visit_building_operational(
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.change_owner_with_rules(
        1,
        a,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(sim.fog.is_cell_visible(a, 12, 12));
    assert!(sim.fog.is_cell_revealed(a, 12, 12));
    assert!(sim.fog.gap_sources()[&a].is_empty());
    assert_eq!(sim.fog.gap_sources()[&owner].len(), 1);
    let radius = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .building
        .gap_generator
        .viewers()[&owner]
        .radius();
    damage(&mut sim, &rules, 1, 1000); // ordinary Explodes=no GAGAP synchronously UnInits
    assert!(
        !sim.substrate
            .entities
            .get(1)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&owner]
            .active()
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&owner]
            .radius(),
        radius
    );
    assert!(sim.fog.gap_sources()[&owner].is_empty());
    assert!(
        !sim.fog
            .sight_admissions_for_test()
            .iter()
            .any(|(key, source)| key.0 == 1 && source.latched)
    );
}

#[test]
fn gap_operational_events_invalidate_map_reveal_latch_including_friendly_reentry() {
    let (mut sim, rules, viewer, owner, _) = fixture();
    sim.session.game_options_mut_for_test().shroud = false;
    sim.session.set_current_house_for_test(Some(viewer));
    crate::sim::scenario_bootstrap::apply_launch_shroud_option(
        &mut sim,
        crate::sim::world::UninitContext::new(&rules),
    );
    assert!(sim.fog.whole_map_revealed_for_owner(viewer));
    insert(&mut sim, &rules, 1, owner, "GAGAP", 12, 12);
    sim.visit_building_operational(
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(!sim.fog.whole_map_revealed_for_owner(viewer));
    assert!(!sim.fog.is_cell_revealed(viewer, 12, 12));
    power(&mut sim, &rules); // low power, but no Building turn has removed it
    insert(&mut sim, &rules, 2, viewer, "GASPYSAT", 1, 1);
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
    assert!(sim.fog.is_cell_revealed(viewer, 12, 12));
    assert!(
        !sim.substrate
            .entities
            .get(1)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&viewer]
            .active()
    );
    assert!(
        sim.fog.whole_map_revealed_for_owner(viewer),
        "rejected post-bulk add must not clear the new mapping latch"
    );

    let (mut sim, rules, viewer, _, _) = fixture();
    sim.session.game_options_mut_for_test().shroud = false;
    sim.session.set_current_house_for_test(Some(viewer));
    crate::sim::scenario_bootstrap::apply_launch_shroud_option(
        &mut sim,
        crate::sim::world::UninitContext::new(&rules),
    );
    insert(&mut sim, &rules, 1, viewer, "GAGAP", 12, 12);
    sim.visit_building_operational(
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        !sim.fog.whole_map_revealed_for_owner(viewer),
        "friendly admitted add clears240 without a hostile receipt"
    );
    insert(&mut sim, &rules, 2, viewer, "GASPYSAT", 1, 1);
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
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&viewer]
            .active()
    );
    assert!(
        !sim.fog.whole_map_revealed_for_owner(viewer),
        "successful friendly re-admission follows the bulk240=true store"
    );
}

/// Consumer fixture: one persistent world, ordinary source Unlimbo, hostile
/// operational gap, actual Techno Limbo, and the shared119/120 sweep gate.
/// The returned snapshots let client tests inspect pixels without owning sight.
pub fn sustained_source_gap_limbo_views() -> Vec<(vision::FogState, InternedId, bool)> {
    let (mut sim, rules, viewer, gapper, _) = fixture();
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    *sim.fog = vision::FogState::new(32, 32);
    sim.session.set_current_house_for_test(Some(viewer));
    let source = sim
        .spawn_object("SIGHT", "Americans", 16, 16, 0, &rules)
        .expect("source Unlimbo");
    let mut views = vec![((*sim.fog).clone(), viewer, true)];
    sim.spawn_object("POWER", "Soviet", 2, 2, 0, &rules)
        .expect("power Unlimbo");
    let gap = sim
        .spawn_object("GAGAP", "Soviet", 18, 16, 0, &rules)
        .expect("gap Unlimbo");
    power(&mut sim, &rules);
    sim.visit_building_operational(gap, &rules, None, &mut FrameEffects::default());
    assert!(
        sim.substrate
            .entities
            .get(gap)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&viewer]
            .active()
    );
    assert_ne!(viewer, gapper);
    views.push(((*sim.fog).clone(), viewer, true));
    sim.techno_limbo_with_rules(source, &rules);
    refresh(&mut sim, &rules);
    assert!(!sim.fog.sight_is_latched(source, viewer));
    views.push(((*sim.fog).clone(), viewer, true));
    for (frame, open) in [(119, true), (120, false)] {
        sim.session.set_binary_frame_for_test(frame);
        sim.tick_pending_shroud_conceal(UninitContext::new(&rules));
        assert_eq!(sim.fog.is_cell_revealed(viewer, 16, 16), open);
        views.push(((*sim.fog).clone(), viewer, open));
    }
    views
}

/// Nontransitive alliance consumer fixture. Only the diplomacy owner installs
/// A↔B↔C; ordinary A sight admits B but never becomes B's exported source.
pub fn nontransitive_source_gap_views() -> Vec<(vision::FogState, InternedId, InternedId)> {
    let (mut sim, rules, a, b, c) = fixture();
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    *sim.fog = vision::FogState::new(32, 32);
    let hostile = sim.intern("Neutral");
    sim.houses
        .register(HouseState::new(hostile, 3, None, false, 10_000, 10));
    let graph = HouseAllianceMap::from([
        ("AMERICANS".into(), ["SOVIET".into()].into()),
        ("SOVIET".into(), ["AMERICANS".into(), "THIRD".into()].into()),
        ("THIRD".into(), ["SOVIET".into()].into()),
    ]);
    sim.install_house_alliances(
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(graph),
        &rules,
    );
    sim.spawn_object("SIGHT", "Soviet", 25, 25, 0, &rules)
        .expect("B source");
    sim.spawn_object("SIGHT", "Third", 25, 10, 0, &rules)
        .expect("C source");
    let source = sim
        .spawn_object("SIGHT", "Americans", 16, 16, 0, &rules)
        .expect("A source");
    assert!(sim.fog.sight_is_latched(source, a));
    assert!(sim.fog.sight_is_latched(source, b));
    assert!(!sim.fog.sight_is_latched(source, c));
    sim.spawn_object("POWER", "Neutral", 2, 25, 0, &rules)
        .expect("hostile power");
    let gap = sim
        .spawn_object("GAGAP", "Neutral", 18, 16, 0, &rules)
        .expect("hostile gap");
    power(&mut sim, &rules);
    let mut views = Vec::new();
    for _ in 0..3 {
        sim.visit_building_operational(gap, &rules, None, &mut FrameEffects::default());
        refresh(&mut sim, &rules);
        assert!(sim.fog.is_cell_visible(b, 16, 16));
        assert!(!sim.fog.is_cell_visible(c, 16, 16));
        assert!(!sim.fog.is_cell_revealed(c, 16, 16));
        views.push(((*sim.fog).clone(), b, c));
    }
    sim.techno_limbo_with_rules(gap, &rules);
    assert!(!sim.fog.is_cell_revealed(c, 16, 16));
    views.push(((*sim.fog).clone(), b, c));
    views
}

/// CreateGap centres its circle on the Location shifted for its height
/// (`0x006FB1CB..0x006FB254`), as does DestroyGap: four levels up, the disc
/// sits two Cells north of the generator's own Cell. The view rebuild keeps
/// that disc for the hostile viewer and the owner's friendly gap fog alike,
/// and taking the generator offline removes it.
#[test]
fn a_raised_gap_generator_centres_its_circle_by_its_height() {
    let (mut sim, rules, a, b, _) = fixture();
    insert(&mut sim, &rules, 1, a, "GAGAP", 16, 16);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(4 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS));
    insert(&mut sim, &rules, 2, a, "POWER", 20, 16);
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    let disc = |sim: &Simulation| {
        (
            sim.fog.is_cell_gap_covered(b, 4, 14),
            sim.fog.is_cell_gap_covered(b, 24, 14),
            sim.fog.is_cell_gap_covered(b, 26, 16),
            sim.fog.is_cell_gap_covered(b, 16, 16),
        )
    };
    assert_eq!(
        disc(&sim),
        (true, true, false, true),
        "radius 10 around (14, 14), not (16, 16)"
    );
    refresh(&mut sim, &rules);
    assert_eq!(disc(&sim), (true, true, false, true));
    assert_eq!(
        (
            sim.fog.is_cell_gap_fog(a, 4, 14),
            sim.fog.is_cell_gap_fog(a, 26, 16)
        ),
        (true, false),
        "the owner's friendly gap fog takes the same disc"
    );
    assert!(sim.go_building_offline(1, &rules, &mut FrameEffects::default()));
    assert_eq!(disc(&sim), (false, false, false, false));
}

#[test]
fn alliance_callbacks_recheck_gap_operation_without_overwriting_the_building_sample() {
    let (mut sim, rules, player, other, _) = fixture();
    insert(&mut sim, &rules, 1, other, "GAGAP", 12, 12);
    insert(&mut sim, &rules, 2, other, "POWER", 16, 12);
    // The manual occupancy helper has no rules-bearing discovery context.
    // Bind the supplied native player only after those fixture objects exist.
    sim.session.set_current_house_for_test(Some(player));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    assert!(sim.fog.is_cell_gap_covered(player, 12, 12));
    let sample = sim
        .entities()
        .get(1)
        .unwrap()
        .building
        .building_last_operational;
    let mut context = UninitContext::new(&rules);
    release_alliance_sight(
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
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        context.reborrow(),
    );
    assert!(!sim.fog.is_cell_gap_covered(player, 12, 12));
    admit_alliance_sight(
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
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        context.reborrow(),
    );
    assert!(sim.fog.is_cell_gap_covered(player, 12, 12));
    assert_eq!(
        sim.entities()
            .get(1)
            .unwrap()
            .building
            .building_last_operational,
        sample
    );

    release_alliance_sight(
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
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        context.reborrow(),
    );
    assert!(sim.go_building_offline(1, &rules, &mut FrameEffects::default()));
    admit_alliance_sight(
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
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        context.reborrow(),
    );
    assert!(!sim.fog.is_cell_gap_covered(player, 12, 12));
    assert_eq!(
        sim.entities()
            .get(1)
            .unwrap()
            .building
            .building_last_operational,
        sample
    );
    assert!(sim.go_building_online(1, &rules, &mut FrameEffects::default()));
    // Online alone has no add. The map callback's fresh operational check
    //can re-admit before Building43FB20 publishes its next6C8 sample.
    assert!(!sim.fog.is_cell_gap_covered(player, 12, 12));
    admit_alliance_sight(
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
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        context,
    );
    assert!(sim.fog.is_cell_gap_covered(player, 12, 12));
    assert_eq!(
        sim.entities()
            .get(1)
            .unwrap()
            .building
            .building_last_operational,
        sample
    );
}

#[test]
fn alliance_callbacks_skip_only_the_allied_map_between_gap_maps() {
    // House order a, b, c. c's gap generator takes the Map4ADEE0/4ADCD0 gap
    // callbacks on a's map and its own; b, which c counts an ally, takes the
    // allied-Building arm instead and no gap callback (4ADFBF/4ADE21).
    let (mut sim, rules, a, b, c) = fixture();
    insert(&mut sim, &rules, 1, c, "GAGAP", 12, 12);
    insert(&mut sim, &rules, 2, c, "POWER", 16, 12);
    sim.session.set_current_house_for_test(Some(a));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    *sim.house_alliances_mut_for_test() = crate::map::houses::HouseAllianceMap::from([(
        "THIRD".to_string(),
        std::collections::BTreeSet::from(["SOVIET".to_string()]),
    )]);
    power(&mut sim, &rules);
    sim.visit_building_operational(1, &rules, None, &mut FrameEffects::default());
    let maps = |sim: &Simulation| {
        [a, b, c].map(|viewer| {
            (
                sim.fog.is_cell_gap_covered(viewer, 12, 12),
                sim.fog.is_cell_gap_fog(viewer, 12, 12),
            )
        })
    };
    let built = maps(&sim);
    assert!(built[1].1, "the allied map counts the friendly gap");
    let mut context = UninitContext::new(&rules);
    release_alliance_sight(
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
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        context.reborrow(),
    );
    let released = maps(&sim);
    assert_eq!(
        (built[0].0, released[0].0),
        (true, false),
        "the enemy map's gap is released"
    );
    assert_eq!(
        released[1], built[1],
        "the allied map takes no gap callback"
    );
    assert_eq!(
        (built[2].1, released[2].1),
        (true, false),
        "the owner's own gap fog is released"
    );
    admit_alliance_sight(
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
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        context,
    );
    assert_eq!(maps(&sim), built);
}
