//! Script actions 18, 28, 29, 35, 36, 44 and 45 through the production script
//! step (`TeamClass::AI @ 0x006E9140`, table `0x006E9F74`).

use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::team_script_vm::TeamScriptRefusal;
use crate::sim::world::intern_rule_type_ids;

const DRIVE: &str = "{4A582741-9839-11d1-B709-00A024DDAFD1}";

/// The 32x32 arena with ore rules, TRUCKA/TRUCKB/TANK and the team AI of
/// `scripts`: TeamType 0 OLDTEAM and 1 NEWTEAM, whose TaskForce takes trucks.
fn scene(scripts: &str) -> (Simulation, RuleSet, InternedId) {
    scene_with(scripts, "")
}

/// [`scene`] with `rules` merged over its rules.
fn scene_with(scripts: &str, rules: &str) -> (Simulation, RuleSet, InternedId) {
    scene_keyed(scripts, rules, "")
}

/// [`scene_with`] with `team_keys` in both TeamTypes' sections.
fn scene_keyed(scripts: &str, rules: &str, team_keys: &str) -> (Simulation, RuleSet, InternedId) {
    let unit = format!("Speed=4\nSpeedType=Track\nMovementZone=Normal\nLocomotor={DRIVE}\n");
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=TRUCKA\n1=TRUCKB\n2=TANK\n\
         [TRUCKA]\nStrength=200\n{unit}[TRUCKB]\nStrength=300\n{unit}\
         [TANK]\nStrength=400\n{unit}"
    ));
    ini.merge(&IniFile::from_str(
        &crate::sim::tiberium::test_support::tiberium_rules_text(),
    ));
    ini.merge(&IniFile::from_str(rules));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6E_9140);
    *sim.overlay_grid_mut_for_test() = Some(OverlayGrid::new(32, 32));
    sim.install_ore_growth_for_test(
        OreGrowthConfig::for_test(false, false, false),
        OreGrowthState::new(32, 32),
    );
    sim.fog_mut_for_test().set_width_for_test(32);
    sim.fog_mut_for_test().set_height_for_test(32);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner_mut_for_test().intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    let map = IniFile::from_str(&format!(
        "{scripts}\n\
         [TaskForces]\n0=TRUCKS\n[TRUCKS]\nGroup=-1\n0=2,TRUCKA\n1=2,TRUCKB\n\
         [TeamTypes]\n0=OLDTEAM\n1=NEWTEAM\n\
         [OLDTEAM]\nHouse=Americans\nScript=RUN\nTaskForce=TRUCKS\nMax=1\n{team_keys}\
         [NEWTEAM]\nHouse=Americans\nScript=IDLE\nTaskForce=TRUCKS\nMax=0\n{team_keys}"
    ));
    let registry =
        TeamAiIniRegistry::from_sources(&IniFile::from_str(""), &map, RulePolicy::stock_campaign());
    sim.install_team_ai_registry(&registry, &rules);
    (sim, rules, owner)
}

fn team(sim: &mut Simulation, owner: InternedId, members: &[u64]) -> u64 {
    let script = sim.interner().get("RUN").unwrap();
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, members.to_vec(), 0)
}

fn run(sim: &mut Simulation, rules: &RuleSet, team: u64) {
    let registry = crate::sim::tiberium::test_support::overlay_registry();
    sim.team_step_script(team, rules, Some(registry), &mut FrameEffects::empty());
}

const SCRIPTS: &str = "[ScriptTypes]\n0=RUN\n1=IDLE\n[IDLE]\n0=5,9\n";

/// Case 18 builds TeamType::Array[1] for the team's House, moves every member
/// over and deletes the old team, ignoring the new TeamType's `Max=0`.
#[test]
fn script18_moves_members_into_a_new_team_and_deletes_the_old_one() {
    let (mut sim, rules, owner) = scene(&format!("{SCRIPTS}[RUN]\n0=18,1\n"));
    crate::sim::team_script_vm::attach(&mut sim);
    let trucks: Vec<u64> = [4, 6]
        .into_iter()
        .map(|x| {
            sim.spawn_object("TRUCKA", "Americans", x, 4, 0, &rules)
                .unwrap()
        })
        .collect();
    let old = team(&mut sim, owner, &trucks);

    run(&mut sim, &rules, old);

    assert!(sim.team_script_vm().vm().team(old).is_none());
    let new_type = sim.interner().get("NEWTEAM").unwrap();
    let new: Vec<_> = sim
        .team_script_vm()
        .vm()
        .teams_in_order()
        .filter(|team| team.team_type_id() == Some(new_type))
        .collect();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].owner(), owner);
    let mut members: Vec<u64> = new[0].members().collect();
    members.sort_unstable();
    assert_eq!(members, trucks);
}

