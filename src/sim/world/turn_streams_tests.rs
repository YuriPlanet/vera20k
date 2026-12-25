//! Turn streams (`turn_streams`): each Logic slot's turn draws from its own
//! stream, and the Scenario table gives each live object pass one draw.

use super::Simulation;
use crate::rules::ruleset::RuleSet;
use crate::sim::rng::{SimRng, trace_draws};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::idle_sleep::check_idle_sleep;
use crate::sim::world::idle_sleep::idle_sleep_counts;
use crate::sim::world::idle_sleep::sleep_idle_objects;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::turn_streams::separate_turn_streams;
use std::collections::BTreeMap;

/// A skirmish of two human houses, each with a power plant, and `count`
/// retail GIs (Americans) standing on Guard in a row: each GI scans every
/// targeting delay and fidgets, drawing in its own turn, and nothing draws
/// outside the turns.
fn standing_gis(rules: &RuleSet, count: u16, streams: bool) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 0x7055_0000_0001, 32);
    let russians = sim.interner.intern("Russians");
    sim.houses_mut_for_test()
        .get_mut(&russians)
        .expect("the arena's computer house")
        .set_is_human_for_test(true);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    // A house left without buildings loses on the first frame.
    for (house, cell) in [("Americans", 4), ("Russians", 26)] {
        sim.spawn_object("GAPOWR", house, cell, cell, 0, rules)
            .expect("a plant spawns");
    }
    for n in 0..count {
        sim.spawn_object("E1", "Americans", 8 + 3 * n, 16, 0, rules)
            .expect("a GI spawns");
    }
    separate_turn_streams(&mut sim.turn_streams, streams);
    sim
}

fn frame(sim: &mut Simulation, rules: &RuleSet) {
    let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
    sim.advance_app_frame(
        &commands,
        rules,
        33,
        super::TickLane::Ordinary,
        &mut super::FrameEffects::default(),
    )
    .expect("an ordinary frame");
}

/// How many draws take `before`'s table to `after`'s.
fn table_draws(before: &SimRng, after: &SimRng) -> usize {
    let mut table = before.clone();
    for count in 0..10_000 {
        if table.state() == after.state() {
            return count;
        }
        table.next_u32();
    }
    panic!("the table moved by 10,000 draws or more");
}

/// With the switch off every turn draws the Scenario table in Logic order,
/// as gamemd does, and the order decides what each object draws. With it on
/// the table gives each pass one draw, its key; each slot's draws come from
/// its own object's stream, the same values on the same frames with the
/// Logic vector reversed; and idle sleep's check, which compares the stream
/// as a sleeper's turn begins and ends, still finds those turns draw nothing.
/// The check hashes the whole world twice a turn, so only the forward run
/// with streams makes it; every run sleeps, and the reversed one must match
/// the checked one draw for draw.
#[test]
fn turns_draw_their_own_streams_in_any_logic_order() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let run = |streams: bool, reversed: bool| {
        let mut sim = standing_gis(rules, 4, streams);
        if reversed {
            let mut order = sim.logic_order().to_vec();
            order.reverse();
            sim.set_logic_order_for_test(order);
        }
        sleep_idle_objects(&mut sim.substrate.entities, &mut sim.idle_sleep, true);
        check_idle_sleep(&mut sim.idle_sleep, streams && !reversed);
        let mut by_object = BTreeMap::<u64, Vec<(u32, u64)>>::new();
        for n in 0..200 {
            let at = sim.session.binary_frame();
            let (before, main) = (sim.scenario_rng.clone(), sim.main_rng.state());
            let (_, draws) = trace_draws(|| frame(&mut sim, rules));
            assert_eq!(sim.main_rng.state(), main, "frame {n} drew from Main");
            let count = |stream: &str, in_slot: bool| {
                draws
                    .iter()
                    .filter(|draw| draw["stream"] == stream)
                    .filter(|draw| !draw["logic_object"].is_null() == in_slot)
                    .count()
            };
            // Every traced table draw is the Scenario stream's.
            let advanced = table_draws(&before, &sim.scenario_rng);
            assert_eq!(advanced, count("table", true) + count("table", false));
            assert_eq!(
                count("turn", false),
                0,
                "frame {n}: a turn draw outside a slot"
            );
            if streams {
                assert_eq!(count("table", true), 0, "frame {n}: a turn drew the table");
                assert_eq!(advanced, 1, "frame {n}: the pass's key alone");
            } else {
                assert_eq!(
                    count("table", false),
                    0,
                    "frame {n}: a draw outside the turns"
                );
                assert_eq!(count("turn", true), 0, "frame {n}: a turn stream");
            }
            for draw in draws.iter().filter(|draw| !draw["logic_object"].is_null()) {
                if streams {
                    assert_eq!(draw["turn_object"], draw["logic_object"], "frame {n}");
                }
                let object = draw["logic_object"].as_u64().unwrap();
                let value = draw["value"].as_u64().unwrap();
                by_object.entry(object).or_default().push((at, value));
            }
        }
        let (_, slept) = idle_sleep_counts(&sim.substrate.entities, &sim.idle_sleep);
        assert!(slept > 50, "{slept} turns were slept or checked");
        by_object
    };
    let forward = run(true, false);
    let drawn: usize = forward.values().map(Vec::len).sum();
    assert!(
        forward.len() > 2 && drawn > 20,
        "{} objects drew {drawn} times",
        forward.len()
    );
    assert_eq!(forward, run(true, true));
    assert_ne!(run(false, false), run(false, true));
}

/// With turn streams on the pass runs by phases, and Phase 3 decides side by
/// side the fire of each shooter it leaves to its serial walk. A shooter's
/// visit takes its decision unless an earlier visit has written it or its
/// target, which most don't, and every frame ends as it does when each visit
/// decides again; debug builds also decide again at every take and check
/// that the weapon and the code match (`combat::parallel_fire::FireAnswers`).
/// Tanks, GIs and conscripts of two human houses trade fire across a gap.
#[test]
fn shooters_take_the_fire_decisions_phase_3_made_while_they_hold() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let fight = |answers: bool| {
        let mut sim = standing_gis(rules, 0, true);
        if !answers {
            sim.fire_answers.turn_off_for_test();
        }
        for n in 0..5 {
            for (kind, house, y) in [
                ("E1", "Americans", 13),
                ("MTNK", "Americans", 14),
                ("HTNK", "Russians", 17),
                ("E2", "Russians", 18),
            ] {
                sim.spawn_object(kind, house, 8 + 3 * n, y, 0, rules)
                    .expect("a soldier or tank spawns");
            }
        }
        let hashes: Vec<u64> = (0..150)
            .map(|_| {
                frame(&mut sim, rules);
                sim.state_hash()
            })
            .collect();
        (hashes, sim.fire_answer_counts())
    };
    let (taken, (offered, reused)) = fight(true);
    assert!(
        offered > 40 && reused * 2 > offered && reused <= offered,
        "{reused} of {offered} decisions taken"
    );
    let (decided_again, _) = fight(false);
    let first_apart = taken.iter().zip(&decided_again).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// One frame, as [`frame`]; what it leaves: the sound events it made.
