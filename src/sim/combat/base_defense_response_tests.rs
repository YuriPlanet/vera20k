//! Focused native-contract tests for the House base-defence responder.

use super::*;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{test_intern, test_interner};
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::team_script_vm::{
    TeamMemberTypeIdentity, TeamScriptAction, TeamScriptDefinition, TeamScriptMember,
    TeamTaskForceDefinition, TeamTaskForceEntry, TeamTypeDefinition,
};
use crate::sim::timer::CdTimer;

fn clear_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(
        width,
        height,
        crate::map::resolved_terrain::test_clear_cell,
    )
}

#[test]
fn gsi_04_05_response_delay_is_the_native_ftol() {
    assert_eq!(response_delay_frames(0.25), 225);
    assert_eq!(response_delay_frames(-0.25), -225);
}

/// A game-mode-nonzero world at `frame` whose Victim and Enemy houses are
/// computer players, with the victim building (1) and the attacking unit (2).
/// Fixture names go through the thread-local test interner; [`respond`]
/// hands the world a copy of it.
fn response_world(frame: u32, attacker_at: (u16, u16)) -> Simulation {
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(frame);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, side) in [("Victim", 0), ("Enemy", 1)] {
        let id = test_intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, false, 0, 10));
    }
    let victim = GameEntity::test_default_of_category(
        1,
        "VICTIM",
        "Victim",
        4,
        attacker_at.1,
        EntityCategory::Structure,
    );
    sim.substrate.entities.insert(victim);
    let mut attacker =
        GameEntity::test_default(2, "ATTACKER", "Enemy", attacker_at.0, attacker_at.1);
    attacker.lifecycle.set_in_limbo_for_test(false);
    attacker.lifecycle.set_cell_marked_for_test(true);
    sim.substrate.entities.insert(attacker);
    sim
}

/// An 8x8 clear map with its zone grid, which a positive scan needs.
fn with_clear_map(sim: &mut Simulation) {
    let terrain = clear_terrain(8, 8);
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    *sim.map.zone_grid = Some(ZoneGrid::build_with_terrain(&path_grid, &terrain, &[], 8, 8).into());
    *sim.map.resolved_terrain = Some(terrain);
    sim.session.set_map_width_for_test(8);
    sim.session.set_map_height_for_test(8);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 8,
        off_fc: 0,
        off_100: 0,
        off_104: 8,
        off_108: 8,
    }));
    sim.set_playfield_size_height_for_test(Some(8));
}

fn response_defender(id: u64, type_name: &str, x: u16) -> GameEntity {
    let mut entity = GameEntity::test_default(id, type_name, "Victim", x, 0);
    entity.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ),
    );
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(Default::default()))
    );
    entity
}

/// The victim building (1) calls for help against the attacker (2).
fn respond(sim: &mut Simulation, rules: &RuleSet) {
    *sim.interner = test_interner();
    respond_to_base_attack(
        sim,
        rules,
        1,
        2,
        &mut crate::sim::world::FrameEffects::default(),
    );
}

#[test]
fn armed_victim_can_skip_base_defense_without_writing_the_attacker_cooldown() {
    let rules = RuleSet::from_ini(&IniFile::from_str(concat!(
        "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=-1\n",
        "[VehicleTypes]\n0=ATTACKER\n[ATTACKER]\nStrength=100\nThreatPosed=50\n",
        "[BuildingTypes]\n0=VICTIM\n[VICTIM]\nStrength=100\nPrimary=GUN\n",
        "[GUN]\nDamage=10\nRange=5\nWarhead=HE\n[HE]\n"
    )))
    .unwrap();
    let campaign_calls_for_help =
        RulePolicy::stock_campaign().with_uses_campaign_base_defense(false);
    for (mode, policy, responds) in [
        (
            ScenarioGameMode::Campaign,
            RulePolicy::stock_campaign(),
            false,
        ),
        (
            ScenarioGameMode::Skirmish,
            RulePolicy::stock_multiplayer(),
            true,
        ),
        (ScenarioGameMode::Campaign, campaign_calls_for_help, true),
    ] {
        let mut sim = response_world(41, (5, 0));
        sim.session.install_admission(mode, None, policy);
        let before = sim
            .substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .base_defense_response
            .cooldown();
        respond(&mut sim, &rules);
        let after = sim
            .substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .base_defense_response
            .cooldown();
        assert_eq!(
            after,
            if responds {
                CdTimer::started(41, 225)
            } else {
                before
            },
            "{mode:?}"
        );
    }
}

