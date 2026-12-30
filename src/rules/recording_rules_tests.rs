use std::sync::Arc;

use super::{RecordingRules, SECTION};
use crate::rules::cncnet_client::CncnetClient;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::ProcessedRulesLayers;
use crate::rules::personal_rules::PersonalRules;
use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use crate::rules::ruleset::RuleSet;
use crate::util::phobos_launch::PhobosSetting;
use crate::util::save_codec;

const PHOBOS: &str = "[General]\nPhobos=yes\n";

fn owner(personal: PersonalRules) -> NativeRulesProcessOwner {
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str("[General]\n"),
        None,
        IniFile::empty(),
        Arc::default(),
        Arc::default(),
    )
    .unwrap();
    owner.use_personal_rules(personal);
    owner
}

fn play(owner: &mut NativeRulesProcessOwner, map: &str) -> Result<RuleSet, String> {
    owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::from_str(map),
        )
        .map(|loaded| loaded.into_parts().0)
        .map_err(|error| error.to_string())
}

fn recorded(client: CncnetClient) -> PersonalRules {
    PersonalRules::for_recording(RecordingRules::new(client))
}

#[test]
fn a_match_carries_its_recording_into_a_save_and_not_into_the_next_match() {
    let mut digests = Vec::new();
    for client in CncnetClient::ALL {
        let mut owner = owner(recorded(client));
        let rules = play(&mut owner, PHOBOS).unwrap();
        assert_eq!(rules.recording(), Some(RecordingRules::new(client)));
        let digest = rules.simulation_config_hash();

        let saved = save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
        let saved: ProcessedRulesLayers = save_codec::deserialize(&saved).unwrap();
        // The process may have moved on to an ordinary match since.
        owner.use_personal_rules(PersonalRules::default());
        let restored = owner.project_saved_scenario_rules(&saved).unwrap();
        assert_eq!(restored.recording(), rules.recording());
        assert!(restored.terrain_rules.original_ground());
        assert_eq!(restored.simulation_config_hash(), digest);

        assert_eq!(play(&mut owner, PHOBOS).unwrap().recording(), None);
        digests.push(digest);
    }
    assert_ne!(digests[0], digests[1], "the client is part of the digest");
}

/// The client's Red Alert 2 mode is Yuri's Revenge's program with four
/// behaviours the client takes from Red Alert 2, so nothing else of RA2 Mode
/// plays. A save carries the mode.
#[test]
fn a_recorded_red_alert_2_match_plays_in_yuris_revenges_program() {
    use crate::rules::locomotor_type::MovementZone;
    use crate::util::ra2_launch;

    const MAP: &str = "[General]\nTiberiumLongScan=32\nTiberiumShortScan=6\n\
        WarpIn=YRWARP\nHarvestersPerRefinery=7\n[AudioVisual]\nWarpIn=RA2WARP\n\
        [AI]\nTiberiumFarScan=48\nTiberiumNearScan=5\n\
        [VehicleTypes]\n0=TANK\n[TANK]\nStrength=1\nMovementZone=CrusherAll\n\
        [BuildingTypes]\n0=FLAK\n[FLAK]\nStrength=1\nAntiAirValue=9\n";
    let answers = |rules: &RuleSet| {
        [
            rules.ra2(),
            rules.prone_needs_no_crawls(),
            rules.mind_controllers_hold_one(),
            rules.purifiers_need_full_power(),
            rules.sensor_arrays_reveal_disguises(),
        ]
    };
    let scans = |rules: &RuleSet| [rules.tiberium_long_scan(), rules.tiberium_short_scan()];
    let zone = |rules: &RuleSet| rules.object("TANK").unwrap().movement_zone;
    let read = |rules: &RuleSet| {
        (
            rules.general.warp_in.name.clone(),
            rules.ra2_harvesters_per_refinery,
            rules.object("FLAK").unwrap().anti_air_value,
        )
    };

    ra2_launch::set_override(true);
    let original = play(&mut owner(PersonalRules::default()), MAP).unwrap();
    assert_eq!(answers(&original), [true, true, true, false, false]);
    assert_eq!(scans(&original), [48 * 256, 5 * 256]);
    assert_eq!(zone(&original), MovementZone::Invalid);
    assert_eq!(read(&original), ("RA2WARP".into(), 7, 0));

    for ra2_mode in [false, true] {
        ra2_launch::set_override(false);
        if ra2_mode {
            ra2_launch::set_client_override();
        }
        let recording = RecordingRules::new(CncnetClient::V9_5_4).with_ra2_mode(ra2_mode);
        let mut owner = owner(PersonalRules::for_recording(recording));
        let rules = play(&mut owner, MAP).unwrap();
        let saved = save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
        let saved: ProcessedRulesLayers = save_codec::deserialize(&saved).unwrap();
        let restored = owner.project_saved_scenario_rules(&saved).unwrap();
        for rules in [&rules, &restored] {
            assert_eq!(rules.recording(), Some(recording));
            let ra2 = ra2_mode;
            assert_eq!(answers(rules), [false, ra2, ra2, ra2, ra2]);
            assert_eq!(scans(rules), [32 * 256, 6 * 256]);
            assert_eq!(zone(rules), MovementZone::CrusherAll);
            assert_eq!(read(rules), ("YRWARP".into(), 2, 9));
            let opening = if ra2_mode { 8 } else { 11 };
            assert_eq!(rules.client_opening_ids(), Some(opening));
        }
    }
    ra2_launch::clear_override();
}

