//! The match cheats of a trusted launch.

use super::*;

// R26-B1: trusted launch -> native Rules owner -> actual House construction,
// native refinery settlement, power assessment and saved-resource restore.
pub(super) fn match_cheat_rules(
    ini: crate::rules::ini_parser::IniFile,
    personal: crate::rules::personal_rules::PersonalRules,
) -> (crate::rules::process_owner::NativeRulesProcessOwner, crate::rules::ruleset::RuleSet) {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        ini, None, crate::rules::ini_parser::IniFile::from_str(""),
        std::sync::Arc::default(), Default::default(),
    ).unwrap();
    owner.use_personal_rules(personal);
    let loaded = owner.load_scenario(
        NativeScenarioRulesPrefix::NonCampaign(None),
        &crate::rules::ini_parser::IniFile::from_str(""),
    ).expect("trusted fresh Rules");
    let (rules, _, _, _) = loaded.into_parts();
    (owner, rules)
}

fn match_cheat_b1_launch_fixture(cheat: bool)
    -> crate::sim::scenario_bootstrap::MatchLaunchDescriptor
{
    use crate::skirmish_launch::{battle_session, LaunchCountry, AiDifficulty};
    let mut launch = battle_session("cheat-fixture.map", &[
        (LaunchCountry::from_country_index(1), AiDifficulty::Normal)
    ]);
    launch.humans[0].slot.country = LaunchCountry::from_country_index(0);
    launch.options.starting_credits = 2000;
    launch.options.short_game = false;
    let mut descriptor = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(launch)
        .expect("resolved fixture");
    if cheat {
        descriptor.approve_match_cheat(crate::rules::personal_rules::MatchCheatProfile::approve(
            0, "Player".into(), 2, 500, 3).unwrap()).unwrap();
    }
    descriptor
}

pub(super) fn match_cheat_b1_world(cheat: bool) -> (
    crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet, Simulation, u64,
) {
    let descriptor = match_cheat_b1_launch_fixture(cheat);
    let (owner, rules) = match_cheat_rules(clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=B1REF\n1=B1GEN\n2=B1DRAIN\n\
         [Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n\
         [B1REF]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
         [B1GEN]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\nPower=100\n\
         [B1DRAIN]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\nPower=-150\n",
    ), descriptor.personal_rules().cloned().unwrap_or_default());
    descriptor.validate_countries(&rules).unwrap();
    let mut sim = Simulation::with_seed(0xB106);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let (width, height) = {
        let terrain = sim.resolved_terrain().unwrap();
        (terrain.width(), terrain.height())
    };
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        &mut sim, &Default::default(), &rules, &descriptor);
    let refinery = sim.spawn_object("B1REF", "Player", 8, 8, 0, &rules).unwrap();
    sim.spawn_object("B1GEN", "Player", 12, 8, 0, &rules).unwrap();
    sim.spawn_object("B1DRAIN", "Player", 16, 8, 0, &rules).unwrap();
    sim.spawn_object("B1GEN", "Computer1", 22, 22, 0, &rules).unwrap();
    sim.resolve_type_handles(&rules);
    (owner, rules, sim, refinery)
}

#[test]
fn match_cheat_b1_native_economy_power_and_opening() {
    let (_, ordinary, mut control, control_ref) = match_cheat_b1_world(false);
    let (_, rules, mut approved, refinery) = match_cheat_b1_world(true);
    let own = approved.houses().order()[0];
    let normal = control.houses().order()[0];
    let rival = approved.houses().order()[1];
    let control_rival = control.houses().order()[1];
    assert_eq!(approved.houses()[&own].economy().credits(), 2500);
    assert_eq!(control.houses()[&normal].economy().credits(), 2000);
    assert_eq!(approved.houses()[&rival].economy().credits(),
        control.houses()[&control_rival].economy().credits());
    assert_ne!(rules.simulation_config_hash(), ordinary.simulation_config_hash());
    let before = approved.houses()[&own].economy().available_money();
    let baseline = control.houses()[&normal].economy().available_money();
    // Test seam invokes the very same settlement receiver as a native unload.
    approved.pay_refinery_owner_for_test(&rules, refinery, 0, 4);
    control.pay_refinery_owner_for_test(&ordinary, control_ref, 0, 4);
    let paid = approved.houses()[&own].economy().available_money() - before;
    let base_paid = control.houses()[&normal].economy().available_money() - baseline;
    assert!(base_paid > 0);
    assert_eq!(paid, base_paid * 2);
    for _ in 0..3 {
        approved.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 67);
        control.advance_tick(&[], Some(&ordinary), None, Some(ordinary.overlay_registry()), 67);
    }
    let p = &approved.power_states()[&own];
    let n = &control.power_states()[&normal];
    assert!(n.total_output() > 0 && n.total_drain() > 0);
    assert_eq!(p.total_output(), n.total_output() * 3);
    assert_eq!(p.total_drain(), n.total_drain());
    assert_eq!(approved.power_states()[&rival].total_output(),
        control.power_states()[&control_rival].total_output());
    eprintln!("R26-B1 native economy/power: opening 2000->2500, ore {base_paid}->{paid}, generation {}->{}, unchanged drain {}",
        n.total_output(),p.total_output(),p.total_drain());
}

#[test]
fn match_cheat_b1_saved_rules_and_world_restore() {
    vera20k_util::test_fixture::on_game_stack(check_saved_profile_restore);
}

fn check_saved_profile_restore() {
    use crate::sim::{drivers::SimDrivers, snapshot::GameSnapshot};
    use crate::sim::snapshot::scenario_resources::{SavedScenarioResourcesRef, SavedMapMetadata};
    let (mut owner, rules, mut sim, refinery) = match_cheat_b1_world(true);
    let house = sim.houses().order()[0];
    sim.pay_refinery_owner_for_test(&rules, refinery, 0, 4);
    let balance = sim.houses()[&house].economy().available_money();
    let digest = rules.simulation_config_hash();
    let speed = sim.terrain_speed_config().clone();
    let terrain = sim.resolved_terrain().unwrap().clone();
    let mut resources = crate::sim::runtime::SimResources::new(rules);
    resources.terrain_template = Some(terrain.clone());
    let source = crate::map::source::LoadedMapSource::Loose {
        cache_lease: Default::default(),
        path: "/nonexistent/b1.map".into(), payload_len: 7,
        source_sha256: "b1-fixture".into(),
    };
    let saved = SavedScenarioResourcesRef::capture(
        &resources, owner.saved_scenario_rules().unwrap(), owner.fixed_art().content_hash(),
        terrain.capture_saved_template().unwrap(),
        SavedMapMetadata::capture(1, &source, &Default::default(), &Default::default(),
            &Default::default(), &[], &Default::default(), &Default::default(),
            &Default::default(), 0, None, [-1,-1], false),
    );
    // Player resource admission requires a saved local view even for this
    // headless fixture. Supply a valid empty view, not a weaker decoder.
    let local_view = crate::sim::snapshot::saved_local_view::SavedLocalView::new(
        [[0, 0]; 4], Vec::new(), false, None, Default::default(),
    ).expect("valid empty local view");
    let bytes = GameSnapshot::save_validated_with_presentation(
        &sim, 1, digest, "B1 saved profile", 0, &[], &[], None, None, Some(&local_view), Some(&saved),
    ).expect("production save envelope");
    // Convert a save from the first writer with offline profiles through
    // the same named conversion the player gets in the load menu.
    for original_hash in [digest, digest ^ 1] {
        use crate::sim::snapshot::{PlayerSaveCells, SnapshotRestoreError, migration};
        use crate::sim::world::SnapshotProcessState;
        let mut original = GameSnapshot::load_with_resources(&bytes).unwrap();
        original.rules_hash = original_hash;
        let old = original.serialize_previous_for_test(0xA26B_8549, &[])
            .unwrap().expect("the original profile writer");
        let converted = migration::migrate_named(old, "Converted skirmish").unwrap();
        let mut loaded = GameSnapshot::load_with_resources(&converted).unwrap();
        assert_eq!(loaded.rules_hash, original_hash);
        loaded.attach_drivers(SimDrivers {
            ext: Some(crate::sim::ext_modules::driver()), ..SimDrivers::NONE
        });
        let result = loaded.restore_player_world(
            SnapshotProcessState::Live(&sim), &resources.rules, terrain.clone(),
            speed.clone(), PlayerSaveCells::FixtureBaseline,
        );
        if original_hash == digest {
            let (resumed, _) = result.expect("the original offline profile resumes");
            assert_eq!(resumed.houses()[&house].economy().available_money(), balance);
        } else {
            assert!(matches!(result, Err(SnapshotRestoreError::InvalidMatchCheat(_))));
        }
    }
    let mut snapshot = GameSnapshot::load_with_resources(&bytes).expect("production resource decode");
    let saved = snapshot.take_scenario_resources().expect("retained Rules resources");
    owner.use_personal_rules(Default::default()); // cannot recover from the outgoing host profile
    let restored_rules = owner.project_saved_scenario_rules(saved.processed_rules()).unwrap();
    assert_eq!(restored_rules.simulation_config_hash(), digest);
    assert_eq!(restored_rules.match_cheat(), resources.rules.match_cheat());
    snapshot.attach_drivers(SimDrivers { ext: Some(crate::sim::ext_modules::driver()), ..SimDrivers::NONE });
    let mut restored = snapshot.restore_checkpoint_map_for_test(&restored_rules,
        restored_rules.overlay_registry(), terrain, speed).expect("actual full-map checkpoint restore");
    restored.resolve_type_handles(&restored_rules);
    assert_eq!(restored.houses()[&house].economy().available_money(), balance);
    let original_before = sim.houses()[&house].economy().available_money();
    sim.pay_refinery_owner_for_test(&resources.rules, refinery, 0, 4);
    restored.pay_refinery_owner_for_test(&restored_rules, refinery, 0, 4);
    assert!(sim.houses()[&house].economy().available_money() > original_before);
    assert_eq!(restored.houses()[&house].economy().available_money(),
        sim.houses()[&house].economy().available_money());
    eprintln!("R26-B1 saved resource/world restore: digest={digest:#x}, balance {balance}, no second bonus, continued native settlement");
}

#[test]
fn match_cheat_b1_launch_and_reserved_rules_reject_invalid() {
    use crate::rules::personal_rules::{PersonalRules, MatchCheatProfile};
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    assert!(PersonalRules::default().match_cheat().is_none());
    assert!(MatchCheatProfile::approve(0, "Player".into(), 0, 0, 1).is_err());
    assert!(MatchCheatProfile::approve(0, "Neutral".into(), 2, 0, 1).is_err());
    let mut launch = match_cheat_b1_launch_fixture(false);
    assert!(launch.approve_match_cheat(MatchCheatProfile::approve(
        0, "Wrong".into(), 2, 0, 1).unwrap()).is_err());
    assert!(launch.approve_match_cheat(MatchCheatProfile::approve(
        1, "Computer1".into(), 2, 500, 1).unwrap()).is_err());
    let launch = match_cheat_b1_launch_fixture(true);
    assert!(launch.validate_match_cheat(true).is_ok());
    assert!(launch.validate_match_cheat(false).is_err());
    let personal = launch.personal_rules().unwrap();
    let replay: PersonalRules = serde_json::from_str(&serde_json::to_string(personal).unwrap()).unwrap();
    assert_eq!(&replay, personal);
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        clear_ground_ini(""), None, crate::rules::ini_parser::IniFile::from_str(""),
        std::sync::Arc::default(), Default::default()).unwrap();
    let injection = crate::rules::ini_parser::IniFile::from_str(
        "[VERA20K.MatchCheat.v1]\nProfile=v1:0:Player:2:500:3\n");
    assert!(owner.load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &injection).is_err());
    eprintln!("R26-B1 profile gates: invalid seat, wrong mode, AI opening bonus and authored marker rejected; replay JSON retained");
}


