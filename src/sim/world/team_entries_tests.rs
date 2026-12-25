//! A world whose team scripts are missing, or refuse its saved teams.

use crate::rules::ini_parser::IniFile;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::drivers::{SimDrivers, TeamDriver};
use crate::sim::house_state::HouseState;
use crate::sim::snapshot::SnapshotRestoreError;
use crate::sim::teams::DormantTeams;
use crate::sim::world::{FrameEffects, Simulation};

/// Team scripts that refuse every world's teams. None of their passes may
/// run: each would read a roster that is not theirs.
static REFUSING: TeamDriver = TeamDriver {
    roster: |_, _| Err(<crate::util::save_codec::Error as serde::de::Error>::custom("refused")),
    team_pass: |_, _, _, _| panic!("a team pass without the scripts' roster"),
    team_creation: |_, _, _, _| panic!("team creation without the scripts' roster"),
    reinforcements: |_, _, _, _, _, _| panic!("reinforcements without the scripts' roster"),
    chrono_reinforcements: |_, _, _, _, _, _| panic!("reinforcements without the scripts' roster"),
    dropship_transport: |_, _, _, _, _, _, _, _| panic!("a dropship without the scripts' roster"),
    chrono_arrival: |_, _, _, _, _, _, _| panic!("a loadout without the scripts' roster"),
};

fn reported(sim: &Simulation) -> bool {
    DormantTeams::of(&*sim.team_script_vm)
        .unwrap()
        .reported_for_test()
}

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nTechLevel=1\n",
    ))
    .unwrap()
}

#[test]
fn scripts_that_refuse_the_teams_never_run_and_the_restore_refuses_the_save() {
    let rules = rules();
    let mut sim = Simulation::with_seed(7);
    let owner = sim.interner.intern("Computer");
    let team_type = sim.interner.intern("TT");
    sim.attach_drivers(SimDrivers {
        commander: None,
        ext: None,
        teams: Some(&REFUSING),
    });

    let mut effects = FrameEffects::default();
    sim.run_team_ai_pass(&rules, None, &mut effects);
    sim.run_team_creation(owner, &rules, &mut effects);
    // Neither is work for the scripts in a world with no team, no computer
    // house and no AI trigger: nothing was reported.
    assert!(!reported(&sim));

    // A trigger's reinforcement team is: it does not arrive, and the world
    // says so once.
    assert_eq!(
        sim.team_reinforcements(false, team_type, 0, &rules, None, &mut effects),
        (false, None)
    );
    assert!(reported(&sim));
    assert_eq!(
        sim.team_reinforcements(true, team_type, 0, &rules, None, &mut effects),
        (false, None)
    );

    let refusal = sim.restore_after_snapshot_load().unwrap_err();
    assert!(matches!(
        refusal,
        SnapshotRestoreError::InvalidTeamState { .. }
    ));
    assert!(refusal.to_string().starts_with("this save is damaged"));
}

#[test]
fn a_world_without_team_scripts_restores_and_brings_no_team() {
    let rules = rules();
    let mut sim = Simulation::with_seed(7);
    let team_type = sim.interner.intern("TT");
    sim.restore_after_snapshot_load().unwrap();
    let mut effects = FrameEffects::default();
    sim.run_team_ai_pass(&rules, None, &mut effects);
    assert!(!reported(&sim));
    assert_eq!(sim.trigger_create_team(team_type, &rules), None);
    assert!(reported(&sim));
}

#[test]
fn a_computer_house_due_to_form_teams_without_the_scripts_is_reported() {
    let rules = rules();
    let mut sim = Simulation::with_seed(7);
    let fixed = IniFile::from_str(&format!(
        "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n0=5,1\n\
         [TaskForces]\n0=F\n[F]\n0=1,E1\n\
         [AITriggerTypes]\nA=Guard,TT,<all>,0,-1,<none>,{},40,10,60,0,0,1,0,<none>,1,0,0\n",
        "00".repeat(32)
    ));
    let registry = TeamAiIniRegistry::from_sources(
        &fixed,
        &IniFile::from_str(""),
        RulePolicy::stock_campaign(),
    );
    let owner = sim.interner.intern("Computer");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    // Its team timer has run out.
    sim.restart_house_team_creation(owner, 0, 0);
    let mut effects = FrameEffects::default();

    // No AI trigger to choose from: the scripts would form no team.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_ai_triggers_active_for_test(true);
    sim.run_team_creation(owner, &rules, &mut effects);
    assert!(!reported(&sim));

    sim.install_team_ai_registry(&registry, &rules);
    assert_eq!(sim.team_script_vm.definitions().registry_counts().3, 1);
    // The house's AI triggers are switched off.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_ai_triggers_active_for_test(false);
    sim.run_team_creation(owner, &rules, &mut effects);
    assert!(!reported(&sim));

    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_ai_triggers_active_for_test(true);
    sim.run_team_creation(owner, &rules, &mut effects);
    assert!(reported(&sim));
}
