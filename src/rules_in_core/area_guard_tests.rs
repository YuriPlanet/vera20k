//! The test of `rules::area_guard_tests` that reads a whole retail Battle, which loads a
//! stock map through the engine (moved from that module, whose other
//! tests and fixtures stay in the rules crate).

use crate::rules::area_guard_tests::*;
use serde_json::json;

#[test]
#[ignore = "slow; run when changing what it covers"]
fn area_guard_sound_inputs_match_full_retail_battle_production_reader() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let corpus = native();
    let last = corpus["retail"]["layers"]
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert_eq!(
        json!(retail.rules.general.guard_sound),
        last["guard"]["name"]
    );
    for name in ["MTNK", "E1"] {
        assert_voices(
            &retail.rules,
            name,
            &last["voices"][name],
            "Hills/Battle production reader",
        );
    }
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    for (name, hash) in [
        ("RULESMD.INI", &corpus["retail"]["layers"][0]["sha256"]),
        ("SOUNDMD.INI", &corpus["retail"]["sound_registry"]["sha256"]),
    ] {
        let bytes = assets.load_file_from_mix(name).unwrap().bytes;
        assert_eq!(
            crate::util::sha256::sha256_hex(&bytes),
            hash.as_str().unwrap(),
            "{name}"
        );
    }
    let audio = crate::rules::audio_sources::AudioDefinitions::select(&assets);
    for sound in corpus["retail"]["sound_registry"]["rows"]
        .as_array()
        .unwrap()
    {
        let definition = audio.sounds().get(sound["name"].as_str().unwrap()).unwrap();
        assert_eq!(json!(definition.sounds), sound["samples"]);
    }
}
