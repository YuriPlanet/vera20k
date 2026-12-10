//! Replay of `tools/ai_team_oracle.json` against the computer's team
//! creation: the team block, the selector, the eligibility arithmetic and the
//! Iron Curtain readiness. Its chooser rows replay in `ai_unit_choice`'s
//! tests, which share these readers.
//!
//! Each row carries what the native run's stubs answered (the selector's
//! eligibility test, the draws); the Rust owner must ask in the same order
//! and reach the same result. The eligibility gates these rows leave open
//! rest on instruction reading.

use crate::sim::team_script_vm::passes::TeamRosterVm;
use std::hash::{DefaultHasher, Hasher};

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::rng::SimRng;
use crate::sim::superweapon::charge_nearly_full_for_test as charge_nearly_full;
use crate::sim::team_script_vm::{TeamScriptDefinition, TeamTaskForceDefinition};
use crate::sim::timer::CdTimer;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use serde_json::Value;

pub(crate) fn rows(section: &str) -> Vec<Value> {
    let oracle: Value =
        serde_json::from_str(crate::test_fixture::text("tools/ai_team_oracle.json")).unwrap();
    oracle[section].as_array().unwrap().clone()
}

/// A dword as the original held it; the stubs record arguments unsigned.
pub(crate) fn dword(value: &Value) -> i32 {
    value.as_i64().unwrap() as u32 as i32
}

pub(crate) fn dwords(value: &Value) -> Vec<i32> {
    value.as_array().unwrap().iter().map(dword).collect()
}

pub(crate) fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

pub(crate) fn index(value: &Value) -> usize {
    usize::try_from(value.as_u64().unwrap()).unwrap()
}

pub(crate) fn events<'a>(row: &'a Value, kind: &str) -> Vec<&'a Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == kind)
        .collect()
}

/// The original's draws, `(low, high, answer)`, all on the Scenario RNG
/// (`Scenario+0x218`).
pub(crate) fn native_draws(row: &Value) -> Vec<(i32, i32, i32)> {
    events(row, "draw")
        .into_iter()
        .map(|draw| {
            assert_eq!(draw[1], 0x218, "a draw off the Scenario RNG");
            (dword(&draw[2]), dword(&draw[3]), dword(&draw[4]))
        })
        .collect()
}

/// `RandomRanged` answering a row's `answers` in order.
pub(crate) struct Draws {
    answers: std::vec::IntoIter<i32>,
    pub(crate) asked: Vec<(i32, i32, i32)>,
}

impl Draws {
    pub(crate) fn new(row: &Value) -> Self {
        Self {
            answers: dwords(&row["answers"]).into_iter(),
            asked: Vec::new(),
        }
    }

    pub(crate) fn draw(&mut self, low: i32, high: i32) -> i32 {
        let value = self.answers.next().expect("an answer for every draw");
        self.asked.push((low, high, value));
        value
    }
}

/// An AI trigger `id` of `weight` whose bounds pin that weight, so the
/// feedback of an evicted team (`TeamClass::~TeamClass`, which the selector
/// rows do not run) leaves it.
pub(crate) fn ai_trigger(
    id: InternedId,
    primary: InternedId,
    secondary: Option<InternedId>,
    weight: NativeF64Bits,
) -> TeamAiTriggerDefinition {
    TeamAiTriggerDefinition {
        id,
        tokens: Default::default(),
        display_name: String::new(),
        enabled: true,
        primary_team_type: Some(primary),
        owner: Some(TeamAiTriggerOwner::All),
        threshold: 0,
        condition: -1,
        object_type: None,
        comparison_mask: [0; 32],
        weights: [weight; 3],
        multiplayer: true,
        side: 0,
        storage_flag_d1: false,
        secondary_team_type: secondary,
        difficulty_enabled: [true; 3],
        source: TeamAiDefinitionSource::FixedAimd,
    }
}

