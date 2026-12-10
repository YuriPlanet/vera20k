use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::rules::ini_parser::IniFile;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::{TeamAiDefinitionSource, TeamAiIniRegistry};
use crate::sim::house_state::HouseState;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::team_script_vm::{TeamAiInstallDiagnostic, TeamScriptDefinition};
use crate::util::native_x87::NativeF64Bits;

use super::Simulation;
use crate::sim::team_script_vm::create_team;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::world::planning::reset_planning_after_player_load;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_frame_upkeep::hash_state_every;

fn zero_ai_trigger_comparison() -> String {
    "00".repeat(32)
}

/// A computer house `Computer` with two E1 at cells (10,10) and (12,10) on
/// flat ground, and a new team of TeamType `TT`: TaskForce `F` (2 E1),
/// script `S` (guard 15 frames, then success), AI trigger `A` (weight 40
/// within 10..60, success delta 5).
fn recruiting_team_fixture() -> (Simulation, RuleSet, u64, [u64; 2]) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nAITriggerSuccessWeightDelta=5\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
    ))
    .expect("minimal rules");
    let comparison = zero_ai_trigger_comparison();
    let aimd = IniFile::from_str(&format!(
        "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n0=5,1\n1=49,0\n\
         [TaskForces]\n0=F\n[F]\n0=2,E1\n\
         [AITriggerTypes]\nA=Trigger,TT,<all>,2,4,<none>,{comparison},40,10,60,1,0,1,0,<none>,1,1,1\n"
    ));
    let registry = TeamAiIniRegistry::from_sources(
        &aimd,
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    let mut sim = Simulation::with_seed(0xA11CE);
    crate::sim::team_script_vm::attach(&mut sim);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    install_team_ai_registry(
        &mut sim.interner,
        &mut *sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );
    let owner = sim.interner.intern("Computer");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    let members = [(10, 10), (12, 10)].map(|(rx, ry)| {
        sim.spawn_object_at_height("E1", "Computer", rx, ry, 0, 0, &rules)
            .expect("E1 spawns")
    });
    let team_type = sim.interner.get("TT").expect("TT interned");
    let team = create_team(
        sim.object_placement_scope_depth(),
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        sim.team_script_vm.vm_mut(),
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.trigger_runtime,
        team_type,
        Some(owner),
        &rules,
    )
    .expect("no Max= limit");
    (sim, rules, team, members)
}

fn trigger_weight(sim: &Simulation) -> NativeF64Bits {
    let (_, record) = sim
        .team_script_vm
        .vm()
        .ai_triggers_in_order()
        .next()
        .expect("trigger A");
    record.weight()
}

#[test]
fn a_recruiting_team_survives_save_load() {
    let (mut original, rules, team_id, _) = recruiting_team_fixture();
    // The loaded copy hashes every frame; the control compares each one.
    hash_state_every(&mut original.state_hash_interval, std::num::NonZeroU64::MIN);
    original.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(
        original
            .team_script_vm
            .vm()
            .team(team_id)
            .unwrap()
            .member_count(),
        1,
        "one recruit per short entry per update"
    );

    let bytes = GameSnapshot::save_validated(&original, 0, 0, "team_vm_test", 0);
    let mut restored = GameSnapshot::load_validated(&bytes, 0, 0, original.session.map_name())
        .expect("snapshot")
        .sim;
    crate::sim::team_script_vm::attach(&mut restored);
    restored
        .restore_after_snapshot_load()
        .expect("references resolve");
    // A save carries no map: the load re-installs the scenario's cells.
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    // Retail load reinitializes Scenario RNG and discards active planning
    // (ClearScene6370B0 / TechnoLoad70BF79); align the control before comparing.
    original.scenario_rng = crate::sim::rng::SimRng::new(0);
    reset_planning_after_player_load(&mut original.planning);
    assert_eq!(original.state_hash(), restored.state_hash());

    for _ in 0..40 {
        let expected = original.advance_tick(&[], Some(&rules), None, None, 67);
        let actual = restored.advance_tick(&[], Some(&rules), None, None, 67);
        assert_eq!(expected.state_hash, actual.state_hash);
    }
    assert!(restored.team_script_vm.vm().team(team_id).is_none());
    assert_eq!(trigger_weight(&original), trigger_weight(&restored));
}

