//! Steady objects change no result: a tank and an infantryman crossing the
//! map, or standing hurt with the tank holding a target, and retail Prism
//! and Gattling Tanks that fight and then stand, and twins with the switch
//! off, stay in the same state and play the same sounds, frame by frame.

use super::{FrameEffects, Simulation, TickLane};
use crate::map::entities::{EntityCategory, MapEntity};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::idle_sleep::check_idle_sleep;
use crate::sim::world::idle_sleep::sleep_idle_objects;
use crate::sim::world::idle_sleep::steady_ai_visits;
use crate::sim::world::sim_frame_upkeep::prepare_unit_voice_visits;

const TANK: u64 = 1;
const GI: u64 = 2;

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\n[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n[AircraftTypes]\n\
         [BuildingTypes]\n\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nSight=6\n\
         [E1]\nStrength=125\nArmor=none\nSpeed=4\nSight=5\n",
    ))
    .expect("steady object test rules parse")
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

/// A skirmish with a tank and an infantryman ordered across the map,
/// steady visits counted or not.
fn movers(rules: &RuleSet, steady: bool) -> Simulation {
    let mut sim = Simulation::with_seed(0x51EE_9000_0003);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim.spawn_from_map(
        &[
            placed("MTNK", EntityCategory::Unit, 10),
            placed("E1", EntityCategory::Infantry, 14),
        ],
        Some(rules),
    );
    sleep_idle_objects(&mut sim.substrate.entities, &mut sim.idle_sleep, steady);
    let americans = sim.interner.get("Americans").unwrap();
    for (id, target_ry) in [(TANK, 10), (GI, 14)] {
        sim.queue_command(CommandEnvelope::new(
            americans,
            sim.session.tick() + 1,
            Command::Move {
                entity_id: id,
                target_rx: 26,
                target_ry,
            },
        ));
    }
    sim
}

/// One frame; what it leaves: the state hash, both objects and the sounds.
fn frame(sim: &mut Simulation, rules: &RuleSet) -> (u64, String, String) {
    let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
    let output = sim
        .advance_app_frame(
            &commands,
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("fixture frame completes");
    let objects =
        [TANK, GI].map(|id| serde_json::to_value(sim.substrate.entities.get(id)).unwrap());
    (
        sim.state_hash(),
        serde_json::to_string(&objects).unwrap(),
        format!("{:?}", output.sound_events),
    )
}

/// Both movers go steady between their timers, and each thing a counted
/// visit would miss makes it run: the mission and scan timers on the way and
/// after arriving, a hand-out (the tank damaged, then repaired, whose
/// estimated health then recovers on its frames), a stage clock left
/// running, and the client's pending voices. The twins match frame by frame.
#[test]
fn steady_movers_match_their_twins_frame_by_frame() {
    let rules = rules();
    let mut steady = movers(&rules, true);
    let mut full = movers(&rules, false);
    for step in 0..360 {
        for sim in [&mut steady, &mut full] {
            let now = sim.session.binary_frame() as i32;
            match step {
                40 => sim
                    .substrate
                    .entities
                    .get_mut(TANK)
                    .unwrap()
                    .health
                    .set(200),
                70 => sim
                    .substrate
                    .entities
                    .get_mut(TANK)
                    .unwrap()
                    .health
                    .set(300),
                200 => sim
                    .substrate
                    .entities
                    .get_mut(GI)
                    .unwrap()
                    .restart_native_stage(0, now, 3),
                // The client names the objects whose voice it waits on before
                // each frame (the frame forgets them).
                230..233 => {
                    prepare_unit_voice_visits(&mut sim.unit_voice_visit_interest, [TANK, GI].into())
                }
                _ => {}
            }
        }
        if step == 40 {
            assert!(!steady.steady(TANK), "a mutable hand-out ends the mark");
        }
        if step == 230 {
            assert!(steady.steady(TANK) && steady.steady(GI), "both are steady");
        }
        let counted = steady_ai_visits(&steady.idle_sleep);
        assert_eq!(
            frame(&mut steady, &rules),
            frame(&mut full, &rules),
            "the twins differ after step {step}"
        );
        if (230..233).contains(&step) {
            assert_eq!(
                steady_ai_visits(&steady.idle_sleep),
                counted,
                "a pending voice runs the visit"
            );
        }
    }
    let counted = steady_ai_visits(&steady.idle_sleep);
    assert!(counted > 300, "{counted} visits counted");
    assert_eq!(
        steady_ai_visits(&full.idle_sleep),
        0,
        "the switch counts none"
    );
}

/// Check mode runs every visit a steady object would count and compares.
#[test]
fn every_visit_a_steady_object_would_count_changes_only_its_counters() {
    let rules = rules();
    let mut sim = movers(&rules, true);
    check_idle_sleep(&mut sim.idle_sleep, true);
    for _ in 0..360 {
        frame(&mut sim, &rules);
    }
    assert!(steady_ai_visits(&sim.idle_sleep) > 300);
}

/// Retail Grizzlies and GIs of one human house, ordered across the arena
/// (the other house is human too), with idle sleep on (steady visits) or
/// off, and turn streams on (the pass plans visits) or off. Returns the
/// movers and the mission each gets queued behind its Move:
/// [`queue_missions`] queues an Attack behind a tank's and a Guard behind a
/// GI's.
fn queued_movers(
    rules: &RuleSet,
    steady: bool,
    streams: bool,
) -> (Simulation, Vec<(u64, MissionType)>) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 0x51EE_9000_0007, 32);
    let russians = sim.interner.intern("Russians");
    sim.houses_mut_for_test()
        .get_mut(&russians)
        .expect("the arena's computer house")
        .set_is_human_for_test(true);
    crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, rules);
    crate::sim::world::sim_construction::resolve_type_handles(
        &mut sim.interner,
        &mut sim.rule_handles,
        rules,
    );
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    // A house left without buildings loses on the first frame.
    for (house, cell) in [("Americans", 4), ("Russians", 26)] {
        sim.spawn_object("GAPOWR", house, cell, cell, 0, rules)
            .expect("a plant spawns");
    }
    let americans = sim.interner.get("Americans").unwrap();
    let mut movers = Vec::new();
    for n in 0..3 {
        for (kind, rx, from, queued) in [
            ("MTNK", 6 + 4 * n, 7, MissionType::Attack),
            ("E1", 8 + 4 * n, 9, MissionType::Guard),
        ] {
            let id = sim
                .spawn_object(kind, "Americans", rx, from, 0, rules)
                .expect("a tank or GI spawns");
            sim.queue_command(CommandEnvelope::new(
                americans,
                sim.session.tick() + 1,
                Command::Move {
                    entity_id: id,
                    target_rx: rx,
                    target_ry: 17,
                },
            ));
            movers.push((id, queued));
        }
    }
    sleep_idle_objects(&mut sim.substrate.entities, &mut sim.idle_sleep, steady);
    crate::sim::world::turn_streams::separate_turn_streams(&mut sim.turn_streams, streams);
    (sim, movers)
}

