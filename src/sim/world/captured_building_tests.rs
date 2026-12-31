//! A Building that changes owner, with Phobos on and off: its powered
//! animations and a build-up in progress.

use super::*;
use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile};
use crate::sim::building_construction::BuildingBodyMode;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::mission::{MissionId, MissionType};

/// Two houses, a power plant for each, and the Americans' `power` building,
/// whose one animation runs only while it is operational.
fn scene(phobos: bool, power: &str, anim: &str) -> (Simulation, RuleSet, u64) {
    let art = IniFile::from_str(&format!(
        "[B]\nActiveAnim=N\n{anim}[PLANT]\n[N]\nLoopCount=-1\nRate=900\n"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "[BuildingTypes]\n0=B\n1=PLANT\n[B]\nStrength=100\n{power}\
             [PLANT]\nStrength=100\nPower=200\n[Animations]\n0=N\n\
             [Clear]\nBuildable=yes\n"
        )),
        &art,
    )
    .unwrap();
    let mut registry = ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("N", 40);
    rules.install_art_data(registry);
    rules.set_phobos_for_test(phobos);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    for (house, x) in [("Americans", 4), ("Russians", 8)] {
        sim.spawn_object("PLANT", house, x, 4, 0, &rules).unwrap();
    }
    let id = sim
        .spawn_object("B", "Americans", 12, 12, 0, &rules)
        .unwrap();
    run(&mut sim, &rules, 20);
    (sim, rules, id)
}

fn run(sim: &mut Simulation, rules: &RuleSet, ticks: u32) {
    for _ in 0..ticks {
        sim.advance_tick(&[], Some(rules), None, None, 67);
    }
}

fn capture(sim: &mut Simulation, rules: &RuleSet, id: u64, house: &str) {
    let owner = sim.interner.intern(house);
    sim.change_owner_with_rules(id, owner, rules, None, &mut FrameEffects::default());
    assert_eq!(sim.substrate.entities.get(id).unwrap().owner(), owner);
}

/// The building's first animation, and whether it is paused.
fn anim(sim: &Simulation, id: u64) -> Option<(u64, bool, i32)> {
    let slot = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .building_art
        .anim_slots()[3]?;
    let runtime = sim.substrate.anims.get(slot).unwrap().runtime();
    Some((slot, runtime.paused, runtime.current_frame))
}

/// A radar taken by a house with power to spare. gamemd pauses its animation
/// in `Grand_Opening` and never resumes it.
#[test]
fn a_captured_powered_building_keeps_moving_with_phobos_on() {
    for phobos in [false, true] {
        let (mut sim, rules, id) = scene(phobos, "Powered=yes\nPower=-20\n", "");
        let (_, paused, before) = anim(&sim, id).unwrap();
        assert!(!paused, "it runs before the capture");
        capture(&mut sim, &rules, id, "Russians");
        run(&mut sim, &rules, 60);
        let (_, paused, after) = anim(&sim, id).unwrap();
        assert_eq!(paused, !phobos, "Phobos {phobos}");
        assert_eq!(after != before, phobos, "Phobos {phobos}");
    }
}

/// The new owner has no power for it: it stops either way.
#[test]
fn a_captured_powered_building_stops_without_power() {
    for phobos in [false, true] {
        let (mut sim, rules, id) = scene(phobos, "Powered=yes\nPower=-300\n", "");
        capture(&mut sim, &rules, id, "Russians");
        run(&mut sim, &rules, 60);
        assert!(anim(&sim, id).unwrap().1, "Phobos {phobos}");
    }
}

/// `0x004549B0` replaces a `PoweredSpecial=` animation, which a building
/// with neither key keeps.
#[test]
fn only_powered_types_run_the_operational_dispatch_after_a_capture() {
    for (power, replaced) in [("PoweredSpecial=yes\n", true), ("", false)] {
        for phobos in [false, true] {
            let (mut sim, rules, id) = scene(phobos, power, "ActiveAnimPoweredSpecial=yes\n");
            let before = anim(&sim, id).unwrap().0;
            capture(&mut sim, &rules, id, "Russians");
            let after = anim(&sim, id).unwrap();
            assert!(!after.1);
            assert_eq!(after.0 != before, phobos && replaced, "{power:?} {phobos}");
        }
    }
}