/// Case 18 joins every member before the old team's destructor
/// (`0x006E96BD..0x006E972B`). A human House's member keeps the old team's
/// Tag when it leaves (`0x006EA892..0x006EA8B5`) and drops it when it joins,
/// so the destructor finds the Tag unreferenced and queues it for delete
/// (`0x006E8E75..0x006E8EAB`).
#[test]
fn script18_deletes_a_human_teams_tag_after_its_members_join() {
    let (mut sim, rules, owner) =
        scene_keyed(&format!("{SCRIPTS}[RUN]\n0=18,1\n"), "", "Tag=TEAMTAG\n");
    crate::sim::team_script_vm::attach(&mut sim);
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_is_human_for_test(true);
    let truck = sim
        .spawn_object("TRUCKA", "Americans", 4, 4, 0, &rules)
        .unwrap();
    let old_type = sim.interner().get("OLDTEAM").unwrap();
    let old = sim.create_team(old_type, Some(owner), &rules).unwrap();
    assert!(sim.team_add_member(old, truck, false, &rules));
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::empty());
    let old_tag = sim.trigger_runtime().object_tag(truck).unwrap();

    run(&mut sim, &rules, old);

    assert!(sim.team_script_vm().vm().team(old).is_none());
    assert_ne!(sim.trigger_runtime().object_tag(truck), Some(old_tag));
    let queued = sim.pending_delete().tickets_for_test();
    assert!(queued.contains(&crate::sim::world::DeferredDeleteTicket::Tag(old_tag)));
}

/// Native indexes past the TeamType array; VERA keeps the team on the step.
#[test]
fn script18_keeps_a_team_whose_argument_names_no_team_type() {
    let (mut sim, rules, owner) = scene(&format!("{SCRIPTS}[RUN]\n0=18,7\n"));
    crate::sim::team_script_vm::attach(&mut sim);
    let truck = sim
        .spawn_object("TRUCKA", "Americans", 4, 4, 0, &rules)
        .unwrap();
    let old = team(&mut sim, owner, &[truck]);

    run(&mut sim, &rules, old);

    let state = sim.team_script_vm().vm().team(old).unwrap();
    assert_eq!(state.members().collect::<Vec<_>>(), [truck]);
    assert!(!state.advance_pending());
    assert_eq!(
        state.refusal(),
        Some(TeamScriptRefusal::InvalidArgument {
            action_id: 18,
            argument: 7
        })
    );
}

/// Case 44 stores TRUCKA's Type on a TRUCKB Unit, and nothing else: Health
/// stays and other types are left alone. Case 29 then sets the House's
/// Production latch.
#[test]
fn script44_swaps_the_truck_type_only_and_script29_starts_production() {
    let (mut sim, mut rules, owner) = scene(&format!("{SCRIPTS}[RUN]\n0=44,0\n1=29,0\n"));
    crate::sim::team_script_vm::attach(&mut sim);
    let art = IniFile::from_str("[TRUCKB]\nVoxel=yes\n[TRUCKA]\nVoxel=no\n");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let loaded = sim
        .spawn_object("TRUCKB", "Americans", 4, 4, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("TANK", "Americans", 6, 4, 0, &rules)
        .unwrap();
    sim.entities_mut_for_test()
        .health_mut_for_test(loaded)
        .unwrap()
        .set_for_test(77);
    let team = team(&mut sim, owner, &[loaded, tank]);
    assert!(sim.entities().get(loaded).unwrap().is_voxel());
    sim.take_looks();

    run(&mut sim, &rules, team);

    assert_eq!(
        sim.take_looks().entities,
        crate::sim::Touched::Ids(vec![loaded])
    );
    let (truck, truck_core) = sim.entities().get_with_core(loaded).unwrap();
    assert!(!truck.is_voxel());
    assert_eq!(sim.interner().resolve(truck.type_ref()), "TRUCKA");
    assert_eq!(truck_core.health().current(), 77);
    let tank = sim.entities().get(tank).unwrap();
    assert_eq!(sim.interner().resolve(tank.type_ref()), "TANK");
    assert!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .advance_pending()
    );

    assert!(!sim.houses()[&owner].ai_activation().production);
    run(&mut sim, &rules, team);
    assert!(sim.houses()[&owner].ai_activation().production);
}