/// Each mover's mission queued behind its Move.
fn queue_missions(sim: &mut Simulation, movers: &[(u64, MissionType)]) {
    for &(id, mission) in movers {
        crate::sim::mission::authority::queue_mission(&mut sim.substrate.entities, id, mission);
    }
}

/// One frame; what it leaves: the state hash, the store's save form (which
/// reads a sleeper as settled) and the sounds.
fn store_frame(sim: &mut Simulation, rules: &RuleSet) -> (u64, String, String) {
    let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
    let output = sim
        .advance_app_frame(
            &commands,
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("fixture frame completes");
    (
        sim.state_hash(),
        serde_json::to_string(&sim.substrate.entities).unwrap(),
        format!("{:?}", output.sound_events),
    )
}

/// The step a queued mission waits from: the movers are on their way.
const QUEUE_STEP: usize = 12;

/// A mover on Move is not ready to commence the mission queued behind it
/// (`UnitClass::AI` at `0x00736465`, `InfantryClass::AI` at `0x0051BC51`),
/// so its visit's Ready/Commence writes nothing and the visit stays steady;
/// once the mover stops, the queued mission commences on the frame it
/// would. The twins match frame by frame, with and without turn streams.
#[test]
fn steady_movers_with_a_queued_mission_match_their_twins_frame_by_frame() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    for streams in [true, false] {
        let (mut steady, movers) = queued_movers(rules, true, streams);
        let (mut full, _) = queued_movers(rules, false, streams);
        let (mut queued_frames, mut steady_queued) = (0, 0);
        let mut waited_moving = std::collections::BTreeSet::new();
        for step in 0..400 {
            if step == QUEUE_STEP {
                queue_missions(&mut steady, &movers);
                queue_missions(&mut full, &movers);
            }
            assert_eq!(
                store_frame(&mut steady, rules),
                store_frame(&mut full, rules),
                "the twins differ after step {step} (turn streams {streams})"
            );
            let speed =
                crate::sim::movement::SpeedRules::new(rules, &steady.interner, &steady.houses);
            let now = steady.session.binary_frame();
            for &(id, _) in &movers {
                let entity = steady.substrate.entities.get(id).unwrap();
                if entity.mission.queued() == MissionId::NONE {
                    continue;
                }
                queued_frames += 1;
                if steady.steady(id) {
                    steady_queued += 1;
                }
                if crate::sim::movement::motion_query::is_moving_now(entity, speed, now) {
                    waited_moving.insert(id);
                }
            }
        }
        // The movers arrive 15 to 18 frames after the missions are queued.
        assert!(
            queued_frames > 80 && steady_queued * 5 >= queued_frames * 4,
            "{steady_queued} of {queued_frames} frames with a mission queued were steady \
             (turn streams {streams})"
        );
        assert_eq!(
            waited_moving.len(),
            movers.len(),
            "every queued mission waited while its mover moved (turn streams {streams})"
        );
        for &(id, mission) in &movers {
            let entity = steady.substrate.entities.get(id).unwrap();
            assert_eq!(
                entity.mission.queued(),
                MissionId::NONE,
                "{id}'s queued {mission:?} commenced once it stopped (turn streams {streams})"
            );
        }
    }
}

