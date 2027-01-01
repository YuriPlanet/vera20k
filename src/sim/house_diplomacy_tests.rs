//! Rust regression tests of the live diplomacy through its production owner.
//! Expected graphs, anger and target drops follow the instruction reading of
//! CanAlly (`0x00501540`), MakeAlly (`0x004F9B70`), MakeEnemy (`0x004F9F90`)
//! and Computer_Paranoid (`0x00501640`); no native execution backs them.

use std::collections::BTreeSet;

use crate::map::houses::HouseAllianceMap;
use crate::map::houses::HouseRoster;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::house_diplomacy::apply_squad_alliances;
use crate::sim::house_diplomacy::computer_paranoid;
use crate::sim::house_diplomacy::make_ally;
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::world::fog_viewers;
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
        &*sim.team_script_vm,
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

/// Original RA2's gate (game.exe `0x004EC5E0..0x004EC602`) is Yuri's
/// Revenge's: Cooperative's vt+4 or Rules `AlliesAllowed=`, which Free For
/// All turns off and Battle on.
#[test]
fn ra2_computer_paranoid_needs_allies_allowed() {
    let mut rules = rules();
    rules.set_ra2_for_test(true);
    let houses = [
        ("Player", "Americans", true),
        ("Computer1", "Russians", false),
        ("Computer2", "Russians", false),
    ];
    for allies_allowed in [false, true] {
        rules.general.allies_allowed = allies_allowed;
        let (mut sim, ids) = sim_with(&rules, &houses);
        paranoid(&mut sim, &rules);
        assert_eq!(
            allies(&sim, "Computer1") == set(&["Computer2"]),
            allies_allowed,
            "AlliesAllowed={allies_allowed}"
        );
        assert_eq!(
            sim.houses[&ids[1]].enemy_house(),
            allies_allowed.then_some(ids[0])
        );
    }
}

/// VERA's RA2 Mode lobby has teams, which game.exe's lacks: a computer
/// slot on a team closes the gate as in Yuri's Revenge
/// (`0x00501668..0x00501675`), so a computer on the human's team stays its
/// ally and the other computer its enemy.
#[test]
fn ra2_a_computer_on_the_humans_team_stays_its_ally() {
    use crate::sim::scenario_bootstrap::{
        NormalizedSkirmishSlot, launch_alliance_map, populate_launch_houses,
    };
    use crate::skirmish_launch::{LaunchCountry, LaunchStartPosition, LaunchTeam};
    let mut rules = rules();
    rules.set_ra2_for_test(true);
    let slot = |name: &str, human, team| NormalizedSkirmishSlot {
        owner_name: name.to_string(),
        country: LaunchCountry::from_country_index(if human { 0 } else { 1 }),
        color_index: 0,
        start_position: LaunchStartPosition::Auto,
        team: LaunchTeam::Team(team),
        is_human: human,
        observer: false,
        controllers: Vec::new(),
        handle: None,
        difficulty: crate::sim::house_state::HouseDifficulty::Normal,
        commander: None,
        ai_profile: crate::rules::vera_ai::AiProfile::Vera,
        previous_vera: false,
        bot_seat: false,
        starting_credits: 10_000,
    };
    let mut sim = Simulation::with_seed(9);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let slots = [
        slot("Player", true, 0),
        slot("Computer1", false, 0),
        slot("Computer2", false, 1),
    ];
    populate_launch_houses(&mut sim, &slots, &rules);
    // The launch's team alliances (`apply_skirmish_launch_alliances`).
    let alliances = launch_alliance_map(&slots, sim.session.rule_policy());
    sim.install_house_alliances(
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(alliances),
        &rules,
    );
    paranoid(&mut sim, &rules);
    assert_eq!(allies(&sim, "Player"), set(&["Computer1"]));
    assert_eq!(allies(&sim, "Computer1"), set(&["Player"]));
    assert!(allies(&sim, "Computer2").is_empty());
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
        ai_profile: crate::rules::vera_ai::AiProfile::Vera,
        previous_vera: false,
        bot_seat: false,
        starting_credits: 10_000,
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
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(target)));
    };
    aim(&mut sim, first, second);
    aim(&mut sim, second, player);
    paranoid(&mut sim, &rules);
    let target = |id| sim.substrate.entities.attack_target_of(id);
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
        &*sim.team_script_vm,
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
        &*sim.team_script_vm,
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
        &*sim.team_script_vm,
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
        sim.house_alliances.matrix_built_for_test(),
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
        &*sim.team_script_vm,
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
        copy.matrix_built_for_test(),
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
        &*sim.team_script_vm,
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
        &*sim.team_script_vm,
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
        &*sim.team_script_vm,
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
        &*sim.team_script_vm,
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