/// Case 45 stores TRUCKB's Type on TRUCKA Units. Their kept Drives then
/// path by TRUCKB's MovementZone=, which native locomotors read from the
/// Type when they use it: across a river TRUCKA cannot cross. The second
/// truck's Drive waits under a Teleport through the store.
#[test]
fn script45_trucks_path_across_water_as_their_new_type() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::FindPathResult;
    use crate::sim::movement::movement_tick::FootPathRequest;
    let (mut sim, rules, owner) = scene_with(
        &format!("{SCRIPTS}[RUN]\n0=45,0\n"),
        "[Water]\nTrack=0%\nAmphibious=100%\n\
         [TRUCKB]\nSpeedType=Amphibious\nMovementZone=Amphibious\n",
    );
    crate::sim::team_script_vm::attach(&mut sim);
    crate::sim::arena_fixture::flood(&mut sim, &rules, 32, (0..32).map(|y| (8, y)));
    let trucks = [4, 6].map(|y| {
        sim.spawn_object("TRUCKA", "Americans", 4, y, 0, &rules)
            .unwrap()
    });
    let frame = sim.session().binary_frame();
    let warped = sim.entities_mut_for_test().get_mut(trucks[1]).unwrap();
    let drive = warped.locomotor.as_mut().unwrap();
    assert!(drive.begin_piggyback(LocomotorKind::Teleport, frame));
    let team = team(&mut sim, owner, &trucks);

    run(&mut sim, &rules, team);
    let warped = sim.entities_mut_for_test().get_mut(trucks[1]).unwrap();
    assert!(warped.locomotor.as_mut().unwrap().end_piggyback().is_some());

    let found = trucks.map(|truck| {
        let goal = DriveCoord::cell(12, 5, 0);
        let bounds = sim.playfield_bounds();
        let request = FootPathRequest::track(sim.entities(), truck, goal, 0, bounds);
        sim.foot_find_path(&request.unwrap(), &rules, None, &mut FrameEffects::empty())
    });
    assert_eq!(
        found,
        [Ok(FindPathResult::Route), Ok(FindPathResult::Route)]
    );
}

/// Case 28 reduces the ore under each member 109 times (Map 0x0057B790).
#[test]
fn script28_reduces_ore_under_each_member() {
    let (mut sim, rules, owner) = scene(&format!("{SCRIPTS}[RUN]\n0=28,0\n"));
    crate::sim::team_script_vm::attach(&mut sim);
    let registry = crate::sim::tiberium::test_support::overlay_registry();
    let ore = registry.id_for_name("TIB01").unwrap();
    let truck = sim
        .spawn_object("TRUCKA", "Americans", 8, 8, 0, &rules)
        .unwrap();
    for cell in [(8, 8), (8, 9)] {
        sim.place_overlay_for_test(cell, ore, 255, registry);
    }
    let team = team(&mut sim, owner, &[truck]);

    run(&mut sim, &rules, team);

    let grid = sim.overlay_grid().unwrap();
    assert_eq!(grid.cell(8, 8).overlay_data, 146);
    assert_eq!(grid.cell(8, 9).overlay_data, 255);
    assert!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .advance_pending()
    );
}

/// Case 36 reveals the whole map to the player (0x00577F30, NULL); case 35
/// shrouds it again (0x00577BB0, NULL) and clears House+240, so the next
/// RevealEntireMap is admitted. The re-seeing pass (0x004ADFF0) is the one
/// Execute31's GrowShroud shares, tested with it.
#[test]
fn script36_reveals_and_script35_shrouds_the_whole_map_again() {
    let (mut sim, rules, owner) = scene(&format!("{SCRIPTS}[RUN]\n0=36,0\n1=35,0\n"));
    crate::sim::team_script_vm::attach(&mut sim);
    let truck = sim
        .spawn_object("TRUCKA", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let team = team(&mut sim, owner, &[truck]);

    run(&mut sim, &rules, team);
    assert!(sim.fog().whole_map_revealed_for_owner(owner));
    let far: Vec<(u16, u16)> = (0..32u16)
        .flat_map(|x| (0..32u16).map(move |y| (x, y)))
        .filter(|&(x, y)| x.abs_diff(8) + y.abs_diff(8) > 6)
        .filter(|&(x, y)| sim.fog().is_cell_revealed(owner, x, y))
        .collect();
    assert!(!far.is_empty());

    run(&mut sim, &rules, team);
    assert!(!sim.fog().whole_map_revealed_for_owner(owner));
    for (x, y) in far {
        assert!(!sim.fog().is_cell_revealed(owner, x, y), "{x},{y}");
    }
    assert!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .advance_pending()
    );
}