#[test]
fn retail_player_control_on_a_building_hit_suppresses_only_campaign_ai_response() {
    use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};

    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules().unwrap();
    let map =
        crate::map::map_file::MapFile::from_bytes(assets.get_ref("ALL01UMD.MAP").unwrap()).unwrap();
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let control = roster
        .houses
        .iter()
        .find(|house| house.name == "Alliance")
        .unwrap()
        .player_control
        .unwrap();
    assert!(control);
    // Reuse the retail House flag in a controlled arena. ALL01's Alliance
    // does not supply this building/defender scene; this is no mission playthrough.
    for (mode, player_control, responds) in [
        (ScenarioGameMode::Campaign, false, true),
        (ScenarioGameMode::Campaign, control, false),
        (ScenarioGameMode::Skirmish, control, true),
    ] {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x708080);
        sim.session.set_game_mode(mode);
        let owner = sim.interner.intern("Russians");
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .assign_player_control(player_control);
        let victim = sim
            .spawn_object("GAPOWR", "Russians", 10, 10, 0, &rules)
            .unwrap();
        let attacker = sim
            .spawn_object("E1", "Americans", 15, 10, 0, &rules)
            .unwrap();
        let defender = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .unwrap();
        let health = sim.substrate.entities.get(victim).unwrap().health.current();
        let source = sim.interner.get("Americans").unwrap();
        let warhead = sim.interner.intern("HE");
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            EntityDamageEvent::direct_receiver(
                victim,
                20,
                0,
                attacker,
                Some(source),
                warhead,
                ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            ),
            &mut FrameEffects::default(),
        );
        assert!(sim.substrate.entities.get(victim).unwrap().health.current() < health);
        let defender = sim.substrate.entities.get(defender).unwrap();
        assert_eq!(
            defender.archive_target(),
            responds.then_some(TargetKind::Entity(victim)),
            "{mode:?}, PlayerControl={player_control}"
        );
        assert_eq!(
            defender.attack_target.target(),
            responds.then_some(TargetKind::Entity(attacker))
        );
    }
}

#[test]
fn native_response_uses_the_paid_foot_head_instead_of_navcom() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/foot_navigation_coordinate.json",
    ))
    .unwrap();
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["family"] == "drive" && row["input"]["name"] == "retained_without_selector"
        })
        .unwrap();
    let mut candidate = GameEntity::test_default(3, "DEFENDER", "Victim", 5, 5);
    candidate.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ),
    );
    let head = &row["input"]["stored_head"];
    assert!(
        candidate
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default().with_head_to_for_test(
                    Some(crate::sim::components::DriveCoord {
                        x: head[0].as_i64().unwrap() as i32,
                        y: head[1].as_i64().unwrap() as i32,
                        z: head[2].as_i64().unwrap() as i32,
                    })
                )
            ))
    );
    candidate
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::Cell {
            rx: 7,
            ry: 7,
        }));
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate.entities.insert(candidate.clone());
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=DEFENDER\n[DEFENDER]\nStrength=100\n",
    ))
    .unwrap();
    let native = &row["coordinate"];
    assert_eq!(
        destination_cell(
            &candidate,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            None,
            &rules,
            &test_interner()
        )
        .unwrap(),
        (
            native[0].as_i64().unwrap() as i32 / 256,
            native[1].as_i64().unwrap() as i32 / 256
        ),
        "RespondToBaseAttack 708533 calls Foot4DBDF0, not the NavCom target",
    );
}

