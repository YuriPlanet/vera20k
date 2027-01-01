//! Native evidence for the Gattling calls of [`super`]:
//! `tools/spatial_oracle/building_gattling.json` replayed through
//! Mission_Attack's arms, Mission_Guard and the Update's Gattling block one
//! call at a time, and its engagements through the production frame.
//!
//! The two charging replays hold in a stock game only: Ares' stage test reads
//! the charged value (TechnoClass_UpdateGattling_Cycle, hook 0x70DEBA).

use std::collections::BTreeMap;

use serde_json::Value;

use super::building_missions_tests::{CODES, FRAME, aim_at, fixture, mission_of};
use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::BuildingShot;
use crate::sim::combat::gattling::{GattlingState, gattling_sound_owner};
use crate::sim::combat::receiver_fixture::with_building_fire_stub;
use crate::sim::combat::veterancy::RANK_ELITE_U16;
use crate::sim::command::Command;
use crate::sim::command::CommandEnvelope;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::authority::override_mission_on_damage_response;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::rng::SimRng;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::techno_ai::building_missions::*;

/// The oracle weapons' ROF by slot (retail `[YAGGUN]`'s: the AA weapon of
/// each stage fires faster than the last).
const ROF: [i32; 6] = [16, 16, 16, 8, 16, 4];

/// Techno6F9EA8 re-drives +4A4 before Guard4496DA releases it. A client
/// whose camera just left earshot must stop the live loop before that release
/// can leave it playing a decay at the previous gain.
#[test]
fn retail_gattling_updates_its_loop_position_before_guard_releases_it() {
    use crate::sim::anim_class::AnimWorldCoord;
    use crate::sim::world::{ClientWorld, FrameEffects, SoundBoundary, TickLane};
    use std::cell::{Cell, RefCell};

    struct Heard {
        owner: u64,
        delivered: Cell<usize>,
        calls: RefCell<Vec<(&'static str, Option<AnimWorldCoord>)>>,
    }
    impl SoundBoundary for Heard {
        fn consume(&mut self, _: ClientWorld<'_>, _: &RuleSet, events: &[SimSoundEvent]) {
            for event in &events[self.delivered.get()..] {
                if matches!(event, SimSoundEvent::GattlingLoopRelease { owner } if *owner == self.owner)
                {
                    self.calls.borrow_mut().push(("release", None));
                }
            }
            self.delivered.set(events.len());
        }
        fn delivered(&self) -> usize {
            self.delivered.get()
        }
        fn update_looping_sound(&mut self, _: ClientWorld<'_>, owner: u64, world: AnimWorldCoord) {
            if owner == self.owner {
                self.calls.borrow_mut().push(("position", Some(world)));
            }
        }
    }

    let Some(mut retail) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    let roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&retail.rules);
    retail
        .rules
        .bind_anim_class_assets(&roots, &assets, theater.extension, "TEMPERATE");
    retail
        .rules
        .bind_effect_assets(&assets, theater.extension, "TEMPERATE");
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6f9ea8);
    intern_rule_type_ids(&mut sim.test_parts_mut().interner, &rules);
    sim.resolve_type_handles(&rules);
    let cannon = sim
        .spawn_object("YAGGUN", "Americans", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 4, 4, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 16, 12, 0, &rules)
        .unwrap();
    // Seen, so Guard's release follows from the cleared target, not from the
    // campaign discovery gate (`0x006F81BE`) hiding the tank from its scan.
    crate::sim::arena_fixture::discover(&mut sim, target);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: cannon,
            target_id: target
        },
        Some(&rules)
    ));
    let started = (0..120).any(|_| {
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::empty(),
            )
            .unwrap();
        output.sound_events.iter().any(|event| {
            matches!(event,
            SimSoundEvent::GattlingLoop { owner, sound_id, .. }
            if *owner == gattling_sound_owner(cannon) && sound_id.name_in(&rules) == "GattlingGunAttackLoop1")
        })
    });
    assert!(
        started,
        "the stock cannon starts its report through its real Attack visit"
    );
    assert!(sim.entities().gattling(cannon).report_latch());
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop { entity_id: cannon },
        Some(&rules)
    ));
    let world = Simulation::movement_sound_world(sim.entities().get(cannon).unwrap());
    let mut heard = Heard {
        owner: gattling_sound_owner(cannon),
        delivered: Cell::new(0),
        calls: RefCell::new(Vec::new()),
    };
    let released = (0..60).any(|_| {
        heard.delivered.set(0);
        heard.calls.borrow_mut().clear();
        sim.advance_app_frame(
            &[],
            &rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::for_sound(&mut heard),
        )
        .unwrap();
        heard
            .calls
            .borrow()
            .iter()
            .any(|(kind, _)| *kind == "release")
    });
    assert!(
        released,
        "the ordinary no-target path reaches Guard's release"
    );
    assert_eq!(
        heard.calls.borrow().as_slice(),
        [("position", Some(world)), ("release", None)]
    );
}

fn golden() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/building_gattling.json")
}

fn rows<'a>(golden: &'a Value, set: &str) -> &'a [Value] {
    golden[set].as_array().unwrap()
}

