//! Team-script tests moved from `sim/world/steady_ai_tests.rs`.

use crate::map::entities::{EntityCategory, MapEntity};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::{FrameEffects, Simulation, TickLane};

const TANK: u64 = 1;
const GI: u64 = 2;

/// One frame; what it leaves: the state hash, both objects and the sounds.
fn frame(sim: &mut Simulation, rules: &RuleSet) -> (u64, String, String) {
    let commands = sim.take_due_commands();
    let output = sim
        .advance_app_frame(
            &commands,
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("fixture frame completes");
    let objects = serde_json::to_value(sim.entities()).unwrap();
    (
        sim.state_hash(),
        serde_json::to_string(&objects).unwrap(),
        format!("{:?}", output.sound_events),
    )
}

const ENEMY: u64 = 3;

/// [`rules`] with an armed tank and the retail house heal keys.
fn fighter_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nSelfHealInfantryFrames=50\nSelfHealInfantryAmount=20\n\
         SelfHealUnitFrames=75\nSelfHealUnitAmount=5\n\
         [InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n[AircraftTypes]\n\
         [BuildingTypes]\n\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nSight=6\n\
         Primary=105mm\n\
         [E1]\nStrength=125\nArmor=none\nSpeed=4\nSight=5\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\
         [Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
    ))
    .expect("steady fighter test rules parse")
}

/// The tank and the infantryman on Sleep, both hurt, their computer house
/// healing both arms (a machine shop's and a hospital's); the tank, alone in
/// a team, holds the target of an enemy tank out of its sight. Steady visits
/// counted or not.
fn fighters(rules: &RuleSet, steady: bool) -> Simulation {
    let mut sim = Simulation::with_seed(0x51EE_9000_0004);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    // Neither house has a building. Its infantry and tanks must keep it in play.
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    // Both owners' houses, the fighters' to heal them.
    for name in ["Americans", "Russians"] {
        let house = sim.interner_mut_for_test().intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(house, 0, None, false, 0, 10));
    }
    let sleeping = |type_id, category, cell_y| MapEntity {
        mission: Some(MissionType::Sleep),
        ..placed(type_id, category, cell_y)
    };
    sim.spawn_from_map(
        &[
            sleeping("MTNK", EntityCategory::Unit, 10),
            sleeping("E1", EntityCategory::Infantry, 14),
            MapEntity {
                owner: "Russians".to_string(),
                cell_x: 26,
                ..placed("MTNK", EntityCategory::Unit, 28)
            },
        ],
        Some(rules),
    );
    sim.sleep_idle_objects(steady);
    crate::sim::team_script_vm::join_team_for_test(&mut sim, &[TANK], false, false);
    let americans = sim.interner().get("Americans").unwrap();
    sim.houses_mut_for_test()
        .get_mut(&americans)
        .unwrap()
        .grant_self_heal(1, 1);
    sim.entities_mut_for_test()
        .get_mut(TANK)
        .unwrap()
        .health
        .set_for_test(200);
    sim.entities_mut_for_test()
        .get_mut(GI)
        .unwrap()
        .health
        .set_for_test(60);
    sim.assign_target_represented(
        TANK,
        Some(TargetKind::Entity(ENEMY)),
        rules,
        &mut FrameEffects::default(),
    )
    .expect("the tank takes its target");
    sim
}

/// Hurt, and the tank holding a target, both fighters go steady, and the
/// house heal frames, whose heal a counted visit would miss, make their
/// visits run. The twins match frame by frame.
#[test]
fn hurt_steady_objects_holding_a_target_match_their_twins_frame_by_frame() {
    let rules = fighter_rules();
    let mut steady = fighters(&rules, true);
    let mut full = fighters(&rules, false);
    for step in 0..300 {
        if step == 100 {
            assert!(
                steady.steady_for_test(TANK) && steady.steady_for_test(GI),
                "both are steady, hurt, the tank holding its target"
            );
        }
        assert_eq!(
            frame(&mut steady, &rules),
            frame(&mut full, &rules),
            "the twins differ after step {step}"
        );
    }
    let tank = steady.entities().get(TANK).unwrap();
    assert!(
        steady.entities().attack_target_of(TANK).is_some(),
        "the tank held its target"
    );
    assert!(tank.health.current() > 200, "the house healed the tank");
    let counted = steady.steady_ai_visits();
    assert!(counted > 300, "{counted} visits counted");
}

