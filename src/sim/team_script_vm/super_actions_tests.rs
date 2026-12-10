//! `tools/superweapon_oracle.py`'s `team_super_actions` rows, script actions
//! 55 and 57 run natively, replayed through the production actions: the
//! row's Supers, power and charge times on the computer house, a team whose
//! centre stands at the row's coordinates, and Fire_SW's calls, the mission
//! target and the step in the oracle's terms.

use crate::sim::team_script_vm::passes::SimTeamSuperActions;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use serde_json::Value;

use super::super::{
    TeamMember, TeamScriptDefinition, TeamTarget, TeamTaskForceDefinition, TeamTypeDefinition,
};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::rule_policy::TeamLimitScope;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::combat::ScanMission;
use crate::sim::house_state::HouseState;
use crate::sim::power_system::PowerState;
use crate::sim::superweapon::SuperWeaponInstance;
use crate::sim::superweapon::{AI_FIRE_LOG, AiFireEvent};
use crate::sim::team_script_vm::actions::team_leader;
use crate::sim::team_script_vm::actions::team_quarry_mission;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF32Bits;

const OWNER: &str = "Computer";
const ENEMY: &str = "Human";

/// The rows' `Type=` values (`SuperWeaponTypeClass+0xB4`), in native order.
const KINDS: [SuperWeaponKind; 6] = [
    SuperWeaponKind::MultiMissile,
    SuperWeaponKind::IronCurtain,
    SuperWeaponKind::LightningStorm,
    SuperWeaponKind::ChronoSphere,
    SuperWeaponKind::ChronoWarp,
    SuperWeaponKind::ParaDrop,
];

/// The rows' default target cell (`TEAM_SW_TARGET_COORDS`), where the
/// replay's enemy power plant stands.
const TARGET_CELL: [i64; 2] = [20, 21];

fn rows() -> Vec<Value> {
    let oracle: Value =
        serde_json::from_str(crate::test_fixture::text("tools/superweapon_oracle.json")).unwrap();
    oracle["team_super_actions"].as_array().unwrap().clone()
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn events<'a>(row: &'a Value, kind: &str) -> Vec<&'a Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == kind)
        .collect()
}

/// The row's `[SuperWeaponTypes]` as `SW<index>` with its `Type=` and
/// recharge frames; member `index` of type `M<index>` with its
/// `LeadershipRating=`, armed to scan; the centre object's `PROBE`; and the
/// enemy's power plant `PLANT`.
/// With `extra` lines added to the `[SW<index>]` sections they name.
fn rules_for_with(row: &Value, extra: &[(usize, &str)]) -> RuleSet {
    let supers = row["supers"].as_array().unwrap();
    let armed = "Strength=100\nPrimary=M60\nSpeed=4\n\
                 Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n";
    let mut ini = format!(
        "[BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=750\nPower=100\n\
         [M60]\nDamage=15\nROF=20\nRange=4\nWarhead=SA\n[SA]\nVerses=100%\n\
         [PROBE]\n{armed}"
    );
    ini += "[InfantryTypes]\n0=PROBE\n";
    let members = row["members"].as_array().unwrap();
    for index in 0..members.len() {
        ini += &format!("{}=M{index}\n", index + 1);
    }
    for (index, member) in members.iter().enumerate() {
        let rating = int(&member["rating"]);
        let loadout = if member["unarmed"].as_bool() == Some(true) {
            "Strength=100\nSpeed=4\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n"
        } else {
            armed
        };
        ini += &format!("[M{index}]\n{loadout}LeadershipRating={rating}\n");
    }
    ini += "[SuperWeaponTypes]\n";
    for index in 0..supers.len() {
        ini += &format!("{index}=SW{index}\n");
    }
    for (index, sw) in supers.iter().enumerate() {
        ini += &format!("[SW{index}]\nType={:?}\n", KINDS[int(&sw["kind"]) as usize]);
        for (_, lines) in extra.iter().filter(|(at, _)| *at == index) {
            ini += lines;
        }
        // Authored action-56 scenes exercise the real two-click transaction;
        // the existing native-oracle rows retain their original type inputs.
        if row["paired_chrono"].as_bool() == Some(true) {
            match int(&sw["kind"]) {
                3 => ini += "PreClick=yes\n",
                4 => ini += "PostClick=yes\nPreDependent=ChronoSphere\n",
                _ => {}
            }
        }
    }
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&ini))
        .expect("fixture rules");
    for (index, sw) in supers.iter().enumerate() {
        let name = format!("SW{index}");
        rules
            .super_weapons
            .values_mut()
            .find(|ty| ty.id.eq_ignore_ascii_case(&name))
            .expect("fixture super weapon")
            .recharge_time_frames = int(&sw["recharge"]);
    }
    rules.general.ai_minor_super_ready_percent =
        NativeF32Bits::from_bits(u32::try_from(row["percent"].as_u64().unwrap()).unwrap());
    rules
}