// R26-B2a: approved stock land-vehicle clones, from real native paid
// production and delivery. No completed-slot fixture or instant spawn of
// the product. Factory buildings are authored arena setup only.
fn match_cheat_b2_world(clones: bool, independent: bool, limited: bool) -> (
    crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet, Simulation, u64, u64,
) {
    use crate::rules::personal_rules::{MatchCheatProfile, PersonalRules};
    let mut descriptor = match_cheat_b1_launch_fixture(false);
    if clones {
        descriptor.approve_match_cheat(MatchCheatProfile::approve_with_land_vehicle_clones(
            0, "Player".into(), 1, 0, 1, true).unwrap()).unwrap();
    }
    let mut personal:PersonalRules=descriptor.personal_rules().cloned().unwrap_or_default();
    personal.set_per_factory_queues(independent);
    descriptor.set_personal_rules(personal.clone());
    let limit=if limited {"BuildLimit=1\n"} else {""};
    let ini=clear_ground_ini(&format!(
        "[General]\nBuildSpeed=0.1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=B2FACT\n1=B2YARD\n\
         [VehicleTypes]\n0=B2TANK\n\
         [B2FACT]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
         Factory=UnitType\nWeaponsFactory=yes\nTechLevel=1\n\
         [B2YARD]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
         Factory=UnitType\nWeaponsFactory=yes\nNaval=yes\nTechLevel=1\n\
         [B2TANK]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n{limit}"
    ));
    let (owner,rules)=match_cheat_rules(ini,personal);
    assert_eq!(rules.general.per_factory_queues,independent);
    descriptor.validate_countries(&rules).unwrap();
    let mut sim=Simulation::with_seed(0xB202);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
    let (w,h)={let terrain=sim.resolved_terrain().unwrap();(terrain.width(),terrain.height())};
    *sim.overlay_grid_mut_for_test()=Some(crate::sim::overlay_grid::OverlayGrid::new(w,h));
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        &mut sim,&Default::default(),&rules,&descriptor);
    let first=sim.spawn_object("B2FACT","Player",8,8,0,&rules).unwrap();
    let second=sim.spawn_object("B2FACT","Player",20,20,0,&rules).unwrap();
    sim.spawn_object("B2YARD","Player",8,20,0,&rules).unwrap();
    sim.spawn_object("B2FACT","Computer1",25,5,0,&rules).unwrap();
    sim.resolve_type_handles(&rules);
    (owner,rules,sim,first,second)
}
fn match_cheat_b2_tanks(sim:&Simulation)->Vec<u64> {
    let owner=sim.houses().order()[0];
    let mut ids:Vec<_>=sim.entities().ids_of_categories(|c|c.is_unit())
        .into_iter().filter(|&id|sim.entities().get_with_status(id).is_some_and(|(e,status)|
            e.owner()==owner && sim.interner().resolve(e.type_ref())=="B2TANK"
                && status.is_object_alive() && !status.in_limbo())).collect();
    ids.sort_unstable();ids
}
fn match_cheat_b2_tick(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet) {
    sim.advance_tick(&[],Some(rules),None,Some(rules.overlay_registry()),67);
}
fn match_cheat_b2_order(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet,scope:&[u64]) {
    use crate::sim::{production,world::FrameEffects};
    let owner=sim.houses().order()[0];
    if rules.general.per_factory_queues {
        production::queue_demand(sim,rules,owner,"B2TANK",scope,false,&mut FrameEffects::default()).unwrap();
    } else {
        production::enqueue_by_type(sim,rules,owner,"B2TANK",&mut FrameEffects::default(),false).unwrap();
    }
}
fn match_cheat_b2_deliver(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet) {
    use crate::sim::{production::{self,ProductionCategory,ProductionPlacement},world::FrameEffects};
    let owner=sim.houses().order()[0];
    for _ in 0..2400 {
        if !match_cheat_b2_tanks(sim).is_empty(){return;}
        if !rules.general.per_factory_queues && sim.production().factories()
            .owner_view(owner,ProductionCategory::Vehicle).is_some_and(|v|v.complete_object().is_some()) {
            // Real native PLACE receiver for the paid held object.
            production::place_production_with_overlays(sim,rules,owner,
                ProductionPlacement::Mobile{category:ProductionCategory::Vehicle},
                Some(rules.overlay_registry()),&mut FrameEffects::default()).unwrap();
            assert!(!match_cheat_b2_tanks(sim).is_empty());
            return;
        }
        match_cheat_b2_tick(sim,rules);
    }
    panic!("paid B2 production did not deliver");
}
fn match_cheat_b2_check_copies(sim:&Simulation,rules:&crate::rules::ruleset::RuleSet,expected:usize) {
    use crate::sim::production::techno_refund;
    let ids=match_cheat_b2_tanks(sim);
    assert_eq!(ids.len(),expected,"actual live paid/copy products");
    let copies:Vec<_>=ids.iter().copied().filter(|id|sim.entities().get(*id).unwrap().is_match_free_clone()).collect();
    assert_eq!(copies.len(),expected-1);
    for id in ids {
        let refund=techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),rules,id).unwrap();
        if sim.entities().get(id).unwrap().is_match_free_clone(){assert_eq!(refund,0);}
        else {assert!(refund>0);}
    }
}
#[test]
fn match_cheat_b2_shared_paid_completion_and_refund() {
    use crate::sim::{production::{self,ProductionCategory,ProductionPlacement},world::FrameEffects};
    let mut spent=Vec::new();
    for clones in [false,true] {
        let (_,rules,mut sim,first,second)=match_cheat_b2_world(clones,false,false);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2_order(&mut sim,&rules,&[]);
        match_cheat_b2_deliver(&mut sim,&rules);
        let count=if clones{2}else{1};
        match_cheat_b2_check_copies(&sim,&rules,count);
        let products=match_cheat_b2_tanks(&sim);
        let positions:Vec<_>=products.iter().map(|id|{
            let e=sim.entities().get(*id).unwrap();(e.position.rx(),e.position.ry())
        }).collect();
        if clones {
            for factory in [first,second] {
                let e=sim.entities().get(factory).unwrap();
                assert!(positions.iter().any(|&(x,y)|x.abs_diff(e.position.rx())<=6 && y.abs_diff(e.position.ry())<=6),
                    "actual product must leave each distinct factory door: {positions:?}");
            }
        }
        let after=sim.houses()[&owner].economy().available_money();
        assert!(after<before);
        spent.push(before-after);
        assert!(sim.production().factories().owner_view(owner,ProductionCategory::Vehicle)
            .is_none_or(|v|v.object.is_none() && v.queue.is_empty()));
        assert!(production::place_production_with_overlays(&mut sim,&rules,owner,
            ProductionPlacement::Mobile{category:ProductionCategory::Vehicle},
            Some(rules.overlay_registry()),&mut FrameEffects::default()).is_err());
        for _ in 0..20 {match_cheat_b2_tick(&mut sim,&rules);}
        match_cheat_b2_check_copies(&sim,&rules,count);
        assert_eq!(sim.houses()[&owner].economy().available_money(),after);
        eprintln!("R26-B2a shared paid completion: clones={clones} products={count} paid={} positions={positions:?} duplicate refused, copy refund zero",before-after);
    }
    assert_eq!(spent[0],spent[1],"clone does not create a second debt");
}
#[test]
fn match_cheat_b2_independent_queues_and_build_limit() {
    use crate::sim::production::ProductionCategory;
    for limited in [false,true] {
        let (_,rules,mut sim,first,second)=match_cheat_b2_world(true,true,limited);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2_order(&mut sim,&rules,&[first]);
        match_cheat_b2_deliver(&mut sim,&rules);
        let count=if limited{1}else{2};
        match_cheat_b2_check_copies(&sim,&rules,count);
        for id in [first,second] {
            assert!(sim.production().factories().player_building_view(id,ProductionCategory::Vehicle)
                .is_none_or(|v|v.object.is_none()&&v.queue.is_empty()));
        }
        assert!(sim.production().demands().is_empty());
        let paid=before-sim.houses()[&owner].economy().available_money();
        assert!(paid>0);
        eprintln!("R26-B2a independent paid completion: limited={limited} products={count} paid={paid}, no copy holder");
    }
}
#[test]
fn match_cheat_b2_cancel_before_completion_never_clones() {
    use crate::sim::{production::{self,ProductionCategory,ProductionCancellation},world::FrameEffects};
    let (_,rules,mut sim,_,_)=match_cheat_b2_world(true,false,false);
    let owner=sim.houses().order()[0];
    let before=sim.houses()[&owner].economy().available_money();
    match_cheat_b2_order(&mut sim,&rules,&[]);
    for _ in 0..2400 {
        match_cheat_b2_tick(&mut sim,&rules);
        if sim.houses()[&owner].economy().available_money()<before {break;}
    }
    assert!(sim.houses()[&owner].economy().available_money()<before);
    assert!(sim.production().factories().owner_view(owner,ProductionCategory::Vehicle)
        .is_some_and(|v|v.progress>0 && v.complete_object().is_none()));
    assert!(production::cancel_production_for_owner(&mut sim,&rules,owner,
        ProductionCancellation::Category(ProductionCategory::Vehicle),false,&mut FrameEffects::default()));
    assert_eq!(sim.houses()[&owner].economy().available_money(),before);
    assert!(match_cheat_b2_tanks(&sim).is_empty());
    assert!(!production::cancel_production_for_owner(&mut sim,&rules,owner,
        ProductionCancellation::Category(ProductionCategory::Vehicle),false,&mut FrameEffects::default()));
    eprintln!("R26-B2a cancel: paid part refunded once; no live clone");
}
fn match_cheat_b2_roundtrip(
    owner:&mut crate::rules::process_owner::NativeRulesProcessOwner,
    rules:crate::rules::ruleset::RuleSet,sim:&Simulation,
)->(crate::rules::ruleset::RuleSet,Simulation) {
    use crate::sim::{drivers::SimDrivers,snapshot::GameSnapshot};
    use crate::sim::snapshot::scenario_resources::{SavedScenarioResourcesRef,SavedMapMetadata};
    let digest=rules.simulation_config_hash();
    let speed=sim.terrain_speed_config().clone();
    let terrain=sim.resolved_terrain().unwrap().clone();
    let mut resources=crate::sim::runtime::SimResources::new(rules);
    resources.terrain_template=Some(terrain.clone());
    let source=crate::map::source::LoadedMapSource::Loose{
        cache_lease:Default::default(),path:"/nonexistent/b2.map".into(),payload_len:7,
        source_sha256:"b2-fixture".into(),
    };
    let saved=SavedScenarioResourcesRef::capture(
        &resources,owner.saved_scenario_rules().unwrap(),owner.fixed_art().content_hash(),
        terrain.capture_saved_template().unwrap(),
        SavedMapMetadata::capture(1,&source,&Default::default(),&Default::default(),
            &Default::default(),&[],&Default::default(),&Default::default(),
            &Default::default(),0,None,[-1,-1],false),
    );
    let local_view=crate::sim::snapshot::saved_local_view::SavedLocalView::new(
        [[0,0];4],Vec::new(),false,None,Default::default()).unwrap();
    let bytes=GameSnapshot::save_validated_with_presentation(
        sim,1,digest,"B2 native production checkpoint",0,&[],&[],None,None,Some(&local_view),Some(&saved)).unwrap();
    let mut snapshot=GameSnapshot::load_with_resources(&bytes).unwrap();
    let saved=snapshot.take_scenario_resources().unwrap();
    owner.use_personal_rules(Default::default());
    let restored_rules=owner.project_saved_scenario_rules(saved.processed_rules()).unwrap();
    assert_eq!(restored_rules.simulation_config_hash(),digest);
    assert!(restored_rules.match_cheat().unwrap().land_vehicle_clones());
    snapshot.attach_drivers(SimDrivers{ext:Some(crate::sim::ext_modules::driver()),..SimDrivers::NONE});
    let mut restored=snapshot.restore_checkpoint_map_for_test(&restored_rules,
        restored_rules.overlay_registry(),terrain,speed).unwrap();
    restored.resolve_type_handles(&restored_rules);
    (restored_rules,restored)
}