fn frame_sounds(sim: &mut Simulation, rules: &RuleSet) -> Vec<super::SimSoundEvent> {
    let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
    sim.advance_app_frame(
        &commands,
        rules,
        33,
        super::TickLane::Ordinary,
        &mut super::FrameEffects::default(),
    )
    .expect("an ordinary frame")
    .sound_events
}

/// Each Gattling loop's events in `events`, in order, the report's pick
/// aside: a Main draw, which the plan's commit makes in its own order.
fn gattling_loop_events(events: &[super::SimSoundEvent]) -> BTreeMap<u64, Vec<String>> {
    let mut loops = BTreeMap::<u64, Vec<String>>::new();
    for event in events {
        let (owner, what) = match event {
            super::SimSoundEvent::GattlingLoop { owner, world, .. } => {
                (*owner, format!("loop at {world:?}"))
            }
            super::SimSoundEvent::GattlingLoopStop { owner } => (*owner, "stop".to_owned()),
            super::SimSoundEvent::GattlingLoopRelease { owner } => (*owner, "release".to_owned()),
            _ => continue,
        };
        loops.entry(owner).or_default().push(what);
    }
    loops
}

/// One frame of [`gattling_tails_stay_on_the_parallel_plan_with_the_same_frames`]:
/// the state hash, each tank's `+0x148` turret frame (outside the hash),
/// Main's state (each report's pick is a draw on it, in the plan's order, so
/// only their count shows) and each Gattling loop's events.
type GattlingFrame = (u64, Vec<String>, u64, BTreeMap<u64, Vec<String>>);

/// Phase 3 plans side by side the firing-update tail of a Gattling that does
/// not fire this frame (`combat::parallel_fire::GattlingTail`): its stage
/// charges while it faces, rearms or turns, and winds down once its target
/// is gone. Retail Gattling Tanks shoot down conscripts and stand; every frame
/// ends as it does when each Gattling goes to the serial walk, turret frames
/// and Main's draws included, and each loop hears the same events.
#[test]
fn gattling_tails_stay_on_the_parallel_plan_with_the_same_frames() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let fight = |serial: bool| {
        crate::sim::combat::parallel_fire::serial_gattling_tail_for_test(serial);
        let mut sim = standing_gis(rules, 0, true);
        let tanks: Vec<u64> = (0..4)
            .map(|n| {
                sim.spawn_object("YTNK", "Americans", 8 + 4 * n, 12, 0, rules)
                    .expect("a Gattling Tank spawns")
            })
            .collect();
        for n in 0..6 {
            sim.spawn_object("E2", "Russians", 7 + 3 * n, 17, 0, rules)
                .expect("a conscript spawns");
        }
        let frames: Vec<GattlingFrame> = (0..300)
            .map(|_| {
                let events = frame_sounds(&mut sim, rules);
                let turrets = tanks
                    .iter()
                    .map(|&id| format!("{:?}", sim.substrate.entities.turret_anim_frame(id)))
                    .collect();
                (
                    sim.state_hash(),
                    turrets,
                    sim.main_rng.state(),
                    gattling_loop_events(&events),
                )
            })
            .collect();
        crate::sim::combat::parallel_fire::serial_gattling_tail_for_test(false);
        let russians = sim.interner.get("Russians").expect("the arena's house");
        let standing = sim
            .substrate
            .entities
            .iter_with_core()
            .filter(|(_, entity, core)| entity.owner() == russians && core.health().current() > 0)
            .count();
        (frames, sim.gattling_tails_planned(), standing)
    };
    let (planned, (tails, charging), standing) = fight(false);
    assert!(
        charging > 50 && tails - charging > 200,
        "{tails} Gattling tails planned side by side, {charging} of them charging"
    );
    assert_eq!(
        standing, 1,
        "the tanks shot every conscript down, the plant stands"
    );
    let heard = planned
        .iter()
        .map(|(.., loops)| loops.values().flatten().count())
        .sum::<usize>();
    assert!(heard > 300, "{heard} loop events");
    let (serial, (none, _), _) = fight(true);
    assert_eq!(
        none, 0,
        "the switch sends every Gattling to the serial walk"
    );
    let first_apart = planned.iter().zip(&serial).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

fn opposing_moves(rules: &RuleSet) -> Simulation {
    let mut sim = standing_gis(rules, 0, true);
    sim.sleep_idle_objects(true);
    let mut orders = Vec::new();
    for n in 0..6 {
        for (kind, house, from, to) in [
            ("MTNK", "Americans", 7, 22),
            ("E1", "Americans", 9, 20),
            ("HTNK", "Russians", 25, 10),
            ("E2", "Russians", 23, 12),
        ] {
            let id = sim
                .spawn_object(kind, house, 6 + 3 * n, from, 0, rules)
                .expect("a soldier or tank spawns");
            orders.push((house, id, 6 + 3 * n, to));
        }
    }
    for (house, id, rx, ry) in orders {
        let owner = sim.interner.intern(house);
        crate::sim::world::command_schedule::queue_command(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            sim.replaying_recorded_commands,
            crate::sim::command::CommandEnvelope::new(
                owner,
                1,
                crate::sim::command::Command::Move {
                    entity_id: id,
                    target_rx: rx,
                    target_ry: ry,
                },
            ),
        );
    }
    sim
}

#[test]
fn prepared_arrivals_match_live_turns_through_combat_and_trajectory_changes() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let run = |serial| {
        super::object_turn::serial_arrivals_for_test(serial);
        let mut sim = opposing_moves(rules);
        sim.batch_path_searches();
        sim.batch_target_scans();
        let frames: Vec<_> = (0..240).map(|_| {
            frame(&mut sim, rules);
            (sim.state_hash(), sim.main_rng.state())
        }).collect();
        (frames, super::object_turn::serial_arrivals_for_test(false))
    };
    let (planned, (walks, tracks)) = run(false);
    assert!(walks > 0 && tracks > 0, "{walks} walks, {tracks} tracks");
    let (live, counts) = run(true);
    assert_eq!(counts, (0, 0));
    assert_eq!(planned.iter().zip(live.iter()).position(|(a, b)| a != b), None);
}

