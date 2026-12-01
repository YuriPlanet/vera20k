//! Rust regression tests of the live diplomacy through its production owner.
//! Expected graphs, anger and target drops follow the instruction reading of
//! CanAlly (`0x00501540`), MakeAlly (`0x004F9B70`), MakeEnemy (`0x004F9F90`)
//! and Computer_Paranoid (`0x00501640`); no native execution backs them.

use std::collections::BTreeSet;

use crate::map::houses::HouseAllianceMap;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::house_diplomacy::computer_paranoid;
use crate::sim::house_diplomacy::make_ally;
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::world::fog_viewers;
use crate::sim::world::install_session_admission;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::trigger_auto_base_building;
use crate::sim::world::{FrameEffects, Simulation};

/// Retail's side layout: Neutral is the `Civilian` side's, Special the
/// `Mutant` side's, and both are MultiplayPassive.
const RULES: &str = "[MultiplayerDialogSettings]\nAlliesAllowed=yes\n\
     [Sides]\nGDI=Americans\nNod=Russians\nCivilian=Neutral\nMutant=Special\n\
     [Countries]\n0=Americans\n1=Russians\n2=Neutral\n3=Special\n\
     [Neutral]\nMultiplayPassive=yes\n[Special]\nMultiplayPassive=yes\n\
     [VehicleTypes]\n0=TANK\n[TANK]\nStrength=1000\n";

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(RULES)).expect("diplomacy rules")
}

/// Houses `(name, country, human)` in that array order, in a skirmish.
fn sim_with(rules: &RuleSet, houses: &[(&str, &str, bool)]) -> (Simulation, Vec<InternedId>) {
    let mut sim = Simulation::with_seed(9);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let ids = houses
        .iter()
        .map(|&(name, country, human)| {
            let id = sim.interner.intern(name);
            let side = rules.country_side_index(country).expect("country side").0;
            let country_id = sim.interner.intern(country);
            let mut house = HouseState::new(id, side, Some(country_id), human, 0, 10);
            house.set_multiplay_passive_for_test(
                crate::sim::house_state::resolve_multiplay_passive(rules, Some(country)),
            );
            sim.houses.register(house);
            id
        })
        .collect();
    (sim, ids)
}

/// Each house's allies, by its graph key.
fn allies(sim: &Simulation, name: &str) -> BTreeSet<String> {
    sim.house_alliances()
        .as_map()
        .get(&name.to_ascii_uppercase())
        .cloned()
        .unwrap_or_default()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_ascii_uppercase()).collect()
}

fn paranoid(sim: &mut Simulation, rules: &RuleSet) {
    computer_paranoid(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        rules,
        None,
        &mut FrameEffects::default(),
    );
    sim.apply_call_follow_ups_for_test(rules);
}

/// Each computer house allies the other and turns on the human. Neutral is
/// refused for its `Civilian` side (`0x0050158F`); Special for leaving the
/// computer no enemy (`0x00501630`). Neutral and Special, not human
/// themselves, ally both computers one way, and are passive to the human
/// (`0x004F9FB8`, `0x004F9FC9`).
#[test]
fn computer_paranoid_allies_the_computers_against_the_human() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("Computer1", "Russians", false),
            ("Computer2", "Russians", false),
            ("Neutral", "Neutral", false),
            ("Special", "Special", false),
        ],
    );
    paranoid(&mut sim, &rules);

    assert_eq!(allies(&sim, "Player"), set(&[]));
    assert_eq!(allies(&sim, "Computer1"), set(&["Computer2"]));
    assert_eq!(allies(&sim, "Computer2"), set(&["Computer1"]));
    assert_eq!(allies(&sim, "Neutral"), set(&["Computer1", "Computer2"]));
    assert_eq!(allies(&sim, "Special"), set(&["Computer1", "Computer2"]));
    let player = ids[0];
    for computer in &ids[1..3] {
        let house = &sim.houses[computer];
        assert_eq!(house.grudge_scores().get(&player), Some(&1));
        assert_eq!(house.enemy_house(), Some(player));
    }
    for passive in &ids[3..] {
        assert!(sim.houses[passive].grudge_scores().is_empty());
        assert_eq!(sim.houses[passive].enemy_house(), None);
    }

    // A second call allies no one anew and angers each computer again.
    paranoid(&mut sim, &rules);
    assert_eq!(allies(&sim, "Computer1"), set(&["Computer2"]));
    assert_eq!(sim.houses[&ids[1]].grudge_scores().get(&player), Some(&2));
}