#[test]
fn match_cheat_b2_saved_delivered_copy_no_repeat() {
    // This fixture holds multiple complete worlds and Rules across save/load.
    // Use the game's existing stack contract, not libtest's default 2 MiB.
    vera20k_util::test_fixture::on_game_stack(match_cheat_b2_saved_delivered_copy_no_repeat_body);
}

fn match_cheat_b2_saved_delivered_copy_no_repeat_body() {
    use crate::sim::production::ProductionCategory;
    let (mut owner,rules,mut sim,_,_)=match_cheat_b2_world(true,false,false);
    let house=sim.houses().order()[0];
    match_cheat_b2_order(&mut sim,&rules,&[]);
    for _ in 0..12 {match_cheat_b2_tick(&mut sim,&rules);}
    assert!(match_cheat_b2_tanks(&sim).is_empty());
    let held=sim.production().factories().owner_view(house,ProductionCategory::Vehicle)
        .and_then(|v|v.object).and_then(|o|o.entity_id).expect("unsettled paid original");
    let before=sim.houses()[&house].economy().available_money();
    let (rules,mut restored)=match_cheat_b2_roundtrip(&mut owner,rules,&sim);
    assert_eq!(restored.houses()[&house].economy().available_money(),before);
    assert_eq!(restored.production().factories().owner_view(house,ProductionCategory::Vehicle)
        .and_then(|v|v.object).and_then(|o|o.entity_id),Some(held));
    match_cheat_b2_deliver(&mut sim,&rules);
    match_cheat_b2_deliver(&mut restored,&rules);
    match_cheat_b2_check_copies(&sim,&rules,2);
    match_cheat_b2_check_copies(&restored,&rules,2);
    let ids=match_cheat_b2_tanks(&sim);
    assert_eq!(match_cheat_b2_tanks(&restored),ids);
    let balance=sim.houses()[&house].economy().available_money();
    assert_eq!(restored.houses()[&house].economy().available_money(),balance);
    let digest=rules.simulation_config_hash();
    let (rules,mut restored)=match_cheat_b2_roundtrip(&mut owner,rules,&restored);
    assert_eq!(match_cheat_b2_tanks(&restored),ids);
    match_cheat_b2_check_copies(&restored,&rules,2);
    for _ in 0..20 {match_cheat_b2_tick(&mut restored,&rules);}
    assert_eq!(match_cheat_b2_tanks(&restored),ids);
    assert_eq!(restored.houses()[&house].economy().available_money(),balance);
    match_cheat_b2_check_copies(&restored,&rules,2);
    eprintln!("R26-B2a saved copy: digest={digest:#x} pending={held} ids={ids:?} money={balance} pre/post-delivery restore, no repeat, zero refund persisted");
}

#[test]
fn match_cheat_b2_profile_independent_and_legacy_identity() {
    use crate::rules::personal_rules::MatchCheatProfile;
    let profile=MatchCheatProfile::approve_with_land_vehicle_clones(0,"Player".into(),1,0,1,true).unwrap();
    assert_eq!((profile.income(),profile.opening_credits(),profile.power()),(1,0,1));
    assert_eq!(profile.audit(),"v2:0:Player:1:0:1:land_vehicle_clones");
    let decoded:MatchCheatProfile=serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap();
    assert_eq!(decoded,profile);
    let legacy:MatchCheatProfile=serde_json::from_str(r#"{"seat":0,"owner":"Player","income":2,"opening_credits":500,"power":3}"#).unwrap();
    assert!(!legacy.land_vehicle_clones());
    assert_eq!(legacy.audit(),"v1:0:Player:2:500:3");
    let (_,rules,_,_)=match_cheat_b1_world(true);
    assert_eq!(rules.simulation_config_hash(),0x2ee8d08d2d85e71);
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    assert!(descriptor.approve_match_cheat(MatchCheatProfile::approve_with_land_vehicle_clones(
        1,"Computer1".into(),1,0,1,true).unwrap()).is_err());
    descriptor.approve_match_cheat(profile).unwrap();
    assert!(descriptor.validate_match_cheat(false).is_err());
    eprintln!("R26-B2a profile: clone-only neutral economy/power; v1 digest retained; computer and LAN denied");
}

#[test]
fn match_cheat_b2_busy_independent_holder_is_not_replaced() {
    use crate::sim::production::ProductionCategory;
    let (_,rules,mut sim,first,second)=match_cheat_b2_world(true,true,false);
    match_cheat_b2_order(&mut sim,&rules,&[first]);
    // Stagger actual orders. Native construction requires at least 54 steps.
    for _ in 0..12 {match_cheat_b2_tick(&mut sim,&rules);}
    assert!(match_cheat_b2_tanks(&sim).is_empty());
    match_cheat_b2_order(&mut sim,&rules,&[second]);
    let held=sim.production().factories().player_building_view(second,ProductionCategory::Vehicle)
        .and_then(|v|v.object).and_then(|o|o.entity_id).expect("second paid product");
    match_cheat_b2_deliver(&mut sim,&rules);
    match_cheat_b2_check_copies(&sim,&rules,1);
    assert_eq!(sim.production().factories().player_building_view(second,ProductionCategory::Vehicle)
        .and_then(|v|v.object).and_then(|o|o.entity_id),Some(held));
    eprintln!("R26-B2a busy independent holder: first delivered, second paid identity={held} retained, no free copy");
}


// R26-B2b1: each new class is an independent trusted match bit. A
// fixture builds actual factories, then pays through the real queue and
// waits for native delivery; no product is spawned as a test shortcut.
fn match_cheat_b2b_fixture(
    category:crate::sim::production::ProductionCategory, mask:u8,
    independent:bool, count:usize, limit:Option<i32>, dry_exit:bool,
)->(crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet,Simulation,Vec<u64>) {
    use crate::rules::personal_rules::{MatchCheatProfile,PersonalRules};
    use crate::rules::process_owner::{NativeRulesProcessOwner,NativeScenarioRulesPrefix};
    use crate::sim::production::ProductionCategory as C;
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    if mask!=0 {
        descriptor.approve_match_cheat(MatchCheatProfile::approve_with_mobile_clones(
            0,"Player".into(),1,0,1,mask).unwrap()).unwrap();
    }
    let mut personal:PersonalRules=descriptor.personal_rules().cloned().unwrap_or_default();
    personal.set_per_factory_queues(independent);
    descriptor.set_personal_rules(personal.clone());
    let limit=limit.map(|n|format!("BuildLimit={n}\n")).unwrap_or_default();
    let ini=clear_ground_ini(&format!(
        "[General]\nBuildSpeed=0.1\nSeparateAircraft=yes\nPadAircraft=B2BPLANE\nRefundPercent=50%\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=B2BBAR\n1=B2BYARD\n2=B2BAIR\n3=B2BGRIND\n4=B2BDUMMY\n\
         [InfantryTypes]\n0=B2BSOLDIER\n[VehicleTypes]\n0=B2BBOAT\n[AircraftTypes]\n0=B2BPLANE\n\
         [B2BBAR]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=InfantryType\nGDIBarracks=yes\n\
         [B2BYARD]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=UnitType\nWeaponsFactory=yes\nNaval=yes\n\
         [B2BAIR]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=AircraftType\nHelipad=yes\nUnitReload=yes\nNumberOfDocks=1\n\
         [B2BGRIND]\nOwner=Americans,Russians\nStrength=1000\nGrinding=yes\n\
         [B2BDUMMY]\nOwner=Americans,Russians\nStrength=1000\n\
         [B2BSOLDIER]\nOwner=Americans,Russians\nStrength=100\nSpeed=4\nCost=540\nSoylent=270\nTechLevel=1\n\
         SpeedType=Foot\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Infantry\n{limit}\
         [B2BBOAT]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\nNaval=yes\n\
         SpeedType=Float\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Water\n\
         [B2BPLANE]\nOwner=Americans,Russians\nStrength=150\nSpeed=14\nCost=540\nTechLevel=1\nAmmo=1\n\
         Landable=yes\nAirportBound=yes\nFighter=yes\nPrimary=B2BGUN\nDock=B2BAIR\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [B2BGUN]\nDamage=10\nRange=6\nROF=60\nProjectile=B2BSHOT\nWarhead=B2BWH\n\
         [B2BSHOT]\nROT=0\n[B2BWH]\nVerses=100%\n"
    ));
    let art=IniFile::from_str("[B2BBAR]\nFoundation=1x1\n[B2BYARD]\nFoundation=1x1\n\
        [B2BAIR]\nFoundation=3x2\nDockingOffset0=0,-128,0\n\
        [B2BGRIND]\nFoundation=1x1\n[B2BDUMMY]\nFoundation=1x1\n");
    let mut owner=NativeRulesProcessOwner::from_cold_start_sources(
        ini,None,art,std::sync::Arc::default(),Default::default()).unwrap();
    owner.use_personal_rules(personal);
    let (rules,_,_,_)=owner.load_scenario(NativeScenarioRulesPrefix::NonCampaign(None),
        &IniFile::from_str("")).expect("trusted mobile Rules").into_parts();
    assert_eq!(rules.general.per_factory_queues,independent);
    descriptor.validate_countries(&rules).unwrap();
    let mut sim=Simulation::with_seed(0xB2B1);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
    let (w,h)={let terrain=sim.resolved_terrain().unwrap();(terrain.width(),terrain.height())};
    *sim.overlay_grid_mut_for_test()=Some(crate::sim::overlay_grid::OverlayGrid::new(w,h));
    if category==C::Ship {
        use crate::map::resolved_terrain::zone_class;
        use crate::rules::terrain_rules::LandType;
        let terrain=sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        // Dry variant has exactly one admissible Float cell: the paid
        // original occupies it, and the second yard has no water exit.
        for (cx,cy) in [(9u16,8u16),(21,20),(9,20)] {
            if dry_exit && (cx,cy)!=(9,8) {continue;}
            let cell=terrain.cell_mut_for_test(cx,cy).unwrap();
            cell.land_type=LandType::Water.as_index();
            cell.base_land_type=cell.land_type;
            cell.zone_type=zone_class::WATER;
            cell.ground_walk_blocked=true;
            cell.base_ground_walk_blocked=true;
            cell.speed_costs.foot=None;cell.speed_costs.track=None;cell.speed_costs.wheel=None;
            cell.speed_costs.float=Some(crate::util::native_x87::NativeF32Bits::ONE);
            cell.base_speed_costs=cell.speed_costs;
        }
        assert!(sim.rebuild_dynamic_navigation(&rules));
    }
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        &mut sim,&Default::default(),&rules,&descriptor);
    let factory=match category {C::Infantry=>"B2BBAR",C::Ship=>"B2BYARD",C::Aircraft=>"B2BAIR",_=>panic!("new mobile class")};
    let mut ids=Vec::new();
    // Unlike the naval/land exits, GetDockCellForObject first requires
    // MapClass::In_Bounds (Size diamond, not rectangular terrain storage).
    // The original (8,8) barracks and every stock fallback dock were outside
    // the arena's W=20 near diagonal. Keep only the infantry fixture inside.
    let origins=if category==C::Infantry {[(12,12),(20,20),(12,20)]}
        else {[(8,8),(20,20),(8,20)]};
    for (x,y) in origins.into_iter().take(count) {
        let id=sim.spawn_object(factory,"Player",x,y,0,&rules).expect("compatible factory");
        if category==C::Infantry {
            let entity=sim.entities().get(id).expect("authored barracks");
            let origin=(entity.position.rx() as i16,entity.position.ry() as i16);
            let preferred=(origin.0+1,origin.1+2);
            // 1x1 foundation, stock GDIBarracks preferred dock, no ExitCoord:
            // dock_exit_coordinate_and_facing moves each outside axis inward.
            let unlimbo=(origin.0,origin.1+1);
            assert_eq!(origin,(x as i16,y as i16));
            assert!(sim.map_cell_in_bounds(origin),"barracks outside native Size diamond");
            assert!(sim.map_cell_in_bounds(preferred),"preferred dock outside native Size diamond");
            assert!(sim.map_cell_in_bounds(unlimbo),"unlimbo outside native Size diamond");
            eprintln!("R26-B2b1-C1 infantry fixture: factory={id} origin={origin:?} preferred={preferred:?} expected_unlimbo={unlimbo:?} map_size={:?}",sim.map_size_diamond());
        }
        ids.push(id);
    }
    sim.spawn_object("B2BDUMMY","Computer1",25,5,0,&rules).unwrap();
    sim.resolve_type_handles(&rules);
    (owner,rules,sim,ids)
}
fn match_cheat_b2b_name(category:crate::sim::production::ProductionCategory)->&'static str {
    use crate::sim::production::ProductionCategory as C;
    match category {C::Infantry=>"B2BSOLDIER",C::Ship=>"B2BBOAT",C::Aircraft=>"B2BPLANE",_=>panic!("new mobile class")}
}
fn match_cheat_b2b_products(sim:&Simulation,category:crate::sim::production::ProductionCategory,
    include_limbo:bool)->Vec<u64> {
    let owner=sim.houses().order()[0];
    let mut ids:Vec<_>=sim.entities().ids_of_categories(|c|c==crate::map::entities::EntityCategory::from(category.object_category()))
        .into_iter().filter(|&id|sim.entities().get_with_status(id).is_some_and(|(e,status)|
            e.owner()==owner && sim.interner().resolve(e.type_ref())==match_cheat_b2b_name(category)
                && status.is_object_alive() && (include_limbo || !status.in_limbo()))).collect();
    ids.sort_unstable();ids
}
fn match_cheat_b2b_order(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,scope:&[u64]) {
    use crate::sim::{production,world::FrameEffects};
    let owner=sim.houses().order()[0];
    let name=match_cheat_b2b_name(category);
    if rules.general.per_factory_queues {
        production::queue_demand(sim,rules,owner,name,scope,false,&mut FrameEffects::default()).unwrap();
    } else {
        production::enqueue_by_type(sim,rules,owner,name,&mut FrameEffects::default(),false).unwrap();
    }
}
fn match_cheat_b2b_deliver(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,prior_count:usize) {
    use crate::sim::{production::{self,ProductionPlacement},world::FrameEffects};
    let owner=sim.houses().order()[0];
    for _ in 0..2400 {
        if match_cheat_b2b_products(sim,category,false).len()>prior_count {return;}
        if !rules.general.per_factory_queues && sim.production().factories()
            .owner_view(owner,category).is_some_and(|v|v.complete_object().is_some()) {
            production::place_production_with_overlays(sim,rules,owner,
                ProductionPlacement::Mobile{category},Some(rules.overlay_registry()),&mut FrameEffects::default()).unwrap();
            if match_cheat_b2b_products(sim,category,false).len()>prior_count {return;}
        }
        match_cheat_b2_tick(sim,rules);
    }
    panic!("native paid mobile production failed to deliver: {category:?}");
}
fn match_cheat_b2b_check(sim:&Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,expected:usize,free:usize)->Vec<u64> {
    let ids=match_cheat_b2b_products(sim,category,false);
    assert_eq!(ids.len(),expected);
    assert_eq!(match_cheat_b2b_products(sim,category,true),ids,"no orphan limbo product");
    let copies:Vec<_>=ids.iter().copied().filter(|id|sim.entities().get(*id).unwrap().is_match_free_clone()).collect();
    assert_eq!(copies.len(),free);
    for id in &ids {
        let refund=crate::sim::production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),rules,*id).unwrap();
        if copies.contains(id) {assert_eq!(refund,0);} else {assert!(refund>0);}
    }
    ids
}
#[test]
fn match_cheat_b2b_infantry_legacy_mask_and_stable_factory_order() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    for (mask,expected) in [(0,1),(P::CLONE_LAND,1),(P::CLONE_INFANTRY,2)] {
        let (_,rules,mut sim,factories)=match_cheat_b2b_fixture(C::Infantry,mask,false,3,Some(2),false);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2b_order(&mut sim,&rules,C::Infantry,&[]);
        match_cheat_b2b_deliver(&mut sim,&rules,C::Infantry,0);
        let ids=match_cheat_b2b_check(&sim,&rules,C::Infantry,expected,expected-1);
        let paid=before-sim.houses()[&owner].economy().available_money();
        assert_eq!(paid,540);
        if expected==2 {
            let copy=ids.iter().find(|id|sim.entities().get(**id).unwrap().is_match_free_clone()).unwrap();
            assert!(sim.entities().get(*copy).unwrap().has_live_contact_with(factories[1]),
                "the smaller compatible idle factory ID gets the last capacity");
            assert!(!sim.entities().get(*copy).unwrap().has_live_contact_with(factories[2]));
        }
        eprintln!("R26-B2b1 infantry: mask={mask} factories={factories:?} products={ids:?} paid={paid}, stable order and legacy isolation");
    }
}
#[test]
fn match_cheat_b2b_independent_infantry_native_completion() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    let (_,rules,mut sim,factories)=match_cheat_b2b_fixture(C::Infantry,P::CLONE_INFANTRY,true,2,None,false);
    let owner=sim.houses().order()[0];
    let before=sim.houses()[&owner].economy().available_money();
    match_cheat_b2b_order(&mut sim,&rules,C::Infantry,&[factories[0]]);
    match_cheat_b2b_deliver(&mut sim,&rules,C::Infantry,0);
    let ids=match_cheat_b2b_check(&sim,&rules,C::Infantry,2,1);
    assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
    for id in factories {
        assert!(sim.production().factories().player_building_view(id,C::Infantry)
            .is_none_or(|v|v.object.is_none()&&v.queue.is_empty()));
    }
    assert!(sim.production().demands().is_empty());
    eprintln!("R26-B2b1 independent infantry: products={ids:?} paid=540, no free holder");
}
#[test]
fn naval_production_delivers_an_icebreaker_and_its_free_copy_on_water() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::production::ProductionCategory::Ship;

    let (mut owner, _, mut sim, _) =
        match_cheat_b2b_fixture(Ship, P::CLONE_NAVAL, false, 2, None, false);
    let map = IniFile::from_str(
        "[General]\nVeraIceRisk=yes\n[Water]\nFloat=100%\n[B2BBOAT]\nWeight=3\n\
         Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n",
    );
    let (rules, _, _, _) = owner
        .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &map)
        .unwrap()
        .into_parts();
    assert!(
        rules
            .general
            .ice
            .is_icebreaker(rules.object("B2BBOAT").unwrap())
    );
    // The fixture hand-paints Float-only water before the map override.
    // Resolve the same three exits with the map's new movement costs.
    let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
    for (x, y) in [(9, 8), (21, 20), (9, 20)] {
        let cell = terrain.cell_mut_for_test(x, y).unwrap();
        cell.speed_costs = rules.terrain_rules.row(LandType::Water).speed_costs;
        cell.base_speed_costs = cell.speed_costs;
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    match_cheat_b2b_order(&mut sim, &rules, Ship, &[]);
    match_cheat_b2b_deliver(&mut sim, &rules, Ship, 0);
    for id in match_cheat_b2b_check(&sim, &rules, Ship, 2, 1) {
        let p = &sim.entities().get(id).unwrap().position;
        let cell = sim
            .resolved_terrain()
            .unwrap()
            .cell(p.rx(), p.ry())
            .unwrap();
        assert_eq!(cell.land_type, LandType::Water.as_index());
    }
}

