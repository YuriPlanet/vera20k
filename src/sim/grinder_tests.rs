//! Rust regressions for Script60/CaptureManager -> Eaten -> Foot arrival -> UnInit.
//! Expected control flow comes from4DFA70,6E9DF9,4D4CB0,51973C; numeric
//! distance/refund/RNG kernels retain their existing native comparisons.

use super::*;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{EntryBaseAction, EntryClickAction};

fn fixture() -> (Simulation, RuleSet) {
    fixture_with("", "")
}

fn fixture_with(grinder_keys: &str, extra_rules: &str) -> (Simulation, RuleSet) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nRefundPercent=50%\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=CIV\n1=ENG\n2=YURI\n[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=GRINDER\n1=OTHER\n\
         [Animations]\n0=ACTIVE\n1=GRIND\n\
         [CIV]\nImage=GI\nStrength=100\nCost=100\nSoylent=75\nSpeed=4\n\
         VoiceDie=VoiceA,VoiceB\nDieSound=DieA,DieB\n\
         Locomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
         [ENG]\nImage=GI\nStrength=100\nCost=100\nSoylent=75\nSpeed=4\nEngineer=yes\n\
         Locomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
         [TANK]\nStrength=300\nCost=600\nSoylent=300\nSpeed=6\nSpeedType=Track\nPassengers=5\nSizeLimit=15\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [GRINDER]\nStrength=1000\nGrinding=yes\n{grinder_keys}\n\
         [OTHER]\nStrength=1000\n\
         [Eaten]\nRate=.016\n\
         [AudioVisual]\nEnterGrinderSound=GrinderGrinding\n{extra_rules}",
    ));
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
            "[SoundList]\n0=GrinderGrinding\n1=VoiceA\n2=VoiceB\n3=DieA\n4=DieB\n\
             5=CustomGrind\n",
        )),
    );
    let sim = crate::sim::arena_fixture::rival_arena(&rules, 60);
    (sim, rules)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, x: u16, y: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, x, y, 0, 0, rules)
        .unwrap()
}

fn mission(sim: &mut Simulation, id: u64, current: MissionType, queued: MissionId) {
    sim.substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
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
fn grinding_sound_binding_keeps_unknown_names_on_the_previous_value() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=First\n1=Second\n",
    ));
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\n[BuildingTypes]\n0=GRINDER\n[GRINDER]\nGrinding.Sound=First\n",
    ));
    for (pass, expected) in [
        ("[GRINDER]\nGrinding.Sound=Unknown\n", Some("First")),
        ("[GRINDER]\nGrinding.Sound=Second\n", Some("Second")),
        ("[GRINDER]\nGrinding.Sound=Unknown\n", Some("Second")),
        ("[GRINDER]\nGrinding.Sound=First\n", Some("First")),
    ] {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(pass));
        let processed = layers.process().unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.bind_type_sound_references(processed.ini(), &sounds);
        assert_eq!(
            rules.object("GRINDER").unwrap().grinding_sound.as_deref(),
            expected,
            "{pass:?}"
        );
    }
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
            .mission(civ)
            .unwrap()
            .queued()
            .known(),
        Some(MissionType::Guard)
    );
    assert!(sim.substrate.entities.is_object_alive(civ));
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

