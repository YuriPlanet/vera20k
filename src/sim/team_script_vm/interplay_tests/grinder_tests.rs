//! Team-script tests moved from `sim/grinder_tests.rs`.

use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::MissionType;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::team_script_vm::{TeamScriptAction, TeamScriptDefinition};
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

fn fixture() -> (Simulation, RuleSet) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nRefundPercent=50%\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=CIV\n[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=GRINDER\n1=OTHER\n\
         [Animations]\n0=ACTIVE\n1=GRIND\n\
         [CIV]\nImage=GI\nStrength=100\nCost=100\nSoylent=75\nSpeed=4\n\
         VoiceDie=VoiceA,VoiceB\nDieSound=DieA,DieB\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [TANK]\nStrength=300\nCost=600\nSoylent=300\nSpeed=6\nSpeedType=Track\nPassengers=5\nSizeLimit=15\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [GRINDER]\nStrength=1000\nGrinding=yes\n\
         [OTHER]\nStrength=1000\n\
         [Eaten]\nRate=.016\n\
         [AudioVisual]\nEnterGrinderSound=GrinderGrinding\n",
    );
    let art = IniFile::from_str(&format!(
        "{}\n[GRINDER]\nFoundation=1x1\nActiveAnim=ACTIVE\nSpecialAnim=GRIND\n\
         [OTHER]\nFoundation=1x1\n[ACTIVE]\nLoopCount=-1\nRate=1\n\
         [GRIND]\nLoopCount=1\nRate=1\n",
        crate::rules::retail_ini_fixture::GI_ART_EXCERPT,
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut art = ArtRegistry::from_ini(&art);
    art.bind_anim_frame_count_for_test("ACTIVE", 8);
    art.bind_anim_frame_count_for_test("GRIND", 8);
    rules.install_art_data(art);
    rules.bind_type_sound_references(
        &ini,
        &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=GrinderGrinding\n1=VoiceA\n2=VoiceB\n3=DieA\n4=DieB\n",
        )),
    );
    let sim = crate::sim::arena_fixture::rival_arena(&rules, 60);
    (sim, rules)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, x: u16, y: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, x, y, 0, 0, rules)
        .unwrap()
}

fn team(sim: &mut Simulation, members: Vec<u64>) -> u64 {
    let script = sim.interner_mut_for_test().intern("Grind");
    let owner = sim.interner_mut_for_test().intern("Russians");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![TeamScriptAction {
                action_id: 60,
                argument: 0,
            }],
        });
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, members, 0)
}

#[test]
fn script60_uses_only_own_grinders_and_releases_members_only_on_success() {
    let (mut sim, rules) = fixture();
    crate::sim::team_script_vm::attach(&mut sim);
    spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    let team = team(&mut sim, vec![civ]);
    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.members().collect::<Vec<_>>(), [civ]);
    assert!(state.advance_pending());

    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 18, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 12);
    let team = self::team(&mut sim, vec![civ]);
    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    assert_eq!(
        sim.team_script_vm().vm().team(team).unwrap().member_count(),
        0
    );
    assert_eq!(sim.team_script_vm().team_for_member(civ), None);
    let foot = sim.entities().get(civ).unwrap();
    assert_eq!(
        foot.navigation.nav_com(),
        Some(NavTargetRef::object(grinder))
    );
    assert_eq!(foot.mission.queued().known(), Some(MissionType::Eaten));
    assert!(!foot.seeking_building_entry());
}

#[test]
#[ignore = "slow; CI runs it"]
fn script60_walks_to_the_grinder_refunds_once_and_resumes_after_save() {
    let (mut sim, rules) = fixture();
    crate::sim::team_script_vm::attach(&mut sim);
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 18, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    let owner = sim.interner().get("Russians").unwrap();
    let credits = sim.houses()[&owner].economy().credits();
    team(&mut sim, vec![civ]);
    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    for _ in 0..12 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let moved = sim.entities().get(civ).unwrap().position.rx();
    assert!(
        moved > 10 && moved < 18,
        "the production Walk must approach before saving: {moved}"
    );
    let bytes = GameSnapshot::save_validated(&sim, 0, 0, "Grind approach", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    crate::sim::team_script_vm::attach(&mut restored);
    restored.restore_after_snapshot_load().unwrap();
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    *sim.scenario_rng_mut_for_test() = crate::sim::rng::SimRng::new(0);
    let mut completed = false;
    for _ in 0..500 {
        let a = sim.advance_tick(&[], Some(&rules), None, None, 67);
        let b = restored.advance_tick(&[], Some(&rules), None, None, 67);
        assert_eq!(a.state_hash, b.state_hash);
        if sim.entities().get(civ).is_none() {
            completed = true;
            break;
        }
    }
    assert!(
        completed,
        "ordinary Walk must reach PerCell and deferred deletion"
    );
    assert!(restored.entities().get(civ).is_none());
    assert_eq!(sim.houses()[&owner].economy().credits(), credits + 75);
    for _ in 0..30 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert_eq!(sim.houses()[&owner].economy().credits(), credits + 75);
    assert!(
        sim.entities()
            .get(grinder)
            .unwrap()
            .lifecycle
            .object_alive()
    );
}