/// Phase 1 plans side by side the visit of a steady object whose Move
/// handler comes due while it moves (`world::parallel_ai`,
/// `steady_ai::steady_move_handler`): the cadence drawn from its own turn
/// stream and the dispatch timer armed. Tanks and soldiers of two human
/// houses, with idle sleep on, cross the field and meet; every frame ends as
/// it does when each such object goes to the serial walk.
#[test]
fn due_move_handlers_stay_on_the_parallel_plan_with_the_same_frames() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let drive = |serial: bool| {
        super::parallel_ai::serial_move_handler_for_test(serial);
        let mut sim = opposing_moves(rules);
        let hashes: Vec<u64> = (0..240)
            .map(|_| {
                frame(&mut sim, rules);
                sim.state_hash()
            })
            .collect();
        super::parallel_ai::serial_move_handler_for_test(false);
        (hashes, sim.steady_move_handlers())
    };
    let (planned, handlers) = drive(false);
    assert!(
        handlers > 100,
        "{handlers} Move handlers ran with their planned visit"
    );
    let (serial, none) = drive(true);
    assert_eq!(
        none, 0,
        "the switch sends every due handler to the serial walk"
    );
    let first_apart = planned.iter().zip(&serial).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// Phase 1 plans side by side the visit of a steady object whose passive
/// block comes due and whose scan finds nothing (`world::parallel_ai`,
/// `techno_ai::passive_scan_finds_nothing`): its commit takes the pass's
/// answer, stamps the scan, draws the delay's jitter from its own turn
/// stream and arms the targeting timer (`Retaliate_And_Scan @ 0x00709820`).
/// Tanks and soldiers of two human houses, with idle sleep and batched scans
/// on, stand out of each other's reach, then cross the field and meet; every
/// frame ends as it does when each such object goes to the serial walk.
#[test]
fn empty_passive_scans_stay_on_the_parallel_plan_with_the_same_frames() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let drive = |serial: bool| {
        super::parallel_ai::serial_passive_scan_for_test(serial);
        let mut sim = standing_gis(rules, 0, true);
        sim.sleep_idle_objects(true);
        sim.batch_target_scans();
        let mut orders = Vec::new();
        for n in 0..6 {
            for (kind, house, from, to) in [
                ("MTNK", "Americans", 5, 22),
                ("E1", "Americans", 7, 20),
                ("HTNK", "Russians", 27, 10),
                ("E2", "Russians", 25, 12),
            ] {
                let id = sim
                    .spawn_object(kind, house, 6 + 3 * n, from, 0, rules)
                    .expect("a soldier or tank spawns");
                orders.push((house, id, 6 + 3 * n, to));
            }
        }
        let mut hashes = Vec::new();
        for step in 0..360 {
            if step == 120 {
                for &(house, id, rx, ry) in &orders {
                    let owner = sim.interner.intern(house);
                    crate::sim::world::command_schedule::queue_command(
                        &sim.session,
                        &mut sim.pending_commands,
                        &sim.local_commands,
                        &sim.dispatch_reserved_slots,
                        &mut sim.frame_command_admissions,
                        sim.replaying_recorded_commands,
                        crate::sim::command::CommandEnvelope::new(
                            owner,
                            sim.session.tick() + 1,
                            crate::sim::command::Command::Move {
                                entity_id: id,
                                target_rx: rx,
                                target_ry: ry,
                            },
                        ),
                    );
                }
            }
            frame(&mut sim, rules);
            hashes.push(sim.state_hash());
        }
        super::parallel_ai::serial_passive_scan_for_test(false);
        (hashes, sim.steady_scans())
    };
    let (planned, scans) = drive(false);
    assert!(
        scans > 100,
        "{scans} empty passive scans ran with their planned visit"
    );
    let (serial, none) = drive(true);
    assert_eq!(
        none, 0,
        "the switch sends every due passive block to the serial walk"
    );
    let first_apart = planned.iter().zip(&serial).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// Phase 1 plans side by side the visit of a steady object whose estimated
/// health recovers (`world::parallel_ai`, `world::steady_ai`): its commit
/// recovers the estimate (Techno6F9F6E) with the counter and the stage
/// clock, as the counted visit does. Standing GIs and tanks of a human
/// house, idle sleep on, have their estimates lowered below their health or
/// raised above it, and count back; every frame ends as it does when each
/// such object goes to the serial walk.
#[test]
fn recovering_estimates_stay_on_the_parallel_plan_with_the_same_frames() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let stand = |serial: bool| {
        super::steady_ai::serial_recover_for_test(serial);
        let mut sim = standing_gis(rules, 6, true);
        sim.sleep_idle_objects(true);
        for n in 0..4 {
            sim.spawn_object("MTNK", "Americans", 8 + 4 * n, 22, 0, rules)
                .expect("a tank spawns");
        }
        let hashes: Vec<u64> = (0..240)
            .map(|step| {
                if step == 20 {
                    let fighters: Vec<(u64, i32)> = sim
                        .substrate
                        .entities
                        .iter_with_core()
                        .filter(|(_, entity, _)| {
                            matches!(
                                entity.category(),
                                crate::map::entities::EntityCategory::Unit
                                    | crate::map::entities::EntityCategory::Infantry
                            )
                        })
                        .map(|(id, _, core)| (id, core.health().current()))
                        .collect();
                    for (n, (id, health)) in fighters.into_iter().enumerate() {
                        let estimate = if n % 3 == 0 { health + 7 } else { health - 40 };
                        *sim.substrate
                            .entities
                            .estimated_health_mut_for_test(id)
                            .expect("a stored fighter") =
                            crate::sim::estimated_health::EstimatedHealth::from_raw(estimate);
                    }
                }
                frame(&mut sim, rules);
                sim.state_hash()
            })
            .collect();
        super::steady_ai::serial_recover_for_test(false);
        (hashes, sim.steady_recovers())
    };
    let (planned, recovers) = stand(false);
    assert!(
        recovers > 150,
        "{recovers} counted visits recovered the estimate"
    );
    let (serial, none) = stand(true);
    assert_eq!(
        none, 0,
        "the switch sends every recovering estimate to the full visit"
    );
    let first_apart = planned.iter().zip(&serial).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// Idle sleep changes no result (`world::idle_sleep`): Phase 1 counts a