/// Check mode runs every visit a hurt or target-holding steady object would
/// count and compares.
#[test]
fn every_visit_a_steady_fighter_would_count_changes_only_its_counters() {
    let rules = fighter_rules();
    let mut sim = fighters(&rules, true);
    sim.check_idle_sleep(true);
    for step in 0..300 {
        if step == 100 {
            assert!(
                sim.steady_for_test(TANK) && sim.steady_for_test(GI),
                "both are steady"
            );
        }
        frame(&mut sim, &rules);
    }
    assert!(sim.steady_ai_visits() > 300);
}

/// The step at which the Iron Curtain covers [`fighters`]' enemy tank.
const CURTAIN_STEP: usize = 120;

/// The Iron Curtain covers the enemy tank: no computer house's object may
/// fire at it (`TechnoClass::GetFireError @ 0x006FC0B0`, T16).
fn curtain_enemy(sim: &mut Simulation) {
    let now = sim.session().binary_frame();
    let enemy = sim
        .entities_mut_for_test()
        .get_mut(ENEMY)
        .expect("the enemy tank");
    crate::sim::test_hooks::techno_iron_curtain_for_test(
        enemy,
        None,
        now,
        600,
        crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
        false,
    );
}

/// On every sixteenth frame the steady tank's visit asks the illegal drop's
/// GetFireError (`0x006FA472`) beside its other steps: it keeps the enemy it
/// may fire on in a counted visit, and once the Iron Curtain covers the
/// enemy, lets it go on the next sixteenth frame in its full visit. In the
/// serial walk and in the phased pass, the frames match those of a twin whose
/// every sixteenth frame runs the tank's full visit.
#[test]
fn a_steady_tank_lets_go_of_a_curtained_target_on_the_next_sixteenth_frame() {
    let rules = fighter_rules();
    let run = |streams: bool, serial: bool| {
        crate::sim::world::serial_target_check_for_test(serial);
        let mut sim = fighters(&rules, true);
        sim.separate_turn_streams(streams);
        let mut curtained_at = 0;
        let mut dropped_at = None;
        let frames: Vec<_> = (0..240)
            .map(|step| {
                let now = sim.session().binary_frame();
                if step == CURTAIN_STEP {
                    curtain_enemy(&mut sim);
                    curtained_at = now;
                }
                let out = frame(&mut sim, &rules);
                if dropped_at.is_none()
                    && sim
                        .entities()
                        .attack_target(TANK)
                        .is_some_and(|tar_com| tar_com.target().is_none())
                {
                    dropped_at = Some(now);
                }
                out
            })
            .collect();
        crate::sim::world::serial_target_check_for_test(false);
        (frames, curtained_at, dropped_at, sim.steady_target_checks())
    };
    for streams in [false, true] {
        let (planned, curtained_at, dropped_at, checks) = run(streams, false);
        assert!(
            checks >= 5,
            "streams {streams}: {checks} counted visits kept the target on a sixteenth frame"
        );
        assert_eq!(
            dropped_at,
            Some(curtained_at.next_multiple_of(16)),
            "streams {streams}: the tank lets go on the first sixteenth frame under the curtain"
        );
        let (serial, _, serial_dropped_at, none) = run(streams, true);
        assert_eq!(
            none, 0,
            "streams {streams}: the switch runs every sixteenth frame in full"
        );
        assert_eq!(serial_dropped_at, dropped_at, "streams {streams}");
        for (step, (a, b)) in planned.iter().zip(&serial).enumerate() {
            assert_eq!(
                a, b,
                "streams {streams}: the twins differ after step {step}"
            );
        }
    }
}

/// Check mode runs every visit the steady tank counts, on the sixteenth
/// frames before and after the Iron Curtain covers its target too, and
/// compares.
#[test]
fn every_sixteenth_frame_a_steady_tank_would_count_changes_only_its_counters() {
    let rules = fighter_rules();
    let mut sim = fighters(&rules, true);
    sim.check_idle_sleep(true);
    for step in 0..240 {
        if step == CURTAIN_STEP {
            curtain_enemy(&mut sim);
        }
        frame(&mut sim, &rules);
    }
    assert!(
        sim.entities()
            .attack_target(TANK)
            .is_some_and(|tar_com| tar_com.target().is_none()),
        "the tank let go of its curtained target"
    );
    assert!(sim.steady_ai_visits() > 200);
}

fn placed(type_id: &str, category: EntityCategory, cell_y: u16) -> MapEntity {
    MapEntity {
        owner: "Americans".to_string(),
        type_id: type_id.to_string(),
        health: 256,
        cell_x: 4,
        cell_y,
        facing: 64,
        category,
        sub_cell: 0,
        veterancy: Some(0),
        high: false,
        mission: None,
        trigger_tag: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
    }
}