/// With turn streams the pass plans a mover's turns side by side: Phase 1
/// counts the steady visit, Phase 3 plans the turn after movement, while
/// the mission queued behind its Move waits. The serial walk, which check
/// mode forces and where it runs every visit a steady object would count
/// and compares, leaves every frame the same.
#[test]
fn queued_movers_plan_their_turns_as_the_serial_walk_does() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let (mut planned, movers) = queued_movers(rules, true, true);
    let (mut serial, _) = queued_movers(rules, true, true);
    check_idle_sleep(&mut serial.idle_sleep, true);
    for step in 0..400 {
        if step == QUEUE_STEP {
            queue_missions(&mut planned, &movers);
            queue_missions(&mut serial, &movers);
        }
        assert_eq!(
            store_frame(&mut planned, rules),
            store_frame(&mut serial, rules),
            "the twins differ after step {step}"
        );
    }
    assert!(steady_ai_visits(&planned.idle_sleep) > 200);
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
    sim.session.game_options_mut_for_test().short_game = false;
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    // Both owners' houses, the fighters' to heal them.
    for name in ["Americans", "Russians"] {
        let house = sim.interner.intern(name);
        sim.houses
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
    sleep_idle_objects(&mut sim.substrate.entities, &mut sim.idle_sleep, steady);
    crate::sim::team_script_vm::join_team_for_test(
        &sim.substrate.entities,
        &mut sim.interner,
        &mut sim.team_script_vm,
        &[TANK],
        false,
        false,
    );
    let americans = sim.interner.get("Americans").unwrap();
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .grant_self_heal(1, 1);
    sim.substrate
        .entities
        .get_mut(TANK)
        .unwrap()
        .health
        .set(200);
    sim.substrate.entities.get_mut(GI).unwrap().health.set(60);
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
                steady.steady(TANK) && steady.steady(GI),
                "both are steady, hurt, the tank holding its target"
            );
        }
        assert_eq!(
            frame(&mut steady, &rules),
            frame(&mut full, &rules),
            "the twins differ after step {step}"
        );
    }
    let tank = steady.substrate.entities.get(TANK).unwrap();
    assert!(
        tank.attack_target.target().is_some(),
        "the tank held its target"
    );
    assert!(tank.health.current() > 200, "the house healed the tank");
    let counted = steady_ai_visits(&steady.idle_sleep);
    assert!(counted > 300, "{counted} visits counted");
}

/// Check mode runs every visit a hurt or target-holding steady object would
/// count and compares.
#[test]
fn every_visit_a_steady_fighter_would_count_changes_only_its_counters() {
    let rules = fighter_rules();
    let mut sim = fighters(&rules, true);
    check_idle_sleep(&mut sim.idle_sleep, true);
    for step in 0..300 {
        if step == 100 {
            assert!(sim.steady(TANK) && sim.steady(GI), "both are steady");
        }
        frame(&mut sim, &rules);
    }
    assert!(steady_ai_visits(&sim.idle_sleep) > 300);
}

/// The step at which the Iron Curtain covers [`fighters`]' enemy tank.
const CURTAIN_STEP: usize = 120;