/// A selector row's world: the house `H0` and its enemy `H1`, a TeamType
/// per `team_types` entry (its `IsBaseDefense=`), the row's teams in order
/// (forming unless `formed`) and its AI triggers.
struct SelectorFixture {
    sim: Simulation,
    rules: RuleSet,
    owner: InternedId,
    enemy: InternedId,
    team_types: Vec<InternedId>,
    triggers: Vec<InternedId>,
    teams: Vec<u64>,
}

fn selector_fixture(row: &Value) -> SelectorFixture {
    let mut rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    rules.general.total_ai_team_cap = dwords(&row["cap"]);
    rules.general.maximum_ai_defensive_teams = dwords(&row["max_defense"]);
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner_mut_for_test().intern("H0");
    let enemy = sim.interner_mut_for_test().intern("H1");
    for name in [owner, enemy] {
        sim.houses_mut_for_test()
            .register(HouseState::new(name, 0, None, false, 0, 10));
    }
    sim.houses_mut_for_test().reorder_for_test(&[owner, enemy]);
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::from_native(dword(&row["difficulty"])).unwrap());
    house
        .team_creation_mut_for_test()
        .set_trigger_ratio_for_test(dword(&row["ratio"]));
    house.set_ai_triggers_active_for_test(flag(&row["active"]));
    house.set_enemy_house_for_test(flag(&row["enemy"]).then_some(enemy));
    let script = sim.interner_mut_for_test().intern("SCRIPT");
    let task_force = sim.interner_mut_for_test().intern("TASKFORCE");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            actions: Vec::new(),
            source: TeamAiDefinitionSource::FixedAimd,
        });
    sim.team_script_vm_mut()
        .vm_mut()
        .register_task_force(TeamTaskForceDefinition {
            id: task_force,
            group: -1,
            entries: Vec::new(),
            source: TeamAiDefinitionSource::FixedAimd,
        });
    let mut team_types = Vec::new();
    for (slot, base_defense) in row["team_types"].as_array().unwrap().iter().enumerate() {
        let id = sim
            .interner_mut_for_test()
            .intern(&format!("TEAMTYPE{slot}"));
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id,
                script_id: script,
                task_force_id: task_force,
                priority: 0,
                is_base_defense: flag(base_defense),
                suicide: false,
                aggressive: false,
                combined_movement_zone: MovementZone::Normal,
                base_zone_relation_enforced: false,
                transport_crossing_required: false,
            });
        team_types.push(id);
    }
    let mut teams = Vec::new();
    for team in row["teams"].as_array().unwrap() {
        let team_owner = if team.get("ours").is_none_or(flag) {
            owner
        } else {
            enemy
        };
        let team_type = team_types[index(&team["type"])];
        let created = dword(&team["created"]);
        let vm = sim.team_script_vm_mut().vm_mut();
        teams.push(if team.get("formed").is_some_and(flag) {
            vm.create_team_from_type(team_owner, team_type, &[], created)
        } else {
            vm.construct_team(
                team_type,
                team_owner,
                TeamLimitScope::PerHouse,
                created,
                false,
                None,
            )
            .unwrap()
        });
    }
    let mut triggers = Vec::new();
    for (slot, trigger) in row["triggers"].as_array().unwrap().iter().enumerate() {
        let id = sim
            .interner_mut_for_test()
            .intern(&format!("TRIGGER{slot}"));
        let weight = u64::from_str_radix(trigger[2].as_str().unwrap(), 16).unwrap();
        sim.team_script_vm_mut()
            .vm_mut()
            .register_ai_trigger(ai_trigger(
                id,
                team_types[index(&trigger[0])],
                trigger[1]
                    .as_u64()
                    .map(|second| team_types[second as usize]),
                NativeF64Bits::from_bits(weight),
            ));
        triggers.push(id);
    }
    SelectorFixture {
        sim,
        rules,
        owner,
        enemy,
        team_types,
        triggers,
        teams,
    }
}

