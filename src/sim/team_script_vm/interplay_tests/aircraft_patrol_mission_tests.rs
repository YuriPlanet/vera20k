//! Team-script tests moved from `sim/aircraft/patrol_mission_tests.rs`.

use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectAiCtx;
use crate::sim::world::Simulation;

const RULES: &str = "[General]\nFlightLevel=1500\n[VehicleTypes]\n0=TANK\n[AircraftTypes]\n0=ORCA\n[BuildingTypes]\n0=GAAIRC\n\
[ORCA]\nStrength=150\nSpeed=14\nAmmo=1\nLandable=yes\nAirportBound=yes\nFighter=yes\nPrimary=Gun\nDock=GAAIRC\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
[GAAIRC]\nStrength=1000\nFoundation=2x2\nHelipad=yes\nUnitReload=yes\nNumberOfDocks=4\nHasStupidGuardMode=no\n\
[Gun]\nDamage=10\nRange=1\nROF=60\nProjectile=Shot\nWarhead=WH\n[Shot]\nROT=1\n[WH]\nVerses=100%\n\
[TANK]\nStrength=1000\nPrimary=Gun\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n";

fn scene() -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(RULES)).unwrap();
    let mut sim = Simulation::with_seed(31);
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let owner = sim.interner_mut_for_test().intern(name);
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner,
                index as u8,
                None,
                true,
                0,
                10,
            ));
    }
    let plane = sim
        .spawn_object_at_height("ORCA", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    sim.substrate_mut_for_test()
        .mission_assign_exact(plane, MissionId::from_known(MissionType::Patrol), 0)
        .unwrap();
    sim.entities_mut_for_test()
        .mission_mut_for_test(plane)
        .unwrap()
        .set_handler_state_for_test(2);
    sim.assign_aircraft_destination_for_test(
        plane,
        Some(NavTargetRef::cell(20, 10)),
        &rules,
        &mut FrameEffects::default(),
    );
    (sim, rules, plane)
}

#[test]
fn patrol_initialization_updates_the_team_through_its_target_owner() {
    use crate::sim::team_script_vm::TeamTarget;
    let (mut sim, rules, plane) = scene();
    crate::sim::team_script_vm::attach(&mut sim);
    let wing = sim
        .spawn_object("ORCA", "Americans", 11, 10, 0, &rules)
        .unwrap();
    let owner = sim.entities().get(plane).unwrap().owner();
    let script = sim.interner_mut_for_test().intern("PATROL-TEAM");
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![plane, wing], 0);
    let old = TeamTarget::Cell { x: 18, y: 10 };
    sim.team_assign_mission_target(team, Some(old.target_kind()), &rules);
    sim.assign_aircraft_destination_for_test(
        wing,
        Some(NavTargetRef::cell(18, 10)),
        &rules,
        &mut FrameEffects::default(),
    );
    sim.assign_target_represented(
        wing,
        Some(old.target_kind()),
        &rules,
        &mut FrameEffects::default(),
    )
    .unwrap();
    sim.entities_mut_for_test()
        .mission_mut_for_test(plane)
        .unwrap()
        .set_handler_state_for_test(0);
    crate::sim::test_hooks::dispatch_mission_for_test(
        &mut sim,
        plane,
        &rules,
        &mut ObjectAiCtx::default(),
    );
    let wing = sim.entities().get(wing).unwrap();
    assert_eq!(
        wing.navigation.nav_com(),
        None,
        "changed team target releases the old leg"
    );
    assert_eq!(
        sim.entities().attack_target_of(wing.stable_id()),
        None,
        "changed team target releases the old aim"
    );
    let (plane, plane_hot) = sim.entities().get_with_hot(plane).unwrap();
    assert_eq!(plane_hot.mission().handler_state(), 1);
    assert_eq!(plane.navigation.nav_com(), Some(NavTargetRef::cell(20, 10)));
}