/// Every replay, room and save made before recordings holds these bytes.
#[test]
fn an_ordinary_match_reads_and_digests_as_before() {
    let ordinary = PersonalRules::default();
    let root = IniFile::from_str(PHOBOS);
    assert!(matches!(
        ordinary.scenario_root(&root),
        std::borrow::Cow::Borrowed(_)
    ));
    assert_eq!(ordinary.compatibility_crc(), None);
    let json = serde_json::to_string(&PersonalRules::for_room(true)).unwrap();
    assert!(!json.contains("recording"), "{json}");

    let mut owner = owner(ordinary);
    play(&mut owner, PHOBOS).unwrap();
    let saved = owner.saved_scenario_rules().unwrap();
    assert!(
        !saved
            .ini()
            .section_names()
            .iter()
            .any(|name| name.eq_ignore_ascii_case(SECTION))
    );
    assert_ne!(
        recorded(CncnetClient::V9_5_3).compatibility_crc(),
        recorded(CncnetClient::V9_5_4).compatibility_crc()
    );
    let mine = recorded(CncnetClient::V9_5_4);
    let json = serde_json::to_string(&mine).unwrap();
    assert_eq!(serde_json::from_str::<PersonalRules>(&json).unwrap(), mine);
}

#[test]
fn authored_rules_cannot_ask_for_recorded_rules() {
    let map = format!("[{}]\nClient=9.5.4\n", SECTION.to_ascii_uppercase());
    for personal in [PersonalRules::default(), recorded(CncnetClient::V9_5_4)] {
        let mut owner = owner(personal);
        let error = play(&mut owner, &map).unwrap_err();
        assert!(error.contains("reserved recording section"), "{error}");
        play(&mut owner, "").expect("the refused map leaves the process usable");
    }
}