/// VERA `[General] AINearestEnemy=`: the computers stay apart and none is
/// turned on the human.
#[test]
fn ai_nearest_enemy_keeps_the_computers_from_banding_against_the_human() {
    let mut rules = rules();
    rules.general.ai_nearest_enemy = true;
    let houses = [
        ("Player", "Americans", true),
        ("Computer1", "Russians", false),
        ("Computer2", "Russians", false),
    ];
    let (mut sim, ids) = sim_with(&rules, &houses);
    paranoid(&mut sim, &rules);
    assert!(sim.house_alliances.as_map().is_empty());
    assert!(sim.houses[&ids[1]].grudge_scores().is_empty());
}

/// The gate (`0x00501640..0x00501675`): the mode's vt+4 (Cooperative only)
/// or Rules `AlliesAllowed=`, and no computer slot with a team, which
/// `Create_Houses` records (`0x006881F5..0x00688209`).
#[test]
fn computer_paranoid_needs_allies_allowed_and_no_computer_team() {
    let mut rules = rules();
    rules.general.allies_allowed = false;
    let houses = [
        ("Player", "Americans", true),
        ("Computer1", "Russians", false),
        ("Computer2", "Russians", false),
    ];
    let (mut sim, ids) = sim_with(&rules, &houses);
    paranoid(&mut sim, &rules);
    assert!(sim.house_alliances.as_map().is_empty());
    assert!(sim.houses[&ids[1]].grudge_scores().is_empty());

    use crate::sim::scenario_bootstrap::{NormalizedSkirmishSlot, populate_launch_houses};
    use crate::skirmish_launch::{LaunchCountry, LaunchStartPosition, LaunchTeam};
    let rules = self::rules();
    let slot = |name: &str, human, team| NormalizedSkirmishSlot {
        owner_name: name.to_string(),
        // Indices in this fixture's [Countries]: Americans 0, Russians 1.
        country: LaunchCountry::from_country_index(if human { 0 } else { 1 }),
        color_index: 0,
        start_position: LaunchStartPosition::Auto,
        team,
        is_human: human,
        observer: false,
        controllers: Vec::new(),
        handle: None,
        difficulty: crate::sim::house_state::HouseDifficulty::Normal,
        commander: None,
    };
    for (human_team, computer_team, paranoid_runs) in [
        (LaunchTeam::Team(0), LaunchTeam::None, true),
        (LaunchTeam::None, LaunchTeam::Team(1), false),
    ] {
        let mut sim = Simulation::with_seed(9);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        populate_launch_houses(
            &mut sim,
            &[
                slot("Player", true, human_team),
                slot("Computer1", false, computer_team),
                slot("Computer2", false, LaunchTeam::None),
            ],
            &rules,
        );
        assert_eq!(sim.session.computer_slot_has_team(), !paranoid_runs);
        paranoid(&mut sim, &rules);
        assert_eq!(
            allies(&sim, "Computer1") == set(&["Computer2"]),
            paranoid_runs,
            "human team {human_team:?}, computer team {computer_team:?}"
        );
    }
}

/// Cooperative's vt+4 (`0x005C4EE0`) answers true, so its computers turn
/// paranoid although retail MPCoopMD sets `AlliesAllowed=no` (`0x00501659`);
/// FreeForAll's (`0x005C0E30`) answers false, like every other mode's.
#[test]
fn cooperative_computers_turn_paranoid_without_allies_allowed() {
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::skirmish_modes::MpModeClass;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_mode_rules_for_map(2, "Hills.mmx")
    else {
        return;
    };
    let rules = retail.rules;
    assert!(!rules.general.allies_allowed);
    let mode = ScenarioGameMode::Skirmish;
    let cooperative = MpModeClass::Cooperative;
    let free_for_all = MpModeClass::FreeForAll;
    let free_for_all_rules = mode.stock_rule_policy(Some(free_for_all));
    for (class, policy, paranoid_runs) in [
        (cooperative, mode.stock_rule_policy(Some(cooperative)), true),
        (free_for_all, free_for_all_rules, false),
        (
            free_for_all,
            free_for_all_rules.with_paranoid_ignores_allies_allowed(true),
            true,
        ),
    ] {
        let (mut sim, ids) = sim_with(
            &rules,
            &[
                ("Player", "Americans", true),
                ("Computer1", "Russians", false),
                ("Computer2", "Russians", false),
            ],
        );
        install_session_admission(
            &mut sim.session,
            &mut sim.mapgen_rng,
            mode,
            Some(class),
            policy,
        );
        paranoid(&mut sim, &rules);
        assert_eq!(
            allies(&sim, "Computer1") == set(&["Computer2"]),
            paranoid_runs,
            "{class:?} {policy:?}"
        );
        assert_eq!(
            !sim.houses[&ids[1]].grudge_scores().is_empty(),
            paranoid_runs,
            "{class:?} {policy:?}"
        );
    }
}