/// Runs the victim's Eaten arrival on the grinder's cell, as the reverse
/// engineering fixture does.
fn grind(sim: &mut Simulation, rules: &RuleSet, foot: u64, grinder: u64) {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
    use crate::sim::movement::locomotor::MovementLayer;

    let (rx, ry) = {
        let entity = sim.substrate.entities.get(foot).unwrap();
        (entity.position.rx(), entity.position.ry())
    };
    sim.substrate.occupancy.add(
        rx,
        ry,
        grinder,
        MovementLayer::Ground,
        None,
        crate::sim::occupancy::CellListInsertion::AppendBuilding,
    );
    let (_entity, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(foot)
        .expect("the foot unit");
    hot.mission_mut().apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Eaten),
        queued: MissionId::NONE,
        suspended: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    hot.attack_target_mut()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(grinder)));
    assert!(sim.foot_per_cell_eaten(
        foot,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
}

fn voc_sounds(sim: &mut Simulation, rules: &RuleSet) -> Vec<String> {
    sim.take_sound_events_for_test()
        .into_iter()
        .filter_map(|event| match event {
            crate::sim::world::SimSoundEvent::VocAt { sound_id, .. } => {
                Some(sound_id.name_in(rules).to_owned())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn grinder_admission_honors_owner_allies_and_type_lists() {
    let (mut sim, rules) = fixture_with(
        "Grinding.AllowOwner=no\nGrinding.AllowAllies=yes\n\
         Grinding.AllowTypes=CIV\nGrinding.DisallowTypes=TANK\n",
        "",
    );
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
    let own = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    let ally = spawn(&mut sim, &rules, "CIV", "Americans", 12, 10);
    let allied_tank = spawn(&mut sim, &rules, "TANK", "Americans", 13, 10);
    sim.house_alliances_mut_for_test()
        .insert("RUSSIANS".into(), ["AMERICANS".into()].into());

    assert!(
        !crate::sim::building_entry::can_grind_techno(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            grinder,
            own,
            &rules,
        ),
        "AllowOwner=no refuses the building's own infantry"
    );
    assert!(
        crate::sim::building_entry::can_grind_techno(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            grinder,
            ally,
            &rules,
        ),
        "an allied infantry in AllowTypes is admitted"
    );
    assert!(
        !crate::sim::building_entry::can_grind_techno(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            grinder,
            allied_tank,
            &rules,
        ),
        "DisallowTypes and AllowTypes both keep a listed tank out"
    );
    assert!(
        !grinder_seek(&mut sim, &rules, own),
        "an automatic grinder seek must skip a grinder that refuses it"
    );
}

#[test]
fn grinder_entry_click_uses_the_same_owner_and_alliance_admission() {
    for (keys, owner, expected) in [
        (
            "Grinding.AllowAllies=yes\n",
            "Russians",
            EntryClickAction::Grind,
        ),
        ("", "Russians", EntryClickAction::NoEnter),
        (
            "Grinding.AllowOwner=no\n",
            "Americans",
            EntryClickAction::NoEnter,
        ),
    ] {
        let (mut sim, rules) = fixture_with(keys, "");
        let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
        let grinder = spawn(&mut sim, &rules, "GRINDER", owner, 14, 10);
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        sim.house_alliances_mut_for_test()
            .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
        let control = sim.control_projection();
        assert_eq!(
            sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules,),
            Some(expected),
            "{keys:?} selects the grinder cursor for the {owner} building"
        );
    }
}

#[test]
fn grinder_entry_click_refuses_enemy_and_warped_targets() {
    let (mut sim, rules) = fixture_with("Grinding.AllowAllies=yes\n", "");
    let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    let enemy_grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
    let control = sim.control_projection();
    assert_eq!(
        sim.entry_click_action_with(
            &control,
            actor,
            enemy_grinder,
            EntryBaseAction::Select,
            &rules,
        ),
        Some(EntryClickAction::NoEnter),
        "0x51F0AF must not let an enemy grinder consume the foot"
    );

    let (mut sim, rules) = fixture_with("Grinding.AllowAllies=yes\n", "");
    let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let (_entity, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(grinder)
        .expect("the grinder");
    hot.status_mut().set_warped_out_for_test(true);
    let control = sim.control_projection();
    assert_eq!(
        sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
        Some(EntryClickAction::NoEnter),
        "a building being warped out must not answer Grind"
    );
}

#[test]
fn grinder_entry_click_accepts_allies_for_non_select_and_one_by_one() {
    let (mut sim, rules) = fixture_with("Grinding.AllowAllies=yes\n", "");
    let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let control = sim.control_projection();
    assert_eq!(
        sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Other, &rules),
        Some(EntryClickAction::Grind),
        "AllowAllies runs the repair row for a non-Select base action"
    );

    let (mut sim, rules) = fixture_with("Grinding.AllowAllies=yes\nUndeploysInto=OTHER\n", "");
    let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let control = sim.control_projection();
    assert_eq!(
        sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
        Some(EntryClickAction::Grind),
        "Phobos' grinder hook has no stock 1x1-with-undeploy exclusion"
    );
}

#[test]
fn grinding_type_lists_trim_and_keep_only_resolved_types() {
    let (_, rules) = fixture_with(
        "Grinding.AllowTypes= Unknown, none, CIV , TANK \nGrinding.DisallowTypes=none\n",
        "",
    );
    assert_eq!(
        rules.object("GRINDER").unwrap().grinding_allow_types,
        vec!["CIV".to_owned(), "TANK".to_owned()],
        "unknown and none entries are dropped; spaces are trimmed; stored IDs are canonical"
    );
    assert!(
        rules
            .object("GRINDER")
            .unwrap()
            .grinding_disallow_types
            .is_empty()
    );

    let (mut sim, rules) = fixture_with("Grinding.AllowTypes=Unknown, none\n", "");
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    assert!(
        crate::sim::building_entry::can_grind_techno(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            grinder,
            civ,
            &rules,
        ),
        "an allow list with no resolvable type is empty, which allows every victim"
    );
}

#[test]
fn grinder_can_load_uses_the_same_admission_as_the_click_row() {
    let (mut sim, rules) = fixture_with("Grinding.AllowOwner=no\n", "");
    let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    assert_ne!(
        crate::sim::radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            grinder,
            actor,
            &rules,
        ),
        crate::sim::radio::RadioResponse::Roger,
        "CAN_LOAD must answer Negatory when CanGrindTechno refuses the foot"
    );
}

#[test]
fn grinder_phobos_switch_off_restores_stock_owner_gate_and_extras() {
    let (mut sim, rules) = fixture_with(
        "Grinding.AllowOwner=no\nGrinding.DisallowTypes=CIV\nGrinding.PlayDieSound=no\n\
         Grinding.Sound=CustomGrind\n",
        "",
    );
    let mut rules = rules;
    rules.set_phobos_for_test(false);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    assert!(
        crate::sim::building_entry::can_grind_techno(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            grinder,
            civ,
            &rules,
        ),
        "with Phobos off the stock owner rule allows its owner and ignores the keys"
    );
    grind(&mut sim, &rules, civ, grinder);
    let sounds = voc_sounds(&mut sim, &rules);
    assert!(sounds.iter().any(|sound| sound == "GrinderGrinding"));
    assert!(
        sounds
            .iter()
            .any(|sound| sound == "DieA" || sound == "DieB"),
        "PlayDieSound=no is a Phobos key and must be ignored with the switch off: {sounds:?}"
    );
    assert!(
        !sounds.iter().any(|sound| sound == "CustomGrind"),
        "Phobos.grinding extras stay off with the master switch off"
    );
}

#[test]
fn grinder_infantry_click_wins_over_passenger_capacity() {
    let (mut sim, mut rules) = fixture_with("InfantryAbsorb=yes\nPassengers=3\nSizeLimit=15\n", "");
    rules.set_phobos_for_test(true);
    let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let control = sim.control_projection();
    assert_eq!(
        sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
        Some(EntryClickAction::Grind),
        "infantry must answer Grind before the passenger row (Phobos 0x51F0AF)"
    );
}

#[test]
fn eaten_denied_grinder_destination_is_not_restored_from_tarcom() {
    let (mut sim, rules) = fixture_with(
        "InfantryAbsorb=yes\nSizeLimit=15\nGrinding.AllowOwner=no\n",
        "",
    );
    let engineer = spawn(&mut sim, &rules, "ENG", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    {
        let entity = sim.substrate.entities.get_mut(engineer).unwrap();
        entity
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::object(grinder)));
        sim.substrate
            .entities
            .attack_target_mut_for_test(engineer)
            .expect("the engineer")
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(grinder)));
    }
    let mut effects = crate::sim::world::FrameEffects::default();
    let _ =
        crate::sim::mission::eaten::mission_eaten(&mut sim, &rules, None, engineer, &mut effects);
    assert!(
        sim.substrate
            .entities
            .get(engineer)
            .unwrap()
            .navigation
            .nav_com()
            .is_none(),
        "LoseDestination (0x4D4D43) skips the C4/Engineer TarCom restore"
    );
}