#[test]
fn gsi_04_05_zero_budget_still_suspends_low_priority_teams_before_scan_exit() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nSuspendPriority=1\nSuspendDelay=2\n\
         [AI]\nComputerBaseDefenseResponse=0\n\
         [VehicleTypes]\n0=ATTACKER\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=100\n\
         [VICTIM]\nStrength=100\nArmor=wood\n",
    ))
    .expect("zero-budget response fixture");
    let mut sim = response_world(9, (6, 4));
    let victim_owner = test_intern("Victim");
    let member_type = test_intern("DEFENDER");
    let script_id = test_intern("LOW_SCRIPT");
    let task_force_id = test_intern("LOW_TASK_FORCE");
    let team_type_id = test_intern("LOW_TEAM");
    let teams = &mut sim.team_script_vm;
    let member_identity = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: member_type,
    };
    teams.register_script(TeamScriptDefinition {
        id: script_id,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: vec![TeamScriptAction {
            action_id: 2,
            argument: 0,
        }],
    });
    teams.register_task_force(TeamTaskForceDefinition {
        id: task_force_id,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type: member_identity,
            count: 1,
        }],
    });
    teams.register_team_type(TeamTypeDefinition {
        id: team_type_id,
        script_id,
        task_force_id,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: crate::rules::locomotor_type::MovementZone::Fly,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let team_id = teams.create_team_from_type(
        victim_owner,
        team_type_id,
        &[TeamScriptMember {
            entity_id: 99,
            member_type: member_identity,
        }],
        0,
    );
    *sim.scenario_rng = SimRng::new(0x0405);
    let rng_before = sim.scenario_rng.logical_state();

    respond(&mut sim, &rules);

    assert!(sim.team_script_vm.team(team_id).unwrap().member_count() == 0);
    assert_eq!(
        sim.team_script_vm
            .team(team_id)
            .unwrap()
            .response_suspension_state(),
        (true, true, true, 9, 1800)
    );
    assert_eq!(sim.scenario_rng.logical_state(), rng_before);
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .base_defense_response
            .cooldown,
        CdTimer::from_raw(-1, 0)
    );
}

#[test]
fn gsi_04_05_positive_transaction_queues_in_order_and_arms_only_on_overshoot() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=DEFENDER\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=50\nThreatPosed=50\n\
         [DEFENDER]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
         [VICTIM]\nStrength=100\nArmor=wood\n\
         [DEFENDERGUN]\nDamage=10\nRange=5\nWarhead=DEFENDERWH\n\
         [DEFENDERWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("positive response fixture");
    let mut sim = response_world(41, (5, 0));
    with_clear_map(&mut sim);
    sim.substrate
        .entities
        .insert(response_defender(3, "DEFENDER", 2));
    sim.substrate
        .entities
        .insert(response_defender(4, "DEFENDER", 3));
    let seed = 0x504F_5349;
    *sim.scenario_rng = SimRng::new(seed);
    let mut expected_rng = SimRng::new(seed);
    let expected_missions = [
        response_mission(expected_rng.next_range_u32_inclusive(0, 99), false),
        response_mission(expected_rng.next_range_u32_inclusive(0, 99), false),
    ];

    respond(&mut sim, &rules);

    for (id, expected_mission) in [3_u64, 4].into_iter().zip(expected_missions) {
        let responder = sim.substrate.entities.get(id).unwrap();
        let expected_mission = match expected_mission {
            ResponseMission::Rescue => MissionType::Rescue,
            ResponseMission::AreaGuard => MissionType::AreaGuard,
        };
        assert_eq!(
            responder.mission.queued(),
            MissionId::from_known(expected_mission)
        );
        assert_eq!(responder.archive_target(), Some(TargetKind::Entity(1)));
        assert_eq!(
            responder.attack_target.target(),
            Some(TargetKind::Entity(2))
        );
    }
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
    let attacker = sim.substrate.entities.get(2).unwrap();
    assert_eq!(
        attacker.seldom.base_defense_response.cooldown,
        CdTimer::started(41, 225)
    );
}