/// `Make_Ally` checks `[AI] Paranoid` at 0x004F9C5F. Trigger 30's
/// BuildConst path calls at 0x0050C2F0 with only the AI and mode gates.
#[test]
#[ignore = "slow; CI runs it"]
fn disabling_paranoid_suppresses_human_ally_but_not_skirmish_base_activation() {
    use crate::rules::rule_policy::ComputerParanoidPolicy;
    use crate::sim::scenario_session::ScenarioGameMode;

    let patch = IniFile::from_str("[AI]\nParanoid=no\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let rules = retail.rules;
    assert!(!rules.general.paranoid);
    assert!(rules.general.allies_allowed);
    let houses = [
        ("Player1", "Americans", true),
        ("Player2", "Americans", true),
        ("Computer1", "Russians", false),
        ("Computer2", "Russians", false),
    ];
    let skirmish = ScenarioGameMode::Skirmish;
    let campaign = ScenarioGameMode::Campaign;
    let stock = skirmish.stock_rule_policy(None);
    for (mode, policy, expects_paranoid) in [
        (skirmish, stock, true),
        (
            skirmish,
            stock.with_computer_paranoid(ComputerParanoidPolicy::Disabled),
            false,
        ),
        (campaign, campaign.stock_rule_policy(None), false),
    ] {
        let (mut sim, ids) = sim_with(&rules, &houses);
        install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, None, policy);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        make_ally(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.object_placement_scope,
            &mut sim.fog,
            &mut sim.house_alliances,
            &mut sim.sound_events,
            &sim.projectiles,
            &sim.team_script_vm,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            ids[0],
            ids[1],
            &rules,
            None,
            &mut FrameEffects::default(),
            false,
        );
        sim.apply_call_follow_ups_for_test(&rules);
        assert_eq!(allies(&sim, "Player1"), set(&["Player2"]));
        assert!(allies(&sim, "Computer1").is_empty());

        sim.spawn_object("NACNST", "Computer1", 12, 12, 0, &rules)
            .expect("spawn the computer construction yard");
        assert!(trigger_auto_base_building(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.fog,
            &mut sim.house_alliances,
            &mut sim.sound_events,
            &sim.projectiles,
            &sim.team_script_vm,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            ids[2],
            1,
            &rules,
            None,
            &mut FrameEffects::default()
        ));
        sim.apply_call_follow_ups_for_test(&rules);
        assert_eq!(sim.houses[&ids[2]].base_center(), Some((12, 12)));
        assert_eq!(
            allies(&sim, "Computer1").contains("COMPUTER2"),
            expects_paranoid,
            "{mode:?} {policy:?}"
        );
    }
}

/// MakeAlly's Logic walk (`0x004F9C7F..0x004F9D48`): a house's objects drop
/// a target its house now allies; others keep theirs.
#[test]
fn make_ally_drops_the_targets_on_the_new_ally() {
    let rules = rules();
    let (mut sim, _) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("Computer1", "Russians", false),
            ("Computer2", "Russians", false),
        ],
    );
    let spawn = |sim: &mut Simulation, owner: &str, rx| {
        sim.spawn_object_at_height("TANK", owner, rx, 10, 0, 0, &rules)
            .expect("tank spawns")
    };
    let first = spawn(&mut sim, "Computer1", 10);
    let second = spawn(&mut sim, "Computer2", 12);
    let player = spawn(&mut sim, "Player", 14);
    let aim = |sim: &mut Simulation, id, target| {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .attack_target
            .set_for_test(Some(TargetKind::Entity(target)));
    };
    aim(&mut sim, first, second);
    aim(&mut sim, second, player);
    paranoid(&mut sim, &rules);
    let target = |id| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .attack_target
            .target()
    };
    assert_eq!(target(first), None);
    assert_eq!(
        target(second),
        Some(crate::sim::combat::TargetKind::Entity(player))
    );
}