#[test]
fn grinder_ares_hijacker_refund_counts_toward_the_weapon_threshold() {
    let (mut sim, rules) = fixture_with(
        "Grinding.Weapon=SelfW\nGrinding.Weapon.RequiredCredits=350\n",
        "[WeaponTypes]\n2=SelfW\nSelfW=ROF=0\nDamage=1\nWarhead=SelfWH\nRange=10\nProjectile=InvisibleLow\n\
         [WarheadTypes]\nSelfWH=CellSpread=1\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%\n\
         AllowDamageOnSelf=yes\n",
    );
    let mut rules = rules;
    rules.set_ares_form_for_test(true);
    let victim = spawn(&mut sim, &rules, "TANK", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    sim.substrate
        .entities
        .get_mut(victim)
        .unwrap()
        .seldom
        .capture_infantry_type_index
        .record(0);
    sim.substrate
        .entities
        .get_mut(grinder)
        .unwrap()
        .building
        .grinding_weapon
        .set_last_fired_frame_for_test(-1);
    sim.session.set_binary_frame_for_test(100);

    grind(&mut sim, &rules, victim, grinder);
    let grinder = sim
        .substrate
        .entities
        .get(grinder)
        .unwrap()
        .building
        .grinding_weapon
        .state_for_test();
    assert_eq!(
        grinder.1, 0,
        "the weapon must consume the direct refund plus the Ares hijacker refund"
    );
    assert_eq!(
        grinder.0, 100,
        "300 Soylent + 75 hijacker clears RequiredCredits=350"
    );
}

#[test]
fn grinder_entry_click_keeps_the_stock_same_owner_rule_without_the_extension() {
    let (mut sim, mut rules) = fixture_with("", "");
    rules.set_phobos_for_test(false);
    let local = sim
        .interner
        .get("Americans")
        .expect("fixture interns Americans");
    sim.session.set_current_house_for_test(Some(local));
    let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let control = sim.control_projection();
    assert_eq!(
        sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
        Some(EntryClickAction::Grind)
    );
}

#[test]
fn grinder_unit_click_uses_owner_and_allies_admission() {
    // Passenger capacity makes the passenger row answer Enter; the grinder
    // admission still has to win for a unit (Phobos 0x740134).
    let absorb = "UnitAbsorb=yes\nPassengers=3\nSizeLimit=15\n";
    for (keys, owner, expected) in [
        (
            format!("Grinding.AllowAllies=yes\n{absorb}"),
            "Russians",
            EntryClickAction::Grind,
        ),
        (absorb.to_string(), "Russians", EntryClickAction::NoEnter),
        (
            format!("Grinding.AllowOwner=no\n{absorb}"),
            "Americans",
            EntryClickAction::NoEnter,
        ),
    ] {
        let (mut sim, mut rules) = fixture_with(&keys, "");
        rules.set_phobos_for_test(true);
        let actor = spawn(&mut sim, &rules, "TANK", "Americans", 10, 10);
        let grinder = spawn(&mut sim, &rules, "GRINDER", owner, 14, 10);
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        sim.house_alliances_mut_for_test()
            .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
        let control = sim.control_projection();
        assert_eq!(
            sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
            Some(expected),
            "{keys:?} selects the grinder cursor for the {owner} building"
        );
    }
}

#[test]
fn grinder_unit_click_keeps_the_stock_grind_cursor_without_the_extension() {
    let absorb = "UnitAbsorb=yes\nPassengers=3\nSizeLimit=15\n";
    let (mut sim, mut rules) = fixture_with(absorb, "");
    rules.set_phobos_for_test(false);
    let actor = spawn(&mut sim, &rules, "TANK", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
    sim.house_alliances_mut_for_test()
        .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
    sim.house_alliances_mut_for_test()
        .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
    let control = sim.control_projection();
    assert_eq!(
        sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
        Some(EntryClickAction::Grind),
        "stock 0x740134 selects Grind before the passenger row"
    );
}

#[test]
fn grinding_play_die_sound_false_skips_both_death_sounds() {
    let (mut sim, rules) = fixture_with("Grinding.PlayDieSound=no\n", "");
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    sim.take_sound_events_for_test();
    grind(&mut sim, &rules, civ, grinder);
    let sounds = voc_sounds(&mut sim, &rules);
    assert!(
        !sounds
            .iter()
            .any(|sound| sound == "VoiceA" || sound == "VoiceB"),
        "PlayDieSound=no skips VoiceDie: {sounds:?}"
    );
    assert!(
        !sounds
            .iter()
            .any(|sound| sound == "DieA" || sound == "DieB"),
        "PlayDieSound=no skips DieSound: {sounds:?}"
    );
    assert_eq!(
        sounds
            .iter()
            .filter(|sound| *sound == "GrinderGrinding")
            .count(),
        1,
        "the stock EnterGrinderSound still plays: {sounds:?}"
    );
}

#[test]
fn grinding_sound_replaces_the_stock_enter_grinder_sound() {
    let (mut sim, rules) = fixture_with("Grinding.Sound=CustomGrind\n", "");
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    sim.take_sound_events_for_test();
    grind(&mut sim, &rules, civ, grinder);
    let sounds = voc_sounds(&mut sim, &rules);
    assert_eq!(
        sounds
            .iter()
            .filter(|sound| *sound == "CustomGrind")
            .count(),
        1,
        "Grinding.Sound plays at the victim's coordinates: {sounds:?}"
    );
    assert_eq!(
        sounds
            .iter()
            .filter(|sound| *sound == "GrinderGrinding")
            .count(),
        0,
        "the custom sound suppresses the stock EnterGrinderSound: {sounds:?}"
    );
}

#[test]
fn engineer_grinder_action_keeps_the_stock_answer_with_phobos_off() {
    use crate::sim::world::EngineerBuildingAction;

    let (mut sim, mut rules) = fixture_with("Grinding.AllowOwner=no\n", "");
    let engineer = spawn(&mut sim, &rules, "ENG", "Americans", 10, 10);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    rules.set_phobos_for_test(false);
    assert_eq!(
        sim.engineer_building_action(engineer, grinder, &rules),
        Some(EngineerBuildingAction::EnterGrinder),
        "the stock engineer action ignores Phobos' owner gate"
    );
    rules.set_phobos_for_test(true);
    assert_eq!(
        sim.engineer_building_action(engineer, grinder, &rules),
        Some(EngineerBuildingAction::NoEnter),
        "Phobos 0x51E63A refuses an owner gate that says no"
    );
}

#[test]
fn grinding_weapon_fires_after_the_required_refund() {
    let (mut sim, rules) = fixture_with(
        "Grinding.Weapon=SelfW\nGrinding.Weapon.RequiredCredits=10\n",
        "[Weapons]\n0=SelfW\n[SelfW]\nDamage=5\nWarhead=SelfWH\nROF=0\n\
         [Warheads]\n0=SelfWH\n[SelfWH]\nAllowDamageOnSelf=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
    let civ = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
    let health = sim
        .substrate
        .entities
        .health(grinder)
        .expect("the grinder")
        .current();
    sim.session.set_binary_frame_for_test(100);
    grind(&mut sim, &rules, civ, grinder);
    let state = sim
        .substrate
        .entities
        .get(grinder)
        .unwrap()
        .building
        .grinding_weapon
        .state_for_test();
    assert_eq!(state.0, 100, "the weapon fired at frame 100");
    assert_eq!(state.1, 0, "firing consumed the refund");
    assert!(
        sim.substrate
            .entities
            .health(grinder)
            .is_some_and(|after| after.current() < health),
        "the weapon detonated on the grinder itself"
    );
}

#[test]
fn grinding_weapon_respects_required_credits_and_rof() {
    let (mut sim, rules) = fixture_with(
        "Grinding.Weapon=SelfW\nGrinding.Weapon.RequiredCredits=40\n",
        "[Weapons]\n0=SelfW\n[SelfW]\nDamage=5\nWarhead=SelfWH\nROF=10\n\
         [Warheads]\n0=SelfWH\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
    let victims = [
        spawn(&mut sim, &rules, "CIV", "Russians", 10, 10),
        spawn(&mut sim, &rules, "CIV", "Russians", 11, 10),
        spawn(&mut sim, &rules, "CIV", "Russians", 12, 10),
    ];
    let state = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(grinder)
            .unwrap()
            .building
            .grinding_weapon
            .state_for_test()
    };

    sim.session.set_binary_frame_for_test(100);
    grind(&mut sim, &rules, victims[0], grinder);
    assert_eq!(state(&sim), (100, 0), "40 credits fire the weapon at 100");

    sim.session.set_binary_frame_for_test(105);
    grind(&mut sim, &rules, victims[1], grinder);
    assert_eq!(
        state(&sim),
        (100, 75),
        "the accumulated credits wait for the ROF gate"
    );

    sim.session.set_binary_frame_for_test(110);
    grind(&mut sim, &rules, victims[2], grinder);
    assert_eq!(
        state(&sim),
        (110, 0),
        "at LastFiredFrame + ROF the weapon fires again"
    );
}

/// A soldier in an open-topped tank that goes into the Grinder looks for a
/// target once more in a recording, if his scan is due.
#[test]
fn a_recorded_rider_scans_once_more_after_his_tank_is_gone() {
    for (recorded, open, due, scans) in [
        (true, true, true, true),
        (false, true, true, false),
        (true, false, true, false),
        (true, true, false, false),
    ] {
        let (mut sim, mut rules) = fixture_with(
            "",
            "[Rifle]\nDamage=10\nRange=5\nROF=10\nProjectile=Invisible\nWarhead=SA\n\
             [Invisible]\nInviso=yes\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [YURI]\nImage=GI\nStrength=100\nSpeed=4\nPrimary=Rifle\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
        );
        rules.object_mut_for_test("TANK").unwrap().open_topped = open;
        rules.set_phobos_for_test(true);
        rules.set_ares_for_test(true);
        rules.set_recording_for_test(recorded.then(|| {
            crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            )
        }));
        let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
        let hull = spawn(&mut sim, &rules, "TANK", "Americans", 10, 10);
        let rider = spawn(&mut sim, &rules, "YURI", "Americans", 11, 10);
        assert!(crate::sim::passenger::board_passenger(
            &mut sim,
            &rules,
            rider,
            hull,
            crate::sim::passenger::BoardingArm::InfantryTransport,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        mission(&mut sim, rider, MissionType::Guard, MissionId::NONE);
        sim.session.set_binary_frame_for_test(100);
        let scan = |sim: &mut Simulation| {
            let timer = sim.substrate.entities.passive_scan_mut_for_test(rider);
            let delay = if due { 10 } else { 30 };
            timer.unwrap().timer_mut_for_test().arm(90, delay);
        };
        scan(&mut sim);
        grind(&mut sim, &rules, hull, grinder);
        assert!(sim.object_is_pending_delete(rider));
        let mut expected = sim.scenario_rng.clone();
        if scans {
            expected.next_range_u32_inclusive(0, 2);
        }
        let mut ctx = crate::sim::world::ObjectAiCtx::default();
        sim.object_ai_visit_one(rider, Some(&rules), &mut ctx);
        let what = format!("recorded {recorded}, open {open}, due {due}");
        assert_eq!(sim.scenario_rng.state(), expected.state(), "{what}");
        // The scan restarts its timer, so a second visit draws nothing.
        sim.object_ai_visit_one(rider, Some(&rules), &mut ctx);
        assert_eq!(sim.scenario_rng.state(), expected.state(), "{what}");
    }
}

#[test]
fn stock_infantry_grinder_click_preserves_delegated_control_multi_human_and_passenger_precedence() {
    // 1. Delegated / shared control under stock rules: local source 0
    // (Americans, house 1) has FullControl over Russians (house 0), so Russians
    // infantry clicking a Russians Grinder must get Grind (not NoEnter).
    {
        let (mut sim, mut rules) = fixture_with("", "");
        rules.set_phobos_for_test(false);
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            crate::sim::scenario_session::ScenarioGameMode::Lan,
        );
        sim.session.install_network_timing(73);
        sim.session.install_shared_house_sources(vec![1], Some(0));
        sim.install_control_grants(vec![crate::sim::control_authority::ControlGrant {
            source: 0,
            house: 0,
            level: crate::sim::control_authority::ControlGrantLevel::FullControl,
        }])
        .expect("install delegated full control");
        let actor = spawn(&mut sim, &rules, "CIV", "Russians", 10, 10);
        let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
        let control = sim.control_projection();
        assert_eq!(
            sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
            Some(EntryClickAction::Grind),
            "stock delegated seat must get Grind on its own delegated Grinder"
        );
    }

    // 2. Multi-human HouseFlags under stock rules: when local player can control
    // both Americans and Russians, Americans infantry must NOT grind in a
    // Russians Grinder.
    {
        let (mut sim, mut rules) = fixture_with("", "");
        rules.set_phobos_for_test(false);
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            crate::sim::scenario_session::ScenarioGameMode::Lan,
        );
        sim.session.install_network_timing(73);
        sim.session.install_shared_house_sources(vec![1], Some(0));
        sim.install_control_grants(vec![crate::sim::control_authority::ControlGrant {
            source: 0,
            house: 0,
            level: crate::sim::control_authority::ControlGrantLevel::FullControl,
        }])
        .expect("install multi-human control");
        let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
        let grinder = spawn(&mut sim, &rules, "GRINDER", "Russians", 14, 10);
        let control = sim.control_projection();
        assert_eq!(
            sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
            Some(EntryClickAction::NoEnter),
            "stock cross-house infantry click on another controlled house's Grinder must be NoEnter"
        );
    }

    // 3. Passenger / absorber precedence under stock rules vs Phobos: a
    // Grinding=yes building with InfantryAbsorb=yes and passenger slots enters
    // as a passenger under stock rules, while Phobos puts grinder first.
    let absorb = "InfantryAbsorb=yes\nPassengers=2\nSizeLimit=15\n";
    {
        let (mut sim, mut rules) = fixture_with(absorb, "");
        rules.set_phobos_for_test(false);
        let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
        let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
        let control = sim.control_projection();
        assert_eq!(
            sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
            Some(EntryClickAction::Enter),
            "stock infantry click must keep passenger/absorber precedence over Grinding"
        );
    }
    {
        let (mut sim, mut rules) = fixture_with(absorb, "");
        rules.set_phobos_for_test(true);
        let actor = spawn(&mut sim, &rules, "CIV", "Americans", 10, 10);
        let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
        let control = sim.control_projection();
        assert_eq!(
            sim.entry_click_action_with(&control, actor, grinder, EntryBaseAction::Select, &rules),
            Some(EntryClickAction::Grind),
            "Phobos puts the grinder cursor ahead of the passenger row"
        );
    }
}

/// A full controller (one of `limit` captives goes into the Grinder) with its
/// scan due, and an enemy tank in range.
fn controller_with_a_ground_captive(
    limit: i32,
    captives: usize,
    recorded: bool,
) -> (Simulation, RuleSet, u64, u64) {
    let (mut sim, mut rules) = fixture_with(
        "",
        "[YURI]\nImage=GI\nStrength=100\nSpeed=4\nSight=8\nPrimary=MINDCONTROL\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [MINDCONTROL]\nDamage=1\nROF=20\nRange=7\nProjectile=BEAM\nWarhead=CONTROLLER\n\
         [BEAM]\nInviso=yes\nAG=yes\n\
         [CONTROLLER]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    rules.set_ares_for_test(recorded);
    rules.set_phobos_for_test(recorded);
    rules.set_recording_for_test(recorded.then(|| {
        crate::rules::recording_rules::RecordingRules::new(
            crate::rules::cncnet_client::CncnetClient::V9_5_3,
        )
    }));
    let yuri = spawn(&mut sim, &rules, "YURI", "Americans", 20, 20);
    let grinder = spawn(&mut sim, &rules, "GRINDER", "Americans", 14, 10);
    let held: Vec<_> = (0..captives)
        .map(|i| spawn(&mut sim, &rules, "TANK", "Americans", 10, 10 + i as u16))
        .collect();
    let enemy = spawn(&mut sim, &rules, "TANK", "Russians", 23, 20);
    crate::sim::arena_fixture::discover(&mut sim, enemy);
    let entities = &mut sim.substrate.entities;
    entities
        .get_mut(yuri)
        .unwrap()
        .install_capture_manager(Box::new(
            crate::sim::capture_manager::CaptureManagerState::with_victims_for_test(
                limit, false, &held,
            ),
        ));
    for &id in &held {
        let captive = entities.get_mut(id).unwrap();
        captive.seldom.mind_control.capture(yuri, 0);
    }
    grind(&mut sim, &rules, held[0], grinder);
    (sim, rules, yuri, enemy)
}

fn captives(sim: &Simulation, controller: u64) -> i32 {
    let controller = sim.substrate.entities.get(controller).unwrap();
    controller.capture_manager().unwrap().count()
}

/// In a recording the captive's destructor frees the place, not its UnInit.
#[test]
fn a_recorded_captive_keeps_its_place_until_it_is_deleted() {
    for (recorded, at_once) in [(false, 1), (true, 2)] {
        let (mut sim, _, yuri, _) = controller_with_a_ground_captive(2, 2, recorded);
        assert_eq!(captives(&sim, yuri), at_once, "{recorded}");
        sim.process_pending_delete();
        assert_eq!(captives(&sim, yuri), 1, "{recorded}");
    }
}

/// A controller that was full looks for its next victim a frame later in a
/// recording; one with room left does so at once.
#[test]
fn a_recorded_full_controller_scans_a_frame_after_the_grinder() {
    for (limit, recorded, first) in [(1, false, 1), (1, true, 2), (2, false, 1), (2, true, 1)] {
        let (mut sim, rules, yuri, enemy) = controller_with_a_ground_captive(limit, 1, recorded);
        mission(&mut sim, yuri, MissionType::Guard, MissionId::NONE);
        sim.substrate
            .entities
            .passive_scan_mut_for_test(yuri)
            .unwrap()
            .timer_mut_for_test()
            .clear();
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        let mut found = 0;
        for frame in 1..=3 {
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            if sim.substrate.entities.attack_target_of(yuri)
                == Some(crate::sim::combat::TargetKind::Entity(enemy))
            {
                found = frame;
                break;
            }
        }
        assert_eq!(found, first, "limit {limit}, recorded {recorded}");
    }
}