/// The Iron Curtain covers the enemy tank: no computer house's object may
/// fire at it (`TechnoClass::GetFireError @ 0x006FC0B0`, T16).
fn curtain_enemy(sim: &mut Simulation) {
    let now = sim.session.binary_frame();
    let enemy = sim
        .substrate
        .entities
        .get_mut(ENEMY)
        .expect("the enemy tank");
    crate::sim::superweapon::invulnerability::techno_iron_curtain(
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
        super::steady_ai::serial_target_check_for_test(serial);
        let mut sim = fighters(&rules, true);
        sim.separate_turn_streams(streams);
        let mut curtained_at = 0;
        let mut dropped_at = None;
        let frames: Vec<_> = (0..240)
            .map(|step| {
                let now = sim.session.binary_frame();
                if step == CURTAIN_STEP {
                    curtain_enemy(&mut sim);
                    curtained_at = now;
                }
                let out = frame(&mut sim, &rules);
                if dropped_at.is_none()
                    && sim
                        .substrate
                        .entities
                        .get(TANK)
                        .is_some_and(|tank| tank.attack_target.target().is_none())
                {
                    dropped_at = Some(now);
                }
                out
            })
            .collect();
        super::steady_ai::serial_target_check_for_test(false);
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
    check_idle_sleep(&mut sim.idle_sleep, true);
    for step in 0..240 {
        if step == CURTAIN_STEP {
            curtain_enemy(&mut sim);
        }
        frame(&mut sim, &rules);
    }
    assert!(
        sim.substrate
            .entities
            .get(TANK)
            .is_some_and(|tank| tank.attack_target.target().is_none()),
        "the tank let go of its curtained target"
    );
    assert!(steady_ai_visits(&sim.idle_sleep) > 200);
}

/// Records, per Gattling loop owner, the moves of its loop and the sound
/// events naming it, in the order the client gets them.
#[derive(Default)]
struct HeardLoops {
    delivered: usize,
    calls: Vec<(u64, String)>,
}

impl super::SoundBoundary for HeardLoops {
    fn consume(&mut self, _: super::ClientWorld<'_>, _: &RuleSet, events: &[super::SimSoundEvent]) {
        for event in &events[self.delivered..] {
            let owner = match event {
                super::SimSoundEvent::GattlingLoop { owner, .. }
                | super::SimSoundEvent::GattlingLoopStop { owner }
                | super::SimSoundEvent::GattlingLoopRelease { owner } => *owner,
                _ => continue,
            };
            self.calls.push((owner, format!("{event:?}")));
        }
        self.delivered = events.len();
    }

    fn delivered(&self) -> usize {
        self.delivered
    }

    fn update_looping_sound(
        &mut self,
        _: super::ClientWorld<'_>,
        owner: u64,
        world: crate::sim::anim_class::AnimWorldCoord,
    ) {
        if crate::sim::combat::gattling::gattling_sound_techno(owner).is_some() {
            self.calls.push((owner, format!("move {world:?}")));
        }
    }
}

/// Retail Prism Tanks (a charge turret) and Gattling Tanks of one human
/// house, with conscripts of the other in their reach; idle sleep on or
/// off, turn streams on (the object pass plans steady visits) or off (the
/// serial walk counts them). Returns the simulation and the tanks.
fn turrets(rules: &RuleSet, sleep: bool, streams: bool) -> (Simulation, Vec<u64>, Vec<u64>) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 0x51EE_9000_0005, 32);
    let russians = sim.interner.intern("Russians");
    sim.houses_mut_for_test()
        .get_mut(&russians)
        .expect("the arena's computer house")
        .set_is_human_for_test(true);
    crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, rules);
    crate::sim::world::sim_construction::resolve_type_handles(
        &mut sim.interner,
        &mut sim.rule_handles,
        rules,
    );
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    // A house left without buildings loses on the first frame.
    for (house, cell) in [("Americans", 4), ("Russians", 26)] {
        sim.spawn_object("GAPOWR", house, cell, cell, 0, rules)
            .expect("a plant spawns");
    }
    let prisms: Vec<u64> = (0..3)
        .map(|n| {
            sim.spawn_object("SREF", "Americans", 8 + 5 * n, 12, 0, rules)
                .expect("a Prism Tank spawns")
        })
        .collect();
    let gattlings: Vec<u64> = (0..3)
        .map(|n| {
            sim.spawn_object("YTNK", "Americans", 10 + 5 * n, 12, 0, rules)
                .expect("a Gattling Tank spawns")
        })
        .collect();
    for n in 0..4 {
        sim.spawn_object("E2", "Russians", 9 + 4 * n, 17, 0, rules)
            .expect("a conscript spawns");
    }
    sleep_idle_objects(&mut sim.substrate.entities, &mut sim.idle_sleep, sleep);
    crate::sim::world::turn_streams::separate_turn_streams(&mut sim.turn_streams, streams);
    (sim, prisms, gattlings)
}