/// sleeping or steady object's visit at the object's own place in Logic
/// order, where the visit it stands for would run, so a later visitor's
/// write (an enemy scan lowering its estimate, a shot) comes after it either
/// way. Two sides march into each other, then scan, fire and plan; with sleep
/// on and off every frame matches.
#[test]
fn idle_sleep_changes_no_frame_of_a_skirmish() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let drive = |sleep: bool| {
        let mut sim = standing_gis(rules, 0, true);
        sim.sleep_idle_objects(sleep);
        let mut orders = Vec::new();
        for n in 0..6 {
            for (kind, house, from, to) in [
                ("MTNK", "Americans", 7, 18),
                ("E1", "Americans", 9, 17),
                ("HTNK", "Russians", 25, 14),
                ("E2", "Russians", 23, 15),
            ] {
                let id = sim
                    .spawn_object(kind, house, 6 + 3 * n, from, 0, rules)
                    .expect("a soldier or tank spawns");
                orders.push((house, id, 6 + 3 * n, to));
            }
        }
        for (house, id, rx, ry) in orders {
            let owner = sim.interner.intern(house);
            crate::sim::world::command_schedule::queue_command(
                &sim.session,
                &mut sim.pending_commands,
                &sim.local_commands,
                &sim.dispatch_reserved_slots,
                &mut sim.frame_command_admissions,
                sim.replaying_recorded_commands,
                crate::sim::command::CommandEnvelope::new(
                    owner,
                    1,
                    crate::sim::command::Command::Move {
                        entity_id: id,
                        target_rx: rx,
                        target_ry: ry,
                    },
                ),
            );
        }
        let hashes: Vec<u64> = (0..300)
            .map(|_| {
                frame(&mut sim, rules);
                sim.state_hash()
            })
            .collect();
        let counted = sim.steady_ai_visits() + sim.idle_sleep_counts().1;
        (hashes, counted)
    };
    let (asleep, counted) = drive(true);
    assert!(counted > 300, "{counted} visits counted with sleep on");
    let (awake, none) = drive(false);
    assert_eq!(none, 0, "no visit counted with sleep off");
    let first_apart = asleep.iter().zip(&awake).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// A standing infantryman never sleeps on a cell that could hide him
/// (`world::idle_sleep`): there the Behind indicator (`0x006FA24A`) asks how
/// the screen shows him, which changes with no hand-out to him. GIs stand
/// north-west of where an MCV deploys and sleep on from frame to frame,
/// though each count wakes them for their later turns; the yard (4x4,
/// OccupyHeight 3) comes up in the MCV's movement turn and hides their
/// cells. Its placement wakes them, they stay awake, and every frame matches
/// with sleep on and off.
#[test]
fn gis_behind_a_deploying_yard_stay_awake_with_the_same_frames() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let drive = |sleep: bool| {
        let mut sim = standing_gis(rules, 0, true);
        sim.sleep_idle_objects(sleep);
        let mcv = sim
            .spawn_object("AMCV", "Americans", 12, 16, 0, rules)
            .expect("an MCV spawns");
        // The yard's foundation covers (11..=14, 15..=18); its first
        // diagonal row behind it hides these cells.
        let gis: Vec<u64> = [(10, 15), (10, 16), (10, 17), (11, 14), (12, 14), (13, 14)]
            .into_iter()
            .map(|(x, y)| {
                sim.spawn_object("E1", "Americans", x, y, 0, rules)
                    .expect("a GI spawns")
            })
            .collect();
        let owner = sim.interner.intern("Americans");
        let structures = |sim: &Simulation| {
            sim.substrate
                .entities
                .values()
                .filter(|entity| {
                    entity.category() == crate::map::entities::EntityCategory::Structure
                        && entity.owner() == owner
                })
                .count()
        };
        let plants = structures(&sim);
        let naps = |sim: &Simulation| {
            gis.iter()
                .map(|&gi| sim.substrate.entities.sleeps_until(gi))
                .collect::<Vec<_>>()
        };
        let mut hashes = Vec::new();
        // A sleeper whose count wakes him for his later turns sleeps on
        // (`parallel_ai::counted_infantry_candidate`).
        let mut slept_on = 0;
        let mut before = naps(&sim);
        for _ in 0..30 {
            frame(&mut sim, rules);
            hashes.push(sim.state_hash());
            let now = naps(&sim);
            slept_on += before
                .iter()
                .zip(&now)
                .filter(|(was, is)| was.is_some() && was == is)
                .count();
            before = now;
        }
        crate::sim::world::command_schedule::queue_command(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            sim.replaying_recorded_commands,
            crate::sim::command::CommandEnvelope::new(
                owner,
                sim.session.tick() + 1,
                crate::sim::command::Command::DeployMcv { entity_id: mcv },
            ),
        );
        let sleeping = |sim: &Simulation| {
            gis.iter()
                .filter(|&&gi| sim.substrate.entities.sleeps_until(gi).is_some())
                .count()
        };
        let mut asleep_as_it_came_up = None;
        for _ in 0..150 {
            let asleep = sleeping(&sim);
            let before = structures(&sim);
            frame(&mut sim, rules);
            hashes.push(sim.state_hash());
            if structures(&sim) > before && asleep_as_it_came_up.is_none() {
                asleep_as_it_came_up = Some(asleep);
            }
        }
        // The Behind indicator's question: does each GI's Cell hide him
        // (`cell_hides_objects`)? The fixture loads no asset bindings, so the
        // indicator's spawn fails at each visit, taking an ID all the same
        // (`techno_ai::behind_indicator_step`), and no GI holds the Anim.
        let hidden = gis
            .iter()
            .filter(|&&gi| {
                sim.substrate.entities.get(gi).is_some_and(|entity| {
                    sim.substrate.hidden_occupation.cell_hides_objects(
                        &sim.substrate.occupancy,
                        entity.position.rx(),
                        entity.position.ry(),
                    )
                })
            })
            .count();
        let yard = structures(&sim) > plants;
        (
            hashes,
            yard,
            slept_on,
            asleep_as_it_came_up,
            sleeping(&sim),
            hidden,
        )
    };
    let (asleep_frames, yard, slept_on, asleep, sleeping_after, hidden) = drive(true);
    assert!(yard, "the MCV deploys");
    assert!(slept_on > 0, "sleeping GIs sleep on from frame to frame");
    assert!(
        asleep.is_some_and(|asleep| asleep > 0),
        "GIs sleep as the yard comes up: {asleep:?}"
    );
    let (awake_frames, ..) = drive(false);
    let first_apart = asleep_frames
        .iter()
        .zip(&awake_frames)
        .position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
    assert_eq!(hidden, 6, "the yard hides every GI's Cell");
    assert_eq!(sleeping_after, 0, "no GI sleeps behind the yard");
}