#[test]
fn match_cheat_b2b_naval_water_and_refused_copy_cleanup() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::production::ProductionCategory as C;
    for dry in [false,true] {
        let (_,rules,mut sim,_)=match_cheat_b2b_fixture(C::Ship,P::CLONE_NAVAL,false,2,None,dry);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2b_order(&mut sim,&rules,C::Ship,&[]);
        let next=sim.next_stable_object_id();
        match_cheat_b2b_deliver(&mut sim,&rules,C::Ship,0);
        let expected=if dry{1}else{2};
        let ids=match_cheat_b2b_check(&sim,&rules,C::Ship,expected,expected-1);
        assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
        assert_eq!(sim.next_stable_object_id(),next+1,"one actual free constructor, even if exit refuses");
        let positions:Vec<_>=ids.iter().map(|id| {
            let e=sim.entities().get(*id).unwrap();
            let cell=sim.resolved_terrain().unwrap().cell(e.position.rx(),e.position.ry()).unwrap();
            assert_eq!(cell.land_type,LandType::Water.as_index());
            (e.position.rx(),e.position.ry())
        }).collect();
        if !dry {assert_ne!(positions[0],positions[1],"separate real naval exits");}
        if dry {assert!(sim.entities().get(next).is_none(),"failed limbo copy must be disposed");}
        for _ in 0..20 {match_cheat_b2_tick(&mut sim,&rules);}
        assert_eq!(sim.next_stable_object_id(),next+1,"no deferred repeat");
        assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
        eprintln!("R26-B2b1 naval: dry_exit={dry} products={ids:?} water_cells={positions:?} attempted_copy={next} paid=540, water only, no orphan/no repeat");
    }
}
#[test]
fn match_cheat_b2b_aircraft_native_docks_and_capacity() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    for independent in [false,true] {
        let (_,rules,mut sim,factories)=match_cheat_b2b_fixture(C::Aircraft,P::CLONE_AIRCRAFT,independent,2,None,false);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2b_order(&mut sim,&rules,C::Aircraft,&[factories[0]]);
        match_cheat_b2b_deliver(&mut sim,&rules,C::Aircraft,0);
        let ids=match_cheat_b2b_check(&sim,&rules,C::Aircraft,2,1);
        assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
        for factory in factories {
            let plane=ids.iter().find(|id|sim.entities().get(**id).unwrap().has_live_contact_with(factory))
                .expect("each real aircraft must have its own native radio dock");
            assert!(sim.entities().get(factory).unwrap().has_live_contact_with(*plane));
        }
        let third=if independent {
            production::queue_demand(&mut sim,&rules,owner,"B2BPLANE",&[],false,&mut FrameEffects::default())
        } else {
            production::enqueue_by_type(&mut sim,&rules,owner,"B2BPLANE",&mut FrameEffects::default(),false)
        };
        assert!(third.is_err(),"native PadAircraft capacity refuses a third paid order");
        eprintln!("R26-B2b1 aircraft: independent={independent} products={ids:?} paid=540, distinct docks, full capacity refuses");
    }
}
#[test]
fn match_cheat_b2b_profile_v3_and_old_v2_digest() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    let old=P::approve_with_land_vehicle_clones(0,"Player".into(),1,0,1,true).unwrap();
    assert_eq!(old.mobile_clone_mask(),P::CLONE_LAND);
    assert_eq!(old.audit(),"v2:0:Player:1:0:1:land_vehicle_clones");
    let (_,rules,_,_,_)=match_cheat_b2_world(true,false,false);
    assert_eq!(rules.simulation_config_hash(),0x85370524d20da193,"accepted B2a digest unchanged");
    let mask=P::CLONE_INFANTRY|P::CLONE_NAVAL|P::CLONE_AIRCRAFT;
    let profile=P::approve_with_mobile_clones(0,"Player".into(),1,0,1,mask).unwrap();
    assert_eq!(profile.audit(),"v3:0:Player:1:0:1:mobile_clones:14");
    assert!(!profile.land_vehicle_clones());
    let json=serde_json::to_string(&profile).unwrap();
    let decoded:P=serde_json::from_str(&json).unwrap();
    assert_eq!(decoded,profile);
    assert!(P::approve_with_mobile_clones(0,"Player".into(),1,0,1,16).is_err());
    assert!(serde_json::from_str::<P>(r#"{"seat":0,"owner":"Player","income":1,"opening_credits":0,"power":1,"additional_mobile_clones":1}"#).is_err());
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    assert!(descriptor.approve_match_cheat(P::approve_with_mobile_clones(1,"Computer1".into(),1,0,1,mask).unwrap()).is_err());
    descriptor.approve_match_cheat(profile).unwrap();
    assert!(descriptor.validate_match_cheat(false).is_err());
    eprintln!("R26-B2b1 profile: v2 digest retained; v3 mask={mask}; land not implied; unknown bits, computer and LAN denied");
}
#[test]
fn match_cheat_b2b_saved_mobile_profile_and_copy() {
    vera20k_util::test_fixture::on_game_stack(match_cheat_b2b_saved_mobile_profile_and_copy_body);
}
fn match_cheat_b2b_saved_mobile_profile_and_copy_body() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    for (category,mask) in [(C::Infantry,P::CLONE_INFANTRY),(C::Ship,P::CLONE_NAVAL),
        (C::Aircraft,P::CLONE_AIRCRAFT)] {
        let (mut owner,rules,mut sim,_)=match_cheat_b2b_fixture(category,mask,false,2,None,false);
        let house=sim.houses().order()[0];
        match_cheat_b2b_order(&mut sim,&rules,category,&[]);
        match_cheat_b2b_deliver(&mut sim,&rules,category,0);
        let ids=match_cheat_b2b_check(&sim,&rules,category,2,1);
        let money=sim.houses()[&house].economy().available_money();
        let digest=rules.simulation_config_hash();
        let (restored_rules,mut restored)=match_cheat_b2b_roundtrip(&mut owner,rules,&sim);
        assert_eq!(restored_rules.match_cheat().unwrap().mobile_clone_mask(),mask);
        assert_eq!(match_cheat_b2b_check(&restored,&restored_rules,category,2,1),ids);
        for _ in 0..20 {match_cheat_b2_tick(&mut restored,&restored_rules);}
        assert_eq!(match_cheat_b2b_check(&restored,&restored_rules,category,2,1),ids);
        assert_eq!(restored.houses()[&house].economy().available_money(),money);
        eprintln!("R26-B2b1 saved mobile: category={category:?} digest={digest:#x} products={ids:?} money={money}, v3 mask={mask} retained, no repeat");
    }
}

