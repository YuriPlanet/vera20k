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

#[test]
fn a_damaged_recording_section_is_refused() {
    let saved = |text: &str| RecordingRules::saved(&IniFile::from_str(text));
    assert_eq!(saved("[General]\n").unwrap(), None);
    let good = format!("[{SECTION}]\nClient=9.5.3\n");
    assert_eq!(
        saved(&good).unwrap(),
        Some(RecordingRules::new(CncnetClient::V9_5_3))
    );
    for bad in ["Client=9.5.5\n", "Client=9.5.3\nOther=1\n"] {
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