/// A deploying yard hides an uplink. The uplink can sleep once it holds
/// its Behind indicator. Missing art makes it retry on every visit, using
/// an object ID each time. Compare every frame's state hash and multiplayer
/// checksum against an always-awake run in both cases.
#[test]
fn a_building_behind_a_deploying_yard_sleeps_only_holding_its_indicator() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut bound = fixture.rules.clone();
    let behind = bound.general.behind.clone().expect("retail sets Behind=");
    assert_eq!(
        bound.bind_anim_class_assets(&[behind], &assets, "TEM", "TEMPERATE"),
        0
    );
    let drive = |rules: &RuleSet, sleep: bool| {
        let mut sim = standing_gis(rules, 0, true);
        sim.sleep_idle_objects(sleep);
        let mcv = sim
            .spawn_object("AMCV", "Americans", 12, 16, 0, rules)
            .expect("an MCV spawns");
        // The yard covers (11..=14, 15..=18). The uplink's reference cell
        // (10, 16) lies in the diagonal row behind the yard.
        let uplink = sim
            .spawn_object("GASPYSAT", "Americans", 9, 15, 0, rules)
            .expect("an uplink spawns");
        let owner = sim.interner.intern("Americans");
        let hidden = |sim: &Simulation| {
            sim.substrate
                .hidden_occupation
                .cell_hides_objects(&sim.substrate.occupancy, 10, 16)
        };
        let mut frames = Vec::new();
        let mut asleep_as_it_came_up = None;
        let mut asleep_hidden = 0;
        for n in 0..120 {
            if n == 30 {
                crate::sim::world::command_schedule::queue_command(
                    &sim.session,
                    &mut sim.pending_commands,
                    &sim.local_commands,
                    &sim.dispatch_reserved_slots,
                    &mut sim.frame_command_admissions,
                    sim.replaying_recorded_commands,
                    crate::sim::command::CommandEnvelope::new(
                        owner,
                        sim.session.tick() + 1,
                        crate::sim::command::Command::DeployMcv { entity_id: mcv },
                    ),
                );
            }
            let asleep = sim.substrate.entities.sleeps_until(uplink).is_some();
            let was_hidden = hidden(&sim);
            frame(&mut sim, rules);
            let checksum = sim
                .multiplayer_frame_checksum_for_test()
                .expect("a checksum")
                .value;
            frames.push((sim.state_hash(), checksum));
            if hidden(&sim) {
                if !was_hidden {
                    asleep_as_it_came_up = Some(asleep);
                }
                asleep_hidden += usize::from(sim.substrate.entities.sleeps_until(uplink).is_some());
            }
        }
        let holds = sim
            .substrate
            .entities
            .get(uplink)
            .is_some_and(|entity| entity.behind_anim().is_some());
        (frames, asleep_as_it_came_up, asleep_hidden, holds)
    };
    for (rules, art) in [(&fixture.rules, false), (&bound, true)] {
        let (asleep_frames, asleep_as_it_came_up, asleep_hidden, holds) = drive(rules, true);
        let (awake_frames, ..) = drive(rules, false);
        let first_apart = asleep_frames
            .iter()
            .zip(&awake_frames)
            .position(|(a, b)| a != b);
        assert_eq!(
            first_apart, None,
            "the first frame that differs (art {art})"
        );
        assert_eq!(
            asleep_as_it_came_up,
            Some(true),
            "the uplink sleeps as the yard comes up (art {art})"
        );
        assert_eq!(holds, art, "the uplink holds the indicator (art {art})");
        assert_eq!(
            asleep_hidden > 0,
            art,
            "the hidden uplink sleeps only holding the indicator (art {art})"
        );
    }
}

/// #6431. The turret covers its own centre once. The yard adds the
/// second contribution, then takes it away when it leaves.
#[test]
fn defense_turrets_behind_a_yard_take_the_marker_only_with_the_fix() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules_with_map_patch};

    let Some((_, assets)) = retail_assets() else {
        return;
    };
    for fix in [false, true] {
        let patch = IniFile::from_str(&format!("[General]\nFixOriginalBugs={}\n", u8::from(fix)));
        let mut rules = retail_battle_rules_with_map_patch(&patch).unwrap().rules;
        assert_eq!(rules.fixes_original_bugs(), fix);
        let behind = rules.general.behind.clone().unwrap();
        assert_eq!(
            rules.bind_anim_class_assets(&[behind], &assets, "TEM", "TEMPERATE"),
            0
        );
        assert!(!rules.object("GACNST").unwrap().can_be_hidden);
        assert!(rules.object("GAPILL").unwrap().can_be_hidden);
        for kind in ["YAGGUN", "NALASR", "NAFLAK", "NASAM", "GTGCAN"] {
            let mut sim = standing_gis(&rules, 0, true);
            // The Grand Cannon's 2x2 foundation puts its centre one cell
            // farther along both axes than a 1x1 turret's.
            let origin = if kind == "GTGCAN" { 9 } else { 10 };
            let turret = sim
                .spawn_object(kind, "Americans", origin, origin, 0, &rules)
                .unwrap();
            let check = |sim: &mut Simulation, count, marked| {
                frame(sim, &rules);
                assert_eq!(
                    sim.substrate.hidden_occupation.count(10, 10),
                    count,
                    "{kind}"
                );
                assert_eq!(
                    sim.substrate
                        .entities
                        .get(turret)
                        .unwrap()
                        .behind_anim()
                        .is_some(),
                    marked,
                    "{kind}, fix={fix}, count={count}"
                );
            };
            check(&mut sim, 1, false);
            let yard = sim
                .spawn_object("GACNST", "Americans", 11, 11, 0, &rules)
                .unwrap();
            check(&mut sim, 2, fix);
            sim.uninit_with_rules(yard, &rules);
            check(&mut sim, 1, false);
        }
    }
}