/// Within a pass the remembered reveal viewers (`vision::RevealViewers`),
/// direct and allied, follow the ally graph's writers: MakeAlly and MakeEnemy
/// change them at once. Debug builds also check each remembered answer
/// against a fresh one.
#[test]
fn ally_writes_reach_the_remembered_reveal_viewers() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("Computer1", "Russians", false),
            ("Computer2", "Russians", false),
        ],
    );
    for &id in &ids {
        sim.fog
            .by_owner_mut_for_test()
            .get_or_insert_with(id, || crate::sim::vision::OwnerVisibility::new(8, 8));
    }
    let config = crate::sim::vision::VisionConfig::default();
    let viewers = |sim: &mut Simulation| {
        // Every house stands for a client map here: the answers' memory, not
        // the client set, is under test.
        let direct = sim.reveal_viewers.direct(
            sim.house_alliances.as_map(),
            ids[1],
            &config,
            &sim.interner,
            &ids,
        );
        let allied =
            sim.reveal_viewers
                .allied(sim.house_alliances.as_map(), ids[1], &sim.interner, &ids);
        (direct.to_vec(), allied.to_vec())
    };
    let (alone, with_ally) = (vec![ids[1]], vec![ids[1], ids[2]]);
    let clients = fog_viewers(&sim.session, &sim.houses, &sim.reveal_viewers);
    sim.reveal_viewers.begin(clients);
    assert_eq!(viewers(&mut sim), (alone.clone(), alone.clone()));
    make_ally(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        ids[1],
        ids[2],
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert_eq!(viewers(&mut sim), (with_ally.clone(), with_ally));
    make_enemy(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        ids[1],
        ids[2],
        &rules,
        &mut FrameEffects::default(),
        false,
    );
    assert_eq!(viewers(&mut sim), (alone.clone(), alone));
    sim.reveal_viewers.end();
}

/// The ally matrix answers as the graph does by name (`is_allied_with`),
/// one way, through MakeAlly and MakeEnemy, which write it in place.
/// Computer1's mask also holds Late, whose id is interned after the matrix
/// is built, so the graph answers for it by name.
#[test]
fn ally_matrix_answers_as_the_graph_through_ally_writes() {
    let rules = rules();
    let (mut sim, mut ids) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("Computer1", "Russians", false),
            ("Computer2", "Russians", false),
        ],
    );
    let one_way = HouseAllianceMap::from([("COMPUTER1".to_string(), set(&["Computer2", "Late"]))]);
    sim.install_house_alliances(
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(one_way),
        &rules,
    );
    let agree = |sim: &Simulation, ids: &[InternedId]| {
        let alliances = &sim.house_alliances;
        for &other in ids {
            let allied_to = alliances.allied_to(&sim.interner, other);
            for &asker in ids {
                let by_name = crate::map::houses::is_allied_with(
                    alliances.as_map(),
                    sim.interner.resolve(asker),
                    sim.interner.resolve(other),
                );
                assert_eq!(alliances.is_allied(&sim.interner, asker, other), by_name);
                assert_eq!(allied_to(asker), by_name);
            }
        }
    };
    let allied =
        |sim: &Simulation, asker, other| sim.house_alliances.is_allied(&sim.interner, asker, other);
    let (first, second) = (ids[1], ids[2]);
    assert!(
        sim.house_alliances.matrix(&sim.interner).is_some(),
        "the sim's own interner reads the matrix"
    );
    agree(&sim, &ids);
    assert!(allied(&sim, first, second) && !allied(&sim, second, first));
    let late = sim.interner.intern("Late");
    ids.push(late);
    agree(&sim, &ids);
    assert!(allied(&sim, first, late));

    make_ally(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        second,
        first,
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(
        sim.house_alliances
            .matrix
            .get()
            .is_some_and(Option::is_some),
        "a write between two rows keeps the matrix"
    );
    agree(&sim, &ids);
    assert!(allied(&sim, second, first));
    make_enemy(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        first,
        second,
        &rules,
        &mut FrameEffects::default(),
        false,
    );
    agree(&sim, &ids);
    assert!(!allied(&sim, first, second) && !allied(&sim, second, first));
    assert!(allied(&sim, first, late));
}