/// `Apply_Squad_Alliances` (0x0069B170) runs while Read_Scenario holds
/// ScenarioInit, but its GameMode 4 pairs still take Make_Ally's live tail
/// (`0x004F9C1F..0x004F9C28` skips the initialization bypass). The squad's
/// humans ally, and the computer turns on them.
#[test]
fn wol_squad_alliances_run_make_ally_live_tail_inside_scenario_init() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("A", "Americans", true),
            ("B", "Americans", true),
            ("C", "Russians", false),
        ],
    );
    for (id, name) in ids.iter().zip(["Ann", "Bob", "Cid"]) {
        sim.houses
            .get_mut(id)
            .unwrap()
            .initialize_scenario_name(name);
    }
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
    sim.session
        .install_wol_start(2, [vec!["Ann".into(), "Bob".into()], vec!["Cid".into()]]);
    sim.with_object_placement_scope(|sim| {
        apply_squad_alliances(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &mut sim.session,
            &sim.object_placement_scope,
            &mut sim.fog,
            &mut sim.house_alliances,
            &mut sim.sound_events,
            &sim.projectiles,
            &*sim.team_script_vm,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            None,
        );
    });

    assert_eq!(allies(&sim, "A"), set(&["B"]));
    assert_eq!(allies(&sim, "B"), set(&["A"]));
    // Make_Ally's live tail reached Computer_Paranoid for both humans; each
    // pair direction runs it once.
    assert_eq!(sim.houses[&ids[2]].grudge_scores().get(&ids[0]), Some(&2));
    assert_eq!(sim.houses[&ids[2]].grudge_scores().get(&ids[1]), Some(&2));
}

/// The production post-map call must hold ScenarioInit around the WOL squad
/// pass. A defeated second squad member is refused by Can_Ally's live
/// remaining-enemy gate, but admitted by its ScenarioInit arm.
#[test]
fn wol_squad_alliances_in_production_finalize_see_scenario_init() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("A", "Americans", true),
            ("B", "Americans", true),
            ("C", "Neutral", false),
        ],
    );
    for (id, name) in ids.iter().zip(["Ann", "Bob", "Cid"]) {
        sim.houses
            .get_mut(id)
            .unwrap()
            .initialize_scenario_name(name);
    }
    sim.houses
        .get_mut(&ids[1])
        .unwrap()
        .set_is_defeated_for_test(true);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
    sim.session
        .install_wol_start(2, [vec!["Ann".into(), "Bob".into()], vec!["Cid".into()]]);

    let roster = HouseRoster::default();
    let input = crate::sim::scenario_post_map::ScenarioPostMapInput {
        map_width: 0,
        map_height: 0,
        fill_silos: false,
        rules: &rules,
        overlay_registry: rules.overlay_registry(),
        house_roster: &roster,
        construction_rules: sim.session.rule_policy(),
        skirmish_session: None,
        campaign_map: None,
        stage_home_global: None,
    };
    sim.finalize_scenario_post_map(input)
        .expect("post-map initialization");

    assert_eq!(allies(&sim, "A"), set(&["B"]));
    assert_eq!(allies(&sim, "B"), set(&["A"]));
}