#[test]
fn team_member_order_is_hashed() {
    let mut forward = Simulation::with_seed(7);
    crate::sim::team_script_vm::attach(&mut forward);
    let mut reverse = Simulation::with_seed(7);
    crate::sim::team_script_vm::attach(&mut reverse);
    for (sim, members) in [
        (&mut forward, vec![19, 7, 11]),
        (&mut reverse, vec![11, 7, 19]),
    ] {
        let owner = sim.interner.intern("Americans");
        let script = sim.interner.intern("TEAM_OPENING");
        sim.team_script_vm
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::FixedAimd,
                actions: Vec::new(),
            });
        sim.team_script_vm
            .vm_mut()
            .create_team(owner, script, members, 0);
    }

    assert_ne!(forward.state_hash(), reverse.state_hash());
}

#[test]
fn production_install_resolves_both_ai_team_buffers_in_fixed_and_map_passes() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
    ))
    .expect("minimal rules");
    let comparison = zero_ai_trigger_comparison();
    let primary = "PRIMARY_123456789012345";
    let secondary = "SECOND__123456789012345";
    let fixed = IniFile::from_str(&format!(
        "[TeamTypes]\n0={primary}\n1={secondary}\n\
         [{primary}]\nScript=S\nTaskForce=F\n\
         [{secondary}]\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n0=2,0\n\
         [TaskForces]\n0=F\n[F]\n0=1,E1\n\
         [AITriggerTypes]\nA=Fixed,{primary}suffix,<all>,2,4,<none>,{comparison},40,10,40,1,0,1,0,{secondary}suffix,1,1,1\n"
    ));
    let scenario = IniFile::from_str(&format!(
        "[AITriggerTypes]\nB=Map,{secondary}suffix,<all>,2,4,<none>,{comparison},40,10,40,1,0,1,0,{primary}suffix,1,1,1\n"
    ));
    let registry =
        TeamAiIniRegistry::from_sources(&fixed, &scenario, RulePolicy::stock_multiplayer());
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    assert!(
        install_team_ai_registry(
            &mut sim.interner,
            &mut *sim.team_script_vm,
            &mut sim.trigger_runtime,
            &registry,
            &rules
        )
        .is_empty()
    );

    let triggers: Vec<_> = sim.team_script_vm.vm().ai_triggers_in_order().collect();
    assert_eq!(triggers.len(), 2);
    let fixed = triggers[0].0;
    let map = triggers[1].0;
    assert_eq!(fixed.primary_team_type, sim.interner.get(primary));
    assert_eq!(fixed.secondary_team_type, sim.interner.get(secondary));
    assert_eq!(map.primary_team_type, sim.interner.get(secondary));
    assert_eq!(map.secondary_team_type, sim.interner.get(primary));
}

