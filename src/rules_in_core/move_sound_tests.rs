//! The test of `rules::move_sound_tests` that reads a whole retail Battle, which loads a
//! stock map through the engine (moved from that module, whose other
//! tests and fixtures stay in the rules crate).

use crate::rules::move_sound_tests::*;
use serde_json::json;

#[test]
#[ignore = "slow; run when changing what it covers"]
fn move_sound_retained_cadence_and_names_match_the_full_retail_battle_reader() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let corpus = native();
    let last = corpus["retail"]["type_layers"]
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert_binding(
        &retail.rules,
        &last["after"],
        "physical Hills/Battle production owner",
    );
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    for (name, hash) in [
        ("RULESMD.INI", &corpus["retail"]["type_layers"][0]["sha256"]),
        ("SOUNDMD.INI", &corpus["retail"]["sound_registry"]["sha256"]),
    ] {
        let loaded = assets.load_file_from_mix(name).unwrap();
        assert_eq!(
            crate::util::sha256::sha256_hex(&loaded.bytes),
            hash.as_str().unwrap(),
            "{name}"
        );
    }
    let audio = crate::rules::audio_sources::AudioDefinitions::select(&assets);
    for original in corpus["retail"]["sound_fields"].as_array().unwrap() {
        let sound = audio
            .sounds()
            .get(original["name"].as_str().unwrap())
            .unwrap();
        assert_eq!(json!(sound.sounds), original["samples"]);
        assert_eq!(json!(sound.control), original["control"]);
        assert_eq!(json!(sound.loop_count), original["loop_count"]);
    }
}