/// A defender already firing at the attacker debits its ThreatPosed from the
/// budget (`0x007085CC`). Debited to exactly zero, nothing arms; below zero,
/// or negative from the start, the shared exit (`0x0070875C`) starts the
/// attacker's cooldown with no assignment or draw.
#[test]
fn gsi_04_05_a_negative_budget_starts_the_cooldown_without_an_assignment() {
    for (response, defender_threat, expected_cooldown) in [
        (1, 50, CdTimer::from_raw(-1, 0)),
        (1, 51, CdTimer::started(41, 225)),
        (-1, 50, CdTimer::started(41, 225)),
    ] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse={response}\n\
             [VehicleTypes]\n0=ATTACKER\n1=DEFENDER\n\
             [BuildingTypes]\n0=VICTIM\n\
             [ATTACKER]\nStrength=100\nArmor=heavy\nCost=50\nThreatPosed=50\n\
             [DEFENDER]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed={defender_threat}\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
             [VICTIM]\nStrength=100\nArmor=wood\n\
             [DEFENDERGUN]\nDamage=10\nRange=5\nWarhead=DEFENDERWH\n\
             [DEFENDERWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        )))
        .expect("engaged defender fixture");
        let mut sim = response_world(41, (5, 0));
        with_clear_map(&mut sim);
        let mut defender = response_defender(3, "DEFENDER", 2);
        defender
            .attack_target
            .set_for_test(Some(TargetKind::Entity(2)));
        sim.substrate.entities.insert(defender);
        *sim.scenario_rng = SimRng::new(0x0405);
        let rng_before = sim.scenario_rng.logical_state();

        respond(&mut sim, &rules);

        assert_eq!(sim.scenario_rng.logical_state(), rng_before);
        let entities = &sim.substrate.entities;
        assert_eq!(entities.get(3).unwrap().archive_target(), None);
        assert_eq!(
            entities
                .get(2)
                .unwrap()
                .seldom
                .base_defense_response
                .cooldown,
            expected_cooldown,
            "response {response}, defender ThreatPosed {defender_threat}"
        );
    }
}

/// The scan takes only the victim's house's objects (admission refuses
/// another house's): a nearer, lower-id defender of the attacker's house is
/// not recruited, one handed to the victim's house is, and one handed away
/// is not; each responder takes one draw.
#[test]
fn gsi_04_05_the_scan_takes_the_victim_house_s_objects_through_ownership_changes() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=DEFENDER\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=50\nThreatPosed=50\n\
         [DEFENDER]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
         [VICTIM]\nStrength=100\nArmor=wood\n\
         [DEFENDERGUN]\nDamage=10\nRange=5\nWarhead=DEFENDERWH\n\
         [DEFENDERWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("positive response fixture");
    let mut sim = response_world(41, (5, 0));
    with_clear_map(&mut sim);
    let (victim_house, enemy) = (test_intern("Victim"), test_intern("Enemy"));
    // The attacker stands at x 5; 3 and 4 start as its house's.
    for (id, x, owner) in [
        (3, 3, enemy),
        (4, 2, enemy),
        (5, 6, victim_house),
        (6, 1, victim_house),
    ] {
        let mut defender = response_defender(id, "DEFENDER", x);
        defender.set_owner_for_test(owner);
        sim.substrate.entities.insert(defender);
    }
    sim.substrate.entities.change_owner(4, victim_house);
    sim.substrate.entities.change_owner(5, enemy);
    let seed = 0x504F_5349;
    *sim.scenario_rng = SimRng::new(seed);
    let mut expected_rng = SimRng::new(seed);
    for _ in 0..2 {
        expected_rng.next_range_u32_inclusive(0, 99);
    }

    respond(&mut sim, &rules);

    let target_of = |id: u64| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .attack_target
            .target()
    };
    for (id, responds) in [(3, false), (4, true), (5, false), (6, true)] {
        assert_eq!(
            target_of(id),
            responds.then_some(TargetKind::Entity(2)),
            "defender {id}"
        );
    }
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
}

/// The weapon-0 peek is GetFireError itself (vt+0x3BC at `0x007084B8`), and
/// only ILLEGAL refuses. A `LandTargeting=1` defender's shot at an attacker
/// on land is ILLEGAL (T40), so it is never recruited; an ordinary defender
/// beside it is.
#[test]
fn gsi_04_05_a_defender_whose_weapon_zero_is_illegal_is_not_recruited() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=DEFENDER\n2=SEAGUARD\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=50\nThreatPosed=50\n\
         [DEFENDER]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
         [SEAGUARD]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
         LandTargeting=1\n\
         [VICTIM]\nStrength=100\nArmor=wood\n\
         [DEFENDERGUN]\nDamage=10\nRange=5\nWarhead=DEFENDERWH\n\
         [DEFENDERWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("illegal responder fixture");
    let mut sim = response_world(41, (5, 0));
    with_clear_map(&mut sim);
    sim.substrate
        .entities
        .insert(response_defender(3, "SEAGUARD", 2));
    sim.substrate
        .entities
        .insert(response_defender(4, "DEFENDER", 3));
    let seed = 0x504F_5349;
    *sim.scenario_rng = SimRng::new(seed);
    let mut expected_rng = SimRng::new(seed);
    expected_rng.next_range_u32_inclusive(0, 99);

    respond(&mut sim, &rules);

    let target_of = |id: u64| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .attack_target
            .target()
    };
    assert_eq!(target_of(3), None);
    assert_eq!(target_of(4), Some(TargetKind::Entity(2)));
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
}

