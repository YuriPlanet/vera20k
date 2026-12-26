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
        .health_mut_for_test(TANK)
        .unwrap()
        .set_for_test(200);
    sim.entities_mut_for_test()
        .health_mut_for_test(GI)
        .unwrap()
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
    assert!(
        steady.entities().attack_target_of(TANK).is_some(),
        "the tank held its target"
    );
    assert!(
        steady.entities().health(TANK).unwrap().current() > 200,
        "the house healed the tank"
    );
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

/// The infantryman of [`standing_member`].
const MAN: u64 = 1;

/// One American infantryman on Guard, alone in a team, and a Russian one
/// far out of his sight to keep that house in play. With `streams` turns
/// draw from their own streams (the phased pass); with `sleep` idle objects
/// sleep. The test team's script is empty, so its first step would end the
/// team: suspended for longer than any test here runs, its update returns
/// at once, so the team stays and the man stands with no order.
fn standing_member(rules: &RuleSet, streams: bool, sleep: bool) -> (Simulation, u64) {
    use crate::sim::team_script_vm::passes::TeamRosterVm;

    let mut sim = Simulation::with_seed(0x51EE_9000_0005);
    sim.separate_turn_streams(streams);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    for name in ["Americans", "Russians"] {
        let house = sim.interner_mut_for_test().intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(house, 0, None, false, 0, 10));
    }
    sim.spawn_from_map(
        &[
            MapEntity {
                mission: Some(MissionType::Guard),
                ..placed("E1", EntityCategory::Infantry, 14)
            },
            MapEntity {
                owner: "Russians".to_string(),
                cell_x: 26,
                ..placed("E1", EntityCategory::Infantry, 28)
            },
        ],
        Some(rules),
    );
    sim.sleep_idle_objects(sleep);
    // `fighter_rules` carries no art sequences, so spawned infantry start with
    // `doing == -1` instead of `DO_READY` (0); put the man in `DO_READY` as a
    // unit with art sequences stands so idle sleep and the pure infantry pass
    // both admit him.
    sim.entities_mut_for_test()
        .get_mut(MAN)
        .expect("the infantryman")
        .mission_leaf
        .set_infantry_doing_verified(0)
        .expect("DO_READY is valid");
    let team = crate::sim::team_script_vm::join_team_for_test(&mut sim, &[MAN], false, false);
    let now = sim.session().binary_frame() as i32;
    let state = sim
        .team_script_vm_mut()
        .vm_mut()
        .teams
        .get_mut(&team)
        .expect("the man's team");
    state.suspended = true;
    state.suspend_timer = crate::sim::timer::CdTimer::started(now, 100_000);
    (sim, team)
}

/// The man's team's leaving-map byte.
fn member_latch(sim: &Simulation) -> Option<bool> {
    sim.team_script_vm().member_team_leaving_map(MAN)
}

/// Clear the man's team's leaving-map byte, as a new mission target on the
/// playfield does.
fn unlatch(sim: &mut Simulation, team: u64) {
    use crate::sim::team_script_vm::passes::TeamRosterVm;

    sim.team_script_vm_mut()
        .vm_mut()
        .teams
        .get_mut(&team)
        .expect("the man's team")
        .leaving_map = false;
}

/// A standing infantryman in the playfield whose team's leaving-map byte is
/// clear sets it again on his turn. The phased pass plans that turn side by
/// side instead of leaving it to the serial walk: the plan carries the
/// write, which Phase 3 makes after the pure plans, and the team ends the
/// frame latched, as the serial walk leaves it.
#[test]
fn a_standing_members_turn_latches_his_team_side_by_side() {
    let rules = fighter_rules();
    let planned = [true, false].map(|streams| {
        let (mut sim, team) = standing_member(&rules, streams, false);
        for _ in 0..30 {
            frame(&mut sim, &rules);
        }
        assert_eq!(
            member_latch(&sim),
            Some(true),
            "streams {streams}: his turns latched the team"
        );
        unlatch(&mut sim, team);
        let before = sim.team_latches_planned();
        frame(&mut sim, &rules);
        assert_eq!(
            member_latch(&sim),
            Some(true),
            "streams {streams}: his next turn latched it again"
        );
        sim.team_latches_planned() - before
    });
    assert_eq!(
        planned,
        [1, 0],
        "the phased pass plans the latch side by side; the serial walk plans no turn"
    );
}

/// A resting infantryman's team loses its leaving-map byte while he sleeps,
/// as a new mission target on the playfield clears it (here written
/// directly, on a suspended team that gives him no orders). In the serial
/// walk his counted visit sets the byte again, as his turn would, and he
/// sleeps on; in the phased pass his post-movement turn does. Either way
/// the world matches a twin whose objects never sleep, frame by frame.
#[test]
fn a_sleeping_infantrymans_counted_visit_latches_his_team_as_his_turn_does() {
    for streams in [false, true] {
        sleeping_member_relatches_his_team(streams);
    }
}