/// The oracle's building as test types, none of them passive-acquiring:
/// `GAT` with retail `[YAGGUN]`'s stage table (`RateDown=` from the row) and
/// six weapon pairs whose one-item `Report=` names their slot (`R0`..`R5`,
/// elite `RE0`..`RE5`), as the oracle's do; `GATEMP`, an EMP cannon; `GATHUT`,
/// unarmed; `PLAIN`, armed and not Gattling. `SHED` is the unarmed enemy they
/// aim at. MissionControl and `GuardAreaTargetingDelay` as the oracle's (its
/// fixture leaves Area Guard's MissionControl entry zeroed); `reports: false`
/// empties every `Report=`.
fn rules(delay: i64, rate_down: i64, reports: bool) -> RuleSet {
    let stages = format!(
        "IsGattling=yes\nWeaponStages=3\nStage1=200\nStage2=400\nStage3=600\n\
         EliteStage1=100\nEliteStage2=200\nEliteStage3=300\nRateUp=1\nRateDown={rate_down}\n"
    );
    let base = "Strength=1000\nArmor=concrete\nFoundation=1x1\nCanPassiveAquire=no\n\
                HasStupidGuardMode=no\n";
    let mut weapons = String::from("TurretCount=1\nWeaponCount=6\n");
    let mut weapon_types = String::new();
    for (slot, rof) in ROF.iter().enumerate() {
        weapons += &format!(
            "Weapon{}=W{slot}\nEliteWeapon{}=E{slot}\n",
            slot + 1,
            slot + 1
        );
        for (name, report) in [
            (format!("W{slot}"), format!("R{slot}")),
            (format!("E{slot}"), format!("RE{slot}")),
        ] {
            weapon_types +=
                &format!("[{name}]\nDamage=1\nROF={rof}\nRange=6\nProjectile=Shell\nWarhead=AP\n");
            if reports {
                weapon_types += &format!("Report={report}\n");
            }
        }
    }
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nGuardAreaTargetingDelay={delay}\n\
         [Guard]\nRate=.030\nAARate=.016\n\
         [Sticky]\nRate=.016\nAARate=.016\n\
         [Attack]\nRate=.016\nAARate=.016\n\
         [Area Guard]\nRate=0\nAARate=0\n\
         [BuildingTypes]\n0=GAT\n1=GATEMP\n2=GATHUT\n3=PLAIN\n4=SHED\n\
         [GAT]\n{base}{stages}{weapons}\
         [GATEMP]\n{base}{stages}{weapons}EMPulseCannon=yes\n\
         [GATHUT]\n{base}{stages}\
         [PLAIN]\n{base}Primary=W0\n\
         [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n\
         {weapon_types}\
         [Shell]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .unwrap()
}

fn row_rules(input: &Value) -> RuleSet {
    rules(
        input["delay"].as_i64().unwrap_or(36),
        input["table"]["rate_down"].as_i64().unwrap_or(50),
        input["report_count"] != 0,
    )
}

/// The row's building type.
fn kind(input: &Value) -> &'static str {
    let flag = |key: &str| input[key].as_bool();
    if flag("gattling") == Some(false) {
        "PLAIN"
    } else if flag("armed") == Some(false) {
        "GATHUT"
    } else if flag("emp_cannon") == Some(true) {
        "GATEMP"
    } else {
        "GAT"
    }
}

/// The row's input state: mission, queue, status, `+0xC4`, the Gattling
/// fields, veterancy, LastFireFrame and `+0x148`, at the oracle's frame.
fn prepare(sim: &mut Simulation, id: u64, input: &Value) {
    let state = &input["state"];
    let int = |key: &str, default: i64| state[key].as_i64().unwrap_or(default);
    let (entity, mut hot) = sim
        .test_parts_mut()
        .substrate
        .entities
        .hot_slot_mut_for_test(id)
        .unwrap();
    hot.mission_mut().apply_test_fixture(MissionTestFixture {
        current: mission_of(input["mission"].as_str().unwrap_or("guard")),
        suspended: MissionId::NONE,
        queued: mission_of(input["queued"].as_str().unwrap_or("none")),
        movement_bypass_latch: 0,
        handler_state: input["status"].as_u64().unwrap_or(0) as u32,
        mission_start_frame: FRAME,
        ai_counter: int("counter", 0) as u32,
        dispatch_timer: MissionDispatchTimer::from_raw(FRAME as i32, 0),
    });
    entity.mission_leaf.set_building_ready_latch(0);
    if state["veterancy"].as_f64().unwrap_or(0.0) >= 2.0 {
        entity.veterancy.set_rank_for_test(RANK_ELITE_U16);
    }
    // The column is store-owned: set it once the hot-slot borrow ends.
    sim.test_parts_mut().substrate.entities.set_gattling(
        id,
        GattlingState::from_fields(
            int("stage", 0) as i32,
            int("value", 0) as i32,
            int("latch", 0) == 1,
        ),
    );
    sim.test_parts_mut().substrate
        .entities
        .last_fire_frame_mut_for_test(id)
        .unwrap()
        .set_for_test(int("last_fire_frame", -100));
    sim.test_parts_mut()
        .substrate
        .entities
        .turret_anim_frame_mut_for_test(id)
        .unwrap()
        .set_for_test(int("turret_count", 0) as i32);
}

/// A sound the Gattling calls start, stop or release, by report name.
#[derive(Debug, PartialEq, Eq)]
enum Sound {
    Loop(String),
    Stop,
    Release,
}

/// The oracle's report sound `index`: weapon slot `index - 1`, elite from 7.
fn report_name(index: u64) -> String {
    if index <= 6 {
        format!("R{}", index - 1)
    } else {
        format!("RE{}", index - 7)
    }
}

/// The loop events a native call list leaves in VERA's model: a stage-up
/// stops the loop before the next one plays. This older oracle does not
/// record Stop405D40's early exits:70DF74 is the stage stop and70DF9C the
/// report-entry stop. Their order is executed in gattling_loop.json's hard
/// transition. Recorded Releases are reached even with a cleared latch.
fn expected_sounds(events: &[Value], stage_up: bool) -> Vec<Sound> {
    let mut sounds = Vec::new();
    for event in events {
        match event[0].as_str().unwrap() {
            "stage_call" if event[1] == "increase" && stage_up => sounds.push(Sound::Stop),
            "play_at" => {
                sounds.push(Sound::Stop);
                sounds.push(Sound::Loop(report_name(event[1].as_u64().unwrap())));
            }
            "release" => sounds.push(Sound::Release),
            _ => {}
        }
    }
    sounds
}

fn sounds(sim: &Simulation, rules: &RuleSet, id: u64) -> Vec<Sound> {
    let owner = gattling_sound_owner(id);
    sim.test_parts()
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::GattlingLoop {
                owner: o, sound_id, ..
            } if *o == owner => Some(Sound::Loop(sound_id.name_in(rules).to_string())),
            SimSoundEvent::GattlingLoopStop { owner: o } if *o == owner => Some(Sound::Stop),
            SimSoundEvent::GattlingLoopRelease { owner: o } if *o == owner => Some(Sound::Release),
            _ => None,
        })
        .collect()
}

fn count(events: &[Value], name: &str, stream: Option<&str>) -> usize {
    events
        .iter()
        .filter(|event| event[0] == name && stream.is_none_or(|stream| event[1] == stream))
        .count()
}

/// Runs `call` and answers its return, asserting the row's draws on both
/// streams: `g_MainRng` (the report pick) and the Scenario's
/// `RandomRanged(0, 2)`.
fn with_draws(sim: &mut Simulation, row: &Value, call: impl FnOnce(&mut Simulation) -> i32) -> i32 {
    let name = &row["input"]["name"];
    let events = row["events"].as_array().unwrap();
    let mut main = sim.test_parts_mut().main_rng.clone();
    for _ in 0..count(events, "rng", Some("main")) {
        main.next_u32();
    }
    let mut scenario = sim.test_parts().scenario_rng.clone();
    for _ in 0..count(events, "rng", Some("scenario_ranged")) {
        scenario.next_range_u32_inclusive(0, 2);
    }
    let returns = call(sim);
    assert_eq!(
        sim.test_parts().main_rng.logical_state(),
        main.logical_state(),
        "{name} g_MainRng draws"
    );
    assert_eq!(
        sim.test_parts().scenario_rng.logical_state(),
        scenario.logical_state(),
        "{name} Scenario draws"
    );
    returns
}