/// Every change of a newer Phobos is off with the clients' 0.4.0.2, and what
/// only that build does is on, for both clients alike.
#[test]
fn a_recorded_match_follows_the_clients_phobos_and_not_the_newer_one() {
    let newer = |rules: &RuleSet| {
        let soldier = rules.object("E1").unwrap();
        [
            rules.lands_off_map_fly_wreck(),
            rules.refuses_lift_from_bunker(),
            rules.counts_cell_infantry_for_owner_reset(),
            rules.guards_with_the_turrets_weapon(),
            rules.scan_delay_heeds_attack_move(),
            rules.reads_sinkable(),
            rules.shares_repair_cost_in_binary64(),
            rules.arrival_plays_warp_in(true),
            rules.prone_speed_for(soldier).is_some(),
            rules.invulnerability_globals().force_shield.kept_on_deploy,
            !rules.ready_to_next_mission_moving_check(),
            rules.fix_repair_step_cost(),
        ]
    };
    let older = |rules: &RuleSet| {
        [
            rules.reinforcements_enter_facing_north(),
            rules.lands_as_older_phobos(),
            rules.wrecks_stay_on_bridges(),
            rules.throws_debris_as_older_phobos(),
            rules.removed_buildings_take_their_anims(),
            rules.vehicles_ignore_second_spawn_offset(),
        ]
    };
    let map = "[General]\nFixRepairStepCost=yes\n[InfantryTypes]\n0=E1\n[E1]\nStrength=1\n";
    let load = |rules: PersonalRules, phobos, map: &str| {
        let mut owner = owner(rules);
        owner.use_phobos_setting(phobos);
        play(&mut owner, map).unwrap()
    };
    let ordinary = load(PersonalRules::default(), PhobosSetting::On, map);
    assert_eq!(newer(&ordinary), [true; 12]);
    assert_eq!(older(&ordinary), [false; 6]);
    assert!(ordinary.arrival_plays_warp_in(false));
    assert_eq!(ordinary.repair_percent(Some(0.15)), 0.15);

    let stock = load(PersonalRules::default(), PhobosSetting::Off, map);
    assert_eq!(older(&stock), [false; 6]);
    assert!(!stock.arrival_plays_warp_in(false));
    assert!(!stock.guards_with_the_turrets_weapon());

    for client in CncnetClient::ALL {
        let rules = load(recorded(client), PhobosSetting::On, map);
        assert_eq!(newer(&rules), [false; 12], "{client:?}");
        assert_eq!(older(&rules), [true; 6], "{client:?}");
        assert!(rules.arrival_plays_warp_in(false));
        assert!(rules.invulnerability_globals().iron_curtain.kept_on_deploy);
        let kept = "[CombatDamage]\nForceShield.KeptOnDeploy=yes\n";
        let rules = load(recorded(client), PhobosSetting::On, kept);
        assert!(rules.invulnerability_globals().force_shield.kept_on_deploy);
    }
}

/// Phobos 0.4.0.2 multiplies a percentage by 0.01 in single precision. A
/// plain number and a percentage that has an exact half are not changed.
#[test]
fn a_recorded_match_reads_repair_percent_in_single_precision() {
    for client in CncnetClient::ALL {
        let mut owner = owner(recorded(client));
        owner.use_phobos_setting(PhobosSetting::On);
        let rules = play(&mut owner, "[General]\nRepairPercent=15%\n").unwrap();
        assert_eq!(rules.repair_percent(None), f64::from(0.149_999_99_f32));
        assert_eq!(rules.repair_percent(Some(0.5)), 0.5);
        // .05 is one of the numbers the reading would move.
        let plain = f64::from(0.05_f32);
        assert_eq!(rules.repair_percent(Some(plain)), plain);
    }
}

/// So does the client read `HoverDampen=`, by which every step of a hovering
/// unit's height is multiplied. Another match keeps the double.
#[test]
fn a_recorded_match_reads_hover_dampen_in_single_precision() {
    let dampen = |personal: PersonalRules, phobos| {
        let mut owner = owner(personal);
        owner.use_phobos_setting(phobos);
        let rules = play(&mut owner, "[General]\nHoverDampen=40%\n").unwrap();
        f64::from_bits(rules.hover_dampen().bits())
    };
    for phobos in [PhobosSetting::On, PhobosSetting::Off] {
        // 40 times 0.01, cut off at 53 bits.
        assert_eq!(
            dampen(PersonalRules::default(), phobos),
            0.4_f64.next_down()
        );
    }
    for client in CncnetClient::ALL {
        let original = dampen(recorded(client), PhobosSetting::Off);
        assert_eq!(original, 0.4_f64.next_down(), "{client:?}");
        let read = dampen(recorded(client), PhobosSetting::On);
        assert_eq!(read, f64::from(0.4_f32.next_down()), "{client:?}");
    }
}