#[test]
fn asker_allies_matches_house_alliances_across_ffa_asymmetric_and_unindexed_houses() {
    let mut interner = crate::sim::intern::StringInterner::new();
    let a = interner.intern("HouseA");
    let b = interner.intern("HouseB");
    let c = interner.intern("HouseC");
    let unindexed = interner.intern("HouseLate");

    // Empty / FFA: every house allies only itself (`NO_ROW` fast path).
    let alliances =
        crate::sim::house_diplomacy::HouseAlliances::new(std::collections::BTreeMap::new());
    for asker in [a, b, c, unindexed] {
        let view = alliances.asker_allies(&interner, asker);
        for other in [a, b, c, unindexed] {
            assert_eq!(
                view.is_allied(other),
                alliances.is_allied(&interner, asker, other),
                "FFA asker={asker:?} other={other:?}"
            );
        }
    }

    // One-way / asymmetric alliance: A allies B, B does not ally A, C has no row.
    let mut graph: std::collections::BTreeMap<String, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    graph.insert(
        crate::map::houses::normalize_house_name("HouseA"),
        BTreeSet::from([crate::map::houses::normalize_house_name("HouseB")]),
    );
    let alliances = crate::sim::house_diplomacy::HouseAlliances::new(graph);
    // Warm the lazy matrix before interning an extra house to also exercise
    // unindexed `other` lookups against a built matrix.
    assert!(alliances.is_allied(&interner, a, b));
    let late_after_rebuild = interner.intern("HousePostRebuild");
    for asker in [a, b, c, unindexed, late_after_rebuild] {
        let view = alliances.asker_allies(&interner, asker);
        for other in [a, b, c, unindexed, late_after_rebuild] {
            assert_eq!(
                view.is_allied(other),
                alliances.is_allied(&interner, asker, other),
                "asymmetric asker={asker:?} other={other:?}"
            );
        }
    }
    assert!(alliances.asker_allies(&interner, a).is_allied(b));
    assert!(!alliances.asker_allies(&interner, b).is_allied(a));
    assert!(!alliances.asker_allies(&interner, c).is_allied(a));

    // Mismatched-interner fallback to `by_name`.
    let mut other_interner = crate::sim::intern::StringInterner::new();
    let oa = other_interner.intern("HouseA");
    let ob = other_interner.intern("HouseB");
    let oc = other_interner.intern("HouseC");
    for asker in [oa, ob, oc] {
        let view = alliances.asker_allies(&other_interner, asker);
        for other in [oa, ob, oc] {
            assert_eq!(
                view.is_allied(other),
                alliances.is_allied(&other_interner, asker, other),
                "fallback asker={asker:?} other={other:?}"
            );
        }
    }

    // Multi-word (> 64 houses) matrix: verify both all-zero (`Some(0)`) and
    // multi-word (`None`) rows match `HouseAlliances::is_allied` across all words.
    let mut big_interner = crate::sim::intern::StringInterner::new();
    let big_ids: Vec<_> = (0..70)
        .map(|i| big_interner.intern(&format!("BigHouse{i:02}")))
        .collect();
    let mut big_graph: std::collections::BTreeMap<String, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for i in 0..69 {
        big_graph.insert(
            crate::map::houses::normalize_house_name(&format!("BigHouse{i:02}")),
            BTreeSet::from([crate::map::houses::normalize_house_name(&format!(
                "BigHouse{:02}",
                i + 1
            ))]),
        );
    }
    let big_alliances = crate::sim::house_diplomacy::HouseAlliances::new(big_graph);
    assert!(big_alliances.is_allied(&big_interner, big_ids[0], big_ids[1]));
    let big_late = big_interner.intern("BigHouseLate");
    for &asker in &[big_ids[0], big_ids[63], big_ids[64], big_ids[69], big_late] {
        let view = big_alliances.asker_allies(&big_interner, asker);
        for &other in &[
            big_ids[0],
            big_ids[1],
            big_ids[64],
            big_ids[65],
            big_ids[69],
            big_late,
        ] {
            assert_eq!(
                view.is_allied(other),
                big_alliances.is_allied(&big_interner, asker, other),
                "multi-word asker={asker:?} other={other:?}"
            );
        }
    }
}

#[test]
fn repeated_scenario_house_names_keep_separate_diplomacy_and_paranoid_groups() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("GDI", "Russians", false),
            ("\0HOUSE:1:GDI", "Russians", false),
            ("Nod", "Russians", false),
        ],
    );
    sim.houses
        .get_mut(&ids[2])
        .unwrap()
        .initialize_scenario_name("GDI");

    assert_eq!(
        super::maps_keyed_like(&sim.interner, &sim.houses, ids[1]),
        BTreeSet::from([ids[1]])
    );
    assert_eq!(
        super::maps_keyed_like(&sim.interner, &sim.houses, ids[2]),
        BTreeSet::from([ids[2]])
    );

    paranoid(&mut sim, &rules);
    assert_eq!(allies(&sim, "Player"), set(&[]));
    assert_eq!(allies(&sim, "GDI"), set(&["\0HOUSE:1:GDI", "NOD"]));
    assert_eq!(allies(&sim, "\0HOUSE:1:GDI"), set(&["GDI", "NOD"]));
    assert_eq!(allies(&sim, "NOD"), set(&["GDI", "\0HOUSE:1:GDI"]));
    for id in &ids[1..=2] {
        assert_eq!(sim.houses[id].grudge_scores().get(&ids[0]), Some(&1));
        assert_eq!(sim.houses[id].enemy_house(), Some(ids[0]));
    }
}

#[test]
fn make_ally_keys_repeated_scenario_houses_by_internal_identity() {
    let rules = rules();
    let (mut sim, ids) = sim_with(
        &rules,
        &[
            ("Player", "Americans", true),
            ("GDI", "Americans", false),
            ("\0HOUSE:1:GDI", "Americans", false),
            ("Nod", "Russians", false),
        ],
    );
    sim.houses
        .get_mut(&ids[2])
        .unwrap()
        .initialize_scenario_name("GDI");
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
        &*sim.team_script_vm,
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
    assert_eq!(allies(&sim, "GDI"), set(&["\0HOUSE:1:GDI"]));
    assert_eq!(allies(&sim, "\0HOUSE:1:GDI"), set(&[]));
    assert_eq!(allies(&sim, "NOD"), set(&[]));
    assert_eq!(allies(&sim, "PLAYER"), set(&[]));
}