fn match_cheat_b2b_roundtrip(
    owner:&mut crate::rules::process_owner::NativeRulesProcessOwner,
    rules:crate::rules::ruleset::RuleSet,sim:&Simulation,
)->(crate::rules::ruleset::RuleSet,Simulation) {
    use crate::sim::{drivers::SimDrivers,snapshot::GameSnapshot};
    use crate::sim::snapshot::scenario_resources::{SavedScenarioResourcesRef,SavedMapMetadata};
    let digest=rules.simulation_config_hash();
    let speed=sim.terrain_speed_config().clone();
    let terrain=sim.resolved_terrain().unwrap().clone();
    let mut resources=crate::sim::runtime::SimResources::new(rules);
    resources.terrain_template=Some(terrain.clone());
    let source=crate::map::source::LoadedMapSource::Loose{
        cache_lease:Default::default(),path:"/nonexistent/b2.map".into(),payload_len:7,
        source_sha256:"b2-fixture".into(),
    };
    let saved=SavedScenarioResourcesRef::capture(
        &resources,owner.saved_scenario_rules().unwrap(),owner.fixed_art().content_hash(),
        terrain.capture_saved_template().unwrap(),
        SavedMapMetadata::capture(1,&source,&Default::default(),&Default::default(),
            &Default::default(),&[],&Default::default(),&Default::default(),
            &Default::default(),0,None,[-1,-1],false),
    );
    let local_view=crate::sim::snapshot::saved_local_view::SavedLocalView::new(
        [[0,0];4],Vec::new(),false,None,Default::default()).unwrap();
    let bytes=GameSnapshot::save_validated_with_presentation(
        sim,1,digest,"B2 native production checkpoint",0,&[],&[],None,None,Some(&local_view),Some(&saved)).unwrap();
    let mut snapshot=GameSnapshot::load_with_resources(&bytes).unwrap();
    let saved=snapshot.take_scenario_resources().unwrap();
    owner.use_personal_rules(Default::default());
    let restored_rules=owner.project_saved_scenario_rules(saved.processed_rules()).unwrap();
    assert_eq!(restored_rules.simulation_config_hash(),digest);
    assert!(restored_rules.match_cheat().unwrap().any_mobile_clones());
    snapshot.attach_drivers(SimDrivers{ext:Some(crate::sim::ext_modules::driver()),..SimDrivers::NONE});
    let mut restored=snapshot.restore_checkpoint_map_for_test(&restored_rules,
        restored_rules.overlay_registry(),terrain,speed).unwrap();
    restored.resolve_type_handles(&restored_rules);
    (restored_rules,restored)
}


#[test]
fn match_cheat_b2b_native_grinder_consumes_free_copy_without_credit() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    let (_,rules,mut sim,_)=match_cheat_b2b_fixture(C::Infantry,P::CLONE_INFANTRY,false,2,None,false);
    let owner=sim.houses().order()[0];
    let grinder=sim.spawn_object("B2BGRIND","Player",14,14,0,&rules).unwrap();
    sim.resolve_type_handles(&rules);
    match_cheat_b2b_order(&mut sim,&rules,C::Infantry,&[]);
    match_cheat_b2b_deliver(&mut sim,&rules,C::Infantry,0);
    let ids=match_cheat_b2b_check(&sim,&rules,C::Infantry,2,1);
    let free=*ids.iter().find(|id|sim.entities().get(**id).unwrap().is_match_free_clone()).unwrap();
    let original=*ids.iter().find(|id|**id!=free).unwrap();
    let quote=crate::sim::production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),&rules,original).unwrap();
    assert!(quote>0);
    for (id,refund) in [(free,0),(original,quote)] {
        let before=sim.houses()[&owner].economy().available_money();
        assert!(sim.foot_enter_grinder(id,&rules),"native grinder seek admitted");
        sim.apply_call_follow_ups_for_test(&rules);
        for _ in 0..2400 {
            if sim.entities().get(id).is_none(){break;}
            match_cheat_b2_tick(&mut sim,&rules);
        }
        assert!(sim.entities().get(id).is_none(),"native grinder must consume real product {id}");
        assert!(sim.entities().get(grinder).is_some());
        let credited=sim.houses()[&owner].economy().available_money()-before;
        assert_eq!(credited,refund);
        eprintln!("R26-B2b1 grinder: product={id} free={} credited={credited} consumed=true",id==free);
    }
}

#[test]
fn match_cheat_b2b_computer_explicit_native_factory_ai_completion() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production,world::FrameEffects};
    let profile=P::approve_with_computer_mobile_clones(1,"Computer1".into(),1,1,P::CLONE_LAND).unwrap();
    assert_eq!(profile.audit(),"v3:1:Computer1:1:0:1:computer_mobile_clones:1");
    let decoded:P=serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap();
    assert_eq!(decoded,profile);
    assert!(P::approve_with_computer_mobile_clones(1,"Computer1".into(),1,1,P::CLONE_INFANTRY).is_err());
    let mut invalid=match_cheat_b1_launch_fixture(false);
    assert!(invalid.approve_match_cheat(P::approve_with_computer_mobile_clones(
        0,"Player".into(),1,1,P::CLONE_LAND).unwrap()).is_err());

    let mut costs=Vec::new();
    for enabled in [false,true] {
        let mut descriptor=match_cheat_b1_launch_fixture(false);
        if enabled {descriptor.approve_match_cheat(profile.clone()).unwrap();}
        let ini=clear_ground_ini(
            "[General]\nBuildSpeed=0.1\n[IQ]\nProduction=100\n\
             [Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=B2AIFACT\n1=B2AIDUMMY\n\
             [VehicleTypes]\n0=B2AITANK\n\
             [B2AIFACT]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
             Factory=UnitType\nWeaponsFactory=yes\nTechLevel=1\n\
             [B2AIDUMMY]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
             [B2AITANK]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n");
        let (_,rules)=match_cheat_rules(ini,descriptor.personal_rules().cloned().unwrap_or_default());
        descriptor.validate_countries(&rules).unwrap();
        let mut sim=Simulation::with_seed(0xB2B2);
        sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
        let (w,h)={let t=sim.resolved_terrain().unwrap();(t.width(),t.height())};
        *sim.overlay_grid_mut_for_test()=Some(crate::sim::overlay_grid::OverlayGrid::new(w,h));
        crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
            &mut sim,&Default::default(),&rules,&descriptor);
        sim.spawn_object("B2AIDUMMY","Player",25,5,0,&rules).unwrap();
        let first=sim.spawn_object("B2AIFACT","Computer1",8,8,0,&rules).unwrap();
        let second=sim.spawn_object("B2AIFACT","Computer1",20,20,0,&rules).unwrap();
        sim.resolve_type_handles(&rules);
        let owner=sim.houses().order()[1];
        let before=sim.houses()[&owner].economy().available_money();
        let held=production::start_one_stock_ai_vehicle_for_test(&mut sim,&rules,first,0,
            &mut FrameEffects::default()).expect("actual AI Factory_AI start");
        assert!(sim.entities().get_with_status(held).unwrap().1.in_limbo());
        let quote=sim.entities().get(held).unwrap().production_start_price();
        assert!(quote>0);
        assert_eq!(sim.production().factories().building_factory(first).unwrap().object().unwrap().entity_id,Some(held));
        for _ in 0..2400 {
            if sim.entities().get_with_status(held).is_some_and(|(_,status)|!status.in_limbo()) {break;}
            match_cheat_b2_tick(&mut sim,&rules);
        }
        let mut ids:Vec<_>=sim.entities().ids_of_categories(|c|c.is_unit())
            .into_iter().filter(|id|sim.entities().get_with_status(*id).is_some_and(|(e,status)|
                e.owner()==owner && sim.interner().resolve(e.type_ref())=="B2AITANK"
                    && status.is_object_alive() && !status.in_limbo())).collect();
        ids.sort_unstable();
        assert!(ids.contains(&held),"original native product actually exited");
        assert_eq!(ids.len(),if enabled{2}else{1});
        assert_eq!(ids.iter().filter(|id|sim.entities().get(**id).unwrap().is_match_free_clone()).count(),
            if enabled{1}else{0});
        if enabled {
            let copy=*ids.iter().find(|id|**id!=held).unwrap();
            assert!(sim.entities().get(copy).unwrap().has_live_contact_with(second));
            assert_eq!(production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),&rules,copy),Some(0));
        }
        let paid=before-sim.houses()[&owner].economy().available_money();
        assert_eq!(paid,quote);
        costs.push(paid);
        assert!(sim.production().factories().building_factory(first).is_none());
        assert!(sim.production().factories().building_factory(second).is_none());
        eprintln!("R26-B2b1 computer Factory_AI: enabled={enabled} held={held} products={ids:?} paid={paid}, no extra paid holder");
    }
    assert_eq!(costs[0],costs[1],"same native AI paid cost with clone OFF and ON");
}