struct Replay {
    sim: Simulation,
    rules: RuleSet,
    team: u64,
    members: Vec<u64>,
    plant: Option<u64>,
}

/// The computer house (its enemy `Human`) holding the row's Supers and
/// power, a team of the row's members from (10, 11) east whose centre is an
/// object
/// at the row's centre coordinates, and the enemy's one-cell power plant at
/// [`TARGET_CELL`] when `plant`.
fn replay(row: &Value, plant: bool) -> Replay {
    replay_with(row, plant, &[])
}

/// [`replay`] over [`rules_for_with`].
fn replay_with(row: &Value, plant: bool, extra: &[(usize, &str)]) -> Replay {
    let rules = rules_for_with(row, extra);
    let mut sim = Simulation::with_seed(0x5C57);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner_mut_for_test().intern(OWNER);
    let enemy = sim.interner_mut_for_test().intern(ENEMY);
    let mut computer = HouseState::new(owner, 0, None, false, 0, 10);
    computer.set_enemy_house_for_test(Some(enemy));
    sim.houses_mut_for_test().register(computer);
    sim.houses_mut_for_test()
        .register(HouseState::new(enemy, 1, None, true, 0, 10));
    sim.session_mut_for_test()
        .set_binary_frame_for_test(u32::try_from(int(&row["frame"])).unwrap());
    let mut power = PowerState::default();
    power.set_total_output_for_test(int(&row["output"]));
    power.set_total_drain_for_test(int(&row["drain"]));
    sim.power_states_mut_for_test().insert(owner, power);
    for (index, sw) in row["supers"].as_array().unwrap().iter().enumerate() {
        let id = sim.interner_mut_for_test().intern(&format!("SW{index}"));
        let mut instance = SuperWeaponInstance::new(id, owner, 0);
        instance.set_is_ready_for_test(flag(&sw["charged"]));
        instance.set_is_active_for_test(flag(&sw["granted"]));
        instance.set_charge_start_tick_for_test(int(&sw["start"]));
        instance.set_charge_duration_for_test(int(&sw["left"]));
        sim.super_weapons_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(id, instance);
    }

    let mut members = Vec::new();
    for (index, member) in row["members"].as_array().unwrap().iter().enumerate() {
        let rx = 10 + u16::try_from(index).unwrap();
        let id = sim
            .spawn_object_at_height(&format!("M{index}"), OWNER, rx, 11, 0, 0, &rules)
            .expect("member spawns");
        let entity = sim.entities_mut_for_test().get_mut(id).unwrap();
        entity
            .lifecycle
            .set_object_alive_for_test(flag(&member["live"]));
        // What_Am_I (vt+0x2C) is all the leader test asks of an aircraft.
        if flag(&member["aircraft"]) {
            entity.set_category_for_test(crate::map::entities::EntityCategory::Aircraft);
        }
        members.push(id);
    }
    let centre = row["centre"].as_array().unwrap();
    let probe = sim
        .spawn_object_at_height("PROBE", OWNER, 5, 5, 0, 0, &rules)
        .expect("centre object spawns");
    // No object stands at negative coordinates; those rows stay out of the
    // full replay.
    let (x, y) = (int(&centre[0]), int(&centre[1]));
    if x >= 0 && y >= 0 {
        let position = &mut sim.entities_mut_for_test().get_mut(probe).unwrap().position;
        position.set_rx_for_test(u16::try_from(x / 256).unwrap());
        position.set_ry_for_test(u16::try_from(y / 256).unwrap());
        position.set_sub_x_for_test(SimFixed::from_num(x % 256));
        position.set_sub_y_for_test(SimFixed::from_num(y % 256));
    }
    let plant = plant.then(|| {
        sim.spawn_object_at_height("PLANT", ENEMY, 20, 21, 0, 0, &rules)
            .expect("plant spawns")
    });

    let script = sim.interner_mut_for_test().intern("SCRIPT");
    let task_force = sim.interner_mut_for_test().intern("TASKFORCE");
    let team_type = sim.interner_mut_for_test().intern("TEAMTYPE");
    let vm = sim.team_script_vm_mut().vm_mut();
    vm.register_script(TeamScriptDefinition {
        id: script,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: Vec::new(),
    });
    vm.register_task_force(TeamTaskForceDefinition {
        id: task_force,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: Vec::new(),
    });
    vm.register_team_type(TeamTypeDefinition {
        id: team_type,
        script_id: script,
        task_force_id: task_force,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: MovementZone::Normal,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    vm.definitions
        .team_type_ini_mut_for_test(team_type)
        .unwrap()
        .only_target_house_enemy = flag(&row["only_enemy"]);
    let team = vm
        .construct_team(team_type, owner, TeamLimitScope::PerHouse, 0, false, None)
        .unwrap();
    let state = vm.teams.get_mut(&team).unwrap();
    state.members = members
        .iter()
        .zip(row["members"].as_array().unwrap())
        .map(|(&id, member)| TeamMember {
            id,
            initiated: flag(&member["joined"]),
        })
        .collect();
    state.zone = Some(TeamTarget::Object(probe));
    state.advance_pending = false;
    Replay {
        sim,
        rules,
        team,
        members,
        plant,
    }
}

/// The rows the full replay runs: one live joined member (the leader rows
/// replay below); the type's `RechargeTime=` (a per-Super override is the
/// module residual); a centre an object can stand at; and a target only
/// where the replay's power plant answers the scan as the stub did (quarry
/// 9, at the row's default cell). The skipped dimensions have their own
/// checks: the leader and the threat call's arguments below, the cell
/// rounding through the centre rows.
fn replayable(row: &Value) -> bool {
    let members = row["members"].as_array().unwrap();
    let default_member = members.len() <= 1
        && members.iter().all(|member| {
            flag(&member["live"]) && flag(&member["joined"]) && !flag(&member["aircraft"])
        })
        && members.iter().all(|member| int(&member["rating"]) == 0);
    let type_recharge = row["supers"]
        .as_array()
        .unwrap()
        .iter()
        .all(|sw| int(&sw["custom"]) == -1);
    let centre = row["centre"].as_array().unwrap();
    let standing = int(&centre[0]) >= 0 && int(&centre[1]) >= 0;
    let target = &row["target"];
    let plant_answers = target.is_null()
        || (int(&row["argument"]) == 9
            && target[0].as_i64().unwrap() / 256 == TARGET_CELL[0]
            && target[1].as_i64().unwrap() / 256 == TARGET_CELL[1]);
    default_member && type_recharge && standing && plant_answers
}

/// What each threat call asks natively, `Quarry_To_Threat`'s mask of the
/// script argument and the TeamType's `OnlyTargetHouseEnemy=`, is what
/// [`Simulation::team_quarry_mission`] asks for the replayed team. Native
/// scans around the leader's own Location; the leader rows below check the
/// leader.
#[test]
fn the_chronoshift_scan_arguments_match_native() {
    let mut calls = 0;
    for row in rows() {
        let events = events(&row, "threat");
        if events.is_empty() {
            continue;
        }
        let Replay { sim, team, .. } = replay(&row, false);
        let mission = team_quarry_mission(sim.team_script_vm().vm(), team, int(&row["argument"]));
        for event in events {
            calls += 1;
            let native = ScanMission::Quarry {
                mask: u32::try_from(event[2].as_i64().unwrap()).unwrap(),
                only_target_house_enemy: event[4].as_u64().unwrap() == 1,
            };
            assert_eq!(mission, native, "{row}");
            assert_eq!(event[3], row["location"], "the leader's Location");
        }
    }
    assert_eq!(calls, 41);
}

/// The leader each threat call was made by: the highest `LeadershipRating=`
/// among live members that joined or are aircraft, the first on a tie, else
/// the head ([`Simulation::team_leader`]).
#[test]
fn the_team_leader_matches_native() {
    let mut checked = 0;
    for row in rows() {
        let Some(event) = events(&row, "threat").first().copied() else {
            continue;
        };
        checked += 1;
        let Replay {
            sim,
            rules,
            team,
            members,
            ..
        } = replay(&row, false);
        let leader = team_leader(
            sim.object_placement_scope_depth(),
            sim.entities(),
            sim.interner(),
            sim.team_script_vm().vm(),
            team,
            &rules,
        )
        .expect("a leader");
        let index = members.iter().position(|&id| id == leader).unwrap();
        assert_eq!(index as u64, event[1].as_u64().unwrap(), "{row}");
    }
    assert_eq!(checked, 41);
}

#[path = "chronoshift_building_tests.rs"]
mod chronoshift_building_tests;

/// Ares's action 55 (hook 6EFC70, 10039EF0) takes the first type whose
/// `SW.AITargeting` is IronCurtain and whose `SW.Group` is the argument, and
/// fires it by its own index; the native firing row's group-0 Iron Curtain
/// does not match argument 9, so the step completes without a launch.
#[test]
fn ares_iron_curtain_action_matches_ai_mode_and_group() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let row = rows()
        .into_iter()
        .find(|row| int(&row["action"]) == 55 && replayable(row) && !events(row, "fire").is_empty())
        .unwrap();
    for (extra, fires) in [(&[][..], false), (&[(1, "SW.Group=9\n")][..], true)] {
        let Replay {
            mut sim,
            rules,
            team,
            ..
        } = replay_with(&row, false, extra);
        AI_FIRE_LOG.set(Some(Vec::new()));
        sim.team_action_iron_curtain(
            team,
            9,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let fired: Vec<_> = AI_FIRE_LOG
            .take()
            .unwrap()
            .into_iter()
            .filter_map(|event| match event {
                AiFireEvent::Fire(id, cell) => Some((sim.interner().resolve(id).to_owned(), cell)),
                _ => None,
            })
            .collect();
        let expected: Vec<(String, (u16, u16))> = if fires {
            vec![("SW1".to_owned(), (12, 13))]
        } else {
            Vec::new()
        };
        assert_eq!(fired, expected, "group read {extra:?}");
        assert!(sim.team_script_vm().vm().teams[&team].advance_pending);
    }
}

/// `tools/ra2_ai_oracle/super_action.json`, game.exe's action 55
/// (`0x006BE010`) run natively: a charged Super fires whatever the power
/// (`0x006BE0E6..0x006BE0EB`), one nearly charged by its type's
/// `RechargeTime=` waits. Native execution read no house field but the
/// Supers vector (`house_reads`: +0x1A0, +0x1AC), so the replay's house runs
/// with no power and must give the same answers. Fire_SW's first
/// argument is the `Type=` (1), which names the Super at that index: a
/// MultiMissile no house holds stands before the row's Super.
#[test]
fn ra2_iron_curtain_action_matches_native() {
    let oracle: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/ra2_ai_oracle/super_action.json",
    ))
    .unwrap();
    for mut row in oracle.as_array().unwrap().clone() {
        assert_eq!(
            row["house_reads"],
            serde_json::json!([0x1A0, 0x1AC]),
            "{}",
            row["name"]
        );
        row["members"] = serde_json::json!([
            { "rating": 0, "live": true, "joined": true, "aircraft": false }
        ]);
        row["only_enemy"] = Value::Bool(false);
        row["output"] = 0.into();
        row["drain"] = 100.into();
        let own = row["supers"][0].take();
        row["supers"] = serde_json::json!([
            { "kind": 0, "recharge": 0, "charged": false, "granted": false, "start": -1, "left": 0 },
            own
        ]);
        let Replay {
            mut sim,
            mut rules,
            team,
            ..
        } = replay(&row, false);
        rules.set_ra2_for_test(true);
        AI_FIRE_LOG.set(Some(Vec::new()));
        sim.team_action_iron_curtain(
            team,
            0,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let fired: Vec<_> = AI_FIRE_LOG
            .take()
            .unwrap()
            .into_iter()
            .filter_map(|event| match event {
                AiFireEvent::Fire(id, cell) => Some((sim.interner().resolve(id).to_owned(), cell)),
                _ => None,
            })
            .collect();
        let expected: Vec<_> = row["fired"]
            .as_array()
            .unwrap()
            .iter()
            .map(|fire| {
                let cell = |at: usize| u16::try_from(fire[1][at].as_u64().unwrap()).unwrap();
                (format!("SW{}", int(&fire[0])), (cell(0), cell(1)))
            })
            .collect();
        let name = &row["name"];
        assert_eq!(fired, expected, "{name}");
        assert_eq!(
            sim.team_script_vm().vm().teams[&team].advance_pending,
            flag(&row["complete"]),
            "{name}"
        );
    }
}
