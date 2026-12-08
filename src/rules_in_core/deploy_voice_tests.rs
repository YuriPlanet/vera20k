//! The test of `rules::deploy_voice_tests` that reads a whole retail Battle, which loads a
//! stock map through the engine (moved from that module, whose other
//! tests and fixtures stay in the rules crate).

use crate::rules::deploy_voice_tests::*;

#[test]
#[ignore = "slow; run when changing what it covers"]
fn stock_pack_voice_slots_match_physical_anytown_battle_production_rules() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let corpus = native();
    assert_binding(
        &retail.rules,
        &corpus["retail_layers"][3]["after"],
        "physical production rules",
    );
    let object = retail.rules.object("YAREFN").unwrap();
    assert_eq!(object.deploy_sound.as_deref(), Some("SlaveMinerUndeploy"));
    let gi = retail.rules.object("E1").unwrap();
    assert_eq!((gi.voice_deploy(), gi.voice_undeploy()), (None, None));
}
