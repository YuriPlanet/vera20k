//! Rust regressions for Script60/CaptureManager -> Eaten -> Foot arrival -> UnInit.
//! Expected control flow comes from4DFA70,6E9DF9,4D4CB0,51973C; numeric
//! distance/refund/RNG kernels retain their existing native comparisons.

use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::*;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::team_script_vm::{TeamScriptAction, TeamScriptDefinition};
use crate::sim::world::intern_rule_type_ids;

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
    let script = sim.interner.intern("Grind");
    let owner = sim.interner.intern("Russians");
    sim.team_script_vm
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![TeamScriptAction {
                action_id: 60,
                argument: 0,
            }],
        });
    sim.team_script_vm
        .vm_mut()
        .create_team(owner, script, members, 0)
}

fn mission(sim: &mut Simulation, id: u64, current: MissionType, queued: MissionId) {
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission
        .apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(current),
            queued,
            suspended: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
}

#[test]
fn script60_uses_only_own_grinders_and_releases_members_only_on_success() {
    let (mut sim, rules) = fixture();
    crate::sim::team_script_vm::attach(&mut sim);
    spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    let team = team(&mut sim, vec![civ]);
    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    let state = sim.team_script_vm.vm().team(team).unwrap();
    assert_eq!(state.members().collect::<Vec<_>>(), [civ]);
    assert!(state.advance_pending());

    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 18, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 12);
    let team = self::team(&mut sim, vec![civ]);
    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    assert_eq!(
        sim.team_script_vm.vm().team(team).unwrap().member_count(),
        0
    );
    assert_eq!(sim.team_script_vm.team_for_member(civ), None);
    let foot = sim.substrate.entities.get(civ).unwrap();
    assert_eq!(
        foot.navigation.nav_com(),
        Some(NavTargetRef::object(grinder))
    );
    assert_eq!(foot.mission.queued().known(), Some(MissionType::Eaten));
    assert!(!foot.seldom.building_entry.seeking());
}

#[test]
fn grinder_seek_keeps_the_last_registered_building_on_distance_ties() {
    let (mut sim, rules) = fixture();
    let first = spawn(&mut sim, &rules, "GRINDER", "Russians", 10, 10);
    let last = spawn(&mut sim, &rules, "GRINDER", "Russians", 20, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 15, 10);
    assert!(grinder_seek(&mut sim, &rules, civ));
    assert_eq!(
        sim.substrate
            .entities
            .get(civ)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::object(last))
    );
    sim.uninit_with_context(last, crate::sim::world::UninitContext::new(&rules));
    assert!(grinder_seek(&mut sim, &rules, civ));
    assert_eq!(
        sim.substrate
            .entities
            .get(civ)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::object(first))
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn script60_walks_to_the_grinder_refunds_once_and_resumes_after_save() {
    let (mut sim, rules) = fixture();
    crate::sim::team_script_vm::attach(&mut sim);
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 18, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    let owner = sim.interner.get("Russians").unwrap();
    let credits = sim.houses[&owner].economy().credits();
    team(&mut sim, vec![civ]);
    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    for _ in 0..12 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let moved = sim.substrate.entities.get(civ).unwrap().position.rx();
    assert!(
        moved > 10 && moved < 18,
        "the production Walk must approach before saving: {moved}"
    );
    let bytes = GameSnapshot::save_validated(&sim, 0, 0, "Grind approach", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    crate::sim::team_script_vm::attach(&mut restored);
    restored.restore_after_snapshot_load().unwrap();
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let mut completed = false;
    for _ in 0..500 {
        let a = sim.advance_tick(&[], Some(&rules), None, None, 67);
        let b = restored.advance_tick(&[], Some(&rules), None, None, 67);
        assert_eq!(a.state_hash, b.state_hash);
        if sim.substrate.entities.get(civ).is_none() {
            completed = true;
            break;
        }
    }
    assert!(
        completed,
        "ordinary Walk must reach PerCell and deferred deletion"
    );
    assert!(restored.substrate.entities.get(civ).is_none());
    assert_eq!(sim.houses[&owner].economy().credits(), credits + 75);
    for _ in 0..30 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert_eq!(sim.houses[&owner].economy().credits(), credits + 75);
    assert!(
        sim.substrate
            .entities
            .get(grinder)
            .unwrap()
            .lifecycle
            .object_alive()
    );
}

#[test]
fn grinder_sound_retains_valid_references_across_native_rules_passes() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=First\n1=Second\n",
    ));
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\n[AudioVisual]\nEnterGrinderSound=First\n",
    ));
    for (pass, expected) in [
        ("[AudioVisual]\nEnterGrinderSound=\n", "First"),
        ("[AudioVisual]\nEnterGrinderSound=Unknown\n", "First"),
        ("[AudioVisual]\nEnterGrinderSound=Second\n", "Second"),
        ("[AudioVisual]\nentergrindersound=First\n", "Second"),
    ] {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(pass));
        let processed = layers.process().unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.bind_type_sound_references(processed.ini(), &sounds);
        assert_eq!(rules.general.enter_grinder_sound.as_deref(), Some(expected));
    }
    assert_eq!(
        crate::rules::ruleset::GeneralRules::default().enter_grinder_sound,
        None
    );
}