/// The row's recorded Gattling state, `+0xC4` and `+0x148`, and the loop
/// events the calls made.
fn assert_gattling(sim: &Simulation, rules: &RuleSet, id: u64, row: &Value, stage_before: i32) {
    let name = &row["input"]["name"];
    let native = &row["gattling"];
    let state = *sim.test_parts().substrate.entities.gattling(id);
    let stage = state.stage();
    assert_eq!(
        i64::from(stage),
        native["stage"].as_i64().unwrap(),
        "{name} stage"
    );
    assert_eq!(
        i64::from(state.value()),
        native["value"].as_i64().unwrap(),
        "{name} value"
    );
    assert_eq!(
        state.report_latch(),
        native["latch"] == 1,
        "{name} latch"
    );
    assert_eq!(
        i64::from(
            sim.test_parts()
                .substrate
                .entities
                .mission_ai_counter(id)
                .unwrap()
        ),
        native["counter"].as_i64().unwrap(),
        "{name} +0xC4"
    );
    assert_eq!(
        i64::from(
            sim.test_parts()
                .substrate
                .entities
                .turret_anim_frame(id)
                .unwrap()
                .frame()
        ),
        native["turret_count"].as_i64().unwrap(),
        "{name} +0x148"
    );
    assert_eq!(
        sounds(sim, rules, id),
        expected_sounds(row["events"].as_array().unwrap(), stage > stage_before),
        "{name} loop"
    );
}

/// Every `attack` row: Mission_Attack's Gattling call per GetFireError code
/// (answered from the row) with its ticks, its `+0xC4` and `+0x148` writes,
/// the FireAt before the charge with SelectWeapon's `2s` (the request carries
/// it), the report draw and loop, and the arms that make no call: the Wait
/// drop, the null target and codes 4, 7 and 11. A plain building keeps its
/// count and advances `+0x148` on OK and REARM. The combat phase then fires
/// each requested shot with the FireAt's weapon, the stage's own even when
/// the charge after it stepped the stage (`ok_stage_up`).
#[test]
fn gattling_attack_matches_the_original() {
    let golden = golden();
    let attack = rows(&golden, "attack");
    assert_eq!(attack.len(), 26);
    for row in attack {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let rules = row_rules(input);
        let (mut sim, building, target) = fixture(&rules, kind(input), (8, 5));
        prepare(&mut sim, building, input);
        if input["target"] == true {
            aim_at(&mut sim, building, target);
        }
        let stage_before = sim.test_parts().substrate.entities.gattling(building).stage();
        let events = row["events"].as_array().unwrap();
        let (returns, fire_calls) = with_building_fire_stub(None, || {
            with_draws(&mut sim, row, |sim| {
                let prelude = sim.attack_prelude_for_test(building, &rules);
                sim.apply_call_follow_ups_for_test(&rules);
                let Some((target, weapon)) = prelude else {
                    return 1;
                };
                let asked = events
                    .iter()
                    .find(|event| event[0] == "fire_error")
                    .unwrap();
                assert_eq!(
                    i64::from(weapon),
                    asked[2].as_i64().unwrap(),
                    "{name} SelectWeapon"
                );
                let code = CODES[input["errors"][0].as_u64().unwrap() as usize];
                attack_arm(
                    sim,
                    building,
                    &rules,
                    target,
                    weapon,
                    code,
                    &mut ObjectAiCtx::default(),
                )
            })
        });
        assert_eq!(
            i64::from(returns),
            row["returns"].as_i64().unwrap(),
            "{name}"
        );
        let (_, building_hot) = sim
            .test_parts()
            .substrate
            .entities
            .get_with_hot(building)
            .unwrap();
        assert_eq!(
            building_hot.mission().current(),
            mission_of(row["mission"].as_str().unwrap()),
            "{name} mission"
        );
        assert_eq!(
            building_hot.mission().queued(),
            mission_of(row["queued"].as_str().unwrap()),
            "{name} queue"
        );
        assert_eq!(
            sim.test_parts()
                .substrate
                .entities
                .attack_target_of(building)
                .is_some(),
            row["target"].is_string(),
            "{name} target"
        );
        let fire_at = events.iter().find(|event| event[0] == "fire_at");
        assert_eq!(
            fire_calls
                .iter()
                .find(|(id, _, _)| *id == building)
                .map(|(_, shot, _)| *shot),
            fire_at.map(|event| BuildingShot::Mission {
                weapon: event[2].as_i64().unwrap() as i32,
                target: TargetKind::Entity(target),
            }),
            "{name} FireAt"
        );
        assert_gattling(&sim, &rules, building, row, stage_before);
        if let Some(event) = fire_at {
            let elite = state_is_elite(input);
            // A second run uses the complete live receiver (no boundary
            // substitute) to check the selected slot before Gattling advances.
            let (mut live, firer, victim) = fixture(&rules, kind(input), (8, 5));
            prepare(&mut live, firer, input);
            aim_at(&mut live, firer, victim);
            let (aimed, weapon) = live.attack_prelude_for_test(firer, &rules).unwrap();
            live.apply_call_follow_ups_for_test(&rules);
            attack_arm(
                &mut live,
                firer,
                &rules,
                aimed,
                weapon,
                FireError::Ok,
                &mut ObjectAiCtx::default(),
            );
            let shot = live_shot(&live, firer);
            assert_eq!(
                shot,
                Some((
                    weapon_name(event[2].as_u64().unwrap(), elite),
                    TargetKind::Entity(target)
                )),
                "{name} shot"
            );
        }
    }
}

/// Whether the row's building is elite (`+0x150` at 2.0 or more).
fn state_is_elite(input: &Value) -> bool {
    input["state"]["veterancy"].as_f64().unwrap_or(0.0) >= 2.0
}

/// The test types' weapon in slot `slot`: `W0`..`W5`, elite `E0`..`E5`.
fn weapon_name(slot: u64, elite: bool) -> String {
    format!("{}{slot}", if elite { 'E' } else { 'W' })
}