#[test]
fn the_selector_matches_the_original() {
    for (number, row) in rows("selector").iter().enumerate() {
        let context = format!("{} selector row {number}", row["name"]);
        let SelectorFixture {
            mut sim,
            rules,
            owner,
            enemy,
            team_types,
            triggers,
            teams,
        } = selector_fixture(row);
        let answers: Vec<bool> = row["eligible"]
            .as_array()
            .unwrap()
            .iter()
            .map(flag)
            .collect();
        let mut asked = Vec::new();
        let mut draws = Draws::new(row);
        let picked = select_team_types_with(
            &mut sim,
            &rules,
            owner,
            |_, trigger, asked_enemy, defense_full| {
                let slot = triggers.iter().position(|&id| id == trigger.id).unwrap();
                asked.push((slot, asked_enemy, defense_full));
                answers[slot]
            },
            |_, low, high| draws.draw(low, high),
            &mut crate::sim::world::FrameEffects::default(),
        );
        let slot_of = |id: InternedId| team_types.iter().position(|&tt| tt == id).unwrap();
        let picked: Vec<usize> = picked.into_iter().map(slot_of).collect();
        let native_picked: Vec<usize> = row["picked"]
            .as_array()
            .unwrap()
            .iter()
            .map(index)
            .collect();
        assert_eq!(picked, native_picked, "{context}: picked");
        let autocreate: Vec<i32> = team_types
            .iter()
            .map(|&id| {
                i32::from(
                    sim.team_script_vm()
                        .vm()
                        .definitions()
                        .team_type_ini(id)
                        .unwrap()
                        .autocreate,
                )
            })
            .collect();
        assert_eq!(
            autocreate,
            dwords(&row["autocreate"]),
            "{context}: Autocreate="
        );
        let native_enemy = flag(&row["enemy"]).then_some(enemy);
        let native_asked: Vec<(usize, Option<InternedId>, bool)> = events(row, "eligible")
            .into_iter()
            .map(|call| (index(&call[1]), native_enemy, dword(&call[2]) != 0))
            .collect();
        assert_eq!(asked, native_asked, "{context}: eligibility asked");
        let live: Vec<u64> = sim
            .team_script_vm()
            .vm()
            .teams_in_order()
            .map(|team| team.id())
            .collect();
        let destroyed: Vec<usize> = events(row, "destroy")
            .into_iter()
            .map(|call| index(&call[1]))
            .collect();
        let native_live: Vec<u64> = teams
            .iter()
            .enumerate()
            .filter(|(slot, _)| !destroyed.contains(slot))
            .map(|(_, &id)| id)
            .collect();
        assert_eq!(live, native_live, "{context}: teams left");
        assert_eq!(draws.asked, native_draws(row), "{context}: draws");
    }
}

#[test]
fn the_eligibility_arithmetic_matches_the_original() {
    for (number, row) in rows("eligibility").iter().enumerate() {
        let context = format!("{} eligibility row {number}", row["name"]);
        let eligible = flag(&row["eligible"]);
        match row["name"].as_str().unwrap() {
            "defense" => {
                let base_defense = trigger_is_base_defense(
                    flag(&row["base_defense"]),
                    row["second"].as_bool(),
                    false,
                );
                // The house plays Normal (index 1).
                let admitted = defense_gate(
                    flag(&row["enemy"]),
                    flag(&row["use_min_rule"]),
                    dword(&row["defense_teams"]),
                    dword(&row["min_defense"][1]),
                    base_defense,
                    flag(&row["flag"]),
                );
                assert_eq!(admitted, eligible, "{context}");
            }
            "compare" => {
                let mut mask = [0u8; 32];
                mask[..4].copy_from_slice(&dword(&row["amount"]).to_le_bytes());
                mask[4..8].copy_from_slice(&dword(&row["comparator"]).to_le_bytes());
                assert_eq!(compare(&mask, dword(&row["money"])), eligible, "{context}");
            }
            "power" => {
                let holds = power_condition_holds(
                    dword(&row["condition"]),
                    dword(&row["output"]),
                    dword(&row["drain"]),
                );
                assert_eq!(holds, eligible, "{context}");
            }
            other => panic!("no eligibility section {other}"),
        }
    }
}