#[test]
fn gsi_04_05_draw_boundary_and_strict_budget_overshoot_are_literal() {
    assert_eq!(response_mission(65, false), ResponseMission::Rescue);
    assert_eq!(response_mission(66, false), ResponseMission::AreaGuard);
    assert_eq!(response_mission(0, true), ResponseMission::AreaGuard);

    assert_eq!(add_assigned_threat(0, 100, 100), (100, false));
    assert_eq!(add_assigned_threat(100, 1, 100), (101, true));
    assert_eq!(add_assigned_threat(i32::MAX, 1, -1), (i32::MIN, false));
}

/// `TechnoClass::Is_Armed @ 0x00701120` consults exactly ONE weapon slot:
/// `GetCurrentWeapon (vt+0x3F4, 0x0070E1A0)` asks `GetWeapon(0)` for a plain
/// type and `GetWeapon(CurrentWeaponNumber)` for a `TurretCount>0` one. A
/// `Secondary=` alone never arms an object, an 18-slot weapon array that is
/// entirely unauthored never arms one either, and `BuildingClass::Is_Armed
/// @ 0x00458DB0` arms an occupied building unconditionally.
#[test]
fn gsi_04_05_is_armed_reads_one_slot_not_the_whole_weapon_array() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=ARMED\n1=UNARMED\n\
         [VehicleTypes]\n0=GUNNER\n1=TURRETNOGUN\n\
         [WeaponTypes]\n0=Gun\n\
         [ARMED]\nStrength=100\nArmor=none\nCost=100\nPrimary=Gun\n\
         [UNARMED]\nStrength=100\nArmor=none\nCost=100\n\
         [GUNNER]\nStrength=100\nArmor=none\nCost=100\nTurretCount=4\nWeaponCount=2\n\
         Weapon1=Gun\nWeapon2=Gun\n\
         [TURRETNOGUN]\nStrength=100\nArmor=none\nCost=100\nTurretCount=4\nWeaponCount=0\n\
         Primary=Gun\n\
         [Gun]\nDamage=10\nROF=10\nRange=5\nWarhead=WH\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("is_armed fixture");

    let armed = GameEntity::test_default(1, "ARMED", "Armed", 1, 1);
    let unarmed = GameEntity::test_default(2, "UNARMED", "Unarmed", 2, 1);
    let gunner = GameEntity::test_default(3, "GUNNER", "Gunner", 3, 1);
    // `TurretCount>0` takes the `WeaponN=` branch of `TechnoTypeClass::ReadINI
    // @ 0x007128B2` and never reads `Primary=`, and `WeaponCount=0` leaves
    // every slot NULL — so `GetWeapon(0)` has no `WeaponType`.
    let turret_no_gun = GameEntity::test_default(4, "TURRETNOGUN", "Empty turret", 4, 1);

    let mut entities = EntityStore::new();
    let interner = test_interner();
    assert!(is_armed(
        &armed,
        rules.object("ARMED").expect("ARMED"),
        &entities,
        &rules,
        &interner
    ));
    assert!(!is_armed(
        &unarmed,
        rules.object("UNARMED").expect("UNARMED"),
        &entities,
        &rules,
        &interner,
    ));
    assert!(is_armed(
        &gunner,
        rules.object("GUNNER").expect("GUNNER"),
        &entities,
        &rules,
        &interner
    ));
    assert!(!is_armed(
        &turret_no_gun,
        rules.object("TURRETNOGUN").expect("TURRETNOGUN"),
        &entities,
        &rules,
        &interner,
    ));

    // `FootClass::Evaluate_Target_Threat @ 0x004D97A0` scores 0 only when the
    // candidate's existing target is an ARMED Techno; an unarmed one falls
    // through to the real distance/threat score.
    entities.insert(armed.clone());
    entities.insert(unarmed.clone());
    let mut candidate = GameEntity::test_default(9, "ARMED", "Responder", 9, 9);

    candidate
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(1)));
    assert_eq!(
        current_target_disposition(&candidate, 99, &entities, &rules, &interner),
        ExistingTargetDisposition::OtherArmedTarget
    );

    candidate
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(2)));
    assert_eq!(
        current_target_disposition(&candidate, 99, &entities, &rules, &interner),
        ExistingTargetDisposition::NoneOrUnarmed
    );

    candidate
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(99)));
    assert_eq!(
        current_target_disposition(&candidate, 99, &entities, &rules, &interner),
        ExistingTargetDisposition::RequestedAttacker
    );
}