/// Observe the shot already emitted before the caller returned.
fn live_shot(sim: &Simulation, building: u64) -> Option<(String, TargetKind)> {
    sim.test_parts()
        .fire_events
        .iter()
        .find(|event| event.attacker_id == building)
        .map(|event| {
            (
                sim.test_parts()
                    .interner
                    .resolve(event.weapon_id)
                    .to_owned(),
                event.target,
            )
        })
}

/// Original44B6D0 returns from FireAt before44B6EF charges Gattling and
/// before the next Logic object. A deferred request cannot supply its rearm
/// or effect to that next caller (including Tesla's appended Spark system).
#[test]
fn building_fire_finishes_before_the_mission_returns() {
    let rules = rules(36, 50, true);
    let (mut sim, building, target) = fixture(&rules, "GAT", (8, 5));
    aim_at(&mut sim, building, target);
    let (aimed, weapon) = sim.attack_prelude_for_test(building, &rules).unwrap();
    sim.apply_call_follow_ups_for_test(&rules);
    attack_arm(
        &mut sim,
        building,
        &rules,
        aimed,
        weapon,
        FireError::Ok,
        &mut ObjectAiCtx::default(),
    );
    assert!(
        sim.test_parts()
            .substrate
            .entities
            .rearm_timer(building)
            .unwrap()
            .remaining(FRAME as i32)
            > 0,
        "FireAt must rearm before returning to the mission, not after Logic"
    );
    assert_eq!(
        sim.test_parts()
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == building)
            .count(),
        1
    );
}

/// Every `guard` row: Mission_Guard's head decays by the whole count and
/// zeroes it before the handler's own work, for Guard, Sticky and Area Guard,
/// armed or not, on the dispatch that commits Attack too, and before the
/// Scenario draw; a plain building keeps its count.
#[test]
fn gattling_guard_matches_the_original() {
    let golden = golden();
    let guard = rows(&golden, "guard");
    assert_eq!(guard.len(), 8);
    for row in guard {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let rules = row_rules(input);
        let (mut sim, building, target) = fixture(&rules, kind(input), (8, 5));
        prepare(&mut sim, building, input);
        if input["target"] == true {
            aim_at(&mut sim, building, target);
        }
        // An unseeded oracle row draws from the fixture's state, whose first
        // draw is 1 like seed 1's.
        *sim.test_parts_mut().scenario_rng = SimRng::new(input["seed"].as_u64().unwrap_or(1));
        let stage_before = sim.test_parts().substrate.entities.gattling(building).stage();
        // The whole handler, as the dispatch runs it: its notes apply
        // before the Rate tail.
        let returns = with_draws(&mut sim, row, |sim| {
            let mut ctx = crate::sim::world::ObjectAiCtx::default();
            let visit = {
                let __tp = sim.test_parts_owners_mut();
                mission_guard(
                    __tp.substrate,
                    &*__tp.interner,
                    &*__tp.terrain_objects,
                    &*__tp.session,
                    __tp.scenario_rng,
                    __tp.main_rng,
                    &*__tp.fog,
                    &*__tp.house_alliances,
                    __tp.lifecycle_test_events,
                    __tp.sound_events,
                    &*__tp.houses,
                    &*__tp.map,
                    &*__tp.super_weapons,
                    &*__tp.ares_tunnels,
                    building,
                    &rules,
                    &mut ctx,
                )
            };
            sim.apply_call_follow_ups(&rules, &mut ctx.effects);
            match visit {
                GuardVisit::Done(delay) => delay,
                GuardVisit::RateTail => {
                    let __tp = sim.test_parts_owners_mut();
                    mission_guard_rate_tail(
                        __tp.substrate,
                        &*__tp.interner,
                        &*__tp.terrain_objects,
                        &*__tp.session,
                        __tp.scenario_rng,
                        &*__tp.house_alliances,
                        __tp.lifecycle_test_events,
                        &*__tp.houses,
                        &*__tp.map,
                        &*__tp.ares_tunnels,
                        building,
                        &rules,
                    )
                }
            }
        });
        assert_eq!(
            i64::from(returns),
            row["returns"].as_i64().unwrap(),
            "{name}"
        );
        let mission = sim
            .test_parts()
            .substrate
            .entities
            .mission(building)
            .unwrap();
        assert_eq!(
            mission.current(),
            mission_of(row["mission"].as_str().unwrap()),
            "{name} mission"
        );
        assert_eq!(
            u64::from(mission.handler_state()),
            row["status"].as_u64().unwrap(),
            "{name} status"
        );
        assert_gattling(&sim, &rules, building, row, stage_before);
    }
}

/// Every `idle_decay` row through [`gattling_idle`]: `Frame - LastFireFrame`
/// against `GuardAreaTargetingDelay + 5`, strict and signed (a negative delay
/// is not clamped), the effective mission's Attack test, one `RateDown` and at
/// most one stage down (elite thresholds for an elite), the two `+0x148`
/// steps, no loop, latch or draw, and nothing for a plain or dead building.
#[test]
fn gattling_idle_decay_matches_the_original() {
    let golden = golden();
    let idle = rows(&golden, "idle_decay");
    assert_eq!(idle.len(), 22);
    for row in idle {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let rules = row_rules(input);
        let (mut sim, building, _) = fixture(&rules, kind(input), (8, 5));
        prepare(&mut sim, building, input);
        let since = input["since"].as_i64().unwrap();
        sim.test_parts_mut()
            .substrate
            .entities
            .last_fire_frame_mut_for_test(building)
            .unwrap()
            .set_for_test(i64::from(FRAME) - since);
        let (_entity, mut hot) = sim
            .test_parts_mut()
            .substrate
            .entities
            .hot_slot_mut_for_test(building)
            .unwrap();
        if input["dead"] == true {
            hot.health_mut().set_for_test(0);
            // The native oracle clears Object+90, not just Health+6C.
            hot.status_mut()
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(false);
        }
        let dead = row["ended"].as_u64().unwrap() == 0x0044_0573;
        assert_eq!(dead, input["dead"] == true, "{name}");
        let stage_before = sim.test_parts().substrate.entities.gattling(building).stage();
        with_draws(&mut sim, row, |sim| {
            {
                let __tp = sim.test_parts_owners_mut();
                gattling_idle(
                    &*__tp.interner,
                    &*__tp.session,
                    __tp.substrate,
                    building,
                    &rules,
                )
            };
            0
        });
        assert_gattling(&sim, &rules, building, row, stage_before);
    }
}