/// The presentation copy takes the matrix the simulation built, read
/// through the copy's own interner, instead of building it again each
/// frame, and answers as the simulation does.
#[test]
fn a_detached_copy_keeps_the_built_matrix() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("Computer1", "Russians", false),
            ("Computer2", "Russians", false),
        ],
    );
    let one_way = HouseAllianceMap::from([("COMPUTER1".to_string(), set(&["Computer2"]))]);
    sim.install_house_alliances(
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(one_way),
        &rules,
    );
    assert!(sim.house_alliances.matrix(&sim.interner).is_some());
    let interner = sim.interner.clone();
    let copy = sim.house_alliances.detached(&sim.interner, &interner);
    assert!(
        copy.matrix.get().is_some_and(Option::is_some),
        "the copy starts with the matrix built"
    );
    assert!(
        copy.matrix(&interner).is_some(),
        "read through its interner"
    );
    for &asker in &ids {
        for &other in &ids {
            assert_eq!(
                copy.is_allied(&interner, asker, other),
                sim.house_alliances.is_allied(&sim.interner, asker, other),
            );
        }
    }
    assert!(
        copy.is_allied(&interner, ids[1], ids[2]) && !copy.is_allied(&interner, ids[2], ids[1])
    );
}

/// A house the headless scenario adds after the load gets a matrix row, as
/// a launch's houses do, instead of every question about it going to the
/// graph by name: the load has already built the matrix.
#[test]
#[ignore = "slow; CI runs it"]
fn a_house_added_after_the_load_gets_a_matrix_row() {
    let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut scene = crate::headless_scenario::load(&retail, "XMP03T4.MAP", 0x1269)
        .expect("physical AnyTown Battle scenario");
    let has_row = |sim: &Simulation, id| {
        let matrix = sim.house_alliances.matrix(&sim.interner);
        matrix.is_some_and(|matrix| matrix.row(id).is_some())
    };
    let local = scene.sim().session.current_house().expect("local house");
    assert!(has_row(scene.sim(), local));
    assert!(
        scene.sim().interner.get("Late").is_none(),
        "a name the load never interned"
    );
    let late = scene.add_human_house("Late", crate::skirmish_launch::LaunchCountry::Yuri);
    assert!(has_row(scene.sim(), late));
}

/// MakeEnemy adds the anger first (`0x004F9FDD`), while the house is still
/// an ally the rescan skips, then breaks both sides (`0x004FA020`,
/// `0x004FA094`). The next call finds no alliance and names the enemy.
#[test]
fn make_enemy_angers_before_it_breaks_both_sides() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("Computer1", "Russians", false),
            ("Computer2", "Russians", false),
        ],
    );
    let both = HouseAllianceMap::from([
        ("COMPUTER1".to_string(), set(&["Computer2"])),
        ("COMPUTER2".to_string(), set(&["Computer1"])),
    ]);
    sim.install_house_alliances(
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(both),
        &rules,
    );
    let (first, second) = (ids[1], ids[2]);
    make_enemy(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        first,
        second,
        &rules,
        &mut FrameEffects::default(),
        false,
    );
    assert_eq!(allies(&sim, "Computer1"), set(&[]));
    assert_eq!(allies(&sim, "Computer2"), set(&[]));
    assert_eq!(sim.houses[&first].grudge_scores().get(&second), Some(&1));
    assert_eq!(sim.houses[&first].enemy_house(), None);
    assert!(sim.houses[&second].grudge_scores().is_empty());

    make_enemy(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        first,
        second,
        &rules,
        &mut FrameEffects::default(),
        false,
    );
    assert_eq!(sim.houses[&first].grudge_scores().get(&second), Some(&2));
    assert_eq!(sim.houses[&first].enemy_house(), Some(second));
}