/// Original RA2 (`Is_Eligible @ 0x0041C990..0x0041C9C4`) counts a trigger
/// as base defense only when its first TeamType is and its second, if any,
/// is too; gamemd takes either (`the_eligibility_arithmetic_matches_the_original`).
/// With no enemy only a base-defense trigger passes the defense gate, so
/// the selector picks a trigger whose second TeamType is no base defense in
/// gamemd and nothing in RA2.
#[test]
fn ra2_base_defense_needs_every_team_type() {
    let row = serde_json::json!({
        "cap": [30, 30, 30],
        "max_defense": [2, 2, 2],
        "difficulty": 1,
        "ratio": 100,
        "active": true,
        "enemy": false,
        "team_types": [true, false],
        "teams": [],
        "triggers": [[0, 1, "4049000000000000"]],
    });
    for ra2 in [false, true] {
        let SelectorFixture {
            mut sim,
            mut rules,
            owner,
            team_types,
            ..
        } = selector_fixture(&row);
        rules.set_ra2_for_test(ra2);
        let admission = AiTriggerAdmission::resolve(sim.session(), &sim.houses()[&owner]);
        let picked = select_team_types(
            &mut sim,
            &rules,
            owner,
            admission,
            &mut FrameEffects::default(),
        );
        let expected = if ra2 { Vec::new() } else { team_types };
        assert_eq!(picked, expected, "ra2 {ra2}");
    }
}

/// AI trigger condition 7 counts the trigger's type that a `Civilian`
/// house holds: gamemd's (`0x0041EC90`) the first such house's, original
/// RA2's (`0x0041CF13..0x0041CF3A`) the last's.
#[test]
fn ra2_condition_seven_asks_the_last_civilian_house() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Country0\n1=Country1\n[Country0]\n[Country1]\n\
         [Sides]\nGDI=Country0\nCivilian=Country1\n",
    ))
    .unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    let mut houses = Houses::default();
    let cleg = interner.intern("CLEG");
    let ids: Vec<InternedId> = ["H0", "H1", "CIV0", "CIV1"]
        .into_iter()
        .zip([0, 0, 1, 1])
        .map(|(name, side)| {
            let id = interner.intern(name);
            let country = interner.intern(&format!("Country{side}"));
            houses.register(HouseState::new(id, side, Some(country), false, 0, 10));
            id
        })
        .collect();
    houses.reorder_for_test(&ids);
    houses
        .get_mut(&ids[2])
        .unwrap()
        .tracking_mut_for_test()
        .set_active_for_test(EntityCategory::Infantry, cleg, 1);
    let mut trigger = ai_trigger(ids[0], cleg, None, NativeF64Bits::from_bits(0));
    trigger.condition = 7;
    trigger.object_type = Some(TeamMemberTypeIdentity {
        category: crate::rules::object_type::ObjectCategory::Infantry,
        id: cleg,
    });
    // "Holds at least one."
    trigger.comparison_mask[..4].copy_from_slice(&1i32.to_le_bytes());
    trigger.comparison_mask[4..8].copy_from_slice(&3i32.to_le_bytes());
    for (ra2, holds) in [(false, true), (true, false)] {
        rules.set_ra2_for_test(ra2);
        let asked = condition_holds(
            &interner,
            &houses,
            &PowerStates::default(),
            &crate::sim::superweapon::SuperWeapons::default(),
            0,
            &rules,
            &trigger,
            ids[0],
            Some(ids[1]),
        );
        assert_eq!(asked, holds, "ra2 {ra2}");
    }
}