fn sleeping_member_relatches_his_team(streams: bool) {
    let rules = fighter_rules();
    let (mut sleeping, team) = standing_member(&rules, streams, true);
    let (mut awake, _) = standing_member(&rules, streams, false);
    // Until he sleeps with a frame to spare before his next timer.
    let mut steps = 0;
    loop {
        assert_eq!(
            frame(&mut sleeping, &rules),
            frame(&mut awake, &rules),
            "streams {streams}: the twins differ after step {steps}"
        );
        steps += 1;
        let now = sleeping.session().binary_frame();
        if sleeping
            .entities()
            .sleeps_until(MAN)
            .is_some_and(|(wake_at, _)| wake_at > now + 2)
        {
            break;
        }
        assert!(steps < 200, "streams {streams}: the man never fell asleep");
    }
    assert_eq!(
        member_latch(&sleeping),
        Some(true),
        "streams {streams}: his turns latched the team"
    );
    unlatch(&mut sleeping, team);
    unlatch(&mut awake, team);
    assert!(
        sleeping.entities().sleeps_until(MAN).is_some(),
        "streams {streams}: the team's write leaves him asleep"
    );
    let counted = sleeping.idle_sleep_counts().1;
    assert_eq!(
        frame(&mut sleeping, &rules),
        frame(&mut awake, &rules),
        "streams {streams}: the twins differ on the frame after the write"
    );
    assert!(
        sleeping.idle_sleep_counts().1 > counted,
        "streams {streams}: his visit was counted"
    );
    if !streams {
        assert!(
            sleeping.entities().sleeps_until(MAN).is_some(),
            "his counted visit left him asleep"
        );
    }
    assert_eq!(
        member_latch(&sleeping),
        Some(true),
        "streams {streams}: his visit latched the team"
    );
    assert_eq!(
        member_latch(&awake),
        Some(true),
        "streams {streams}: his turn latched the team"
    );
    for step in 0..8 {
        assert_eq!(
            frame(&mut sleeping, &rules),
            frame(&mut awake, &rules),
            "streams {streams}: the twins differ {step} frames on"
        );
    }
}

#[test]
fn a_guard_beyond_the_map_stays_with_his_team_until_release() {
    use crate::map::authored_overlay::NativeOverlayMapShape;
    use crate::map::playfield::PlayfieldBounds;
    use crate::sim::team_script_vm::passes::{SimTeamMembership, TeamRosterVm};
    let rules = fighter_rules();
    let cells: Vec<_> = NativeOverlayMapShape::new(32, 32)
        .recalc_cells()
        .into_iter()
        .map(|(x, y)| (x as u16, y as u16))
        .collect();
    for streams in [false, true] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 519, 64);
        sim.separate_turn_streams(streams);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_raw_local_size(
            32,
            32,
            [2, 4, 28, 22],
        )));
        sim.set_playfield_size_height_for_test(Some(32));
        let mut terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
        terrain.test_set_native_allocated_cells(&cells);
        sim.install_resolved_terrain_for_new_map(terrain);
        assert!(sim.rebuild_dynamic_navigation(&rules));
        // The packed entry reaches a real cell in the next row, while the
        // actor's position stays outside the full map.
        assert_eq!(
            sim.spawn_from_map(
                &[
                    MapEntity {
                        cell_x: 529,
                        mission: Some(MissionType::Guard),
                        ..placed("E1", EntityCategory::Infantry, 15)
                    },
                    MapEntity {
                        owner: "Russians".into(),
                        cell_x: 42,
                        ..placed("E1", EntityCategory::Infantry, 28)
                    },
                ],
                Some(&rules)
            ),
            2
        );
        // As in standing_member, start ready so the missing art sequences
        // do not keep the guard awake by themselves.
        sim.entities_mut_for_test()
            .get_mut(MAN)
            .unwrap()
            .mission_leaf
            .set_infantry_doing_verified(0)
            .unwrap();
        let team = crate::sim::team_script_vm::join_team_for_test(&mut sim, &[MAN], false, false);
        let state = sim
            .team_script_vm_mut()
            .vm_mut()
            .teams
            .get_mut(&team)
            .unwrap();
        state.suspended = true;
        state.suspend_timer = crate::sim::timer::CdTimer::started(0, 100_000);
        sim.sleep_idle_objects(true);
        for _ in 0..8 {
            frame(&mut sim, &rules);
            assert!(sim.entities().sleeps_until(MAN).is_none());
        }
        assert_eq!(member_latch(&sim), Some(false));
        assert_eq!(
            sim.entities().current_mission(MAN),
            Some(MissionType::Guard)
        );
        sim.team_remove_member_for_test(team, MAN, false, &rules);
        assert_eq!(member_latch(&sim), None);
        frame(&mut sim, &rules);
        assert!(!sim.entities().contains(MAN));
        assert!(sim.entities().contains(2));
    }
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