#[test]
fn production_install_keeps_fixed_and_scenario_resolution_losses_as_diagnostics() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
    ))
    .expect("minimal rules");
    let comparison = zero_ai_trigger_comparison();
    let fixed_with_unknown = IniFile::from_str(&format!(
        "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n0=2,0\n\
         [TaskForces]\n0=F\n[F]\n0=1,GHOST\n\
         [AITriggerTypes]\nA=Trigger,TT,<all>,2,4,<none>,{comparison},40,10,40,1,0,1,0,<none>,1,1,1\n"
    ));
    let fixed_registry = TeamAiIniRegistry::from_sources(
        &fixed_with_unknown,
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    assert!(fixed_registry.fixed_source_is_complete());

    let mut fixed_sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut fixed_sim);
    intern_rule_type_ids(&mut fixed_sim.interner, &rules);
    resolve_type_handles(&mut fixed_sim.interner, &mut fixed_sim.rule_handles, &rules);
    let fixed_diagnostics = install_team_ai_registry(
        &mut fixed_sim.interner,
        &mut *fixed_sim.team_script_vm,
        &mut fixed_sim.trigger_runtime,
        &fixed_registry,
        &rules,
    );

    assert_eq!(
        fixed_diagnostics,
        vec![TeamAiInstallDiagnostic::UnknownTaskForceMember {
            task_force_id: "F".to_string(),
            member_type: "GHOST".to_string(),
            source: TeamAiDefinitionSource::FixedAimd,
        }]
    );
    // TaskForceClass::ReadINI 0x006E8420 drops the member and keeps the rest.
    assert_eq!(
        fixed_sim
            .team_script_vm
            .vm()
            .definitions()
            .registry_counts(),
        (1, 1, 1, 1),
        "a stale fixed-AIMD name is diagnosed and the registry still installs"
    );
    let force = fixed_sim.interner.get("F").expect("F is interned");
    assert!(
        fixed_sim
            .team_script_vm
            .vm()
            .definitions()
            .task_force(force)
            .expect("F installs")
            .entries
            .is_empty()
    );

    let clean_fixed = IniFile::from_str(&format!(
        "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n0=2,0\n\
         [TaskForces]\n0=F\n[F]\n0=1,E1\n\
         [AITriggerTypes]\nA=Trigger,TT,<all>,2,4,<none>,{comparison},40,10,40,1,0,1,0,<none>,1,1,1\n"
    ));
    let scenario = IniFile::from_str("[TaskForces]\n0=MAP_F\n[MAP_F]\n0=1,GHOST\n");
    let scenario_registry =
        TeamAiIniRegistry::from_sources(&clean_fixed, &scenario, RulePolicy::stock_multiplayer());
    assert!(scenario_registry.fixed_source_is_complete());

    let mut scenario_sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut scenario_sim);
    intern_rule_type_ids(&mut scenario_sim.interner, &rules);
    resolve_type_handles(
        &mut scenario_sim.interner,
        &mut scenario_sim.rule_handles,
        &rules,
    );
    let scenario_diagnostics = install_team_ai_registry(
        &mut scenario_sim.interner,
        &mut *scenario_sim.team_script_vm,
        &mut scenario_sim.trigger_runtime,
        &scenario_registry,
        &rules,
    );

    assert_eq!(
        scenario_diagnostics,
        vec![TeamAiInstallDiagnostic::UnknownTaskForceMember {
            task_force_id: "MAP_F".to_string(),
            member_type: "GHOST".to_string(),
            source: TeamAiDefinitionSource::Scenario,
        }]
    );
    assert_eq!(
        scenario_sim
            .team_script_vm
            .vm()
            .definitions()
            .registry_counts(),
        (2, 1, 1, 1),
        "scenario-origin omissions remain diagnosed, nonfatal overlays"
    );
}

#[test]
fn fixed_trigger_naming_an_absent_team_type_installs_without_a_team() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
    ))
    .expect("minimal rules");
    let comparison = zero_ai_trigger_comparison();
    let fixed = IniFile::from_str(&format!(
        "[AITriggerTypes]\nA=Dangling,NO_SUCH_TT,<all>,2,4,<none>,{comparison},40,10,40,1,0,1,0,<none>,1,1,1\n"
    ));
    let registry = TeamAiIniRegistry::from_sources(
        &fixed,
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);

    let diagnostics = install_team_ai_registry(
        &mut sim.interner,
        &mut *sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );

    assert_eq!(
        diagnostics,
        vec![TeamAiInstallDiagnostic::MissingAiTriggerTeamType {
            trigger_id: "A".to_string(),
            team_type_id: "NO_SUCH_TT".to_string(),
            source: TeamAiDefinitionSource::FixedAimd,
        }]
    );
    let vm = &sim.team_script_vm;
    let trigger = vm
        .vm()
        .definitions()
        .ai_trigger(vm.vm().definitions().ai_trigger_order()[0])
        .unwrap();
    assert_eq!(trigger.primary_team_type, None);
}