/// One frame heard through `heard`; what it leaves: the state hash, every
/// object, the sound events and each Gattling loop's moves and events.
fn turret_frame(
    sim: &mut Simulation,
    rules: &RuleSet,
    heard: &mut HeardLoops,
) -> (
    u64,
    String,
    String,
    std::collections::BTreeMap<u64, Vec<String>>,
) {
    // Each frame delivers its own events from the first.
    heard.delivered = 0;
    let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
    let output = sim
        .advance_app_frame(
            &commands,
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::for_sound(heard),
        )
        .expect("fixture frame completes");
    let mut loops = std::collections::BTreeMap::<u64, Vec<String>>::new();
    for (owner, call) in heard.calls.drain(..) {
        loops.entry(owner).or_default().push(call);
    }
    (
        sim.state_hash(),
        // The save form, which reads a sleeping conscript as settled.
        serde_json::to_string(&sim.substrate.entities).unwrap(),
        format!("{:?}", output.sound_events),
        loops,
    )
}

/// The tanks shoot the conscripts down, then stand. A Prism Tank goes
/// steady once its rearm countdown has run out and its charge index rests
/// at 0, a Gattling Tank while it neither fights nor holds a timer of its
/// visit; the count moves a Gattling's loop as its visit would. The twins
/// match frame by frame, each loop's moves and events included, whether the
/// object pass plans the steady visits or the serial walk counts them.
#[test]
fn steady_charge_turrets_and_gattlings_match_their_twins_frame_by_frame() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    for streams in [true, false] {
        let (mut steady, prisms, gattlings) = turrets(rules, true, streams);
        let (mut full, ..) = turrets(rules, false, streams);
        let mut steady_heard = HeardLoops::default();
        let mut full_heard = HeardLoops::default();
        let (mut steady_prisms, mut steady_gattlings) = (0, 0);
        let mut moves = 0;
        for step in 0..400 {
            let left = turret_frame(&mut steady, rules, &mut steady_heard);
            assert_eq!(
                left,
                turret_frame(&mut full, rules, &mut full_heard),
                "the twins differ after step {step} (turn streams {streams})"
            );
            moves += left
                .3
                .values()
                .flatten()
                .filter(|call| call.starts_with("move"))
                .count();
            steady_prisms += prisms.iter().filter(|&&id| steady.steady(id)).count();
            steady_gattlings += gattlings.iter().filter(|&&id| steady.steady(id)).count();
        }
        // Three of each kind over 400 frames: most frames after the fight.
        assert!(
            steady_prisms > 100,
            "{steady_prisms} steady Prism Tank frames (turn streams {streams})"
        );
        assert!(
            steady_gattlings > 100,
            "{steady_gattlings} steady Gattling Tank frames (turn streams {streams})"
        );
        assert!(
            moves > 900,
            "{moves} loop moves heard (turn streams {streams})"
        );
        let russians = steady.interner.get("Russians").expect("the arena's house");
        let left = steady
            .substrate
            .entities
            .values()
            .filter(|entity| entity.owner() == russians && entity.health.current() > 0)
            .count();
        assert_eq!(
            left, 1,
            "the tanks shot every conscript down, the plant stands (turn streams {streams})"
        );
    }
}

/// Check mode runs every visit a steady Prism or Gattling Tank would count
/// and compares.
#[test]
fn every_visit_a_steady_turret_would_count_changes_only_its_counters() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let (mut sim, prisms, gattlings) = turrets(rules, true, false);
    check_idle_sleep(&mut sim.idle_sleep, true);
    let mut heard = HeardLoops::default();
    let mut went_steady = std::collections::BTreeSet::new();
    for _ in 0..400 {
        turret_frame(&mut sim, rules, &mut heard);
        went_steady.extend(
            prisms
                .iter()
                .chain(&gattlings)
                .copied()
                .filter(|&id| sim.steady(id)),
        );
    }
    assert!(prisms.iter().any(|id| went_steady.contains(id)));
    assert!(gattlings.iter().any(|id| went_steady.contains(id)));
    assert!(steady_ai_visits(&sim.idle_sleep) > 300);
}