#[test]
fn gattling_negative_rate_down_charges_an_idle_cannon_from_zero() {
    let rules = rules(36, -5, true);
    let (mut sim, building, _) = fixture(&rules, "GAT", (8, 5));
    prepare(&mut sim, building, &serde_json::json!({"mission": "guard"}));
    assert!(!sim.entities().gattling_is_stored(building));

    // The original starts charging on the first frame past the idle delay.
    for (since, charge, animation) in [(41, 0, 0), (42, 5, 1)] {
        sim.test_parts_mut()
            .substrate
            .entities
            .last_fire_frame_mut_for_test(building)
            .unwrap()
            .set_for_test(i64::from(FRAME) - since);
        let parts = sim.test_parts_owners_mut();
        gattling_idle(
            parts.interner,
            parts.session,
            parts.substrate,
            building,
            &rules,
        );
        let entities = sim.entities();
        assert_eq!(entities.gattling(building).value(), charge);
        assert_eq!(
            entities.turret_anim_frame(building).unwrap().frame(),
            animation
        );
        assert_eq!(entities.gattling_is_stored(building), charge > 0);
    }
}

/// One cadence row's event, applied before frame `k`.
enum Event {
    Acquire,
    Lose,
    /// A retaliation: `Override_Mission(Attack, target, 0)`.
    Override,
    /// GetFireError answers RANGE this frame: the building aims at a second
    /// target beyond its weapons' range just before it.
    OutOfRange,
}