fn match_cheat_b2b2_fixture(
    category:crate::sim::production::ProductionCategory, mask:u8,
    independent:bool, count:usize, computer:bool, docks:u8, vat:bool,
)->(crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet,Simulation,Vec<u64>) {
    use crate::rules::personal_rules::{MatchCheatProfile,PersonalRules};
    use crate::rules::process_owner::{NativeRulesProcessOwner,NativeScenarioRulesPrefix};
    use crate::sim::production::ProductionCategory as C;
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    if mask!=0 {
        let profile=if computer {
            MatchCheatProfile::approve_with_computer_class_clones(1,"Computer1".into(),1,1,mask)
        } else {
            MatchCheatProfile::approve_with_mobile_clones(0,"Player".into(),1,0,1,mask)
        }.unwrap();
        descriptor.approve_match_cheat(profile).unwrap();
    }
    let mut personal:PersonalRules=descriptor.personal_rules().cloned().unwrap_or_default();
    personal.set_per_factory_queues(independent);
    descriptor.set_personal_rules(personal.clone());
    assert!(!computer || !independent);
    let house_name=if computer {"Computer1"} else {"Player"};
    let other_name=if computer {"Player"} else {"Computer1"};
    let mut ini=clear_ground_ini(&format!(
        "[General]\nBuildSpeed=0.1\nSeparateAircraft=yes\nPadAircraft=B2BPLANE\nRefundPercent=50%\nRepairStep=10\nRepairPercent=25%\n[IQ]\nProduction=100\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=B2BBAR\n1=B2BYARD\n2=B2BAIR\n3=B2BGRIND\n4=B2BDUMMY\n5=B2BVAT\n6=B2BLAND\n7=B2BDEPOT\n\
         [InfantryTypes]\n0=B2BSOLDIER\n[VehicleTypes]\n0=B2BBOAT\n1=B2BTANK\n[AircraftTypes]\n0=B2BPLANE\n\
         [B2BBAR]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=InfantryType\nGDIBarracks=yes\n\
         [B2BYARD]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=UnitType\nWeaponsFactory=yes\nNaval=yes\n\
         [B2BAIR]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=AircraftType\nHelipad=yes\nUnitReload=yes\nNumberOfDocks={docks}\n\
         [B2BGRIND]\nOwner=Americans,Russians\nStrength=1000\nGrinding=yes\n\
         [B2BDUMMY]\nOwner=Americans,Russians\nStrength=1000\n\
         [B2BSOLDIER]\nOwner=Americans,Russians\nStrength=100\nSpeed=4\nCost=540\nSoylent=270\nTechLevel=1\n\
         SpeedType=Foot\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Infantry\n\
         [B2BVAT]\nOwner=Americans,Russians\nStrength=1000\nCloning=yes\n\
         [B2BLAND]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=UnitType\nWeaponsFactory=yes\n\
         [B2BDEPOT]\nOwner=Americans,Russians\nStrength=1000\nUnitRepair=yes\nNumberOfDocks=1\n\
         [B2BTANK]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
         [B2BBOAT]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\nNaval=yes\n\
         SpeedType=Float\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Water\n\
         [B2BPLANE]\nOwner=Americans,Russians\nStrength=150\nSpeed=14\nCost=540\nTechLevel=1\nAmmo=1\n\
         Landable=yes\nAirportBound=yes\nFighter=yes\nPrimary=B2BGUN\nDock=B2BAIR\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [B2BGUN]\nDamage=10\nRange=6\nROF=60\nProjectile=B2BSHOT\nWarhead=B2BWH\n\
         [B2BSHOT]\nROT=0\n[B2BWH]\nVerses=100%\n"
    ));
    let mut art=IniFile::from_str("[B2BBAR]\nFoundation=1x1\n[B2BYARD]\nFoundation=1x1\n\
        [B2BAIR]\nFoundation=3x2\nDockingOffset0=0,-128,0\nDockingOffset1=0,128,0\n\
        [B2BGRIND]\nFoundation=1x1\n[B2BDUMMY]\nFoundation=1x1\n[B2BVAT]\nFoundation=1x1\n[B2BLAND]\nFoundation=1x1\n[B2BDEPOT]\nFoundation=3x2\nDockingOffset0=0,0,0\n");
    // The depot test needs a stock odd-cell foundation: an even-height
    // 3x2 centre is 128 leptons from the nearest cell centre, outside the
    // ordinary Drive depot's <100 service radius. Match the stock GADEPT
    // 3x3 geometry; retain the other fixtures' original ART.
    let repair_scene=category==C::Vehicle && computer;
    if repair_scene {
        // Stock GADEPT and NADEPT use NumberImpassableRows=1 (see
        // building_repair.depot_waiters.json). The reader default -1
        // keeps the building occupant as a blocker even for UnitRepair.
        // Restore the native blocked first strip and open service strip.
        ini.merge(&IniFile::from_str("[B2BDEPOT]\nHasStupidGuardMode=false\nNumberImpassableRows=1\n[B2BLAND]\nExitCoord=512,256,0\n"));
        // Use the stock GAWEAP bay/Drive track geometry for this test
        // that needs products to actually leave their factories before
        // visiting a different structure. Other category tests need
        // only their own delivery witnesses.
        art.merge(&IniFile::from_str("[B2BDEPOT]\nFoundation=3x3\n[B2BLAND]\nFoundation=5x3\n"));
    }
    let mut owner=NativeRulesProcessOwner::from_cold_start_sources(
        ini,None,art.clone(),std::sync::Arc::default(),Default::default()).unwrap();
    owner.use_personal_rules(personal);
    let (mut rules,_,_,_)=owner.load_scenario(NativeScenarioRulesPrefix::NonCampaign(None),
        &IniFile::from_str("")).expect("trusted mobile Rules").into_parts();
    // Scenario processing owns Foundation, but the normal app/headless
    // asset-binding step owns the actual DockingOffset array. Without it
    // B2b2's declared offsets never reached the live rules (pads=[]).
    if (category==C::Aircraft && docks>1) || repair_scene {
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    }
    if category==C::Aircraft && docks>1 {
        let airfield=rules.object("B2BAIR").expect("resolved airfield");
        let pads:Vec<_>=airfield.pads.iter().map(|p|p.lepton_offset).collect();
        assert_eq!(pads,vec![(0,-128,0),(0,128,0)],"native ART pad projection");
        eprintln!("R26-B2b2-C2 bound airfield ART: pads={pads:?}");
    }
    if repair_scene {
        let depot=rules.object("B2BDEPOT").expect("resolved repair depot");
        let pads:Vec<_>=depot.pads.iter().map(|p|p.lepton_offset).collect();
        assert_eq!(pads,vec![(0,0,0)],"native depot ART pad projection");
        assert!(depot.unit_repair && !depot.has_stupid_guard_mode,
            "stock repair depot must execute its Guard service scan");
        assert_eq!(depot.foundation,"3x3");
        assert_eq!(depot.number_impassable_rows,1,"stock depot service strip");
        eprintln!("R26-B2b2-C5 depot entry rules: NumberImpassableRows={}",depot.number_impassable_rows);
        let factory=rules.object("B2BLAND").expect("resolved land factory");
        assert_eq!(factory.foundation,"5x3");
        assert_eq!(factory.exit_coord,Some((512,256,0)));
        eprintln!("R26-B2b2-C3 fixture: depot UnitRepair=true HasStupidGuardMode=false; factory foundation=5x3 ExitCoord={:?}",factory.exit_coord);
    }
    assert_eq!(rules.general.per_factory_queues,independent);
    descriptor.validate_countries(&rules).unwrap();
    let mut sim=Simulation::with_seed(0xB2B1);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
    let (w,h)={let terrain=sim.resolved_terrain().unwrap();(terrain.width(),terrain.height())};
    *sim.overlay_grid_mut_for_test()=Some(crate::sim::overlay_grid::OverlayGrid::new(w,h));
    if category==C::Ship {
        use crate::map::resolved_terrain::zone_class;
        use crate::rules::terrain_rules::LandType;
        let terrain=sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        // Native water exit cells for the two stock yards.
        for (cx,cy) in [(9u16,8u16),(21,20),(9,20)] {
            let cell=terrain.cell_mut_for_test(cx,cy).unwrap();
            cell.land_type=LandType::Water.as_index();
            cell.base_land_type=cell.land_type;
            cell.zone_type=zone_class::WATER;
            cell.ground_walk_blocked=true;
            cell.base_ground_walk_blocked=true;
            cell.speed_costs.foot=None;cell.speed_costs.track=None;cell.speed_costs.wheel=None;
            cell.speed_costs.float=Some(crate::util::native_x87::NativeF32Bits::ONE);
            cell.base_speed_costs=cell.speed_costs;
        }
        assert!(sim.rebuild_dynamic_navigation(&rules));
    }
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        &mut sim,&Default::default(),&rules,&descriptor);
    let factory=match category {C::Infantry=>"B2BBAR",C::Ship=>"B2BYARD",C::Aircraft=>"B2BAIR",C::Vehicle=>"B2BLAND",_=>panic!("new mobile class")};
    let mut ids=Vec::new();
    let origins=if matches!(category,C::Infantry|C::Vehicle) {[(12,12),(20,20),(12,20)]}
        else {[(8,8),(20,20),(8,20)]};
    for (x,y) in origins.into_iter().take(count) {
        let id=sim.spawn_object(factory,house_name,x,y,0,&rules).expect("compatible factory");
        if category==C::Infantry {
            assert!(sim.map_cell_in_bounds((x as i16+1,y as i16+2)));
        }
        ids.push(id);
    }
    sim.spawn_object("B2BDUMMY",other_name,25,5,0,&rules).unwrap();
    if vat {
        assert_eq!(category,C::Infantry);
        sim.spawn_object("B2BVAT",house_name,22,12,0,&rules).expect("stock cloning vat");
    }
    sim.resolve_type_handles(&rules);
    (owner,rules,sim,ids)
}

fn match_cheat_b2b2_products(sim:&Simulation,category:crate::sim::production::ProductionCategory,
    computer:bool,limbo:bool)->Vec<u64> {
    use crate::sim::production::ProductionCategory as C;
    let owner=sim.houses().order()[if computer{1}else{0}];
    let name=if category==C::Vehicle {"B2BTANK"} else {match_cheat_b2b_name(category)};
    let mut ids:Vec<_>=sim.entities().ids_of_categories(|c|c==crate::map::entities::EntityCategory::from(category.object_category()))
        .into_iter().filter(|id|sim.entities().get_with_status(*id).is_some_and(|(e,status)|
            e.owner()==owner && sim.interner().resolve(e.type_ref())==name
                && status.is_object_alive() && (limbo || !status.in_limbo()))).collect();
    ids.sort_unstable();ids
}

fn match_cheat_b2b2_check(sim:&Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,computer:bool,expected:usize,free:usize)->Vec<u64> {
    let ids=match_cheat_b2b2_products(sim,category,computer,false);
    assert_eq!(ids.len(),expected);
    assert_eq!(match_cheat_b2b2_products(sim,category,computer,true),ids,"no orphan held product");
    let copies:Vec<_>=ids.iter().copied().filter(|id|sim.entities().get(*id).unwrap().is_match_free_clone()).collect();
    assert_eq!(copies.len(),free);
    for id in ids.iter().copied() {
        let refund=crate::sim::production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),rules,id).unwrap();
        if copies.contains(&id) {assert_eq!(refund,0);} else {assert!(refund>0);}
    }
    ids
}

fn match_cheat_b2b2_ai_deliver(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,source:u64)->u64 {
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    let held=production::start_one_stock_ai_mobile_for_test(sim,rules,source,category,
        if category==C::Vehicle{1}else{0},&mut FrameEffects::default()).expect("native stock Factory_AI start");
    assert!(sim.entities().get_with_status(held).unwrap().1.in_limbo());
    assert_eq!(sim.production().factories().building_factory(source).unwrap().object().unwrap().entity_id,Some(held));
    for _ in 0..2400 {
        if sim.entities().get_with_status(held).is_some_and(|(_,status)|!status.in_limbo()) {break;}
        match_cheat_b2_tick(sim,rules);
    }
    assert!(sim.entities().get_with_status(held).is_some_and(|(_,status)|!status.in_limbo()&&status.is_object_alive()),
        "native paid stock product {held} did not deliver");
    assert!(sim.production().factories().building_factory(source).is_none());
    held
}

