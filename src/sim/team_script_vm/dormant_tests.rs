//! The world's stand-in roster against the team scripts' own: what a world
//! saves and hashes does not depend on whether the scripts were attached
//! while no team lived, and a save's teams pass through a world without them.

use std::hash::Hasher;

use crate::rules::ini_parser::IniFile;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::house_state::HouseState;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::teams::DormantTeams;
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids};

fn rules() -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nTechLevel=1\n",
    ))
    .unwrap()
}

/// Two AI triggers of different initial weights.
fn registry() -> TeamAiIniRegistry {
    let fixed = IniFile::from_str(&format!(
        "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n0=5,1\n\
         [TaskForces]\n0=F\n[F]\n0=1,E1\n\
         [AITriggerTypes]\n\
         A=Guard,TT,<all>,0,-1,<none>,{0},40,10,60,0,0,1,0,<none>,1,0,0\n\
         B=Strike,TT,<all>,0,-1,<none>,{0},75,10,90,0,0,1,0,<none>,1,0,0\n",
        "00".repeat(32)
    ));
    TeamAiIniRegistry::from_sources(&fixed, &IniFile::from_str(""), RulePolicy::stock_campaign())
}

/// A world with the AI triggers installed; the team scripts are attached
/// before that, after it, or not at all.
fn world(rules: &RuleSet, attach_first: bool, attach_last: bool) -> Simulation {
    let mut sim = Simulation::with_seed(0xD0E5);
    if attach_first {
        super::attach(&mut sim);
    }
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    sim.resolve_type_handles(rules);
    sim.install_team_ai_registry(&registry(), rules);
    if attach_last {
        super::attach(&mut sim);
    }
    sim
}

/// `sim` as a test of the stand-in runs it: without the scripts on purpose.
fn on_purpose(mut sim: Simulation) -> Simulation {
    sim.team_script_vm_mut()
        .as_any_mut()
        .downcast_mut::<DormantTeams>()
        .expect("the stand-in")
        .run_without_scripts_for_test();
    sim
}

fn stands_in(sim: &Simulation) -> bool {
    sim.team_script_vm().as_any().is::<DormantTeams>()
}

/// Whether the stand-in of `sim` reported team work without the scripts.
fn reported(sim: &Simulation) -> bool {
    sim.team_script_vm()
        .as_any()
        .downcast_ref::<DormantTeams>()
        .unwrap()
        .reported_for_test()
}

fn roster_hash(sim: &Simulation) -> u64 {
    let mut hasher = crate::util::state_hasher::FrameHasher::new();
    sim.team_script_vm().hash_state(0, &mut hasher);
    hasher.finish()
}

#[test]
fn a_new_world_saves_and_hashes_the_same_with_and_without_the_scripts() {
    crate::test_fixture::on_game_stack(
        a_new_world_saves_and_hashes_the_same_with_and_without_the_scripts_body,
    );
}

fn a_new_world_saves_and_hashes_the_same_with_and_without_the_scripts_body() {
    let rules = rules();
    let without = on_purpose(world(&rules, false, false));
    let early = world(&rules, true, false);
    let late = world(&rules, false, true);
    assert!(stands_in(&without) && !stands_in(&early) && !stands_in(&late));
    assert_eq!(late.team_script_vm().definitions().registry_counts().3, 2);

    assert!(!reported(&without));
    let saved = without.team_script_vm().saved().unwrap();
    assert_eq!(
        saved,
        early.team_script_vm().saved().unwrap(),
        "each AI trigger starts at its initial weight"
    );
    assert_eq!(saved, late.team_script_vm().saved().unwrap());

    assert_eq!(roster_hash(&without), roster_hash(&early));
    assert_eq!(roster_hash(&without), roster_hash(&late));
    assert_eq!(without.state_hash(), early.state_hash());
    assert_eq!(without.state_hash(), late.state_hash());

    let bytes = GameSnapshot::save(&without, 0, 0, "teams", 0);
    assert_eq!(bytes, GameSnapshot::save(&early, 0, 0, "teams", 0));
    assert_eq!(bytes, GameSnapshot::save(&late, 0, 0, "teams", 0));
    let new_world_hash = roster_hash(&without);

    // The scripts run a computer house's team creation the same whether they
    // were attached before the definitions or after them; without them it
    // does not run.
    let mut worlds = [early, late, without];
    for sim in &mut worlds {
        let owner = sim.interner_mut_for_test().intern("Computer");
        let mut house = HouseState::new(owner, 0, None, false, 0, 10);
        house.set_ai_triggers_active_for_test(true);
        sim.houses_mut_for_test().register(house);
        for _ in 0..40 {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
        }
    }
    let [early, late, without] = worlds;
    assert_eq!(early.state_hash(), late.state_hash());
    assert_eq!(
        early.team_script_vm().saved().unwrap(),
        late.team_script_vm().saved().unwrap()
    );
    assert_ne!(early.state_hash(), without.state_hash());
    assert!(reported(&without));

    // A saved new world is a new world again once read, with or without the
    // scripts.
    let mut read = GameSnapshot::load(&bytes).unwrap().sim;
    assert!(stands_in(&read));
    assert_eq!(roster_hash(&read), new_world_hash);
    super::attach(&mut read);
    assert!(!stands_in(&read));
    assert_eq!(roster_hash(&read), new_world_hash);
    assert_eq!(read.team_script_vm().saved().unwrap(), saved);
}