/// Supplied zone groups/labels are the original consumer-seam inputs. The
/// complete Rust response transaction must recruit exactly when original
/// response708080 admits this source layer, and consume one dispatch draw.
#[test]
fn native_bridge_response_recruits_from_all_28_original_zone_seams() {
    run_native_bridge_response_seams(false);
}

/// Original7085A4/7085A9 precede the Unit-only victim+2DC gate at7085AD.
/// The supplied slave state is a control-flow witness; the existing native
/// corpus establishes the earlier coordinate/layer/reach queries and Dummy.
/// This does not establish a stock SLAV ToProtect trigger.
#[test]
fn native_bridge_response_queries_precede_the_unit_slave_victim_gate() {
    run_native_bridge_response_seams(true);
}

fn run_native_bridge_response_seams(victim_is_slave: bool) {
    use crate::sim::movement::bridge_layer_oracle_tests as native;
    let corpus = native::corpus();
    let rows = corpus["response_seams"].as_array().unwrap();
    assert_eq!(rows.len(), 28);
    for row in rows {
        let input = &row["input"];
        let infantry = input["family"] == "walk";
        let zone = match row["movement_zone"].as_i64().unwrap() {
            0 => "Normal",
            3 => "AmphibiousDestroyer",
            4 => "AmphibiousCrusher",
            10 => "Water",
            other => panic!("movement zone {other}"),
        };
        let types = if infantry {
            "[InfantryTypes]\n0=DEFENDER\n[VehicleTypes]\n0=ATTACKER\n1=VICTIM\n"
        } else {
            "[VehicleTypes]\n0=ATTACKER\n1=VICTIM\n2=DEFENDER\n"
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=3\n{types}\
             [ATTACKER]\nStrength=100\nCost=50\nThreatPosed=50\n\
             [VICTIM]\nStrength=100\n\
             [DEFENDER]\nStrength=100\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone={zone}\nPrimary=GUN\n\
             [GUN]\nDamage=10\nRange=5\nWarhead=WH\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )))
        .unwrap();
        let mut sim = response_world(41, (5, 5));
        let terrain = native::terrain(input);
        *sim.map.zone_grid = Some(native::zones(&terrain, row).into());
        *sim.map.resolved_terrain = Some(terrain);
        sim.set_playfield_bounds_for_test(Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(8, 0, 0, 8, 8),
        ));
        sim.set_playfield_size_height_for_test(Some(8));
        sim.substrate
            .entities
            .insert(native::candidate(&row["victim"], 1, "VICTIM"));
        if victim_is_slave {
            *sim.substrate.entities.get_mut(1).unwrap().seldom.slave =
                crate::sim::slave_manager::SlaveLink::for_test(Some(99), Vec::new());
        }
        sim.substrate
            .entities
            .insert(native::candidate(input, 3, "DEFENDER"));
        let seed = 0x708080;
        *sim.scenario_rng = SimRng::new(seed);
        let mut expected_rng = SimRng::new(seed);
        let reachable = row["output"]["reachable"].as_bool().unwrap();
        let recruits = reachable && (infantry || !victim_is_slave);
        if recruits {
            expected_rng.next_range_u32_inclusive(0, 99);
        }
        respond(&mut sim, &rules);
        let selected = sim
            .substrate
            .entities
            .get(3)
            .unwrap()
            .attack_target
            .target();
        assert_eq!(
            selected,
            recruits.then_some(TargetKind::Entity(2)),
            "{}:{}",
            input["family"],
            input["name"]
        );
        assert_eq!(
            sim.scenario_rng.logical_state(),
            expected_rng.logical_state(),
            "{}:{} dispatch draws",
            input["family"],
            input["name"]
        );
        native::assert_dummy(
            sim.map.resolved_terrain.as_ref().unwrap(),
            &row["output"]["final_dummy"],
            input["name"].as_str().unwrap(),
        );
    }
}