fn match_cheat_b2b2_ai_class(category:crate::sim::production::ProductionCategory,mask:u8) {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    for enabled in [false,true] {
        let (_,rules,mut sim,factories)=match_cheat_b2b2_fixture(category,if enabled{mask}else{0},false,2,true,1,false);
        let house=sim.houses().order()[1];
        let before=sim.houses()[&house].economy().available_money();
        let held=match_cheat_b2b2_ai_deliver(&mut sim,&rules,category,factories[0]);
        let ids=match_cheat_b2b2_check(&sim,&rules,category,true,if enabled{2}else{1},if enabled{1}else{0});
        assert!(ids.contains(&held));
        assert_eq!(before-sim.houses()[&house].economy().available_money(),540);
        assert!(sim.production().factories().building_factory(factories[1]).is_none());
        let positions:Vec<_>=ids.iter().map(|id|{
            let e=sim.entities().get(*id).unwrap();
            (e.position.rx(),e.position.ry())
        }).collect();
        if enabled {
            let copy=*ids.iter().find(|id|**id!=held).unwrap();
            if category==C::Ship {
                for (x,y) in &positions {
                    assert_eq!(sim.resolved_terrain().unwrap().cell(*x,*y).unwrap().land_type,
                        crate::rules::terrain_rules::LandType::Water.as_index());
                }
                assert_ne!(positions[0],positions[1]);
            } else {
                assert!(sim.entities().get(copy).unwrap().has_live_contact_with(factories[1]));
            }
        }
        if enabled {
            let profile=rules.match_cheat().unwrap();
            assert!(profile.computer_mobile_clones());
            assert_eq!(profile.mobile_clone_mask(),mask);
            assert_eq!(serde_json::from_str::<P>(&serde_json::to_string(profile).unwrap()).unwrap(),*profile);
        }
        eprintln!("R26-B2b2 stock computer: category={category:?} enabled={enabled} held={held} products={ids:?} positions={positions:?} paid=540 mask={mask}");
    }
}

#[test]
fn match_cheat_b2b2_computer_infantry_native_completion() {
    match_cheat_b2b2_ai_class(crate::sim::production::ProductionCategory::Infantry,
        crate::rules::personal_rules::MatchCheatProfile::CLONE_INFANTRY);
}
#[test]
fn match_cheat_b2b2_computer_naval_native_completion() {
    match_cheat_b2b2_ai_class(crate::sim::production::ProductionCategory::Ship,
        crate::rules::personal_rules::MatchCheatProfile::CLONE_NAVAL);
}
#[test]
fn match_cheat_b2b2_computer_aircraft_native_completion() {
    match_cheat_b2b2_ai_class(crate::sim::production::ProductionCategory::Aircraft,
        crate::rules::personal_rules::MatchCheatProfile::CLONE_AIRCRAFT);
}

#[test]
fn match_cheat_b2b2_partial_airfield_two_paid_completions() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    for independent in [false,true] {
        let (_,rules,mut sim,factories)=match_cheat_b2b2_fixture(C::Aircraft,P::CLONE_AIRCRAFT,independent,2,false,2,false);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        for n in 1..=2 {
            match_cheat_b2b_order(&mut sim,&rules,C::Aircraft,&[factories[0]]);
            match_cheat_b2b_deliver(&mut sim,&rules,C::Aircraft,(n-1)*2);
            let actual=match_cheat_b2b2_products(&sim,C::Aircraft,false,true);
            eprintln!("R26-B2b2-C1 docks: independent={independent} order={n} all_products={actual:?} live={:?}",
                match_cheat_b2b2_products(&sim,C::Aircraft,false,false));
            for &id in &actual {
                let (e,status)=sim.entities().get_with_status(id).unwrap();
                let p=crate::sim::movement::ground_pose::object_get_coords(e,status.on_bridge(),sim.resolved_terrain());
                let linked:Vec<_>=factories.iter().copied().filter(|f|e.has_live_contact_with(*f)).collect();
                eprintln!("R26-B2b2-C1 aircraft: id={id} free={} limbo={} xyz=({},{},{}) linked={linked:?}",
                    e.is_match_free_clone(),status.in_limbo(),p.x,p.y,p.z);
            }
            let ids=match_cheat_b2b2_check(&sim,&rules,C::Aircraft,false,n*2,n);
            assert_eq!(before-sim.houses()[&owner].economy().available_money(),540*n as i32);
            let mut coords=Vec::new();
            for &factory in &factories {
                let mut linked=Vec::new();
                for &id in &ids {
                    let e=sim.entities().get(id).unwrap();
                    if e.has_live_contact_with(factory) {
                        assert!(sim.entities().get(factory).unwrap().has_live_contact_with(id));
                        let p=crate::sim::movement::ground_pose::object_get_coords(e,false,sim.resolved_terrain());
                        coords.push((p.x,p.y));linked.push(id);
                    }
                }
                assert_eq!(linked.len(),n);
                eprintln!("R26-B2b2 docks: independent={independent} paid_orders={n} factory={factory} contacts={linked:?}");
            }
            coords.sort_unstable();coords.dedup();
            assert_eq!(coords.len(),n*2,"native pad positions do not overlap");
            eprintln!("R26-B2b2 docks: products={ids:?} distinct_xy={coords:?} total_paid={}",540*n);
        }
        let third=if independent {
            production::queue_demand(&mut sim,&rules,owner,"B2BPLANE",&[],false,&mut FrameEffects::default())
        } else {
            production::enqueue_by_type(&mut sim,&rules,owner,"B2BPLANE",&mut FrameEffects::default(),false)
        };
        assert!(third.is_err(),"all four native pads full");
    }
}

#[test]
fn match_cheat_b2b2_stock_vat_only_paid_original_triggers_native_copy() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    for enabled in [false,true] {
        let (_,rules,mut sim,_)=match_cheat_b2b2_fixture(C::Infantry,if enabled{P::CLONE_INFANTRY}else{0},false,2,false,1,true);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2b_order(&mut sim,&rules,C::Infantry,&[]);
        match_cheat_b2b_deliver(&mut sim,&rules,C::Infantry,0);
        let ids=match_cheat_b2b2_products(&sim,C::Infantry,false,false);
        assert_eq!(ids.len(),if enabled{3}else{2},"one native vat copy, not one per match copy");
        assert_eq!(match_cheat_b2b2_products(&sim,C::Infantry,false,true),ids);
        assert_eq!(ids.iter().filter(|id|sim.entities().get(**id).unwrap().is_match_free_clone()).count(),if enabled{1}else{0});
        assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
        for _ in 0..20 {match_cheat_b2_tick(&mut sim,&rules);}
        assert_eq!(match_cheat_b2b2_products(&sim,C::Infantry,false,false),ids);
        eprintln!("R26-B2b2 native vat: enabled={enabled} products={ids:?} paid=540 stock_vat_copies=1 no_recursive_copy");
    }
}

#[test]
fn match_cheat_b2b2_computer_profile_and_saved_mobile_products() {
    vera20k_util::test_fixture::on_game_stack(match_cheat_b2b2_computer_profile_and_saved_mobile_products_body);
}
fn match_cheat_b2b2_computer_profile_and_saved_mobile_products_body() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    let mask=P::CLONE_INFANTRY|P::CLONE_NAVAL|P::CLONE_AIRCRAFT;
    let profile=P::approve_with_computer_class_clones(1,"Computer1".into(),1,1,mask).unwrap();
    assert_eq!(profile.audit(),"v3:1:Computer1:1:0:1:computer_mobile_clones:14");
    assert!(!profile.land_vehicle_clones());
    assert!(P::approve_with_computer_class_clones(1,"Computer1".into(),1,1,0).is_err());
    assert!(P::approve_with_computer_class_clones(1,"Computer1".into(),1,1,16).is_err());
    let mut invalid=match_cheat_b1_launch_fixture(false);
    assert!(invalid.approve_match_cheat(P::approve_with_computer_class_clones(0,"Player".into(),1,1,mask).unwrap()).is_err());
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    descriptor.approve_match_cheat(profile).unwrap();
    assert!(descriptor.validate_match_cheat(false).is_err());
    for (category,bit) in [(C::Infantry,P::CLONE_INFANTRY),(C::Ship,P::CLONE_NAVAL),(C::Aircraft,P::CLONE_AIRCRAFT)] {
        let (mut owner,rules,mut sim,factories)=match_cheat_b2b2_fixture(category,bit,false,2,true,1,false);
        let house=sim.houses().order()[1];
        match_cheat_b2b2_ai_deliver(&mut sim,&rules,category,factories[0]);
        let ids=match_cheat_b2b2_check(&sim,&rules,category,true,2,1);
        let money=sim.houses()[&house].economy().available_money();
        let digest=rules.simulation_config_hash();
        let (restored_rules,mut restored)=match_cheat_b2b_roundtrip(&mut owner,rules,&sim);
        let approved=restored_rules.match_cheat().unwrap();
        assert!(approved.computer_mobile_clones());
        assert_eq!(approved.mobile_clone_mask(),bit);
        for _ in 0..20 {match_cheat_b2_tick(&mut restored,&restored_rules);}
        assert_eq!(match_cheat_b2b2_check(&restored,&restored_rules,category,true,2,1),ids);
        assert_eq!(restored.houses()[&house].economy().available_money(),money);
        eprintln!("R26-B2b2 saved computer: category={category:?} digest={digest:#x} mask={bit} ids={ids:?} money={money} no repeat");
    }
}

#[test]
fn match_cheat_b2b2_computer_busy_infantry_holder_preserved() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    let (_,rules,mut sim,factories)=match_cheat_b2b2_fixture(C::Infantry,P::CLONE_INFANTRY,false,2,true,1,false);
    let first=production::start_one_stock_ai_mobile_for_test(&mut sim,&rules,factories[0],C::Infantry,0,&mut FrameEffects::default()).unwrap();
    for _ in 0..12 {match_cheat_b2_tick(&mut sim,&rules);}
    let second=production::start_one_stock_ai_mobile_for_test(&mut sim,&rules,factories[1],C::Infantry,0,&mut FrameEffects::default()).unwrap();
    assert_ne!(first,second);
    for _ in 0..2400 {
        if sim.entities().get_with_status(first).is_some_and(|(_,status)|!status.in_limbo()) {break;}
        match_cheat_b2_tick(&mut sim,&rules);
    }
    assert_eq!(match_cheat_b2b2_products(&sim,C::Infantry,true,false),vec![first]);
    assert_eq!(match_cheat_b2b2_products(&sim,C::Infantry,true,true),vec![first,second]);
    let retained=sim.production().factories().building_factory(factories[1]).unwrap();
    assert_eq!(retained.object().unwrap().entity_id,Some(second));
    assert!(sim.entities().get_with_status(second).unwrap().1.in_limbo());
    assert!(!sim.entities().get(first).unwrap().is_match_free_clone());
    eprintln!("R26-B2b2 busy computer: first={first} second_paid_holder={second} retained, no free product");
}

