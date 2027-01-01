//! The per-game Ares and Phobos switches (`rules::ares_switch`,
//! `rules::phobos_switch`) through the production Rules owner: retail data
//! plays as gamemd; a game's own Ares key or `ares.mix` turns Ares on, and the
//! routed paths with it, and a game's own Phobos key turns Phobos on.

use crate::assets::asset_manager::AssetManager;
use crate::rules::ini_parser::IniFile;
use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use crate::rules::retail_ini_fixture::{retail_assets, retail_rules_owner};
use crate::rules::ruleset::RuleSet;

/// The retail install as it is. The retail fixtures ship `ares.mix` on a
/// thread read the Ares way (`retail_ini_fixture::retail_rules_owner`); the
/// retail archives do not.
fn installed(assets: &AssetManager) -> NativeRulesProcessOwner {
    assert!(!assets.ships_ares());
    retail_rules_owner(assets).with_ares_mix(false)
}

fn skirmish(owner: &mut NativeRulesProcessOwner, mode: Option<&IniFile>, map: &IniFile) -> RuleSet {
    owner
        .load_scenario(NativeScenarioRulesPrefix::NonCampaign(mode), map)
        .unwrap()
        .into_parts()
        .0
}

#[test]
#[ignore = "slow; CI runs it"]
fn water_image_retains_find_only_bindings_through_layers_and_save() {
    let Some((_, assets)) = retail_assets() else {
        return;
    };
    let mut owner = installed(&assets);
    let mode = IniFile::from_str(
        "[ROBO]\nWaterImage=mtNk\n[CMIN]\nWaterImage=MTNK\n[CMON]\nWaterImage=MTNK\n",
    );
    let rules = skirmish(
        &mut owner,
        Some(&mode),
        &IniFile::from_str(
            "[ROBO]\nWaterImage=MISSING\n[CMIN]\nWaterImage=<none>\n[MTNK]\nwaterimage=ROBO\n",
        ),
    );
    assert_eq!(rules.object("ROBO").unwrap().water_image(), Some("MTNK"));
    assert_eq!(rules.object("CMIN").unwrap().water_image(), None);
    assert_eq!(rules.object("MTNK").unwrap().water_image(), None);
    assert!(
        crate::rules::voxel_frame_catalog::unit_atlas_variants("CMIN", Some(&rules))
            .iter()
            .any(|id| id == "MTNK"),
        "the dock-unloading type can itself select WaterImage"
    );
    assert!(rules.object("MISSING").is_none(), "Find never allocates");
    let saved = crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
    let restored = crate::util::save_codec::deserialize(&saved).unwrap();
    let restored = owner.project_saved_scenario_rules(&restored).unwrap();
    assert_eq!(restored.object("ROBO").unwrap().water_image(), Some("MTNK"));
    assert_eq!(restored.object("CMIN").unwrap().water_image(), None);
}

/// Saved Rules restore only into a game read the same way: the Rules owner's
/// own `ares.mix` answer decides, not the launch or the calling thread.
#[test]
fn saved_rules_restore_only_into_a_game_read_the_same_way() {
    let owner = |ships_ares: bool| {
        let _ares_way = crate::rules::ares_switch::read_ares_way(ships_ares);
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::empty(),
            None,
            IniFile::empty(),
            std::sync::Arc::default(),
            std::sync::Arc::default(),
        )
        .unwrap();
        owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap();
        owner
    };
    let (stock, ares) = (owner(false), owner(true));
    let restore = |from: &NativeRulesProcessOwner, into: &NativeRulesProcessOwner| {
        into.project_saved_scenario_rules(from.saved_scenario_rules().unwrap())
    };
    assert!(restore(&stock, &stock).is_ok());
    assert!(restore(&ares, &ares).is_ok());
    // The error says which way the save was made; the load box tells the
    // player which setting to go back to.
    for (from, into, saved_with_ares) in [(&ares, &stock, true), (&stock, &ares, false)] {
        assert!(matches!(
            restore(from, into),
            Err(crate::rules::error::RulesError::SavedAresMismatch { saved_with_ares: saved })
                if saved == saved_with_ares
        ));
    }
}