#[test]
fn defense_turrets_behind_fix_respects_repurposed_buildings() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    let patch = IniFile::from_str(
        "[General]\nFixOriginalBugs=yes\n[YAGGUN]\nTurret=no\n[NAFLAK]\nTurretAnim=SAM\n",
    );
    let Some(fixture) = retail_battle_rules_with_map_patch(&patch) else {
        return;
    };
    assert!(fixture.rules.object("NASAM").unwrap().can_be_hidden);
    for kind in ["YAGGUN", "NAFLAK"] {
        assert!(!fixture.rules.object(kind).unwrap().can_be_hidden, "{kind}");
    }
}

/// Exercise the stock turret rule without requiring installed game assets.
/// A yard hides the cannon, but neither a bunker nor a gate opts in.
#[test]
fn hidden_turrets_show_behind_indicator_only_under_fix_original_bugs() {
    use crate::rules::ini_parser::IniFile;

    const RULES_INI: &str = "\
[General]
Behind=BEHIND

[Sides]
GDI=Americans
Nod=Russians

[Countries]
0=Americans
1=Russians

[Americans]
Side=GDI

[Russians]
Side=Nod

[Animations]
0=BEHIND

[BuildingTypes]
0=GAPOWR
1=GACNST
2=YAGGUN
3=NATBNK
4=GAGATE

[GAPOWR]
Name=Power Plant
Strength=750
Armor=wood
TechLevel=1
Sight=4
Owner=Americans,Russians
Power=200

[GACNST]
Name=Construction Yard
Strength=1000
Armor=steel
TechLevel=1
Sight=8
Owner=Americans
Power=0

[YAGGUN]
Name=Gattling Cannon
Image=YAGGUN
Turret=yes
TurretAnim=YAGGUN
Strength=400
Armor=steel
BuildCat=Combat
IsBaseDefense=yes
TechLevel=1
Sight=6
Owner=Americans
Power=-50

[NATBNK]
Name=Tank Bunker
Strength=600
Armor=steel
BuildCat=Combat
TechLevel=1
Sight=5
Owner=Americans
Power=0

[GAGATE]
Name=Gate
Strength=300
Armor=concrete
BuildCat=Combat
IsBaseDefense=yes
Gate=yes
TechLevel=1
Sight=1
Owner=Americans
Power=0
";

    const ART_INI: &str = "\
[BEHIND]
Normalized=yes

[GAPOWR]
Foundation=2x2
Height=3
OccupyHeight=3
CanHideThings=True
CanBeHidden=False

[GACNST]
Foundation=4x4
Height=4
OccupyHeight=4
CanHideThings=True
CanBeHidden=False

[YAGGUN]
Foundation=1x1
Height=3
OccupyHeight=2
CanHideThings=True
CanBeHidden=False

[NATBNK]
Foundation=2x2
Height=3
OccupyHeight=2
CanHideThings=False
CanBeHidden=False

[GAGATE]
Foundation=1x1
Height=1
OccupyHeight=1
CanHideThings=False
CanBeHidden=False
";

    let art = IniFile::from_str(ART_INI);
    let mut retail_bound = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES_INI),
        &art,
    )
    .unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("BEHIND", 1);
    retail_bound.install_art_data(registry.clone());

    let mut fixed_bound = retail_bound.clone();
    fixed_bound.general.fix_original_bugs = true;
    fixed_bound.install_art_data(registry);
    assert!(!retail_bound.object("YAGGUN").unwrap().can_be_hidden);
    assert!(fixed_bound.object("YAGGUN").unwrap().can_be_hidden);

    let run = |rules: &RuleSet, sleep: bool| {
        let mut sim = standing_gis(rules, 0, true);
        sim.sleep_idle_objects(sleep);
        // Tall Construction Yard at (12, 16) covers diagonal cells behind it,
        // including (11, 15), (11, 16) and (11, 17).
        let yard = sim
            .spawn_object("GACNST", "Americans", 12, 16, 0, rules)
            .expect("a Construction Yard spawns");
        // Hidden Gatling Cannon (`CanBeHidden=False`, `CanHideThings=True`, 1x1).
        let hidden_gatling = sim
            .spawn_object("YAGGUN", "Americans", 11, 15, 0, rules)
            .expect("a hidden Gatling Cannon spawns");
        // Exposed Gatling Cannon standing alone in the open (`count == 1`, self-contributed).
        let open_gatling = sim
            .spawn_object("YAGGUN", "Americans", 22, 22, 0, rules)
            .expect("an open Gatling Cannon spawns");
        // Hidden Tank Bunker (`CanBeHidden=False`, `CanHideThings=False`, 2x2):
        // its reference cell (11, 16) has cover count 1 contributed solely by the yard.
        let hidden_bunker = sim
            .spawn_object("NATBNK", "Americans", 10, 16, 0, rules)
            .expect("a hidden Tank Bunker spawns");
        // Gate behind the yard stays excluded even if marked IsBaseDefense=yes.
        let hidden_gate = sim
            .spawn_object("GAGATE", "Americans", 11, 18, 0, rules)
            .expect("a hidden Gate spawns");
        assert_eq!(sim.substrate.hidden_occupation.count(11, 16), 1);

        let mut frames = Vec::new();
        for _ in 0..10 {
            frame(&mut sim, rules);
            frames.push(sim.state_hash());
        }
        let has_behind = |sim: &Simulation, id: u64| {
            sim.substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.behind_anim().is_some())
        };
        let before = (
            has_behind(&sim, hidden_gatling),
            has_behind(&sim, open_gatling),
            has_behind(&sim, hidden_bunker),
            has_behind(&sim, hidden_gate),
        );

        // Removing the covering yard must wake sleeping hidden turrets and clear
        // their indicators with the same state hash as always-awake.
        sim.remove_entity_occupancy(yard);
        for _ in 0..10 {
            frame(&mut sim, rules);
            frames.push(sim.state_hash());
        }
        let after = (
            has_behind(&sim, hidden_gatling),
            has_behind(&sim, hidden_bunker),
        );
        (frames, before, after)
    };

    // Retail default: none of these show the indicator.
    let (_, (retail_gatling, retail_open, retail_bunker, retail_gate), _) = run(&retail_bound, true);
    assert!(!retail_gatling, "retail YAGGUN stays unhidden");
    assert!(!retail_open, "retail open YAGGUN stays unhidden");
    assert!(!retail_bunker, "retail NATBNK stays unhidden");
    assert!(!retail_gate, "retail GAGATE stays unhidden");

    // Compare the marker lifetime with and without the idle sleep optimization.
    let (
        asleep_frames,
        (fixed_gatling, fixed_open, fixed_bunker, fixed_gate),
        (after_gatling, after_bunker),
    ) = run(&fixed_bound, true);
    let (awake_frames, ..) = run(&fixed_bound, false);
    assert_eq!(asleep_frames, awake_frames, "idle sleep must match awake");
    assert!(fixed_gatling, "fixed hidden YAGGUN shows Behind indicator");
    assert!(!fixed_open, "fixed open YAGGUN must not hide itself");
    assert!(!fixed_bunker, "a covered bunker is not a stock turret");
    assert!(!fixed_gate, "fixed GAGATE stays excluded");
    assert!(
        !after_gatling && !after_bunker,
        "removing the yard clears the Behind indicators"
    );
}

