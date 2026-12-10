//! Script22 -> Map580BC0, using the process-current player's shroud.

use crate::sim::team_script_vm::passes::SimTeamActions;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::*;
use crate::rules::rule_policy::RulePolicy;
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::runtime::SimRuntime;
use super::packed_cell_tests::{frame, reload, scene};
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::world::UninitContext;
use crate::sim::world::initialize_scenario_sight;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::trigger_reveal_at_waypoint;

#[test]
#[ignore = "slow; CI runs it"]
fn recruited_scout_keeps_its_selected_shrouded_cell_after_reload_then_finishes() {
    let Some((mut scene, team, member)) = scene("0=22,777", "E2", true, |scene| {
        let rules = &scene.runtime.resources.rules;
        // A real Action17 prior exposes the starting area on the player's
        // map, so scouting must select farther than ordinary Team Stray.
        assert!(trigger_reveal_at_waypoint(
            scene.runtime.simulation.playfield_bounds(),
            scene.runtime.simulation.playfield_size_height(),
            scene.runtime.simulation.object_placement_scope_depth(),
            &scene.runtime.simulation.substrate.occupancy,
            &mut scene.runtime.simulation.substrate.entities,
            &mut scene.runtime.simulation.substrate.discovery_follow_ups,
            &scene.runtime.simulation.interner,
            &scene.runtime.simulation.session,
            &mut scene.runtime.simulation.fog,
            &mut scene.runtime.simulation.houses,
            &scene.runtime.simulation.map.path_grid,
            scene.runtime.simulation.map.resolved_terrain.as_ref(),
            &mut scene.runtime.simulation.dirty_cells,
            &mut scene.runtime.simulation.power_states,
            &scene.runtime.simulation.trigger_runtime,
            697,
            UninitContext::new(rules)
        ));
    }) else {
        return;
    };
    let sim = scene.sim();
    let state = sim.team_script_vm.vm().team(team).unwrap();
    assert!(state.refusal().is_none(), "{:?}", state.refusal());
    let target = state.mission_target_for_test().expect("Script22 selects a Cell");
    assert!(matches!(target, TeamTarget::Cell { .. }));
    let viewer = sim.session.current_house().unwrap();
    assert_ne!(
        viewer,
        state.owner(),
        "native query uses PlayerPtr, not Team House"
    );
    let point = team_target_coord(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        target,
    )
    .unwrap();
    let cells = NativeCellQuery::canonical(sim.resolved_terrain().unwrap());
    assert!(crate::sim::vision::point_is_shrouded(
        &sim.fog, &cells, viewer, point
    ));
    assert!(
        !state.advance_pending(),
        "the selected unknown Cell requires movement"
    );
    reload(&mut scene);
    let rules = &scene.runtime.resources.rules;
    let sim = &mut scene.runtime.simulation;
    let before = sim.scenario_rng.logical_state();
    sim.team_step_script(team, rules, None, &mut FrameEffects::default());
    assert_eq!(
        sim.team_script_vm
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test(),
        Some(target)
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        before,
        "later visits do not reroll Map580BC0"
    );
    for _ in 0..1_000 {
        frame(&mut scene);
        if scene.sim().team_script_vm.vm().team(team).is_none() {
            break;
        }
    }
    let sim = scene.sim();
    assert!(
        sim.team_script_vm.vm().team(team).is_none(),
        "the scout arrives and reaches script EOF"
    );
    assert!(sim.team_script_vm.team_for_member(member).is_none());
    assert!(
        object_distance_to(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            member,
            target.target_kind()
        )
        .unwrap()
            <= scene.runtime.resources.rules.general.stray
    );
    let actor = sim.entities().get(member).unwrap();
    assert!(actor.lifecycle.object_alive());
    assert!(actor.navigation.nav_com().is_none());
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_revealed_player_map_returns_the_scout_to_its_center_without_a_search_draw() {
    let Some((mut scene, team, member)) = scene("0=22,-1", "E2", false, |_| {}) else {
        return;
    };
    let sim = &mut scene.runtime.simulation;
    let rules = &scene.runtime.resources.rules;
    let state = sim.team_script_vm.vm().team(team).unwrap();
    assert!(state.refusal().is_none(), "{:?}", state.refusal());
    let center = state.zone_for_test().unwrap();
    assert_eq!(state.mission_target_for_test(), Some(center));
    assert!(state.advance_pending());
    let before = sim.scenario_rng.logical_state();
    sim.team_run_action(
        team,
        TeamScriptAction {
            action_id: 22,
            argument: 912,
        },
        true,
        rules,
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        before,
        "no shrouded candidate means no Scenario RNG request"
    );
    assert_eq!(
        sim.team_script_vm
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test(),
        Some(center)
    );
    frame(&mut scene);
    assert!(scene.sim().team_script_vm.vm().team(team).is_none());
    assert!(
        scene
            .sim()
            .entities()
            .get(member)
            .unwrap()
            .lifecycle
            .object_alive()
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn script_22_refuses_the_other_mode_even_with_offline_topology() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let Some((mut scene, team, _)) = scene("0=22,-1", "E2", false, |_| {}) else {
        return;
    };
    let sim = &mut scene.runtime.simulation;
    sim.session.set_game_mode(ScenarioGameMode::Other);
    assert!(!sim.session.execution_topology().is_lockstep());
    let before = sim.scenario_rng.logical_state();
    sim.team_run_action(
        team,
        TeamScriptAction {
            action_id: 22,
            argument: -1,
        },
        true,
        &scene.runtime.resources.rules,
        None,
        &mut FrameEffects::default(),
    );
    assert!(
        sim.team_script_vm
            .vm()
            .team(team)
            .unwrap()
            .refusal()
            .is_some()
    );
    assert_eq!(sim.scenario_rng.logical_state(), before);
}

pub(super) fn campaign_scene(
    script: &str,
    member_type: &str,
) -> Option<(SimRuntime, u64, InternedId)> {
    use crate::map::map_file::MapFile;
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    use crate::rules::team_ai_ini::TeamAiIniRegistry;
    use crate::sim::campaign_carry_over::CampaignCarryOver;
    use crate::sim::runtime::SimResources;
    use crate::sim::scenario_bootstrap as bootstrap;

    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    // An authored campaign arena, not a retail mission playthrough. The
    // campaign rules passes, Basic.Player, Trigger4 and recruitment are real.
    let map = MapFile::from_bytes(format!("[Basic]\nNewINIFormat=4\nPlayer=Americans\n\
        [Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=2,2,28,24\n\
        [IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
        [Houses]\n0=Russians\n1=Americans\n[Russians]\nCountry=Russians\n[Americans]\nCountry=Americans\n\
        [Waypoints]\n1=20025\n\
        [Infantry]\nSCOUT=Russians,{member_type},256,20,20,0,Guard,0,None,0,-1,0,1,1\n\
        [TeamTypes]\n0=SCOUT-TEAM\n[SCOUT-TEAM]\nHouse=Russians\nScript=SCOUT-SCRIPT\nTaskForce=SCOUT-FORCE\nGroup=-1\nMax=1\n\
        [ScriptTypes]\n0=SCOUT-SCRIPT\n[SCOUT-SCRIPT]\n{script}\n\
        [TaskForces]\n0=SCOUT-FORCE\n[SCOUT-FORCE]\nGroup=-1\n0=1,{member_type}\n\
        [Triggers]\nSCOUT-TRIGGER=Russians,<none>,Scout,0,1,1,1,0\n\
        [Events]\nSCOUT-TRIGGER=1,13,0,1\n[Actions]\nSCOUT-TRIGGER=1,4,1,SCOUT-TEAM,0,0,0,0,A\n\
        [Tags]\nSCOUT-TAG=0,Scout,SCOUT-TRIGGER\n").as_bytes()).unwrap();
    let (mut rules, _, art, _) = crate::rules::retail_ini_fixture::retail_rules_owner(&assets)
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    // The production loader installs fixed ART and binds its action bank
    // before actors; the sequence binder resolves each type through that ART.
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let teams =
        TeamAiIniRegistry::load_retail(&assets, &map.ini, RulePolicy::stock_campaign()).unwrap();
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let mut sim = Simulation::with_seed(0x580BC0);
    crate::sim::team_script_vm::attach(&mut sim);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .initialize_campaign_startup(1, 1, None, 0, CampaignCarryOver::CLEARED, None)
        .unwrap();
    bootstrap::initialize_map_roster_houses(&mut sim, &roster, &rules, Some(&map.ini));
    bootstrap::initialize_campaign_current_house(&mut sim.session, &mut sim.houses, &map.ini);
    install_team_ai_registry(
        &mut sim.interner,
        &mut *sim.team_script_vm,
        &mut sim.trigger_runtime,
        &teams,
        &rules,
    );
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &teams,
        None,
        None,
        None,
    );
    sim.session.install_waypoints(&map.waypoints);
    assert_eq!(sim.spawn_from_map(&map.entities, Some(&rules)), 1);
    // Full_Init's Fill registers unattached timed Tags after the map actors;
    // definitions alone do not put Event13 into Logic's update list.
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );
    initialize_scenario_sight(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        UninitContext::new(&rules),
    );
    sim.initialize_fog_of_war(UninitContext::new(&rules));
    let member = sim.entities().values().next().unwrap().stable_id();
    let ty = sim.interner.get("SCOUT-TEAM").unwrap();
    sim.session.publish_started();
    let runtime = SimRuntime {
        simulation: sim,
        resources: std::sync::Arc::new(SimResources::new(rules)),
    };
    Some((runtime, member, ty))
}

#[test]
fn campaign_startup_runs_an_authored_scout_through_its_timed_trigger() {
    let Some((mut runtime, member, ty)) = campaign_scene("0=22,0", "E2") else {
        return;
    };
    let mut observed = None;
    let mut scouted = false;
    for _ in 0..500 {
        runtime.advance_frame_for_tooling(&[], 22).unwrap();
        let sim = &runtime.simulation;
        if let Some(team) = sim.team_script_vm.vm().first_team_of_type(ty) {
            observed = Some(team.id());
            assert!(team.refusal().is_none(), "{:?}", team.refusal());
            if team.cursor() == 0 {
                assert_eq!(team.members().collect::<Vec<_>>(), [member]);
                assert!(matches!(team.mission_target_for_test(), Some(TeamTarget::Cell { .. })));
                scouted = true;
            }
        } else if observed.is_some() {
            break;
        }
    }
    assert!(scouted, "the campaign Team executes its scouting action");
    let team = observed.expect("the campaign timed Trigger4 creates its Team");
    assert!(runtime.simulation.team_script_vm.vm().team(team).is_none());
    assert!(
        runtime
            .simulation
            .team_script_vm
            .team_for_member(member)
            .is_none()
    );
    assert!(
        runtime
            .simulation
            .entities()
            .get(member)
            .unwrap()
            .lifecycle
            .object_alive()
    );
}
