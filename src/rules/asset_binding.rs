// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared ART metadata and post-terrain asset closure binding for `RuleSet`.
//!
//! Both fresh scenario loads and saved-game restores call these single-owner
//! binders so gameplay ART projections, animation frame dimensions and terrain
//! shape residency match across both routes.

use crate::assets::asset_manager::AssetManager;
use crate::rules::ares_switch;
use crate::rules::art_data::ArtRegistry;
use crate::rules::art_problems;
use crate::rules::effect_asset_catalog::{
    log_unbound_combat_explosion_roots, tolerant_anim_class_roots_for_load,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase;

/// The largest game-folder art INI [`adopt_game_folder_pictures`] reads.
const GAME_FOLDER_ART_MAX: usize = 64 << 20;

/// Install the process-selected ART metadata before terrain construction or
/// saved-cell rebinding. RulesLoad675210 restores type state, while the
/// hierarchy/theater loaders rebind resident images (LoadContent67E730).
/// Keep the same gameplay ART projection and marking dimensions on both routes.
pub fn bind_rules_art_metadata(
    rules: &mut RuleSet,
    fixed_art: &IniFile,
    assets: &AssetManager,
    theater_ext: &str,
    theater_name: &str,
) {
    // ARTMD is read the way the game's Rules were (`ares_switch::ares_way`).
    let _ares_way = ares_switch::read_ares_way(rules.reads_ares_way());
    // This load's art problems, shown once its match has loaded
    // (`input::messages::post_art_problems`), start here.
    art_problems::begin();
    let mut art = ArtRegistry::from_ini(fixed_art);
    adopt_game_folder_pictures(&mut art, assets, theater_ext, theater_name);
    rules.install_art_data(art);
    let (populated, fallback) = rules.populate_anim_frame_dims(assets, theater_ext, theater_name);
    log::info!("Anim frame dims: {populated} populated, {fallback} fallback (defaults to 30x30)");
}

/// VERA (docs/en/picture-model-art.md, "Pictures a game folder declares"): a
/// game whose art is not the game folder's own (a mod's `artmd.ini`, or
/// RA2 Mode's art) draws the pictures the game folder's art root and
/// `artmd.ini` declare for the sections whose SHP neither the mod nor the
/// game folder holds ([`ArtRegistry::adopt_game_folder_pictures`]), the
/// first file declaring a section winning. A picture pack leaves out the
/// SHPs its pictures replace, so without this those sections draw nothing.
fn adopt_game_folder_pictures(
    art: &mut ArtRegistry,
    assets: &AssetManager,
    theater_ext: &str,
    theater_name: &str,
) {
    let root = assets.ini_roots().art();
    if !assets.mod_selected() && root.eq_ignore_ascii_case("artmd.ini") {
        return;
    }
    let mut names = vec![root];
    if !root.eq_ignore_ascii_case("artmd.ini") {
        names.push("artmd.ini");
    }
    for name in names {
        let Some((bytes, source)) = assets
            .base_asset_candidates(name, GAME_FOLDER_ART_MAX)
            .next()
        else {
            continue;
        };
        let folder_art = match IniFile::from_bytes(bytes) {
            Ok(ini) => ini,
            Err(error) => {
                log::warn!("Game folder {name} from {source} does not read ({error})");
                continue;
            }
        };
        let adopted =
            art.adopt_game_folder_pictures(&folder_art, theater_ext, theater_name, |file| {
                assets.contains(file)
            });
        if !adopted.is_empty() {
            log::info!(
                "{} art sections without their SHP draw the pictures the game folder's {name} \
                 ({source}) declares, such as {}",
                adopted.len(),
                adopted[..adopted.len().min(8)].join(", ")
            );
        }
    }
}

/// The common post-terrain asset binding order. Saved loading supplies the
/// complete retained scheduler closure, including authored animations that
/// have since expired, rather than constructing their objects again. The
/// Terrain phase preserves the distinct fresh/saved shape residency.
/// Map-authored trigger and script animations bind tolerantly; the ones that
/// bind join that closure.
pub fn bind_rules_asset_closure(
    rules: &mut RuleSet,
    roots: &[String],
    authored_anim_roots: &[String],
    assets: &AssetManager,
    theater_ext: &str,
    theater_name: &str,
    terrain_phase: TerrainAssetLoadPhase,
) -> anyhow::Result<()> {
    // The asset closures follow the way the game's Rules were read.
    let _ares_way = ares_switch::read_ares_way(rules.reads_ares_way());
    rules.bind_scheduler_anim_assets(roots, assets, theater_ext, theater_name);
    // The strict pass replaces the scheduler set; tolerant bindings must follow.
    let tolerant_roots = tolerant_anim_class_roots_for_load(rules, terrain_phase);
    let unbound = rules.bind_anim_class_assets(&tolerant_roots, assets, theater_ext, theater_name);
    log_unbound_combat_explosion_roots(unbound);
    rules.bind_anim_class_assets(authored_anim_roots, assets, theater_ext, theater_name);
    rules.bind_effect_assets(assets, theater_ext, theater_name);
    rules.bind_building_buildup_assets(assets, theater_name);
    rules.bind_building_rubble_assets(assets, theater_ext, theater_name);
    rules.bind_terrain_assets(assets, theater_ext, terrain_phase);
    rules.bind_alpha_images(assets);
    Ok(())
}
