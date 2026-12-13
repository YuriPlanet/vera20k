//! VERA: the Rules a fresh network match binds, read without loading it, for
//! a launcher's start probe and art check (`app::start_probe`,
//! docs/en/spawn.md "Start probe"). The steps are the fresh load's own, in
//! its order (`init`'s "rules", "art-metadata" and the asset closure before
//! "objects"): the same theater load, scenario Rules, Art and asset binders,
//! so what the start certifies of these Rules (`agreement::start_rules`,
//! `RuleSet::file_inputs_hash`) is what the loaded match certifies. A change
//! to those steps in `init` changes them here in the same change.

use anyhow::{Context, Result};

use crate::app::process_assets::ProcessAssets;
use crate::map::actions::ActionMap;
use crate::map::map_file::MapFile;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::skirmish_launch::SkirmishLaunchSession;
use crate::skirmish_modes::MpModeClass;

/// The scenario Rules of a network match of `launch` on `map`, with their
/// Art and asset closure bound as the fresh load binds them, from `process`'s
/// sources. It loads the map's theater into `process`'s assets, as the match
/// does, so `ProcessAssets::match_terrain_digest` then answers for this map.
///
/// The one difference: the fresh load roots the scheduler's animations at
/// the Tile##Anim rows its terrain construction resolves, which need the
/// match's seed; this binds the rest, as the headless loader does
/// (`sim::headless_scenario`). Those rows draw only.
pub(crate) fn bound_network_rules(
    process: &mut ProcessAssets,
    launch: &SkirmishLaunchSession,
    map: &MapFile,
) -> Result<RuleSet> {
    bind(
        process,
        Scenario::Map(map),
        &launch.mode.override_file,
        launch.mode.class,
        launch.seats_computers(),
        launch.mod_ai_slots.len(),
    )
}

/// The Rules a network match of `mode` binds in `theater` on a map that adds
/// nothing to them: what an art check reads (`app::start_probe::art_check`),
/// without a map's triggers or teams.
pub(crate) fn bound_theater_rules(
    process: &mut ProcessAssets,
    theater: &str,
    mode_file: &str,
    class: MpModeClass,
) -> Result<RuleSet> {
    bind(
        process,
        Scenario::Theater(theater),
        mode_file,
        class,
        false,
        0,
    )
}

/// What a binding reads besides the mode: a map, or a bare theater.
enum Scenario<'a> {
    Map(&'a MapFile),
    Theater(&'a str),
}

fn bind(
    process: &mut ProcessAssets,
    scenario: Scenario<'_>,
    mode_file: &str,
    class: MpModeClass,
    seats_computers: bool,
    mod_ai_seats: usize,
) -> Result<RuleSet> {
    use crate::app::match_runtime::session::SessionMode;
    use crate::rules::rule_policy::BootstrapRuleProfile;
    let (assets, owner, _) = process.manager_and_rules_with_tile_cache();
    let assets = assets.context("retail assets are unavailable")?;
    let owner = owner.context("the game's Rules are not loaded")?;
    let no_map = IniFile::empty();
    let no_actions = ActionMap::default();
    let (theater, theater_name, map_ini, actions) = match scenario {
        Scenario::Map(map) => (
            super::init::load_match_theater(assets, map, true)?,
            map.header.theater.as_str(),
            &map.ini,
            &map.actions,
        ),
        Scenario::Theater(name) => (
            crate::map::theater::load_theater(assets, name),
            name,
            &no_map,
            &no_actions,
        ),
    };
    let theater_ext = theater.as_ref().map_or_else(
        || super::init_helpers::theater_ext_for(theater_name),
        |theater| theater.extension,
    );
    let mode_ini = crate::rules::retail_sources::select_mode_ini(assets, Some(mode_file))
        .map_err(anyhow::Error::msg)?;
    // A launcher's match is a relay (WOL) match; LAN plays the same policy.
    let rule_policy = SessionMode::Wol
        .stock_rule_policy_for_bootstrap(BootstrapRuleProfile::Multiplayer, Some(class));
    let ai_file = crate::rules::retail_sources::match_ai_file(assets, true, seats_computers);
    // TMCJ4F is read in Skirmish alone (`init::should_read_tmcj4f`).
    let (mut rules, team_ai_registry, _, fixed_art_ini, _, _, _) =
        super::init::prepare_scenario_rules(
            owner,
            assets,
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(mode_ini.as_ref()),
            map_ini,
            None,
            rule_policy,
            ai_file,
            mod_ai_seats,
        )?
        .into_parts();
    super::init_helpers::bind_rules_art_metadata(
        &mut rules,
        &fixed_art_ini,
        assets,
        theater_ext,
        theater_name,
    );
    let roots = crate::map::resolved_terrain::scheduler_anim_roots(&rules, &[]);
    let mut authored_anim_roots = crate::map::actions::trigger_anim_class_roots(&rules, actions);
    authored_anim_roots.extend(team_ai_registry.script_anim_class_roots(&rules));
    super::init_helpers::bind_rules_asset_closure(
        &mut rules,
        &roots,
        &authored_anim_roots,
        assets,
        theater_ext,
        theater_name,
        crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
    )?;
    Ok(rules)
}