/// A pending voice is one peer's: the sound player names the units whose
/// line waits on their next visit, and only on the peer that hears them.
/// A peer whose player hears every American unit's voice plays every frame
/// as a twin that hears nothing, while the two sides march into each other,
/// scan, fire and plan, count and commit their visits side by side.
#[test]
fn a_peers_pending_voices_leave_its_frames_as_a_silent_peers() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let drive = |voices: bool| {
        let mut sim = standing_gis(rules, 0, true);
        sim.sleep_idle_objects(true);
        let americans = sim.interner.intern("Americans");
        let mut orders = Vec::new();
        for n in 0..6 {
            for (kind, house, from, to) in [
                ("MTNK", "Americans", 7, 22),
                ("E1", "Americans", 9, 20),
                ("HTNK", "Russians", 25, 10),
                ("E2", "Russians", 23, 12),
            ] {
                let id = sim
                    .spawn_object(kind, house, 6 + 3 * n, from, 0, rules)
                    .expect("a soldier or tank spawns");
                orders.push((house, id, 6 + 3 * n, to));
            }
        }
        for (house, id, rx, ry) in orders {
            let owner = sim.interner.intern(house);
            crate::sim::world::command_schedule::queue_command(
                &sim.session,
                &mut sim.pending_commands,
                &sim.local_commands,
                &sim.dispatch_reserved_slots,
                &mut sim.frame_command_admissions,
                sim.replaying_recorded_commands,
                crate::sim::command::CommandEnvelope::new(
                    owner,
                    1,
                    crate::sim::command::Command::Move {
                        entity_id: id,
                        target_rx: rx,
                        target_ry: ry,
                    },
                ),
            );
        }
        let mut heard = 0;
        let hashes: Vec<u64> = (0..240)
            .map(|_| {
                if voices {
                    let owners = sim
                        .substrate
                        .entities
                        .values()
                        .filter(|entity| entity.owner() == americans)
                        .map(|entity| entity.stable_id())
                        .collect();
                    sim.prepare_unit_voice_visits(owners);
                }
                let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
                let output = sim
                    .advance_app_frame(
                        &commands,
                        rules,
                        33,
                        super::TickLane::Ordinary,
                        &mut super::FrameEffects::default(),
                    )
                    .expect("an ordinary frame");
                heard += output
                    .sound_events
                    .iter()
                    .filter(|event| matches!(event, super::SimSoundEvent::UnitVoiceVisit { .. }))
                    .count();
                sim.state_hash()
            })
            .collect();
        (hashes, heard, sim.steady_move_handlers())
    };
    let (silent, none, handlers) = drive(false);
    assert_eq!(none, 0, "a silent peer hears no voice");
    assert!(
        handlers > 100,
        "{handlers} Move handlers ran with their planned visit"
    );
    let (voiced, heard, _) = drive(true);
    assert!(heard > 300, "{heard} voice visits heard");
    let first_apart = silent.iter().zip(&voiced).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// Phase 3 plans side by side the turn of an infantryman whose action's
/// loop is over when the sequencer's default arm asks for the action
/// playing, which `Do_Action` refuses: a walker's Walk, a standing man's
/// Ready (`combat::parallel_fire`, the default arm). GIs and conscripts of
/// two human houses walk to the middle of the field, stop four cells apart
/// and fight; every frame ends as it does when each such man goes to the
/// serial walk.
#[test]
fn finished_loops_stay_on_the_parallel_plan_with_the_same_frames() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let fight = |serial: bool| {
        crate::sim::combat::parallel_fire::serial_default_arm_for_test(serial);
        let mut sim = standing_gis(rules, 0, true);
        let mut orders = Vec::new();
        for n in 0..6 {
            for (kind, house, from, to) in [("E1", "Americans", 8, 14), ("E2", "Russians", 24, 18)]
            {
                let id = sim
                    .spawn_object(kind, house, 6 + 3 * n, from, 0, rules)
                    .expect("a soldier spawns");
                orders.push((house, id, 6 + 3 * n, to));
            }
        }
        for (house, id, rx, ry) in orders {
            let owner = sim.interner.intern(house);
            crate::sim::world::command_schedule::queue_command(
                &sim.session,
                &mut sim.pending_commands,
                &sim.local_commands,
                &sim.dispatch_reserved_slots,
                &mut sim.frame_command_admissions,
                sim.replaying_recorded_commands,
                crate::sim::command::CommandEnvelope::new(
                    owner,
                    1,
                    crate::sim::command::Command::Move {
                        entity_id: id,
                        target_rx: rx,
                        target_ry: ry,
                    },
                ),
            );
        }
        let mut loops_over = 0;
        let hashes: Vec<u64> = (0..200)
            .map(|_| {
                frame(&mut sim, rules);
                loops_over += finished_loops(&sim, rules);
                sim.state_hash()
            })
            .collect();
        crate::sim::combat::parallel_fire::serial_default_arm_for_test(false);
        (hashes, loops_over, sim.finished_loops_planned())
    };
    let (planned, loops_over, side_by_side) = fight(false);
    assert!(loops_over > 300, "{loops_over} loops over at a frame's end");
    assert!(
        side_by_side > 100,
        "{side_by_side} finished loops planned side by side"
    );
    let (serial, _, none) = fight(true);
    assert_eq!(
        none, 0,
        "the switch sends every finished loop to the serial walk"
    );
    let first_apart = planned.iter().zip(&serial).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// Phase 3 plans side by side the turn of an infantryman with a NavCom whose