/// TAction30's 0x0050C210 can call ComputerParanoid before clearing placement
/// scope. CanAlly 0x005015A1 admits that scope before defeated/count gates, while
/// MakeAlly 0x004F9C31 skips its live target/Paranoid tail. Initial saved-Allies
/// metadata and native GameMode 4 remain outside the current model.
#[test]
fn initial_scope_allies_keep_targets_and_can_ally_without_a_remaining_enemy() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("Computer1", "Russians", false),
            ("Computer2", "Russians", false),
        ],
    );
    let first = sim
        .spawn_object_at_height("TANK", "Computer1", 10, 10, 0, 0, &rules)
        .unwrap();
    let second = sim
        .spawn_object_at_height("TANK", "Computer2", 12, 10, 0, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(first)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(second)));
    sim.with_object_placement_scope(|sim| {
        paranoid(sim, &rules);
        assert!(sim.object_placement_scope_active());
    });
    assert!(!sim.object_placement_scope_active());
    assert_eq!(allies(&sim, "Computer1"), set(&["Computer2"]));
    assert_eq!(allies(&sim, "Computer2"), set(&["Computer1"]));
    assert_eq!(
        sim.substrate
            .entities
            .get(first)
            .unwrap()
            .attack_target
            .target(),
        Some(TargetKind::Entity(second))
    );
    sim.with_object_placement_scope(|sim| {
        make_enemy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &mut sim.house_alliances,
            &mut sim.sound_events,
            &sim.projectiles,
            &sim.team_script_vm,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            ids[0],
            ids[1],
            &rules,
            &mut FrameEffects::default(),
            false,
        )
    });
    assert!(allies(&sim, "Computer1").is_empty());
    assert!(allies(&sim, "Computer2").is_empty());
}

/// The ALLY event (`EventClass::Execute 0x004C6DEE`) toggles on the sender's
/// mask with the announcement: MakeAlly sets one side, the reply makes it
/// mutual, and a second toggle breaks both. Every step is a human line; the
/// voice follows the local House (`0x004F9E01..0x004F9F35`,
/// `0x004FA186..0x004FA1D5`).
#[test]
fn the_ally_event_toggles_and_announces_for_the_local_house() {
    use crate::sim::world::{AllianceEva, SimSoundEvent};
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("A", "Americans", true),
            ("B", "Russians", true),
            ("C", "Russians", true),
        ],
    );
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
    let announced = |sim: &mut Simulation, local: usize, sender: &str, index: i32| {
        sim.session.set_current_house_for_test(Some(ids[local]));
        sim.sound_events.clear_for_test();
        assert!(sim.apply_command(
            sender,
            &crate::sim::command::Command::Ally { house_index: index },
            Some(&rules),
        ));
        sim.sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::AllianceChanged {
                    owner,
                    other,
                    formed,
                    line,
                    eva,
                } => Some((*owner, *other, *formed, *line, *eva)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (a, b) = (ids[0], ids[1]);
    assert_eq!(
        announced(&mut sim, 0, "A", 1),
        [(a, b, true, true, Some(AllianceEva::Requesting))]
    );
    assert_eq!(allies(&sim, "A"), set(&["B"]));
    assert_eq!(allies(&sim, "B"), set(&[]));
    // C, a third party, hears the mutual alliance as an enemy one.
    assert_eq!(
        announced(&mut sim, 2, "B", 0),
        [(b, a, true, true, Some(AllianceEva::EnemyFormed))]
    );
    assert_eq!(allies(&sim, "B"), set(&["A"]));
    assert_eq!(
        announced(&mut sim, 1, "A", 1),
        [(a, b, false, true, Some(AllianceEva::Broken))],
        "breaking clears both sides"
    );
    assert_eq!(allies(&sim, "A"), set(&[]));
    assert_eq!(allies(&sim, "B"), set(&[]));
    // Asked by B, A hears the request; a mutual reply is Formed for A.
    assert_eq!(
        announced(&mut sim, 0, "B", 0),
        [(b, a, true, true, Some(AllianceEva::Requested))]
    );
    assert_eq!(
        announced(&mut sim, 0, "A", 1),
        [(a, b, true, true, Some(AllianceEva::Formed))]
    );
}

/// Without the announcement (Paranoid, triggers) a human sender still gets
/// the line and no voice; a computer sender gets neither.
#[test]
fn only_a_human_sender_prints_the_alliance_line() {
    use crate::sim::world::SimSoundEvent;
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("Computer1", "Russians", false),
            ("Computer2", "Russians", false),
        ],
    );
    sim.session.set_current_house_for_test(Some(ids[0]));
    make_ally(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        ids[0],
        ids[1],
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    make_ally(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        ids[1],
        ids[2],
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    let lines: Vec<_> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::AllianceChanged {
                owner, line, eva, ..
            } => Some((*owner, *line, *eva)),
            _ => None,
        })
        .collect();
    assert_eq!(lines, [(ids[0], true, None)]);
}