#[test]
fn a_saves_live_team_passes_through_a_world_without_the_scripts() {
    crate::test_fixture::on_game_stack(
        a_saves_live_team_passes_through_a_world_without_the_scripts_body,
    );
}

fn a_saves_live_team_passes_through_a_world_without_the_scripts_body() {
    let rules = rules();
    let mut original = world(&rules, true, false);
    let member = original
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let team = super::join_team_for_test(&mut original, &[member], false, false);
    let saved = original.team_script_vm().saved().unwrap();
    let bytes = GameSnapshot::save(&original, 0, 0, "teams", 0);

    // Read without the scripts: the team is kept as saved and saved back,
    // and no roster question sees it.
    let mut loaded = on_purpose(GameSnapshot::load(&bytes).unwrap().sim);
    assert!(stands_in(&loaded));
    assert_eq!(loaded.team_script_vm().team_of(member), None);
    assert_eq!(loaded.team_script_vm().saved().unwrap(), saved);
    // It saves what the same world saves once the scripts hold its teams.
    let mut taken_over = GameSnapshot::load(&bytes).unwrap().sim;
    super::attach(&mut taken_over);
    assert_eq!(
        GameSnapshot::save(&loaded, 0, 0, "teams", 0),
        GameSnapshot::save(&taken_over, 0, 0, "teams", 0)
    );
    // Only the scripts know what a save's teams hash as: here it is not what
    // a new world's do, so a peer without the scripts cannot agree with one
    // that has them.
    assert_ne!(
        roster_hash(&loaded),
        roster_hash(&world(&rules, false, false))
    );
    assert_ne!(roster_hash(&loaded), roster_hash(&original));
    // The frame's team pass has teams to run and no scripts: reported.
    assert!(!reported(&loaded));
    loaded.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    assert!(reported(&loaded));

    // The scripts take the team over as it was saved.
    super::attach(&mut loaded);
    assert!(!stands_in(&loaded));
    assert_eq!(loaded.team_script_vm().team_of(member), Some(team));
    assert_eq!(loaded.team_script_vm().saved().unwrap(), saved);
    assert_eq!(roster_hash(&loaded), roster_hash(&original));
}

/// The Phobos team-script writer added wait-without-target state to
/// `TeamScriptState` without a history entry. A live team from the
/// AlternateFLH writer reads that state as its defaults after a full snapshot
/// migration.
#[test]
fn old_phobos_team_saves_restore_wait_without_target_defaults() {
    crate::test_fixture::on_game_stack(
        old_phobos_team_saves_restore_wait_without_target_defaults_body,
    );
}

fn old_phobos_team_saves_restore_wait_without_target_defaults_body() {
    use super::TeamRosterVmForTest;
    use crate::sim::snapshot::migration::migrate;
    use crate::sim::snapshot::{GameSnapshot, storage};
    use crate::sim::teams::SavedTeams;
    use crate::util::save_codec;

    let fixture = "tools/save_compatibility/fixtures/v0.4.9-units.sav";
    let mut current = storage::decode(crate::test_fixture::bytes(fixture)).unwrap();
    migrate(&mut current).unwrap();
    let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
    let member = snapshot
        .sim
        .entities()
        .ids_of_categories(|category| category.is_foot())
        .into_iter()
        .next()
        .expect("fixture holds a foot unit");
    let team_id = super::join_team_for_test(&mut snapshot.sim, &[member], false, false);
    let expected = snapshot.sim.team_script_vm().saved().unwrap();
    assert_ne!(expected, SavedTeams::default());

    const PHOBOS_ALTERNATE_FLH: u32 = 0x9F61_3D16;
    let missing: &'static [(&'static str, &'static [&'static str])] = &[(
        "TeamScriptState",
        &[
            "phobos_wait_no_target_attempts",
            "phobos_wait_no_target_counter",
            "phobos_wait_no_target_timer",
            "phobos_attack_item",
            "phobos_last_kill_was_team_target",
            "phobos_move_close_enough",
            "phobos_move_mission_end_mode",
        ],
    )];
    let mut old = snapshot
        .serialize_previous_for_test(PHOBOS_ALTERNATE_FLH, missing)
        .unwrap()
        .expect("the AlternateFLH writer");
    migrate(&mut old).unwrap();
    let mut converted = GameSnapshot::load_with_resources(&old).unwrap();
    assert_eq!(
        converted.sim.team_script_vm().saved().unwrap(),
        expected,
        "a live team's old record keeps its defaults through migration"
    );

    super::attach(&mut converted.sim);
    let state = converted
        .sim
        .team_script_vm()
        .vm_for_test()
        .team(team_id)
        .expect("the live team restores");
    assert_eq!(state.phobos_wait_no_target_attempts_for_test(), 0);
    assert_eq!(state.phobos_wait_no_target_counter_for_test(), 0);
    assert_eq!(state.phobos_attack_item_for_test(), None);
    assert_eq!(state.phobos_move_mission_end_mode_for_test(), 0);
}