#[test]
fn match_cheat_b2b2_computer_repair_sale_actual_credit() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    use crate::sim::combat::{EntityDamageEvent,ReceiverCallFlags,TargetKind};
    use crate::sim::mission::MissionType;
    use crate::sim::movement::infantry_entry::{InfantryEntryArgs,EntryQueryMode};
    let (_,rules,mut sim,factories)=match_cheat_b2b2_fixture(C::Vehicle,P::CLONE_LAND,false,2,true,1,false);
    let owner=sim.houses().order()[1];
    let depot=sim.spawn_object("B2BDEPOT","Computer1",14,17,0,&rules).expect("stock repair depot");
    sim.resolve_type_handles(&rules);
    let pad=crate::sim::movement::building_dock_coordinate(sim.entities(),depot,None,
        sim.resolved_terrain(),&rules,sim.interner()).expect("native depot pad");
    assert_eq!((pad.x.rem_euclid(256),pad.y.rem_euclid(256)),(128,128),
        "stock Drive repair pad must be at a cell centre");
    assert!(sim.map_cell_in_bounds(((pad.x/256) as i16,(pad.y/256) as i16)));
    eprintln!("R26-B2b2-C2 depot pad: id={depot} xyz=({},{},{})",pad.x,pad.y,pad.z);
    let money_before_production=sim.houses()[&owner].economy().available_money();
    let original=match_cheat_b2b2_ai_deliver(&mut sim,&rules,C::Vehicle,factories[0]);
    assert_eq!(money_before_production-sim.houses()[&owner].economy().available_money(),540);
    let ids=match_cheat_b2b2_check(&sim,&rules,C::Vehicle,true,2,1);
    let copy=*ids.iter().find(|id|**id!=original).unwrap();
    // ExitObject::Placed proves Unlimbo, not that the factory door /
    // ForceTrack / radio clearance sequence has completed. A Repair
    // command during that sequence may be queued by the factory exit
    // arm or overwritten by Mission_Unload's initial Guard assignment.
    // Require actual native release and settled navigation before
    // damage or a new order; do not clear any contacts or force a move.
    let money_after_production=sim.houses()[&owner].economy().available_money();
    let initial_positions:Vec<_>=ids.iter().map(|&id|{
        let (e,status)=sim.entities().get_with_status(id).expect("delivered product");
        let p=crate::sim::movement::ground_pose::object_get_coords(e,status.on_bridge(),sim.resolved_terrain());
        (id,(p.x,p.y))
    }).collect();
    eprintln!("R26-B2b2-C4 identities: paid={original} free={copy} initial={initial_positions:?}");
    // MissionType::AreaGuard = 11 is a native stationary AI post, not
    // Unload (=16). The Foot idle selector keeps Guard OR AreaGuard,
    // and computer Find_Path fallback can also select AreaGuard. Neither
    // label alone establishes a successful exit. Require displacement,
    // actual locomotor stop, no destination/queued mission and both
    // radio/tether endpoints released; keep the factory Guard gate.
    let released=|sim:&Simulation| {
        initial_positions.iter().all(|&(id,initial)|{
            let blocks_landing=sim.entities().flight_attitude(id).blocks_landing();
            sim.entities().get_with_hot(id).is_some_and(|(e,hot)| {
            let p=crate::sim::movement::ground_pose::object_get_coords(e,hot.status().on_bridge(),sim.resolved_terrain());
            hot.status().is_object_alive() && !hot.status().in_limbo()
                && (p.x,p.y)!=initial
                && e.seldom.radio_contacts.is_empty() && e.seldom.tether.partner().is_none()
                && e.navigation.nav_com().is_none()
                && crate::sim::movement::motion_query::is_moving(e,blocks_landing)==Some(false)
                && matches!(hot.mission().current().known(),Some(MissionType::Guard|MissionType::AreaGuard))
                && hot.mission().queued()==crate::sim::mission::MissionId::NONE
            })})
        && factories.iter().all(|id|sim.entities().get_with_hot(*id).is_some_and(|(e,hot)|
            e.seldom.radio_contacts.is_empty() && e.seldom.tether.partner().is_none()
                && hot.mission().current().known()==Some(MissionType::Guard)
                && hot.mission().queued()==crate::sim::mission::MissionId::NONE))
    };
    for step in 0..2400 {
        if released(&sim) {break;}
        if step%100==0 {
            for &id in ids.iter().chain(factories.iter()) {
                let blocks_landing=sim.entities().flight_attitude(id).blocks_landing();
                let (e,hot)=sim.entities().get_with_hot(id).expect("native release actor");
                let p=crate::sim::movement::ground_pose::object_get_coords(e,hot.status().on_bridge(),sim.resolved_terrain());
                let contacts:Vec<_>=e.seldom.radio_contacts.iter_live().collect();
                eprintln!("R26-B2b2-C3 factory clearance: step={step} id={id} mission={} queued={} handler={} xyz=({},{},{}) contacts={contacts:?} tether={:?} nav={:?} moving={:?}",
                    hot.mission().current().raw(),hot.mission().queued().raw(),hot.mission().handler_state(),
                    p.x,p.y,p.z,e.seldom.tether.partner(),e.navigation.nav_com(),
                    crate::sim::movement::motion_query::is_moving(e,blocks_landing));
            }
        }
        assert!(sim.advance_tick(&[],Some(&rules),None,Some(rules.overlay_registry()),67).frame_committed);
    }
    assert!(released(&sim),"both native factory exits must fully release their products before Repair");
    assert_eq!(match_cheat_b2b2_check(&sim,&rules,C::Vehicle,true,2,1),ids);
    assert_eq!(sim.houses()[&owner].economy().available_money(),money_after_production);
    eprintln!("R26-B2b2-C3 factory clearance complete: frame={} products={ids:?} factories={factories:?} money={money_after_production}",sim.session().binary_frame());
    for &(id,initial) in &initial_positions {
        let blocks_landing=sim.entities().flight_attitude(id).blocks_landing();
        let (e,hot)=sim.entities().get_with_hot(id).expect("released product");
        let p=crate::sim::movement::ground_pose::object_get_coords(e,hot.status().on_bridge(),sim.resolved_terrain());
        eprintln!("R26-B2b2-C4 released: id={id} free={} initial={initial:?} final=({},{}) mission={:?} moving={:?} contacts_empty={} tether={:?} nav={:?}",
            e.is_match_free_clone(),p.x,p.y,hot.mission().current().known(),
            crate::sim::movement::motion_query::is_moving(e,blocks_landing),e.seldom.radio_contacts.is_empty(),
            e.seldom.tether.partner(),e.navigation.nav_com());
    }
    // Read the same native Can_Enter_Cell receiver used by path search.
    // Both probes refer to real in-bounds cells, not a supplied oracle
    // answer, and do not assign a destination or modify occupancy.
    let pad_cell=((pad.x/256) as i16,(pad.y/256) as i16);
    let depot_nw={
        let e=sim.entities().get(depot).expect("live depot");
        (e.position.rx() as i16,e.position.ry() as i16)
    };
    for id in [copy,original] {
        let entry=sim.entry_reads(&rules);
        let blocked=entry.mover_can_enter(id,depot_nw,InfantryEntryArgs::REPAIR,EntryQueryMode::CheckLocomotor);
        let pad_result=entry.mover_can_enter(id,pad_cell,InfantryEntryArgs::REPAIR,EntryQueryMode::CheckLocomotor);
        eprintln!("R26-B2b2-C5 depot entry: product={id} stage=before_order nw={depot_nw:?} result={blocked:?} pad={pad_cell:?} result={pad_result:?}");
        // The native depot sale's useless latch is the declared scene
        // input. This is not a claim that a tank naturally becomes a
        // useless harvester. Real damage, Repair order, contact, service,
        // On_Sold and removal/credit are required; no direct sale call.
        sim.entities_mut_for_test().get_mut(id).unwrap().set_useless(true);
        // Rules owns WarheadType allocation. The synthetic world's
        // intern_rule_type_ids only interns techno/superweapon names;
        // direct damage fixtures must intern a resolved warhead explicitly.
        assert!(rules.warhead("B2BWH").is_some(),"resolved damage warhead");
        let wh=sim.interner_mut_for_test().intern("B2BWH");
        assert_eq!(sim.interner().get("B2BWH"),Some(wh));
        eprintln!("R26-B2b2-C1 repair: product={id} warhead=B2BWH resolved/interned");
        sim.commit_direct_damage_receiver(&rules,Some(rules.overlay_registry()),
            EntityDamageEvent::direct_receiver(id,75,0,0,None,wh,
                ReceiverCallFlags{ignore_defenses:true,arg6:false}),
            &mut FrameEffects::default());
        assert!(sim.entities().health(id).unwrap().current()<300);
        let quote=production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),&rules,id).unwrap();
        if id==copy {assert_eq!(quote,0);} else {assert!(quote>0);}
        let before=sim.houses()[&owner].economy().credits();
        let spent_before=sim.houses()[&owner].economy().spent_credits();
        let command=Command::clicked_mission(id,MissionType::Repair,TargetKind::Entity(depot));
        let record=sim.encode_megamission_record(owner,&command).expect("native Repair record");
        let directed=sim.decode_native_command_record(&record,sim.session().tick())
            .expect("native Repair record decodes");
        assert!(sim.advance_tick(&[directed],Some(&rules),None,Some(rules.overlay_registry()),67).frame_committed);
        let mut contact_seen=false;
        let mut service_seen=false;
        let mut previous=None;
        for step in 0..2400 {
            contact_seen|=sim.entities().get(depot).is_some_and(|e|e.has_live_contact_with(id));
            let Some((e,status))=sim.entities().get_with_status(id) else{break;};
            let m=sim.entities().mission(id).unwrap();
            let dm=sim.entities().mission(depot).unwrap();
            let hp=sim.entities().health(id).unwrap().current();
            let p=crate::sim::movement::ground_pose::object_get_coords(e,status.on_bridge(),sim.resolved_terrain());
            let distance=crate::util::native_x87::distance_3d_leptons([p.x,p.z,p.y],[pad.x,pad.z,pad.y]);
            let service=dm.current().known()==Some(MissionType::Repair) && dm.handler_state()==1;
            service_seen|=service;
            let state=(m.current().raw(),m.queued().raw(),dm.current().raw(),dm.handler_state(),hp,e.is_useless(),contact_seen);
            // ArchiveTarget and pending-entry are read-only witnesses:
            // a nearby holding cell is not proof of a completed dock.
            if previous!=Some(state) || step%200==0 {
                let entry=sim.entry_reads(&rules);
                let pad_result=entry.mover_can_enter(id,pad_cell,InfantryEntryArgs::REPAIR,EntryQueryMode::CheckLocomotor);
                eprintln!("R26-B2b2-C5 depot entry: product={id} step={step} pad={pad_cell:?} result={pad_result:?}");
                eprintln!("R26-B2b2-C2 repair trace: product={id} step={step} state={state:?} xyz=({},{},{}) pad_distance={distance} nav={:?} archive={:?} pending={:?} linked={} reciprocal={}",
                    p.x,p.y,p.z,e.navigation.nav_com(),e.archive_target(),e.pending_entry(),e.has_live_contact_with(depot),
                    sim.entities().get(depot).unwrap().has_live_contact_with(id));
                previous=Some(state);
            }
            assert!(sim.advance_tick(&[],Some(&rules),None,Some(rules.overlay_registry()),67).frame_committed);
        }
        eprintln!("R26-B2b2-C2 repair end: product={id} contact_seen={contact_seen} service_seen={service_seen} removed={}",sim.entities().get(id).is_none());
        assert!(contact_seen,"actual depot contact required");
        assert!(service_seen,"actual depot Repair state 1 required");
        assert!(sim.entities().get(id).is_none(),"native depot must consume sold product");
        assert!(sim.entities().get(depot).is_some());
        let economy=sim.houses()[&owner].economy();
        let net=economy.credits()-before;
        let repair_spend=economy.spent_credits()-spent_before;
        assert!(repair_spend>=0);
        assert_eq!(net+repair_spend,quote,"native sale credit net of actual repair expense");
        eprintln!("R26-B2b2 repair sale: product={id} free={} quote={quote} net={net} repair_spend={repair_spend} removed=true",id==copy);
    }
}