#[test]
fn the_super_weapon_readiness_matches_the_original() {
    for (number, row) in rows("charge").iter().enumerate() {
        let remaining = CdTimer::from_raw(dword(&row["start"]), dword(&row["duration"]))
            .remaining(dword(&row["frame"]));
        let percent = NativeF32Bits::from_bits(dword(&row["percent"]) as u32);
        assert_eq!(
            charge_nearly_full(remaining, dword(&row["recharge"]), percent),
            flag(&row["ready"]),
            "charge row {number}"
        );
    }
}

/// `AIMinorSuperReadyPercent=1e999` reads as a binary32 infinity, so the
/// threshold `1.0f - percent` is -inf and no finite charge ratio is below
/// it; `-1e999` makes it +inf, which every finite ratio is below.
#[test]
fn an_infinite_ready_percent_loads_as_the_fpu_loads_it() {
    let percent = |text: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nAIMinorSuperReadyPercent={text}\n"
        )))
        .unwrap()
        .general
        .ai_minor_super_ready_percent
    };
    assert!(!charge_nearly_full(0, 100, percent("1e999")));
    assert!(charge_nearly_full(100, 100, percent("-1e999")));
}

fn rng_digest(rng: &SimRng) -> u64 {
    let mut hasher = DefaultHasher::new();
    rng.hash_state(&mut hasher);
    hasher.finish()
}

#[test]
fn the_team_block_matches_the_original() {
    for (number, row) in rows("team_block").iter().enumerate() {
        let mut rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
        rules.general.team_delays = dwords(&row["delays"]);
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                dword(&row["game_mode"]) != 0,
            ),
        );
        sim.session_mut_for_test()
            .set_binary_frame_for_test(dword(&row["frame"]) as u32);
        let owner = sim.interner_mut_for_test().intern("H0");
        let mut house = HouseState::new(owner, 0, None, flag(&row["human"]), 0, 10);
        house.set_player_control_for_test(flag(&row["control"]));
        house.set_multiplay_passive_for_test(flag(&row["passive"]));
        house.set_difficulty_for_test(
            HouseDifficulty::from_native(dword(&row["difficulty"])).unwrap(),
        );
        house
            .team_creation_mut_for_test()
            .set_timer_for_test(CdTimer::from_raw(
                dword(&row["start"]),
                dword(&row["duration"]),
            ));
        sim.houses_mut_for_test().register(house);
        let before = rng_digest(sim.scenario_rng());
        update_team_creation(
            &mut sim,
            &rules,
            owner,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let timer = sim.houses()[&owner].team_creation().timer();
        assert_eq!(
            vec![timer.start_frame(), timer.duration()],
            dwords(&row["timer"]),
            "team block row {number}: timer"
        );
        // The selector's first draw, `RandomRanged(1, 100)`, marks its call.
        assert_eq!(
            rng_digest(sim.scenario_rng()) != before,
            dword(&row["selected"]) == 1,
            "team block row {number}: selector"
        );
    }
}

#[test]
fn ares_trigger_side_tokens_admit_any_registered_side() {
    assert!(
        super::side_admits(0, 3, true, false),
        "token 0 is unrestricted"
    );
    assert!(
        super::side_admits(4, 3, true, false),
        "token 4 selects side index 3"
    );
    assert!(!super::side_admits(4, 2, true, false));
    assert!(!super::side_admits(1, 3, true, false));
    assert!(super::side_admits(3, 2, true, false));
}

#[test]
fn npatch_uses_the_ares_side_mapping_without_ares() {
    assert!(super::side_admits(4, 3, false, true));
    assert!(!super::side_admits(4, 0, false, true));
    assert!(!super::side_admits(4, 2, false, true));
    assert!(super::side_admits(1, 0, false, true));
    assert!(
        super::side_admits(5, 4, false, true),
        "NPatch uses the same token-to-side mapping for later sides"
    );
    assert!(!super::side_admits(5, 0, false, true));
    assert!(
        super::side_admits(4, 0, false, false),
        "stock leaves the fourth token unrestricted"
    );
}