/// The cadence rows through the production frame (`advance_tick`), frame by
/// frame: mission, `+0xC4`, stage, value, latch, `+0x148`, LastFireFrame, the
/// shot and its weapon (the stage's `2s`, fired before the visit's charge),
/// the loop events and the `g_MainRng` draws: a cannon charges RateUp per
/// frame it spends attacking, its stage rises at 200 and 400 with a new loop,
/// the drop tail and every Guard dispatch decay by their counts, and the idle
/// decay starts `GuardAreaTargetingDelay + 6` frames after the last shot.
/// A retaliation's first Attack dispatch charges the Guard's whole count.
///
/// Substitutions, as in `building_dispatch_cadence_matches_the_original`: the
/// oracle answers FireAt with a rearm of exactly the fired weapon's ROF, so
/// the replay overwrites the one each shot wrote (GetROF's own draw is
/// `combat::rof`'s), and it restores the Scenario stream to the oracle's
/// before each frame, since the oracle's FireAt draws nothing. The
/// turretless fixture never answers FACING, so `facing_stretch` (whose arm
/// the `attack` rows pin) is not replayed.
#[test]
fn gattling_cadence_matches_the_original() {
    let golden = golden();
    let cadence = rows(&golden, "cadence");
    assert_eq!(cadence.len(), 5);
    let mut shots_compared = 0;
    let mut loops_compared = 0;
    for row in cadence {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        if name == "facing_stretch" {
            continue;
        }
        assert_eq!(input["seed"], 1, "{name}");
        let rules = row_rules(input);
        let mut sim = Simulation::new();
        sim.install_resolved_terrain_for_new_map(test_flat_ground_grid(16));
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let building = sim
            .spawn_object("GAT", "Americans", 5, 5, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("SHED", "Russians", 8, 5, 0, &rules)
            .unwrap();
        let far = sim
            .spawn_object("SHED", "Russians", 15, 5, 0, &rules)
            .unwrap();
        let events: BTreeMap<u64, Event> = input["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| {
                let kind = match event[1].as_str().unwrap() {
                    "acquire" => Event::Acquire,
                    "lose" => Event::Lose,
                    "override" => Event::Override,
                    "error:8" => Event::OutOfRange,
                    other => panic!("event {other}"),
                };
                (event[0].as_u64().unwrap(), kind)
            })
            .collect();
        *sim.test_parts_mut().main_rng = SimRng::new(input["main_seed"].as_u64().unwrap_or(1));
        let mut scenario_draws = 0;
        // The object pass of the frame `advance_tick` commits as `start + k`
        // runs at `base + k`, the frame its timers record.
        let start = sim.test_parts().session.binary_frame();
        let base = i64::from(start) - 1;
        let mut stage_before = 0;
        for frame in row["frames"].as_array().unwrap() {
            let k = frame["frame"].as_u64().unwrap();
            let at = format!("{name} frame {k}");
            match events.get(&k) {
                Some(Event::Acquire) => {
                    sim.assign_target_represented(
                        building,
                        Some(TargetKind::Entity(target)),
                        &rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
                }
                Some(Event::Lose) => {
                    sim.assign_target_represented(
                        building,
                        None,
                        &rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
                }
                Some(Event::Override) => {
                    assert!({
                        let __tp = sim.test_parts_owners_mut();
                        let __tp_sub = __tp.substrate.test_parts_mut();
                        override_mission_on_damage_response(
                            __tp_sub.entities,
                            __tp_sub.call_follow_ups,
                            &*__tp_sub.voxel_anims,
                            &*__tp.interner,
                            &*__tp.terrain_objects,
                            &*__tp.session,
                            &*__tp.house_alliances,
                            &*__tp.houses,
                            &*__tp.map,
                            building,
                            target,
                            &rules,
                        )
                    });
                    sim.apply_call_follow_ups_for_test(&rules);
                }
                Some(Event::OutOfRange) => aim_at(&mut sim, building, far),
                None => {}
            }
            let mut scenario = SimRng::new(1);
            for _ in 0..scenario_draws {
                scenario.next_range_u32_inclusive(0, 2);
            }
            *sim.test_parts_mut().scenario_rng = scenario;
            let native_events = frame["events"].as_array().unwrap();
            scenario_draws += count(native_events, "rng", Some("scenario_ranged"));
            let mut main = sim.test_parts_mut().main_rng.clone();
            for _ in 0..count(native_events, "rng", Some("main")) {
                main.next_u32();
            }
            sim.test_parts_mut().fire_events.clear_for_test();
            sim.test_parts_mut().sound_events.clear_for_test();
            sim.advance_tick(&[], Some(&rules), None, None, 67);
            assert_eq!(
                u64::from(sim.test_parts().session.binary_frame() - start),
                k,
                "{name}"
            );

            let mission = sim
                .test_parts()
                .substrate
                .entities
                .mission(building)
                .unwrap();
            assert_eq!(
                mission.current(),
                mission_of(frame["mission"].as_str().unwrap()),
                "{at} mission"
            );
            let native = &frame["gattling"];
            let lff = native["last_fire_frame"].as_i64().unwrap();
            assert_eq!(
                sim.test_parts()
                    .substrate
                    .entities
                    .last_fire_frame(building)
                    .unwrap()
                    .frame(),
                if lff == -100 {
                    -100
                } else {
                    lff - i64::from(FRAME) + base
                },
                "{at} LastFireFrame"
            );
            assert_eq!(
                sim.test_parts().main_rng.logical_state(),
                main.logical_state(),
                "{at} g_MainRng draws"
            );
            let shot = sim
                .test_parts()
                .fire_events
                .iter()
                .find(|event| event.attacker_id == building)
                .map(|event| {
                    assert_eq!(event.report_sound_id, None, "{at} per-shot report");
                    sim.test_parts()
                        .interner
                        .resolve(event.weapon_id)
                        .to_string()
                });
            let native_shot = native_events
                .iter()
                .find(|event| event[0] == "fire_at")
                .map(|event| event[2].as_u64().unwrap() as usize);
            assert_eq!(
                shot,
                native_shot.map(|weapon| format!("W{weapon}")),
                "{at} shot"
            );
            if let Some(weapon) = native_shot {
                shots_compared += 1;
                sim.test_parts_mut()
                    .substrate
                    .entities
                    .rearm_timer_mut_for_test(building)
                    .unwrap()
                    .start((base + k as i64) as i32, ROF[weapon]);
            }
            loops_compared += count(native_events, "play_at", None);
            let frame_row = serde_json::json!({
                "input": {"name": at},
                "gattling": native,
                "events": native_events,
            });
            assert_gattling(&sim, &rules, building, &frame_row, stage_before);
            stage_before = native["stage"].as_i64().unwrap() as i32;
        }
    }
    // 25, 41, 17 and 3 shots with the stages' weapons; a loop at each first
    // charge and stage-up.
    assert_eq!((shots_compared, loops_compared), (86, 9));
}

/// Every `report_gate` row through
/// [`crate::sim::combat::world_fire::per_shot_report`]: a Gattling type
/// plays no per-shot report whatever its list; any other plays
/// `Report[(u16)+0x3C8 % Count]` unless the list is empty.
#[test]
fn per_shot_report_matches_the_original() {
    let golden = golden();
    let gate = rows(&golden, "report_gate");
    assert_eq!(gate.len(), 12);
    for row in gate {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let count = input["count"].as_u64().unwrap() as usize;
        let ini = IniFile::from_str(&format!(
            "[W]\nDamage=1\nReport={}\n",
            ["S11", "S12", "S13"][..count].join(",")
        ));
        let weapon =
            crate::rules::weapon_type::WeaponType::from_ini_section("W", ini.section("W").unwrap());
        let played = crate::sim::combat::world_fire::per_shot_report(
            &weapon,
            input["gattling"] == true,
            input["sequence"].as_u64().unwrap() as u16,
        );
        let native = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event[0] == "play_at")
            .map(|event| format!("S{}", event[1]));
        assert_eq!(played.map(str::to_string), native, "{name}");
    }
}

/// A retail Gattling Cannon (`[YAGGUN]`: Stage1..3 = 200/400/600, RateUp 1,
/// RateDown 50) through the production frame on Dustbowl, against an unarmed
/// enemy MCV five cells east:
/// - From its Attack commit it charges one per frame (every dispatch passes
///   the frames since the last): the value is the frames since the commit,
///   or one less between the dispatches a REARM return spaces out.
/// - Its stage rises once the value it starts a charge from reaches 200 and
///   400, each with a new loop (`GattlingGunAttackLoop1`..`3`, a hard stop
///   before the next), and every shot fires the stage's ground weapon as the
///   dispatch found it (`AGGattling`, `AGGattling2`, `AGGattling3`) with no
///   per-shot report.
/// - The MCV drives off. Once the cannon drops it, the drop tail or the first
///   Guard dispatch releases the loop, and each call decays 50 a frame and at
///   most one stage: stage 0 and value 0 within three Guard dispatches.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_dustbowl_gattling_cannon_spins_up_and_winds_down() {
    use super::building_missions_tests::{retail_distance, retail_dustbowl_defence, retail_frame};
    let (mut scenario, cannon, truck, (x, y)) =
        retail_dustbowl_defence("YAGGUN", "Russians", "Americans", "AMCV", 2);
    {
        let rules = &scenario.runtime.resources.rules;
        let obj = rules.object("YAGGUN").unwrap();
        let table = &obj.gattling_stages;
        assert!(obj.is_gattling);
        assert_eq!(
            (1..=3)
                .map(|stage| table.threshold(stage, false))
                .collect::<Vec<_>>(),
            [200, 400, 600]
        );
        assert_eq!((table.rate_up(), table.rate_down()), (1, 50));
    }
    let ground = ["AGGattling", "AGGattling2", "AGGattling3"];
    let owner = gattling_sound_owner(cannon);
    let state = |scenario: &crate::headless_scenario::HeadlessScenario| {
        let entities = scenario.sim().entities();
        let (_entity, hot) = entities.get_with_hot(cannon).unwrap();
        let state = *entities.gattling(cannon);
        (
            hot.mission().current().known(),
            hot.attack_target().target().is_some(),
            state.stage(),
            state.value(),
        )
    };
    let loops = |output: &crate::sim::world::SimFrameOutput, rules: &RuleSet| {
        output
            .sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::GattlingLoop {
                    owner: o, sound_id, ..
                } if *o == owner => Some(Sound::Loop(sound_id.name_in(rules).to_string())),
                SimSoundEvent::GattlingLoopStop { owner: o } if *o == owner => Some(Sound::Stop),
                SimSoundEvent::GattlingLoopRelease { owner: o } if *o == owner => {
                    Some(Sound::Release)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let mut sounds = Vec::new();
    let mut stage_ups = Vec::new();
    let mut shots = [0_usize; 3];
    let mut attacking = 0;
    for frame in 0..700_u32 {
        let (_, _, stage_before, _) = state(&scenario);
        let output = retail_frame(&mut scenario, Vec::new());
        let (mission, _, stage, value) = state(&scenario);
        if mission == Some(MissionType::Attack) {
            // The commit frame counts, and its count went to the Guard head.
            attacking += 1;
            if value < 600 {
                assert!(
                    (1..=2).contains(&(attacking - value)),
                    "frame {frame}: value {value} after {attacking} frames in Attack"
                );
            }
        }
        if stage != stage_before {
            assert_eq!(stage, stage_before + 1, "frame {frame}");
            let threshold = [200, 400][stage_before as usize];
            assert!(
                (threshold + 1..=threshold + 3).contains(&value),
                "frame {frame}: stage {stage} at value {value}"
            );
            stage_ups.push(frame);
        }
        for event in output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == cannon)
        {
            assert_eq!(event.target, TargetKind::Entity(truck));
            assert_eq!(
                event.report_sound_id, None,
                "frame {frame}: per-shot report"
            );
            assert_eq!(
                scenario
                    .sim()
                    .test_parts()
                    .interner
                    .resolve(event.weapon_id),
                ground[stage_before as usize],
                "frame {frame}: the stage's ground weapon"
            );
            shots[stage_before as usize] += 1;
        }
        sounds.extend(loops(&output, &scenario.runtime.resources.rules));
    }
    println!("YAGGUN: stage-ups at {stage_ups:?}, shots per stage {shots:?}");
    assert_eq!(stage_ups.len(), 2, "two stage-ups");
    assert!(shots.iter().all(|&count| count > 0), "{shots:?}");
    assert_eq!(
        sounds
            .into_iter()
            .skip_while(|sound| *sound == Sound::Release)
            .collect::<Vec<_>>(),
        [
            Sound::Stop,
            Sound::Loop("GattlingGunAttackLoop1".to_string()),
            Sound::Stop,
            Sound::Stop,
            Sound::Loop("GattlingGunAttackLoop2".to_string()),
            Sound::Stop,
            Sound::Stop,
            Sound::Loop("GattlingGunAttackLoop3".to_string()),
        ]
    );

    let enemy_house = scenario
        .sim()
        .test_parts()
        .interner
        .get("Americans")
        .unwrap();
    let tick = scenario.sim().test_parts().session.tick();
    let order = retail_frame(
        &mut scenario,
        vec![CommandEnvelope::new(
            enemy_house,
            tick + 1,
            Command::Move {
                entity_id: truck,
                target_rx: x + 17,
                target_ry: y,
            },
        )],
    );
    let mut sounds = loops(&order, &scenario.runtime.resources.rules);
    let dropped = (0..600_u32)
        .find(|_| {
            let output = retail_frame(&mut scenario, Vec::new());
            sounds.extend(loops(&output, &scenario.runtime.resources.rules));
            !state(&scenario).1
        })
        .expect("the cannon drops the MCV");
    println!(
        "YAGGUN: dropped the MCV {dropped} frames after the order, {} leptons out",
        retail_distance(&scenario, cannon, truck)
    );
    let wound_down = (0..60_u32).find(|_| {
        let output = retail_frame(&mut scenario, Vec::new());
        sounds.extend(loops(&output, &scenario.runtime.resources.rules));
        let (mission, _, stage, value) = state(&scenario);
        mission == Some(MissionType::Guard) && (stage, value) == (0, 0)
    });
    assert!(wound_down.is_some(), "stage and value back to 0 on Guard");
    assert!(!sounds.is_empty(), "the no-target path reaches Release");
    assert!(
        sounds.iter().all(|sound| *sound == Sound::Release),
        "wind-down only releases"
    );
}

#[test]
fn retail_yaggun_aa_weapon_enforces_12_cell_3d_range_over_6_cell_ground_range() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x7a6601);
    sim.test_parts_mut()
        .session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.test_parts_mut()
        .session
        .game_options_mut_for_test()
        .short_game = false;
    intern_rule_type_ids(&mut sim.test_parts_mut().interner, rules);
    sim.resolve_type_handles(rules);

    let cannon = sim
        .spawn_object("YAGGUN", "Americans", 12, 12, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 4, 4, 0, rules)
        .unwrap();
    // This fixture queries range before the first normal house update.
    sim.assess_power_for_test(rules);
    assert_eq!(sim.building_operational_state(cannon, rules), Some(true));

    // Ground tank at 7 cells: past AGGattling Range=6 (1536 leptons).
    let tank = sim
        .spawn_object("MTNK", "Russians", 19, 12, 0, rules)
        .unwrap();
    // Airborne rocketeer at 10 cells horizontal and 500 leptons altitude
    // (~2608 leptons 3D <= AAGattCann Range=12 = 3072 leptons).
    let rocketeer = sim
        .spawn_object("JUMPJET", "Russians", 22, 12, 0, rules)
        .unwrap();
    let terrain = sim.test_parts().map.resolved_terrain.clone();
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(rocketeer)
        .unwrap()
        .position
        .set_height(false, 500, terrain.as_ref(), None);
    sim.test_parts_mut().substrate.display.submit(
        rocketeer,
        Some(crate::sim::world::display_layers::DisplayLayer::TOP),
    );

    assert_eq!(
        sim.selected_weapon_fire_error(rules, cannon, TargetKind::Entity(tank), true),
        FireError::Range,
        "YAGGUN ground weapon (AGGattling, Range=6) must reject ground target at 7 cells"
    );
    // B7 Facing runs strictly after T61 InRange passed, so Ok | Facing proves
    // AAGattCann passed the 3072-lepton 3D range test (unlike Rearm/Busy/etc.).
    let aa_err = sim.selected_weapon_fire_error(rules, cannon, TargetKind::Entity(rocketeer), true);
    assert!(
        matches!(aa_err, FireError::Ok | FireError::Facing),
        "YAGGUN AA weapon (AAGattCann, Range=12) must pass T61 InRange at 10 cells (~2608 leptons 3D), got {aa_err:?}"
    );

    // Move rocketeer to 12 cells horizontal + 500 leptons altitude (~3112 leptons 3D > 3072).
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(rocketeer)
        .unwrap()
        .position
        .set_rx_for_test(24);
    assert_eq!(
        sim.selected_weapon_fire_error(rules, cannon, TargetKind::Entity(rocketeer), true),
        FireError::Range,
        "YAGGUN AA weapon (AAGattCann, Range=12) must reject airborne target beyond 3072 leptons 3D"
    );

    // Spawn level describes the cell. The flight query reads exact height.
    let aircraft = sim
        .spawn_object("ORCA", "Russians", 22, 12, 0, rules)
        .unwrap();
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(aircraft)
        .unwrap()
        .position
        .set_height(false, 520, terrain.as_ref(), None);
    assert_eq!(
        crate::sim::movement::air_movement::current_fly_height(
            sim.entities().get(aircraft).unwrap(),
            sim.entities().on_bridge(aircraft),
            terrain.as_ref(),
        ),
        520
    );
    let air_in_err =
        sim.selected_weapon_fire_error(rules, cannon, TargetKind::Entity(aircraft), true);
    assert!(
        matches!(air_in_err, FireError::Ok | FireError::Facing),
        "YAGGUN AAGattCann must pass T61 InRange against airborne ORCA at 10 cells, got {air_in_err:?}"
    );
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(aircraft)
        .unwrap()
        .position
        .set_rx_for_test(24);
    assert_eq!(
        sim.selected_weapon_fire_error(rules, cannon, TargetKind::Entity(aircraft), true),
        FireError::Range,
        "YAGGUN AAGattCann must reject airborne ORCA beyond 3072 leptons 3D"
    );
}