#[test]
fn a_damaged_recording_section_is_refused() {
    let saved = |text: &str| RecordingRules::saved(&IniFile::from_str(text));
    assert_eq!(saved("[General]\n").unwrap(), None);
    let good = format!("[{SECTION}]\nClient=9.5.3\n");
    assert_eq!(
        saved(&good).unwrap(),
        Some(RecordingRules::new(CncnetClient::V9_5_3))
    );
    assert_eq!(
        saved(&format!("{good}RA2Mode=yes\n")).unwrap(),
        Some(RecordingRules::new(CncnetClient::V9_5_3).with_ra2_mode(true))
    );
    for bad in [
        "Client=9.5.5\n",
        "Client=9.5.3\nOther=1\n",
        "Client=9.5.3\nRA2Mode=no\n",
        "RA2Mode=yes\n",
    ] {
        let text = format!("[{SECTION}]\n{bad}");
        assert!(saved(&text).is_err(), "{text}");
    }
}

#[test]
fn a_recorded_match_plays_the_originals_choices_and_the_clients_phobos() {
    let general = |rules: &RuleSet| {
        [
            rules.general.unselectable_spawned_aircraft,
            rules.general.stop_sold_gattling_sound,
            rules.general.pause_uncaptured_tech_anims,
            rules.general.collapse_detached_bridges,
            rules.general.collapse_isolated_fences,
        ]
    };
    let newer_phobos = |rules: &RuleSet| {
        [
            rules.retaliation_keeps_equal_threat_target(),
            rules.rounds_deploy_health(),
        ]
    };
    let mut ordinary = owner(PersonalRules::default());
    ordinary.use_phobos_setting(PhobosSetting::On);
    let ordinary = play(&mut ordinary, "").unwrap();
    assert_eq!(general(&ordinary), [true; 5]);
    assert_eq!(newer_phobos(&ordinary), [true; 2]);
    assert!(!ordinary.lands_fly_wreck_outside_playfield());

    for client in CncnetClient::ALL {
        let mut owner = owner(recorded(client));
        owner.use_phobos_setting(PhobosSetting::On);
        let rules = play(&mut owner, "").unwrap();
        assert!(rules.phobos(), "the client's own Phobos still plays");
        assert_eq!(general(&rules), [false; 5]);
        assert_eq!(newer_phobos(&rules), [false; 2]);
        assert_eq!(
            rules.lands_fly_wreck_outside_playfield(),
            client == CncnetClient::V9_5_4
        );
    }
}

/// One entry per behaviour where VERA differs from the original on purpose.
/// The value of `TerrainRules::original_ground` stays out of the rules digest
/// and the save, which carry the recording itself.
#[test]
fn only_a_recorded_match_drops_veras_own_behaviour() {
    let own = |rules: &RuleSet| {
        [
            rules.slave_miners_mind_cliffs(),
            rules.crushers_follow_their_victim(),
            rules.attack_move_answers_neutrals(),
            rules.bridge_deck_sets_grade(),
            rules.chronosphere_keeps_to_playfield(),
            !rules.deploy_order_stops_any_vehicle(),
            !rules.off_map_cell_has_land_speed(),
            !rules.sinking_hover_counts_as_powered(),
            !rules.path_search_holds_newest(),
            !rules.terrain_rules.original_ground(),
        ]
    };
    let digest = |rules: &crate::rules::terrain_rules::TerrainRules| {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        rules.hash(&mut hasher);
        hasher.finish()
    };
    let mut ordinary = owner(PersonalRules::default());
    let ordinary = play(&mut ordinary, "").unwrap();
    assert_eq!(own(&ordinary), [true; 10]);
    let save = |rules: &RuleSet| crate::util::save_codec::serialize(&rules.terrain_rules).unwrap();
    for client in CncnetClient::ALL {
        let mut owner = owner(recorded(client));
        let rules = play(&mut owner, "").unwrap();
        assert_eq!(own(&rules), [false; 10]);
        assert_eq!(
            digest(&rules.terrain_rules),
            digest(&ordinary.terrain_rules)
        );
        assert_eq!(save(&rules), save(&ordinary));
    }
}
