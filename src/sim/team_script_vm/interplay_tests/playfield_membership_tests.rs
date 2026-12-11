//! Team-script tests moved from `sim/world/playfield_membership_tests.rs`.

use crate::map::map_file::MapFile;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::sim_construction::intern_rule_type_ids;

const PLAYFIELD: crate::sim::cell_rect::PlayfieldBounds =
    crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(20, 0, 0, 20, 8);

fn rules(balloon: bool) -> Option<crate::rules::retail_ini_fixture::RetailBattleRules> {
    let patch = if balloon {
        IniFile::from_str("")
    } else {
        IniFile::from_str("[JUMPJET]\nBalloonHover=no\n")
    };
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &patch,
    )?;
    let object = retail.rules.object("JUMPJET").unwrap();
    assert_eq!(object.balloon_hover, balloon);
    assert!(object.jumpjet);
    assert_eq!(
        object.locomotor,
        crate::rules::locomotor_type::LocomotorKind::Jumpjet
    );
    assert!(!retail.rules.object("MTNK").unwrap().balloon_hover);
    assert!(!retail.rules.object("SHAD").unwrap().balloon_hover);
    Some(retail)
}

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x4DA670);
    *sim.playfield_bounds_mut_for_test() = Some(PLAYFIELD);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    for house in sim.houses_mut_for_test().values_mut() {
        house.set_country_for_test(Some(house.name()));
    }
    let americans = sim.interner().get("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(americans);
    sim
}

fn inside(sim: &Simulation, actor: u64) -> bool {
    sim.playfield_membership_mode_one_for_test(actor).unwrap()
}

fn reinforcement_scene(
    balloon: bool,
) -> Option<(Simulation, RuleSet, OverlayTypeRegistry, u64, u64)> {
    let retail = rules(balloon)?;
    let overlays = OverlayTypeRegistry::from_ini(&retail.processed_rules, Some(&retail.fixed_art));
    // The authored map's trigger/Team/waypoint readers are real; its terrain
    // and playfield are the declared flat arena, not an XMP03T4 map replay.
    let map = MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=0,0,20,8\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
          [Basic]\nNewINIFormat=4\n\
          [Triggers]\nARRIVE=Americans,<none>,Arrive,0,1,1,1,0\n\
          [Events]\nARRIVE=1,13,0,0\n\
          [Actions]\nARRIVE=1,7,1,RocketeerEntry,0,0,0,0,A\n\
          [Tags]\nARRIVE_TAG=0,Arrive,ARRIVE\n\
          [TeamTypes]\n0=RocketeerEntry\n\
          [RocketeerEntry]\nHouse=Americans\nScript=EntryMove\nTaskForce=EntryForce\n\
          Waypoint=A\nMax=1\nRecruiter=no\nAutocreate=no\n\
          [ScriptTypes]\n0=EntryMove\n\
          [EntryMove]\n0=3,1\n1=24,0\n\
          [TaskForces]\n0=EntryForce\n\
          [EntryForce]\n0=1,JUMPJET\n\
          [Waypoints]\n0=10010\n1=10018\n",
    )
    .unwrap();
    let (_, assets) = crate::rules::retail_ini_fixture::retail_scenario_assets()?;
    let registry =
        TeamAiIniRegistry::load_retail(&assets, &map.ini, RulePolicy::stock_multiplayer()).unwrap();
    let mut sim = arena(&retail.rules);
    crate::sim::team_script_vm::attach(&mut sim);
    sim.install_team_ai_registry(&registry, &retail.rules);
    sim.session_mut_for_test().install_waypoints(&map.waypoints);
    sim.initialize_trigger_definitions(&map, &registry, None, None, None);
    sim.classify_map_triggers(&retail.rules);
    sim.advance_triggers(&retail.rules, Some(&overlays), &mut FrameEffects::default());
    let actor = sim
        .entities()
        .values()
        .find(|entity| sim.interner().resolve(entity.type_ref()) == "JUMPJET")
        .expect("Action7 creates and places the actual registered Rocketeer")
        .stable_id();
    let (team, _) = sim.team_script_vm().team_for_member(actor).unwrap();
    assert!(!inside(&sim, actor), "the authored origin is off-playfield");
    let entity = sim.entities().get(actor).unwrap();
    assert!(
        !entity.in_playfield(),
        "Unlimbo establishes false naturally"
    );
    assert!(entity.lifecycle.object_alive());
    assert!(!entity.lifecycle.in_limbo());
    Some((sim, retail.rules, overlays, team, actor))
}

fn tick(sim: &mut Simulation, rules: &RuleSet, overlays: &OverlayTypeRegistry) {
    let commands = sim.take_due_commands();
    let grid = sim.path_grid_snapshot();
    sim.advance_tick(&commands, Some(rules), grid.as_deref(), Some(overlays), 33);
}

#[test]
#[ignore = "slow; CI runs it"]
fn authored_reinforcement_crosses_then_foot_ai_admits_before_the_next_process() {
    for balloon in [true, false] {
        let Some((mut sim, rules, overlays, team, actor)) = reinforcement_scene(balloon) else {
            return;
        };
        crate::sim::team_script_vm::attach(&mut sim);
        let mut crossed = false;
        for _ in 0..240 {
            let was_inside = inside(&sim, actor);
            tick(&mut sim, &rules, &overlays);
            if !was_inside && inside(&sim, actor) {
                let entity = sim.entities().get(actor).unwrap();
                let phase = entity
                    .locomotor
                    .as_ref()
                    .unwrap()
                    .jumpjet_runtime()
                    .unwrap()
                    .phase();
                assert!(
                    matches!(phase, 2 | 3),
                    "Hold/Translate cruise, phase {phase}"
                );
                assert!(
                    !entity.in_playfield(),
                    "a cruising cell change is not a native PerCell membership writer"
                );
                crossed = true;
                break;
            }
        }
        assert!(
            crossed,
            "the real Team script must fly the Rocketeer inside"
        );
        tick(&mut sim, &rules, &overlays);
        assert_eq!(sim.entities().get(actor).unwrap().in_playfield(), balloon);

        for _ in 0..360 {
            if sim.team_script_vm().vm().team(team).is_none() {
                break;
            }
            tick(&mut sim, &rules, &overlays);
        }
        assert!(
            sim.team_script_vm().vm().team(team).is_none(),
            "Move/24/EOF completes"
        );
        assert!(sim.team_script_vm().team_for_member(actor).is_none());
        let entity = sim.entities().get(actor).unwrap();
        assert!(entity.lifecycle.object_alive());
        assert!(!entity.lifecycle.in_limbo());
        assert!(
            entity.in_playfield(),
            "the nonballoon lands through real PerCell"
        );
        sim.occupancy()
            .validate_memberships_for_test(sim.entities())
            .unwrap();
    }
}