fn phobos_gattling_idle_rules(extra: &str, ammo: &str) -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPhobos=yes\nGuardAreaTargetingDelay=10\n\
         [BuildingTypes]\n0=GAT\n1=SHED\n\
         [GAT]\nStrength=1000\nArmor=concrete\nFoundation=1x1\n\
         CanPassiveAquire=no\nIsGattling=yes\nWeaponStages=3\n\
         Stage1=20\nStage2=40\nStage3=60\nRateUp=1\nRateDown=5\n{ammo}{extra}\n\
         [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n"
    )))
    .unwrap()
}

fn run_gattling_idle(sim: &mut Simulation, building: u64, rules: &RuleSet) {
    let parts = sim.test_parts_owners_mut();
    gattling_idle(
        &*parts.interner,
        &*parts.session,
        parts.substrate,
        building,
        rules,
    );
}

/// The Phobos `DecreaseValue` hook (`0x70DE40`) through the production
/// building Update Gattling block (`gattling_idle`): accumulated ticks wait
/// out `RateDown.Delay`, the stage test still runs every call, the cover rate
/// applies at `Ammo <= RateDown.Cover.AmmoBelow`, and a negative delay skips
/// the value write.
#[test]
fn phobos_gattling_idle_honors_delay_cover_and_negative_delay() {
    let rules = phobos_gattling_idle_rules("RateDown.Delay=2\n", "");
    assert!(rules.phobos());
    let (mut sim, building, _) = fixture(&rules, "GAT", (8, 5));
    sim.test_parts_mut()
        .substrate
        .entities
        .last_fire_frame_mut_for_test(building)
        .unwrap()
        .set_for_test(i64::from(FRAME) - 100);
    sim.test_parts_mut()
        .substrate
        .entities
        .set_gattling(building, GattlingState::from_fields(2, 100, false));
    run_gattling_idle(&mut sim, building, &rules);
    let state = *sim.test_parts_mut().substrate.entities.gattling(building);
    assert_eq!(
        (state.value(), state.rate_down_state_for_test()),
        (100, (1, false, u32::MAX))
    );
    run_gattling_idle(&mut sim, building, &rules);
    let state = *sim.test_parts_mut().substrate.entities.gattling(building);
    assert_eq!(state.value(), 100);
    assert_eq!(state.rate_down_state_for_test(), (2, false, u32::MAX));
    run_gattling_idle(&mut sim, building, &rules);
    let state = *sim.test_parts_mut().substrate.entities.gattling(building);
    assert_eq!(
        state.value(),
        95,
        "one tick past the delay subtracts RateDown"
    );
    assert_eq!(state.stage(), 2);
    assert_eq!(state.rate_down_state_for_test(), (0, true, u32::MAX));

    // A delay-skipped call still runs the native stage threshold test.
    sim.test_parts_mut()
        .substrate
        .entities
        .set_gattling(building, GattlingState::from_fields(2, 10, false));
    run_gattling_idle(&mut sim, building, &rules);
    let state = *sim.test_parts_mut().substrate.entities.gattling(building);
    assert_eq!((state.value(), state.stage()), (10, 1));

    // Low ammo replaces RateDown with Cover.Value at the inclusive threshold.
    let cover_rules = phobos_gattling_idle_rules(
        "RateDown.Cover.Value=2\nRateDown.Cover.AmmoBelow=2\n",
        "Ammo=3\n",
    );
    let (mut cover_sim, cover_building, _) = fixture(&cover_rules, "GAT", (8, 5));
    cover_sim
        .test_parts_mut()
        .substrate
        .entities
        .last_fire_frame_mut_for_test(cover_building)
        .unwrap()
        .set_for_test(i64::from(FRAME) - 100);
    {
        let entities = &mut cover_sim.test_parts_mut().substrate.entities;
        entities.set_gattling(cover_building, GattlingState::from_fields(2, 100, false));
        entities
            .get_mut(cover_building)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .set_current_for_test(2);
    }
    run_gattling_idle(&mut cover_sim, cover_building, &cover_rules);
    assert_eq!(
        cover_sim
            .test_parts_mut()
            .substrate
            .entities
            .gattling(cover_building)
            .value(),
        98,
        "ammo 2 equals the threshold, so Cover.Value 2 applies"
    );
    {
        let entities = &mut cover_sim.test_parts_mut().substrate.entities;
        entities.set_gattling(cover_building, GattlingState::from_fields(2, 100, false));
        entities
            .get_mut(cover_building)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .set_current_for_test(3);
    }
    run_gattling_idle(&mut cover_sim, cover_building, &cover_rules);
    assert_eq!(
        cover_sim
            .test_parts_mut()
            .substrate
            .entities
            .gattling(cover_building)
            .value(),
        95,
        "ammo 3 is above the threshold, so stock RateDown 5 applies"
    );

    // Negative delay skips the value write but keeps the native stage test.
    let negative_rules = phobos_gattling_idle_rules("RateDown.Delay=-1\n", "");
    let (mut negative_sim, negative_building, _) = fixture(&negative_rules, "GAT", (8, 5));
    negative_sim
        .test_parts_mut()
        .substrate
        .entities
        .last_fire_frame_mut_for_test(negative_building)
        .unwrap()
        .set_for_test(i64::from(FRAME) - 100);
    negative_sim
        .test_parts_mut()
        .substrate
        .entities
        .set_gattling(negative_building, GattlingState::from_fields(2, 100, false));
    run_gattling_idle(&mut negative_sim, negative_building, &negative_rules);
    let state = *negative_sim
        .test_parts_mut()
        .substrate
        .entities
        .gattling(negative_building);
    assert_eq!((state.value(), state.stage()), (100, 2));
    assert_eq!(state.rate_down_state_for_test(), (0, false, u32::MAX));
    negative_sim
        .test_parts_mut()
        .substrate
        .entities
        .set_gattling(negative_building, GattlingState::from_fields(2, 10, false));
    run_gattling_idle(&mut negative_sim, negative_building, &negative_rules);
    let state = *negative_sim
        .test_parts_mut()
        .substrate
        .entities
        .gattling(negative_building);
    assert_eq!(state.value(), 10);
    assert_eq!(state.stage(), 1);
}