#[test]
fn production_install_diagnoses_fixed_resolution_loss_under_same_identity_map_overlays() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
    ))
    .expect("minimal rules");
    let comparison = zero_ai_trigger_comparison();
    let fixed = IniFile::from_str(&format!(
        "[TeamTypes]\n0=TT\n[TT]\nScript=MISSING_SCRIPT\nTaskForce=F\nPriority=5\n\
         [ScriptTypes]\n0=S\n[S]\n0=2,0\n\
         [TaskForces]\n0=F\n[F]\n0=1,GHOST\n\
         [AITriggerTypes]\nA=Fixed bad,TT,<all>,2,4,GHOST,{comparison},40,10,40,1,0,1,0,<none>,1,1,1\n"
    ));
    let scenario = IniFile::from_str(&format!(
        "[TeamTypes]\n0=TT\n[TT]\nPriority=20\n\
         [TaskForces]\n0=F\n[F]\n0=1,E1\n\
         [AITriggerTypes]\nA=Map repair,TT,<all>,2,4,E1,{comparison},40,10,40,1,0,1,0,<none>,1,1,1\n"
    ));
    let registry =
        TeamAiIniRegistry::from_sources(&fixed, &scenario, RulePolicy::stock_multiplayer());
    assert!(registry.fixed_source_is_complete());
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);

    let diagnostics = install_team_ai_registry(
        &mut sim.interner,
        &mut *sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );

    assert_eq!(
        diagnostics,
        vec![
            TeamAiInstallDiagnostic::UnknownTaskForceMember {
                task_force_id: "F".to_string(),
                member_type: "GHOST".to_string(),
                source: TeamAiDefinitionSource::FixedAimd,
            },
            TeamAiInstallDiagnostic::UnknownAiTriggerObject {
                trigger_id: "A".to_string(),
                object_type: "GHOST".to_string(),
                source: TeamAiDefinitionSource::FixedAimd,
            },
        ]
    );
    // TeamTypeClass::ReadINI 0x006F1090 allocates the missing Script.
    assert_eq!(
        sim.team_script_vm.vm().definitions().registry_counts(),
        (1, 2, 1, 1),
        "the fixed losses stay diagnosed and the overlaid registry installs"
    );
}

/// A computer house `Computer`, whose current enemy is `Human`, with two
/// `member`s at cells (10,10) and (12,10) on flat ground and a new team of
/// TeamType `TT` (TaskForce 2 `member`) running `script`; `Human` owns the
/// two `buildings`. The houses' base centres are (10,11) and (18,11).
fn team_fixture(
    rules: &str,
    member: &str,
    buildings: [(&str, u16, u16); 2],
    script: &str,
) -> (Simulation, RuleSet, u64, [u64; 2], [u64; 2]) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(rules))
        .expect("minimal rules");
    let comparison = zero_ai_trigger_comparison();
    let aimd = IniFile::from_str(&format!(
        "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n{script}\n\
         [TaskForces]\n0=F\n[F]\n0=2,{member}\n\
         [AITriggerTypes]\nA=Trigger,TT,<all>,2,4,<none>,{comparison},40,10,60,1,0,1,0,<none>,1,1,1\n"
    ));
    let registry = TeamAiIniRegistry::from_sources(
        &aimd,
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    let mut sim = Simulation::with_seed(0xA77AC);
    crate::sim::team_script_vm::attach(&mut sim);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    install_team_ai_registry(
        &mut sim.interner,
        &mut *sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );
    let owner = sim.interner.intern("Computer");
    let enemy = sim.interner.intern("Human");
    let mut computer = HouseState::new(owner, 0, None, false, 0, 10);
    computer.set_enemy_house_for_test(Some(enemy));
    computer.set_base_center_for_test(Some((10, 11)));
    sim.houses.register(computer);
    let mut human = HouseState::new(enemy, 1, None, true, 0, 10);
    human.set_base_center_for_test(Some((18, 11)));
    sim.houses.register(human);
    let members = [(10, 10), (12, 10)].map(|(rx, ry)| {
        sim.spawn_object_at_height(member, "Computer", rx, ry, 0, 0, &rules)
            .expect("member spawns")
    });
    let buildings = buildings.map(|(building, rx, ry)| {
        sim.spawn_object_at_height(building, "Human", rx, ry, 0, 0, &rules)
            .expect("building spawns")
    });
    let team_type = sim.interner.get("TT").expect("TT interned");
    let team = create_team(
        sim.object_placement_scope_depth(),
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        sim.team_script_vm.vm_mut(),
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.trigger_runtime,
        team_type,
        Some(owner),
        &rules,
    )
    .expect("no Max= limit");
    (sim, rules, team, members, buildings)
}

