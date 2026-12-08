//! The retail Battle fixtures that load a stock map: the rules a Battle on
//! that map plays with, through the startup, mode and map owners, after the
//! app's Choose Map scan registers the scenario archives. They need the map
//! loader and the skirmish modes, so they sit in the engine beside the rules'
//! own fixtures, and `rules::retail_ini_fixture` re-exports them.

use std::path::PathBuf;

use crate::assets::asset_manager::AssetManager;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{
    REQUIRE_RETAIL_ASSETS_ENV, RetailBattleRules, art_registry, required, retail_assets,
    retail_rules_owner,
};
use crate::test_fixture::once_per_process;

/// [`retail_assets`] as a Battle launch holds it: after the shell archives
/// register and the app's Choose Map scan registers the loose YRO scenario
/// archives. The scan parses every listed map, so it runs once per test
/// process; each caller gets its own copy.
pub fn retail_scenario_assets() -> Option<(PathBuf, AssetManager)> {
    let root = std::env::var_os("RA2_DIR");
    let required = required(std::env::var_os(REQUIRE_RETAIL_ASSETS_ENV).as_deref());
    once_per_process(("after the Choose Map scan", root, required), || {
        let (root, mut assets) = retail_assets()?;
        assets
            .register_neutral_archives()
            .expect("register retail shell archives");
        crate::map::scenario_sources::list_skirmish_scenario_records_with_assets(
            &root,
            &mut assets,
            None,
        )
        .expect("register retail scenario archives");
        Some((root, assets))
    })
}

/// Bounded stock Hills/Battle fixture through the app's source-selection order.
/// No claims about campaign, TMCJ4F, LANGRULE Digest or other maps/modes.
pub fn retail_battle_rules() -> Option<RetailBattleRules> {
    retail_battle_rules_for_map("Hills.mmx")
}

/// The same physical retail startup/mode/map source owner for a requested
/// stock Battle map. Rules and the fixed ART snapshot keep their production
/// selection and reader order; this does not load the app's asset bindings.
pub fn retail_battle_rules_for_map(map_name: &str) -> Option<RetailBattleRules> {
    retail_mode_rules_for_map(1, map_name)
}

/// A named retail Battle map with explicit scenario input, through the same
/// startup/mode/map owner. Used by native reader and drawing comparisons whose
/// scenario introduces a later admitted type section.
pub fn retail_battle_rules_for_map_with_patch(
    map_name: &str,
    patch: &IniFile,
) -> Option<RetailBattleRules> {
    retail_mode_rules_for_map_impl(1, map_name, Some(patch))
}

/// An explicit authored override merged into Hills' map before the existing
/// production pass. Keep startup, mode and map chronology intact: reparsing
/// a projected merged INI loses the startup AudioVisual defaults/postpass.
pub fn retail_battle_rules_with_map_patch(patch: &IniFile) -> Option<RetailBattleRules> {
    retail_mode_rules_for_map_impl(1, "Hills.mmx", Some(patch))
}

/// [`retail_battle_rules_for_map`] for another retail skirmish mode, by its
/// roster id.
pub fn retail_mode_rules_for_map(mode_id: i32, map_name: &str) -> Option<RetailBattleRules> {
    retail_mode_rules_for_map_impl(mode_id, map_name, None)
}

fn retail_mode_rules_for_map_impl(
    mode_id: i32,
    map_name: &str,
    patch: Option<&IniFile>,
) -> Option<RetailBattleRules> {
    // Patched loads are not kept: callers patch different keys, so a copy
    // would only hold memory. Tests that share one patch keep it themselves.
    if let Some(patch) = patch {
        return load_retail_mode_rules_for_map(mode_id, map_name, Some(patch));
    }
    once_per_process((mode_id, map_name.to_owned()), || {
        load_retail_mode_rules_for_map(mode_id, map_name, None)
    })
    .map(RetailBattleRules::with_fresh_serial)
}

fn load_retail_mode_rules_for_map(
    mode_id: i32,
    map_name: &str,
    patch: Option<&IniFile>,
) -> Option<RetailBattleRules> {
    use crate::rules::retail_sources::select_ini;

    // The owner selects its startup sources before the shell and Choose Map
    // archives register. It reads its own copy of the archives, so its cold
    // start and the Choose Map scan run side by side.
    let (owner, scenario) = std::thread::scope(|scope| {
        let scenario = scope.spawn(retail_scenario_assets);
        let owner = retail_assets().map(|(_, assets)| retail_rules_owner(&assets));
        let scenario = scenario.join();
        (
            owner,
            scenario.unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
        )
    });
    let mut owner = owner?;
    let authored_rules = owner.selected_rules_root().clone();
    let (root, mut assets) = scenario?;
    let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets)
        .expect("load retail mode roster");
    let mode = crate::skirmish_modes::mode_by_id(&modes, mode_id).expect("stock skirmish mode");
    let mut map =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, map_name, &assets)
            .expect("load requested retail Battle fixture");
    if let Some(patch) = patch {
        map.map.ini.merge(patch);
    }
    crate::map::theater::load_theater(&mut assets, &map.map.header.theater)
        .expect("load fixture theater before mode selection");
    let mode = select_ini(&assets, &mode.override_file).expect("select Battle override");
    eprintln!("retail mode {:?}; map {:?}", mode.source, map.source);
    let (mut rules, processed_rules, fixed_art, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(&mode.ini)),
            &map.map.ini,
        )
        .expect("process noncampaign retail Battle Rules")
        .into_parts();
    let art = art_registry(&fixed_art);
    rules.install_art_data(art);
    Some(RetailBattleRules {
        authored_rules: std::sync::Arc::new(authored_rules),
        fixed_art: std::sync::Arc::new(fixed_art),
        processed_rules: std::sync::Arc::new(processed_rules),
        rules,
    })
}