/// failed-path byte (`+0x6DC`) is set: the unreachable-NavCom recovery asks
/// his Can_Enter_Cell only when the rest of it would drop the NavCom, which
/// never happens to a man walking (`combat::parallel_fire`). GIs and
/// conscripts of two human houses walk to the middle of the field and fight,
/// every one with the byte set from his fourth frame on; every frame ends as
/// it does when each such man goes to the serial walk.
#[test]
fn blocked_men_stay_on_the_parallel_plan_with_the_same_frames() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let walk = |serial: bool| {
        crate::sim::combat::parallel_fire::serial_blocked_entry_for_test(serial);
        let mut sim = standing_gis(rules, 0, true);
        let mut orders = Vec::new();
        for n in 0..6 {
            for (kind, house, from, to) in [("E1", "Americans", 8, 14), ("E2", "Russians", 24, 18)]
            {
                let id = sim
                    .spawn_object(kind, house, 6 + 3 * n, from, 0, rules)
                    .expect("a soldier spawns");
                orders.push((house, id, 6 + 3 * n, to));
            }
        }
        let men: Vec<u64> = orders.iter().map(|&(_, id, _, _)| id).collect();
        for (house, id, rx, ry) in orders {
            let owner = sim.interner.intern(house);
            crate::sim::world::command_schedule::queue_command(
                &sim.session,
                &mut sim.pending_commands,
                &sim.local_commands,
                &sim.dispatch_reserved_slots,
                &mut sim.frame_command_admissions,
                sim.replaying_recorded_commands,
                crate::sim::command::CommandEnvelope::new(
                    owner,
                    1,
                    crate::sim::command::Command::Move {
                        entity_id: id,
                        target_rx: rx,
                        target_ry: ry,
                    },
                ),
            );
        }
        let hashes: Vec<u64> = (0..200)
            .map(|step| {
                if step == 3 {
                    for &id in &men {
                        if let Some(infantry) = sim
                            .substrate
                            .entities
                            .get_mut(id)
                            .and_then(|man| man.infantry.as_mut())
                        {
                            infantry.set_cell_entry_blocked_for_test(true);
                        }
                    }
                }
                frame(&mut sim, rules);
                sim.state_hash()
            })
            .collect();
        crate::sim::combat::parallel_fire::serial_blocked_entry_for_test(false);
        (hashes, sim.blocked_men_planned())
    };
    let (planned, side_by_side) = walk(false);
    assert!(
        side_by_side > 100,
        "{side_by_side} blocked men planned side by side"
    );
    let (serial, none) = walk(true);
    assert_eq!(
        none, 0,
        "the switch sends every blocked man to the serial walk"
    );
    let first_apart = planned.iter().zip(&serial).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// Phase 3 plans side by side the turn of a Mirage Tank whose disguise
/// update writes nothing (`cloak_disguise::unit_disguise_update_writes_nothing`):
/// moving with no disguise on, or standing disguised with no enemy
/// infantryman beside it. Its clear, its reveal and its pick, which draws,
/// stay on the serial walk. Mirage Tanks drive a few cells and stand;
/// conscripts walk up beside them and are shot; every frame ends as it does
/// when each Mirage Tank goes to the serial walk.
#[test]
fn still_mirages_stay_on_the_parallel_plan_with_the_same_frames() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let meet = |serial: bool| {
        crate::sim::combat::parallel_fire::serial_disguise_for_test(serial);
        let mut sim = standing_gis(rules, 0, true);
        let mut orders = Vec::new();
        let mut tanks = Vec::new();
        for n in 0..4 {
            let id = sim
                .spawn_object("MGTK", "Americans", 8 + 4 * n, 10, 0, rules)
                .expect("a Mirage Tank spawns");
            tanks.push(id);
            orders.push(("Americans", id, 8 + 4 * n, 13));
        }
        for n in 0..6 {
            let id = sim
                .spawn_object("E2", "Russians", 7 + 3 * n, 24, 0, rules)
                .expect("a conscript spawns");
            orders.push(("Russians", id, 8 + 4 * (n % 4), 14));
        }
        for (house, id, rx, ry) in orders {
            let owner = sim.interner.intern(house);
            crate::sim::world::command_schedule::queue_command(
                &sim.session,
                &mut sim.pending_commands,
                &sim.local_commands,
                &sim.dispatch_reserved_slots,
                &mut sim.frame_command_admissions,
                sim.replaying_recorded_commands,
                crate::sim::command::CommandEnvelope::new(
                    owner,
                    1,
                    crate::sim::command::Command::Move {
                        entity_id: id,
                        target_rx: rx,
                        target_ry: ry,
                    },
                ),
            );
        }
        let mut disguised = 0;
        let mut lost = 0;
        let mut was = vec![false; tanks.len()];
        let hashes: Vec<u64> = (0..300)
            .map(|_| {
                frame(&mut sim, rules);
                for (tank, was) in tanks.iter().zip(was.iter_mut()) {
                    let now = sim
                        .substrate
                        .entities
                        .get(*tank)
                        .and_then(|tank| tank.disguise_state())
                        .is_some_and(|disguise| disguise.is_disguised());
                    disguised += usize::from(now);
                    lost += usize::from(*was && !now);
                    *was = now;
                }
                sim.state_hash()
            })
            .collect();
        crate::sim::combat::parallel_fire::serial_disguise_for_test(false);
        (hashes, sim.disguisers_planned(), disguised, lost)
    };
    let (planned, side_by_side, disguised, lost) = meet(false);
    assert!(disguised > 300, "{disguised} tank-frames disguised");
    assert!(lost > 0, "a disguise was lost {lost} times");
    assert!(
        side_by_side > 300,
        "{side_by_side} Mirage Tank turns planned side by side"
    );
    let (serial, none, ..) = meet(true);
    assert_eq!(
        none, 0,
        "the switch sends every Mirage Tank to the serial walk"
    );
    let first_apart = planned.iter().zip(&serial).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// How many living infantrymen end the frame with their action's loop
/// over and the sequencer's default arm next.
fn finished_loops(sim: &Simulation, rules: &RuleSet) -> usize {
    sim.substrate
        .entities
        .values_with_status()
        .filter(|(_, status)| status.is_object_alive())
        .filter_map(|(entity, _)| {
            let doing = entity.mission_leaf.as_infantry()?.doing();
            let count = sim
                .interner
                .animation_sequence_in_category(
                    entity.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )?
                .infantry_action(doing)?
                .frames_per_facing;
            (crate::sim::movement::infantry_action::sequencer_takes_default_arm(doing)
                && sim
                    .substrate
                    .entities
                    .stage(entity.stable_id())
                    .unwrap()
                    .value()
                    >= count)
                .then_some(())
        })
        .count()
}
