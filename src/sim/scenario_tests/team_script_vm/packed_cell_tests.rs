//! Script4/6E95B3 through parsed Trigger4, recruitment and ordinary movement.

use crate::sim::team_script_vm::passes::SimTeamAi;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::*;
use crate::headless_scenario::{HeadlessScenario, battle_session, load_session};
use crate::rules::ini_parser::IniFile;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::combat::TargetKind;
use crate::sim::house_state::HouseState;
use crate::sim::light_sources::rebuild_lighting_sources_after_load;
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::team_script_vm::actions::canonical_team_cell;
use crate::sim::teams::orders::team_member_assign_target;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::install_fresh_process_main;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::publish_scenario_started;
use crate::sim::world::reconstruct_cellclass_dummy_for_map_resize;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::world::trigger_waypoint_location;
use crate::sim::world::{FrameEffects, Simulation, SnapshotProcessState, TickLane};
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};

pub(super) fn frame(scene: &mut HeadlessScenario) {
    let commands = scene.runtime.simulation.take_due_commands();
    let result = scene
        .runtime
        .advance_frame(
            &commands,
            22,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert!(!result.outcome_waiting);
}

pub(super) fn scene(
    script: &str,
    member_type: &str,
    shroud: bool,
    prepare: impl FnOnce(&mut HeadlessScenario),
) -> Option<(HeadlessScenario, u64, u64)> {
    let (root, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let stock = assets.resolve_ref("XMP03T4.MAP").unwrap();
    let stock = std::str::from_utf8(&stock.bytes).unwrap();
    // Retail already defines98/99. Duplicate-key CRC selection changes
    // when an entry is added, so author unused slots instead of shadowing.
    let stock_ini = IniFile::from_str(stock);
    for index in ["697", "698", "700", "701"] {
        assert!(!stock_ini.section_or_empty("Waypoints").is_present(index));
    }
    let mut map = super::firesale_retail_tests::scenario(stock, script);
    // The team is made once the Computer house's MCV has deployed: a later
    // deploy sends every ground unit of the house, the member too, to the new
    // base over the script's destination
    // (`HouseClass::MoveGroundForcesToBase @ 0x0050C920`). The MCV starts
    // facing north (`0x005D708B`), turns, and deploys after frame 19.
    map = map.replacen("F0520004=1,13,0,1\n", "F0520004=1,13,0,4\n", 1);
    // Select authored inputs before the production reader; normal recruitment
    // supplies membership and the live type remains the actor constructor's.
    map = map
        .replacen(
            "FireRifle=Computer,E2,",
            &format!("FireRifle=Computer,{member_type},"),
            1,
        )
        .replacen(
            "Name=One stock rifleman\nGroup=-1\n0=1,E2\n",
            &format!("Name=One stock rifleman\nGroup=-1\n0=1,{member_type}\n"),
            1,
        );
    super::firesale_retail_tests::insert_section_records(
        &mut map,
        "Waypoints",
        "697=85030\n698=85036\n700=-2\n701=-3\n",
    );
    let directory = crate::map::source::test_support::TestDirectory::new("team-packed-cell");
    directory.write("packed-cell.map", map.as_bytes());
    let path = directory.path().join("packed-cell.map");
    let name = path.to_str().unwrap();
    let mut launch = battle_session(name, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
    launch.local_slot_mut().start_position = LaunchStartPosition::Position(2);
    launch.opponents[0].start_position = LaunchStartPosition::Position(1);
    launch.options.starting_credits = 5000;
    launch.options.unit_count = 0;
    launch.options.short_game = false;
    launch.options.crates = false;
    launch.options.shroud = shroud;
    let mut scene = load_session(&root, name, 0x6E95B3, launch).unwrap();
    crate::sim::team_script_vm::attach(&mut scene.runtime.simulation);
    prepare(&mut scene);
    let sim = scene.sim();
    let owner = Simulation::scenario_house_named(&sim.houses, "Computer").unwrap();
    let member = sim
        .entities()
        .values()
        .find(|entity| {
            entity.owner() == owner
                && sim.interner.resolve(entity.type_ref()) == member_type
                && (entity.position.rx(), entity.position.ry()) == (30, 85)
        })
        .unwrap()
        .stable_id();
    let team_type = sim.interner.get("F0520001").unwrap();
    for _ in 0..120 {
        frame(&mut scene);
        if let Some(team) = scene
            .sim()
            .team_script_vm
            .vm()
            .first_team_of_type(team_type)
            && team.formed()
            && team.cursor() == 0
        {
            assert_eq!(team.members().collect::<Vec<_>>(), [member]);
            let team = team.id();
            let sim = scene.sim();
            assert!(
                sim.entities().values().any(|entity| {
                    entity.owner() == owner && sim.interner.resolve(entity.type_ref()) == "NACNST"
                }),
                "the Computer house's yard must stand before its team moves"
            );
            return Some((scene, team, member));
        }
    }
    panic!("timed Trigger4 did not create and recruit its team");
}

pub(super) fn reload(scene: &mut HeadlessScenario) {
    let runtime = &mut scene.runtime;
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let map_hash = scene.map.ini.content_hash();
    let rules_hash = rules.simulation_config_hash();
    let bytes = GameSnapshot::save_validated(sim, map_hash, rules_hash, "packed-cell", 0);
    let mut loaded =
        GameSnapshot::load_validated(&bytes, map_hash, rules_hash, sim.session.map_name())
            .unwrap()
            .sim;
    crate::sim::team_script_vm::attach(&mut loaded);
    retain_process_state_for_load(
        &mut loaded.substrate.raw_cell_occupation,
        &mut loaded.session,
        &mut loaded.main_rng,
        &mut loaded.mapgen_rng,
        &mut loaded.map.resolved_terrain,
        &mut loaded.map.shared_cell_dummy,
        SnapshotProcessState::Live(sim),
    );
    loaded.bind_shared_cell_dummy(crate::map::resolved_terrain::SharedCellDummy::fresh());
    reconstruct_cellclass_dummy_for_map_resize(
        &mut loaded.substrate.raw_cell_occupation,
        &mut loaded.substrate.base_reservations,
        loaded.map.resolved_terrain.as_ref(),
        &loaded.map.shared_cell_dummy,
        &mut loaded.trigger_runtime,
    );
    loaded.restore_after_snapshot_load().unwrap();
    crate::sim::production::validate_restored_factory_state(
        &loaded.substrate.entities,
        &loaded.substrate.slave_managers,
        &loaded.interner,
        &loaded.production,
        rules,
    )
    .unwrap();
    loaded.rebuild_caches_after_load(
        sim.resolved_terrain().unwrap().clone(),
        sim.terrain_speed_config().clone(),
        rules,
    );
    loaded
        .restore_map_authority_after_snapshot_load(
            rules,
            runtime.resources.rules.overlay_registry(),
            None,
        )
        .unwrap();
    intern_rule_type_ids(&mut loaded.interner, rules);
    loaded.resolve_type_handles(rules);
    rebuild_lighting_sources_after_load(
        &loaded.substrate.entities,
        &loaded.interner,
        &loaded.session,
        &mut loaded.lighting_sources,
        rules,
    );
    let dummy = effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
    );
    dummy.adopt_prepared_load_state(&effective_shared_cell_dummy(
        loaded.map.resolved_terrain.as_ref(),
        &loaded.map.shared_cell_dummy,
    ));
    loaded.bind_shared_cell_dummy(dummy);
    // No app process cell here: the install writes a stand-in nothing reads.
    install_fresh_process_main(&loaded.main_rng, &crate::sim::rng::MainRng::new(0));
    publish_scenario_started(&mut loaded.session);
    runtime.replace_simulation(loaded);
}

#[test]
#[ignore = "slow; CI runs it"]
fn authored_packed_cell_team_moves_after_reload_and_finishes_at_eof() {
    // Signed packed128 coordinates, not a waypoint number (6E95B7..6E95E5).
    let target = TeamTarget::Cell { x: 36, y: 85 };
    let Some((mut scene, team, member)) =
        scene(&format!("0=4,{}", 85 * 128 + 36), "E2", false, |_| {})
    else {
        return;
    };
    let state = scene.sim().team_script_vm.vm().team(team).unwrap();
    assert!(state.refusal().is_none(), "{:?}", state.refusal());
    assert_eq!(state.mission_target_for_test(), Some(target));
    assert!(!state.advance_pending());
    assert!(
        scene
            .sim()
            .entities()
            .get(member)
            .unwrap()
            .navigation
            .nav_com()
            .is_some_and(
                |nav| nav.same_pointer(target.target_kind().into(), scene.sim().resolved_terrain())
            )
    );
    let origin = scene.sim().entities().get(member).unwrap().position.clone();
    reload(&mut scene);
    assert_eq!(
        scene
            .sim()
            .team_script_vm
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test(),
        Some(target)
    );
    for _ in 0..600 {
        frame(&mut scene);
        if scene.sim().team_script_vm.vm().team(team).is_none() {
            break;
        }
    }
    let sim = scene.sim();
    assert!(
        sim.team_script_vm.vm().team(team).is_none(),
        "CoordinateMove must complete Script4"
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
    let member = sim.entities().get(member).unwrap();
    assert!(member.lifecycle.object_alive());
    assert_ne!(
        (member.position.rx(), member.position.ry()),
        (origin.rx(), origin.ry())
    );
    assert!(
        member.navigation.nav_com().is_none(),
        "completed Move releases its destination"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn packed_cell_dummy_keeps_its_pointer_across_restamps_and_reload() {
    let Some((mut scene, team, member)) = scene("0=4,-1", "E2", false, |_| {}) else {
        return;
    };
    let target = TeamTarget::Cell { x: -1, y: 0 };
    assert_eq!(
        scene
            .sim()
            .team_script_vm
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test(),
        Some(target)
    );
    let expected = scene.sim().trigger_waypoint_location(700).unwrap();
    let current = scene.sim().team_target_coord(target).unwrap();
    assert_eq!(
        [current.x, current.y],
        [expected[0], expected[1]],
        "retained Cell+48 reads the current Dummy without restamping"
    );
    reload(&mut scene);
    let sim = &mut scene.runtime.simulation;
    let rules = &scene.runtime.resources.rules;
    let expected =
        trigger_waypoint_location(&sim.session, sim.map.resolved_terrain.as_ref(), 701).unwrap();
    let current = team_target_coord(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        target,
    )
    .unwrap();
    assert_eq!([current.x, current.y], [expected[0], expected[1]]);
    assert_eq!(
        sim.team_script_vm
            .vm()
            .team(team)
            .unwrap()
            .mission_target_for_test(),
        Some(target)
    );
    team_member_assign_target(
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        member,
        target,
        rules,
    );
    sim.apply_call_follow_ups_for_test(rules);
    let changed_token = canonical_team_cell(sim.map.resolved_terrain.as_ref(), (-2, 0));
    team_assign_mission_target(
        sim.playfield_bounds(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
            &sim.substrate.miners,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        sim.team_script_vm.vm_mut(),
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        team,
        Some(changed_token),
        rules,
    );
    assert_eq!(
        sim.entities().get(member).unwrap().attack_target.target(),
        Some(TargetKind::Cell(u16::MAX, 0)),
        "same Dummy pointer must not clear the member's target (6E905C)"
    );
}

#[test]
fn a_team_only_dummy_target_makes_its_live_coordinate_part_of_the_hash() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("Owner");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    let map = IniFile::from_str(
        "[TeamTypes]\n0=TEAM\n[TEAM]\nScript=SCRIPT\nTaskForce=FORCE\n[ScriptTypes]\n0=SCRIPT\n[SCRIPT]\n0=2,0\n[TaskForces]\n0=FORCE\n[FORCE]\n0=1,E2\n",
    );
    let registry =
        TeamAiIniRegistry::from_sources(&IniFile::empty(), &map, RulePolicy::stock_campaign());
    install_team_ai_registry(
        &mut sim.interner,
        &mut *sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );
    let team_type = sim.interner.get("TEAM").unwrap();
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
    .unwrap();
    let target = canonical_team_cell(sim.map.resolved_terrain.as_ref(), (-1, 0));
    team_assign_mission_target(
        sim.playfield_bounds(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
            &sim.substrate.miners,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        sim.team_script_vm.vm_mut(),
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        team,
        Some(target),
        &rules,
    );
    let before = sim.state_hash();
    let _ = canonical_team_cell(sim.map.resolved_terrain.as_ref(), (-2, 0));
    assert_ne!(
        sim.state_hash(),
        before,
        "Team-held Dummy changes future GetCoords and movement even with no entity retaining it"
    );
}