#[test]
fn team_do_mission_25_reaches_patrol_dispatch_and_enters_idle() {
    use crate::rules::team_ai_ini::TeamAiDefinitionSource;
    use crate::sim::team_script_vm::{TeamScriptAction, TeamScriptDefinition};
    let (mut sim, rules, plane) = scene();
    crate::sim::team_script_vm::attach(&mut sim);
    sim.assign_aircraft_destination_for_test(plane, None, &rules, &mut FrameEffects::default());
    sim.substrate_mut_for_test()
        .mission_assign_exact(plane, MissionId::from_known(MissionType::Guard), 0)
        .unwrap();
    let owner = sim.entities().get(plane).unwrap().owner();
    let script = sim.interner_mut_for_test().intern("DO-PATROL");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            actions: vec![TeamScriptAction {
                action_id: 11,
                argument: 25,
            }],
            source: TeamAiDefinitionSource::FixedAimd,
        });
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![plane], 0);
    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    // Queue may already commence through its synchronous readiness call.
    sim.substrate_mut_for_test()
        .mission_commence_exact(plane, 0)
        .unwrap();
    assert_eq!(
        sim.entities().mission(plane).unwrap().current().known(),
        Some(MissionType::Patrol)
    );
    crate::sim::test_hooks::dispatch_mission_for_test(
        &mut sim,
        plane,
        &rules,
        &mut ObjectAiCtx::default(),
    );
    assert_ne!(
        sim.entities().mission(plane).unwrap().current().known(),
        Some(MissionType::Patrol)
    );
}

/// Phobos `0x41915D`: an aircraft put to sleep on its pad while it holds its
/// team's focus as Target is released once it has full Ammo, for the team to
/// send out again. The original keeps it asleep, and so does Phobos with any
/// other Target.
#[test]
fn an_airfield_releases_a_sleeping_aircraft_to_its_teams_focus_with_phobos() {
    use crate::sim::team_script_vm::TeamTarget;
    for (phobos, ares) in [(false, false), (true, false), (false, true), (true, true)] {
        for (focused, ammo) in [(true, 1), (true, 0), (false, 1)] {
            let (mut sim, mut rules, plane) = scene();
            rules.set_phobos_for_test(phobos);
            rules.set_ares_form_for_test(ares);
            crate::sim::team_script_vm::attach(&mut sim);
            let field = sim
                .spawn_object("GAAIRC", "Americans", 14, 10, 0, &rules)
                .unwrap();
            let victim = sim
                .spawn_object("TANK", "Russians", 20, 10, 0, &rules)
                .unwrap();
            let owner = sim.entities().get(plane).unwrap().owner();
            let script = sim.interner_mut_for_test().intern("PATROL-TEAM");
            let teams = sim.team_script_vm_mut().vm_mut();
            let team = teams.create_team(owner, script, vec![plane], 0);
            let focus = if focused { victim } else { field };
            teams
                .team_mut_for_test(team)
                .unwrap()
                .set_focus_for_test(Some(TeamTarget::Object(focus)));
            let effects = &mut FrameEffects::default();
            sim.assign_aircraft_destination_for_test(plane, None, &rules, effects);
            let target = Some(crate::sim::combat::TargetKind::Entity(victim));
            sim.assign_target_represented(plane, target, &rules, effects)
                .unwrap();
            let entities = sim.entities_mut_for_test();
            for (id, contact) in [(field, plane), (plane, field)] {
                let contacts = &mut entities.get_mut(id).unwrap().seldom.radio_contacts;
                contacts.set_slot(0, contact);
            }
            let rounds = entities.get_mut(plane).unwrap().ammo_mut().unwrap();
            rounds.set_current_for_test(ammo);
            sim.substrate_mut_for_test()
                .mission_assign_exact(plane, MissionId::from_known(MissionType::Sleep), 0)
                .unwrap();
            crate::sim::test_hooks::airfield_reload_for_test(&mut sim, field, &rules);
            let mission = sim.entities().mission(plane).unwrap().effective().known();
            let released = phobos && focused && ammo == 1;
            assert_eq!(
                mission != Some(MissionType::Sleep),
                released,
                "Phobos={phobos} Ares={ares} focused={focused} ammo {ammo}: {mission:?}"
            );
            assert_eq!(
                sim.entities().attack_target_of(plane),
                target.filter(|_| !released),
                "Enter_Idle_Mode drops the Target of a released aircraft"
            );
        }
    }
}