#[test]
fn eaten_idles_when_its_grinder_expires_without_falling_back_to_hunt() {
    let (mut sim, rules) = fixture();
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 18, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    assert!(grinder_seek(&mut sim, &rules, civ));
    mission(&mut sim, civ, MissionType::Eaten, MissionId::NONE);
    sim.uninit_with_context(grinder, crate::sim::world::UninitContext::new(&rules));
    assert_eq!(
        sim.substrate
            .entities
            .get(civ)
            .unwrap()
            .navigation
            .nav_com(),
        None
    );
    crate::sim::world::dispatch_foot_mission(
        &mut sim,
        civ,
        &rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    )
    .unwrap();
    assert_eq!(
        sim.substrate
            .entities
            .get(civ)
            .unwrap()
            .mission
            .queued()
            .known(),
        Some(MissionType::Guard)
    );
    assert!(
        sim.substrate
            .entities
            .get(civ)
            .unwrap()
            .lifecycle
            .object_alive()
    );
    let owner = sim.interner.get("Russians").unwrap();
    assert_eq!(sim.houses[&owner].economy().credits(), 0);
}

/// Original RA2 has no Grinding= field: refund-on-entry is hardcoded on the
/// Cloning vats and takes only infantry. In RA2 Mode a Cloning building must
/// accept an infantry foot via CAN_LOAD (ROGER); the YR profile keeps Cloning
/// as clone-only and refuses (no Passengers, no Grinding).
#[test]
fn ra2_cloning_vat_accepts_foot_via_can_load() {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[BuildingTypes]\n0=VAT\n\
             [E1]\nStrength=100\nCost=100\n\
             [VAT]\nStrength=1000\nCloning=yes\n",
        ),
        &IniFile::from_str("[VAT]\nFoundation=1x1\n"),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 60);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let vat = sim
        .spawn_object("VAT", "Americans", 20, 10, 0, &rules)
        .unwrap();
    let gi = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();

    rules.set_ra2_for_test(true);
    assert_eq!(
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            vat,
            gi,
            &rules
        ),
        crate::sim::radio::RadioResponse::Roger,
        "RA2 Cloning vat accepts a foot"
    );
    rules.set_ra2_for_test(false);
    assert_ne!(
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            vat,
            gi,
            &rules
        ),
        crate::sim::radio::RadioResponse::Roger,
        "YR Cloning vat does not accept a foot"
    );
}

/// A Cloning vat refunds infantry only: RA2 has no Grinding= field, so the
/// vat's hardcoded refund-on-entry is an infantry behavior. A tank must never
/// be recycled through it, while a YR `Grinding=` building still eats tanks.
#[test]
fn ra2_cloning_vat_refuses_a_vehicle_while_a_grinder_eats_it() {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=TANK\n\
             [BuildingTypes]\n0=VAT\n1=GRINDER\n\
             [E1]\nStrength=100\nCost=100\n\
             [TANK]\nStrength=300\nCost=600\nSpeed=6\nSpeedType=Track\n\
             [VAT]\nStrength=1000\nCloning=yes\n\
             [GRINDER]\nStrength=1000\nGrinding=yes\n",
        ),
        &IniFile::from_str("[VAT]\nFoundation=1x1\n[GRINDER]\nFoundation=1x1\n"),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 60);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let vat = sim
        .spawn_object("VAT", "Americans", 20, 10, 0, &rules)
        .unwrap();
    let grinder = sim
        .spawn_object("GRINDER", "Americans", 20, 14, 0, &rules)
        .unwrap();
    let gi = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("TANK", "Americans", 12, 14, 0, &rules)
        .unwrap();

    rules.set_ra2_for_test(true);
    assert_eq!(
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            vat,
            gi,
            &rules
        ),
        crate::sim::radio::RadioResponse::Roger,
        "RA2 Cloning vat still refunds an infantry foot"
    );
    assert_ne!(
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            vat,
            tank,
            &rules
        ),
        crate::sim::radio::RadioResponse::Roger,
        "RA2 Cloning vat must not recycle a tank"
    );
    assert_eq!(
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            grinder,
            tank,
            &rules
        ),
        crate::sim::radio::RadioResponse::Roger,
        "a Grinding building still eats a tank under RA2 Mode"
    );

    rules.set_ra2_for_test(false);
    assert_ne!(
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            vat,
            tank,
            &rules
        ),
        crate::sim::radio::RadioResponse::Roger,
        "YR Cloning vat is clone-only and never recycles a tank"
    );
    assert_eq!(
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            grinder,
            tank,
            &rules
        ),
        crate::sim::radio::RadioResponse::Roger,
        "YR Grinding building keeps eating tanks"
    );
}

/// PutInGrinder as its callers run it: the seek, then the notes it left.
fn grinder_seek(sim: &mut Simulation, rules: &RuleSet, id: u64) -> bool {
    let found = foot_enter_grinder(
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
        id,
        rules,
    );
    sim.apply_call_follow_ups_for_test(rules);
    found
}