/// Production retail ToProtect ReceiveDamage reaches the response scan with
/// live spawned Unit/Drive state. Terrain and zone scalars are supplied; this
/// regression does not claim native map-loader or full damage parity.
#[test]
fn retail_bridge_base_response_runs_through_the_protected_damage_receiver() {
    use crate::sim::movement::bridge_layer_oracle_tests as native;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    assert!(
        rules.object("HARV").unwrap().to_protect,
        "retail protected War Miner"
    );
    assert_eq!(
        rules.object("MTNK").unwrap().movement_zone,
        crate::rules::locomotor_type::MovementZone::Normal
    );
    let corpus = native::corpus();
    for name in [
        "response_paid_head_split",
        "response_paid_head_split_equal_labels",
    ] {
        let row = corpus["response_seams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["family"] == "drive" && row["input"]["name"] == name)
            .unwrap();
        let mut sim = Simulation::with_seed(0x708080);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.set_binary_frame_for_test(41);
        for (name, side) in [("Americans", 0), ("Russians", 1)] {
            let owner = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(owner, side, None, false, 0, 10));
        }
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let victim = sim
            .spawn_object("HARV", "Americans", 1, 5, 0, &rules)
            .unwrap();
        let attacker = sim
            .spawn_object("HTNK", "Russians", 10, 5, 0, &rules)
            .unwrap();
        let defender = sim
            .spawn_object("MTNK", "Americans", 5, 5, 0, &rules)
            .unwrap();
        sim.resolve_type_handles(&rules);
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        for supplied in row["input"]["cells"].as_array().unwrap() {
            let x = supplied["xy"][0].as_u64().unwrap() as u16;
            let y = supplied["xy"][1].as_u64().unwrap() as u16;
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            cell.level = supplied["level"].as_i64().unwrap() as u8;
            cell.slope_type = supplied["slope"].as_u64().unwrap() as u8;
            cell.bridge_facts.raw_flags = supplied["flags"].as_u64().unwrap() as u32;
        }
        *sim.map.zone_grid = Some(native::zones(terrain, row).into());
        sim.set_playfield_bounds_for_test(Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(8, 0, 0, 8, 8),
        ));
        sim.set_playfield_size_height_for_test(Some(8));
        for (id, input) in [(victim, &row["victim"]), (defender, &row["input"])] {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            let xyz = native::coord(&input["current"]);
            entity.position.set_rx_for_test((xyz.x / 256) as u16);
            entity.position.set_ry_for_test((xyz.y / 256) as u16);
            entity
                .position
                .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(xyz.x % 256));
            entity
                .position
                .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(xyz.y % 256));
            entity.position.set_exact_z_leptons_for_test(Some(xyz.z));
            {
                let loco = entity.locomotor.as_mut().unwrap();
                assert!(loco.ensure_installed_track_state());
                assert!(loco.store_track_head(
                    crate::sim::movement::track_process::TrackFamily::Drive,
                    Some(native::coord(&input["stored_head"]))
                ));
            };
        }
        sim.substrate
            .entities
            .get_mut(defender)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::Cell {
                rx: 9,
                ry: 5,
            }));
        let health = sim.substrate.entities.get(victim).unwrap().health.current();
        let warhead = sim.interner.intern("AP");
        let source_house = Some(sim.substrate.entities.get(attacker).unwrap().owner());
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            super::super::EntityDamageEvent::direct_receiver(
                victim,
                5,
                0,
                attacker,
                source_house,
                warhead,
                super::super::ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            ),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            sim.substrate.entities.get(victim).unwrap().health.current() < health,
            "{name}: real damage commit"
        );
        let selected = sim
            .substrate
            .entities
            .get(defender)
            .unwrap()
            .attack_target
            .target();
        assert_eq!(
            selected,
            row["output"]["reachable"]
                .as_bool()
                .unwrap()
                .then_some(TargetKind::Entity(attacker)),
            "{name}: retail responder choice"
        );
    }
}