#[test]
fn squad_alliances_ally_each_clan_list_and_fix_the_alliances() {
    // Apply_Squad_Alliances 0x0069B170: GameMode 4, both lists nonempty;
    // each entry gathers the human Houses whose +0x15FF4 matches it under
    // _stricmp, every pair in a list allies, and FixedAlliance is set.
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("A", "Americans", true),
            ("B", "Russians", true),
            ("C", "Americans", true),
            ("D", "Russians", true),
            ("E", "Americans", false),
        ],
    );
    for (id, name) in ids.iter().zip(["Ann", "Bob", "Cid", "Dee", "Ann"]) {
        sim.houses
            .get_mut(id)
            .unwrap()
            .initialize_scenario_name(name);
    }
    sim.session.install_wol_start(
        2,
        [
            vec!["ann".into(), "CID".into()],
            vec!["Bob".into(), "Dee".into()],
        ],
    );
    // Outside GameMode 4 nothing happens.
    sim.apply_squad_alliances(&rules, None);
    assert!(allies(&sim, "A").is_empty() && !sim.session.fixed_alliance());
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
    sim.apply_squad_alliances(&rules, None);
    assert_eq!(allies(&sim, "A"), set(&["C"]));
    assert_eq!(allies(&sim, "C"), set(&["A"]));
    assert_eq!(allies(&sim, "B"), set(&["D"]));
    // The computer named like a list entry is not human.
    assert!(allies(&sim, "E").is_empty());
    assert!(sim.session.fixed_alliance() && sim.session.wol_tournament_game());

    // One empty list: the flag is cleared and nobody allies.
    let (mut sim, _) = sim_with(&rules, &[("A", "Americans", true)]);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
    sim.session.set_fixed_alliance(true);
    sim.session
        .install_wol_start(2, [vec!["Ann".into()], Vec::new()]);
    sim.apply_squad_alliances(&rules, None);
    assert!(!sim.session.fixed_alliance());
}

/// A 120-player match allies more than 64 houses (Computer_Paranoid). The
/// matrix still covers them, beyond a single `u64` mask, and answers as the
/// graph does by name; before, it was never built for them, so every
/// question went to the graph by name.
#[test]
fn the_ally_matrix_covers_more_than_64_houses() {
    let rules = rules();
    let (mut sim, _) = sim_with(&rules, &[("Player", "Americans", true)]);
    let names: Vec<String> = (0..70).map(|index| format!("Computer{index:02}")).collect();
    let ring = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let next = &names[(index + 1) % names.len()];
            (name.to_ascii_uppercase(), set(&[next.as_str()]))
        })
        .collect();
    sim.install_house_alliances(
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(ring),
        &rules,
    );
    let ids: Vec<InternedId> = names.iter().map(|name| sim.interner.intern(name)).collect();
    assert!(
        sim.house_alliances.matrix(&sim.interner).is_some(),
        "70 houses get a matrix"
    );
    let alliances = &sim.house_alliances;
    assert!(alliances.is_allied(&sim.interner, ids[63], ids[64]));
    assert!(!alliances.is_allied(&sim.interner, ids[64], ids[63]));
    assert!(alliances.is_allied(&sim.interner, ids[68], ids[69]));
    assert!(alliances.is_allied(&sim.interner, ids[69], ids[0]));
    assert!(!alliances.is_allied(&sim.interner, ids[0], ids[69]));
}

#[test]
fn a_large_sparse_graph_uses_by_name_alliances() {
    let targets = (0..4096).map(|n| format!("ALLY{n}")).collect();
    let alliances = super::HouseAlliances::new([("OWNER".to_owned(), targets)].into());
    let mut names = crate::sim::intern::StringInterner::default();
    let owner = names.intern("Owner");
    let ally = names.intern("Ally4095");
    assert!(alliances.is_allied(&names, owner, ally));
    assert!(!alliances.is_allied(&names, ally, owner));
    assert!(
        alliances.matrix(&names).is_none(),
        "a sparse graph needs no large bitmap"
    );
}