/// A non-finite running weight, which only a damaged save can hold, counts
/// as weight 0 (FISTP's indefinite low dword) instead of stopping the draw.
#[test]
fn a_non_finite_saved_weight_draws_as_zero() {
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    let owner = sim.interner_mut_for_test().intern("H0");
    let [broken, kept, broken_team, kept_team] = ["BROKEN", "KEPT", "BROKENTEAM", "KEPTTEAM"]
        .map(|name| sim.interner_mut_for_test().intern(name));
    let nan = NativeF64Bits::from_bits(f64::NAN.to_bits());
    sim.team_script_vm_mut()
        .vm_mut()
        .register_ai_trigger(ai_trigger(broken, broken_team, None, nan));
    sim.team_script_vm_mut()
        .vm_mut()
        .register_ai_trigger(ai_trigger(
            kept,
            kept_team,
            None,
            NativeF64Bits::from_bits(3.0f64.to_bits()),
        ));
    let mut asked = Vec::new();
    let picked = draw_ai_trigger(
        &mut sim,
        &rules,
        owner,
        None,
        false,
        |_, _, _, _| true,
        |_, low, high| {
            asked.push((low, high));
            high
        },
    );
    assert_eq!((asked, picked), (vec![(1, 3)], vec![kept_team]));
}

/// A house that plays VERA AI restarts its team timer on VERA AI's own
/// `TeamDelays=` (docs/en/vera-ai.md), and one on Original AI on the match's.
#[test]
fn a_vera_ai_house_restarts_on_its_own_team_delays() {
    use crate::rules::vera_ai::AiProfile;
    let mut rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    rules.general.team_delays = vec![2000, 2500, 3500];
    let vera = rules.ai_rules(AiProfile::Vera).team_delays()[0];
    assert_ne!(vera, 2000, "VERA AI sets its own TeamDelays");
    for (profile, delay) in [(AiProfile::Original, 2000), (AiProfile::Vera, vera)] {
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session_mut_for_test().set_binary_frame_for_test(100);
        let owner = sim.interner_mut_for_test().intern("H0");
        let mut house = HouseState::new(owner, 0, None, false, 0, 10);
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(profile, &rules, 0, 0);
        house
            .team_creation_mut_for_test()
            .set_timer_for_test(CdTimer::from_raw(0, 1));
        sim.houses_mut_for_test().register(house);
        update_team_creation(
            &mut sim,
            &rules,
            owner,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let timer = sim.houses()[&owner].team_creation().timer();
        assert_eq!(timer.duration(), delay, "{profile:?}");
    }
}

/// game.exe's conditions 5 and 6 (`0x0041D330`, `0x0041D3E0`) weigh the
/// charge left against the type's `RechargeTime=`; gamemd asks the Super's
/// own charge time first (`GetRechargeTime @ 0x006CC260`).
#[test]
fn ra2_super_readiness_reads_the_type_recharge_time() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nAIMinorSuperReadyPercent=0.5\n\
         [SuperWeaponTypes]\n0=SW\n[SW]\nRechargeTime=1\n",
    ))
    .unwrap();
    assert_eq!(rules.super_weapon("SW").unwrap().recharge_time_frames, 900);
    let mut interner = crate::sim::intern::StringInterner::new();
    let owner = interner.intern("House");
    let sw = interner.intern("SW");
    let mut instance = crate::sim::superweapon::SuperWeaponInstance::new(sw, owner, 0);
    instance.set_is_active_for_test(true);
    instance.set_charge_duration_for_test(900);
    instance.set_recharge_time_for_test(100);
    let mut supers = crate::sim::superweapon::SuperWeapons::default();
    supers
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw, instance);
    let ready = |rules: &RuleSet| {
        crate::sim::superweapon::super_nearly_ready(&interner, &supers, 800, rules, owner, "SW")
    };
    // 100 frames left: of the Super's 100 not ready, of the type's 900 ready.
    assert!(!ready(&rules));
    rules.set_ra2_for_test(true);
    assert!(ready(&rules));
}