/// Script action 53 with aircraft members: the team's `Set_Destination`
/// (vt+0x480) is `AircraftClass::Assign_Destination @ 0x0041AA80`, so the
/// aircraft fly to the gathering cell and the script goes on (#1111).
#[test]
fn a_computer_aircraft_team_flies_to_its_gathering_cell() {
    let (mut sim, rules, team_id, members, _) = team_fixture(
        "[General]\nAISafeDistance=4\n\
         [AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=150\nSpeed=14\nAmmo=1\nPrimary=Gun\n\
         Landable=yes\nMovementZone=Fly\nSpeedType=Winged\n\
         Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n0=PLANTA\n1=PLANTB\n\
         [PLANTA]\nStrength=750\nPower=100\nFoundation=2x2\n\
         [PLANTB]\nStrength=750\nPower=200\nFoundation=2x2\n\
         [Gun]\nDamage=15\nROF=20\nRange=4\nWarhead=SA\n[SA]\nVerses=100%\n",
        "ORCA",
        [("PLANTA", 18, 8), ("PLANTB", 18, 13)],
        "0=53,0\n1=49,0",
    );
    // 4 cells from the enemy's centre (18,11) towards the house's (10,11).
    let seed = (14, 11);
    let near_seed = |rx: u16, ry: u16| {
        (i32::from(rx) - seed.0).abs() <= 2 && (i32::from(ry) - seed.1).abs() <= 2
    };
    let mut sent = false;
    let mut arrived = [false; 2];
    for _ in 0..900 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        for (n, &member) in members.iter().enumerate() {
            let Some(entity) = sim.entities().get(member) else {
                continue;
            };
            sent |= matches!(
                entity.navigation.nav_com(),
                Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) if near_seed(rx, ry)
            );
            arrived[n] |= near_seed(entity.position.rx(), entity.position.ry());
        }
        if sim.team_script_vm.vm().team(team_id).is_none() {
            break;
        }
    }
    assert!(sent, "a member was sent near {seed:?}");
    assert_eq!(arrived, [true; 2], "both aircraft flew there");
    assert!(
        sim.team_script_vm.vm().team(team_id).is_none(),
        "the team arrived and its script ran to the end"
    );
}

/// Ares TeamClass_GatherAtFriendlyBase_Distance (1003A2A0, hook 0x6EFB69):
/// action 54 regroups its argument plus `AIFriendlyDistance` (else
/// `AISafeDistance`) cells from the base towards the enemy's, and action 53
/// (1003A270, hook 0x6EF8A1) gathers its argument plus `AISafeDistance`
/// from the enemy's base: each lands where the same total distance alone
/// does, and not where `AISafeDistance` alone does.
#[test]
fn ares_gather_actions_add_their_argument_to_the_distance() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let target = |general: &str, script: &str| {
        let (mut sim, rules, team_id, _, _) = team_fixture(
            &format!(
                "[General]\n{general}\
                 [InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\n\
                 Locomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
                 [BuildingTypes]\n0=PLANTA\n1=PLANTB\n\
                 [PLANTA]\nStrength=750\nPower=100\nFoundation=2x2\n\
                 [PLANTB]\nStrength=750\nPower=200\nFoundation=2x2\n"
            ),
            "E1",
            [("PLANTA", 18, 8), ("PLANTB", 18, 13)],
            script,
        );
        for _ in 0..300 {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
            if let Some(target) = sim
                .team_script_vm
                .vm()
                .team(team_id)
                .and_then(|team| team.mission_target_for_test())
            {
                return target;
            }
        }
        panic!("{script} assigns no mission target");
    };
    let regroup = target("AISafeDistance=4\nAIFriendlyDistance=3\n", "0=54,2");
    assert_eq!(regroup, target("AISafeDistance=5\n", "0=54,0"));
    assert_ne!(regroup, target("AISafeDistance=4\n", "0=54,0"));
    assert_eq!(
        target("AISafeDistance=4\n", "0=54,1"),
        target("AISafeDistance=5\n", "0=54,0")
    );
    let gather = target("AISafeDistance=3\nAIFriendlyDistance=9\n", "0=53,2");
    assert_eq!(gather, target("AISafeDistance=5\n", "0=53,0"));
    assert_ne!(gather, target("AISafeDistance=3\n", "0=53,0"));
}