/// Frames from a capture in the build-up until the building has opened.
fn frames_to_open_after_capture(phobos: bool, captured: bool) -> u32 {
    let (mut sim, mut rules, _) = scene(phobos, "Powered=yes\nPower=-20\n", "");
    rules.set_buildup_control_for_test("B", [0, 20, 2]);
    let id = crate::sim::world::world_spawn::spawn_object_limbo_at_height(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.houses,
        &mut sim.planning,
        "B",
        "Americans",
        16,
        16,
        0,
        0,
        &rules,
    )
    .unwrap();
    sim.reveal_constructed_object_at_height(
        id,
        16,
        16,
        0,
        0,
        crate::sim::world::PlacementEvidence::EvaluateMark,
        &rules,
        &mut FrameEffects::default(),
    )
    .unwrap();
    // The computer's own order, commenced at once.
    let now = sim.session.binary_frame() as i32;
    sim.substrate.entities.install_building_up_for_test(
        id,
        crate::sim::building_construction::BuildingUp::placed_by_computer([0, 20, 2], now),
        now,
    );
    run(&mut sim, &rules, 5);
    assert!(playing_buildup(&sim.substrate.entities, id));
    if captured {
        capture(&mut sim, &rules, id, "Russians");
        let opened = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            opened.building_art.actually_placed(),
            !phobos,
            "only gamemd opens it at the capture"
        );
    }
    for frame in 0..200 {
        let entity = sim.substrate.entities.get(id).unwrap();
        if entity.building_art.actually_placed() && !entity.in_construction_bstate() {
            assert!(anim(&sim, id).is_some());
            return frame;
        }
        run(&mut sim, &rules, 1);
    }
    panic!("the building never opened");
}

/// A building captured while it is going up plays its build-up to the end
/// with Phobos on. gamemd opens it at once.
#[test]
fn a_building_captured_in_its_buildup_finishes_it_with_phobos_on() {
    let kept = frames_to_open_after_capture(true, false);
    assert!(kept > 20);
    assert_eq!(frames_to_open_after_capture(false, false), kept);
    assert_eq!(frames_to_open_after_capture(true, true), kept);
    assert!(frames_to_open_after_capture(false, true) < 5);
}

/// `0x0044939F` needs both the current Construction mission and its frames.
#[test]
fn only_a_building_in_its_buildup_drops_what_the_capture_queued() {
    for (mission, body, dropped) in [
        (
            MissionType::Construction,
            BuildingBodyMode::Construction,
            true,
        ),
        (MissionType::Guard, BuildingBodyMode::Construction, false),
        (MissionType::Construction, BuildingBodyMode::Idle, false),
    ] {
        let (mut sim, _, id) = scene(true, "", "");
        let entities = &mut sim.substrate.entities;
        let (entity, mut hot) = entities.hot_slot_mut(id).unwrap();
        hot.mission_mut()
            .set_current_for_test(MissionId::from_known(mission), 1);
        hot.mission_mut()
            .write_queue_and_clear_b8(MissionId::from_known(MissionType::Guard));
        entity.mission_leaf.set_building_ready_latch(1);
        let body_state = entity.building_body_mut_for_test().unwrap();
        body_state.set_state_for_test(body as i32);
        entities.begin_building_body(id, BuildingBodyMode::Active, 0);
        keep_playing_buildup(entities, id);
        let (entity, hot) = entities.get_with_hot(id).unwrap();
        assert_eq!(entity.building_ready_latch() == 0, dropped);
        assert_eq!(!entity.building_body_queued(), dropped);
        assert_eq!(hot.mission().queued() == MissionId::NONE, dropped);
    }
}
