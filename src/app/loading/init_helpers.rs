//! App init helper functions — map file loading, atlas building, rules/art loading,
//! skirmish seeding, overlay atlas construction.
//!
//! Split from `loading::init` for file-size limits.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::map::houses::HouseColorMap;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::terrain::TerrainGrid;
use crate::map::theater::{self, TileImage, TileKey};
use crate::render::batch::BatchRenderer;
use crate::render::gpu::GpuContext;
use crate::render::sidebar_cameo_atlas::{self, SidebarCameoAtlas};
use crate::render::sprite_atlas::{self, SpriteAtlas};
use crate::render::tile_atlas::{self, TileAtlas};
use crate::render::unit_atlas::{self, UnitAtlas};
use crate::rules::effect_asset_catalog::tolerant_anim_class_roots;
use crate::rules::ini_parser::IniFile;
#[cfg(test)]
use crate::rules::retail_sources::load_startup_rules;
use crate::rules::ruleset::RuleSet;

use crate::sim::world::Simulation;

pub(crate) fn build_sidebar_cameo_atlas(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    asset_manager: &AssetManager,
    rules: Option<&RuleSet>,
) -> Option<SidebarCameoAtlas> {
    let rules = rules?;
    maybe_export_sidebar_cameo_debug(asset_manager, rules);
    let palette = load_sidebar_cameo_palette(asset_manager)?;
    sidebar_cameo_atlas::build_sidebar_cameo_atlas(gpu, batch, asset_manager, rules, &palette)
}

pub(crate) fn maybe_export_sidebar_cameo_debug(asset_manager: &AssetManager, rules: &RuleSet) {
    let enabled = std::env::var("RA2_DEBUG_CAMEO_PALETTES")
        .ok()
        .map(|v| {
            let v = v.trim().to_ascii_lowercase();
            v == "1" || v == "true" || v == "yes" || v == "on"
        })
        .unwrap_or(false);
    if !enabled {
        return;
    }

    let palette_names = [
        "cameo.pal",
        "cameomd.pal",
        "mousepal.pal",
        "anim.pal",
        "unittem.pal",
        "unit.pal",
        "temperat.pal",
        "isotem.pal",
    ];
    sidebar_cameo_atlas::export_debug_palette_sheet(
        asset_manager,
        rules,
        Path::new("debug_sidebar_cameo_palettes.png"),
        &palette_names,
    );
}

/// Init_Game `0x0052BA60` converts CAMEO.PAL like every palette load; the
/// later names are VERA fallbacks for installs without it.
pub(crate) fn load_sidebar_cameo_palette(asset_manager: &AssetManager) -> Option<Palette> {
    let palette_names = [
        "cameo.pal",
        "cameomd.pal",
        "mousepal.pal",
        "anim.pal",
        "unittem.pal",
        "unit.pal",
        "temperat.pal",
    ];
    for name in palette_names {
        if let Some(palette) =
            crate::render::sidebar_cameo_atlas::load_cameo_palette(asset_manager, name)
        {
            log::info!("Sidebar cameos using palette {}", name);
            return Some(palette);
        }
    }
    log::warn!("Sidebar cameo palette not found");
    None
}

/// `RA2_DEBUG_SPAWN_UNITS` owner: the scenario's current House (`A83D4C`), so
/// every run spawns for the local player. A world without one has no player to
/// own the spawn, and the spawn is skipped.
pub(crate) fn debug_spawn_owner(sim: &Simulation) -> Option<String> {
    let owner = crate::app::match_runtime::state::scenario_local_owner(sim).map(str::to_owned);
    if owner.is_none() {
        log::warn!("RA2_DEBUG_SPAWN_UNITS ignored: the scenario has no current House");
    }
    owner
}

/// `RA2_DEBUG_SPAWN_UNITS` stress spawn list: `TYPE` places one, `TYPE:COUNT`
/// places `COUNT`. A count that is not a positive integer drops that entry with
/// a warning, so a typo cannot quietly become a one-unit run.
pub(crate) fn parse_debug_spawn_units_env() -> Option<Vec<(String, usize)>> {
    let raw = std::env::var("RA2_DEBUG_SPAWN_UNITS").ok()?;
    parse_debug_spawn_units(&raw)
}

fn parse_debug_spawn_units(raw: &str) -> Option<Vec<(String, usize)>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let enabled_tokens = ["1", "true", "yes", "on"];
    if enabled_tokens
        .iter()
        .any(|v| trimmed.eq_ignore_ascii_case(v))
    {
        return Some(
            ["HTNK", "MTNK", "E1"]
                .iter()
                .map(|type_id| (type_id.to_string(), 1))
                .collect(),
        );
    }
    let mut items: Vec<(String, usize)> = Vec::new();
    for entry in trimmed.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let (type_id, count) = match entry.split_once(':') {
            Some((name, count)) => {
                let name = name.trim();
                let Some(count) = count.trim().parse::<usize>().ok().filter(|c| *c > 0) else {
                    log::warn!("Debug spawn entry '{entry}' has an unusable count; skipped");
                    continue;
                };
                (name.to_string(), count)
            }
            None => (entry.to_string(), 1),
        };
        if type_id.is_empty() {
            continue;
        }
        items.push((type_id, count));
    }
    if items.is_empty() { None } else { Some(items) }
}

/// Where `RA2_DEBUG_SPAWN_MARCH` sends a stress army after the spawn pass.
pub(crate) enum DebugSpawnMarch {
    /// The cell opposite the spawn anchor, so the army crosses the whole map.
    FarSide,
    /// A cell named by the variable.
    Cell(u16, u16),
}

pub(crate) fn parse_debug_spawn_march_env() -> Option<DebugSpawnMarch> {
    let raw = std::env::var("RA2_DEBUG_SPAWN_MARCH").ok()?;
    parse_debug_spawn_march(&raw)
}

/// `RA2_DEBUG_SPAWN_MARCH=1` marches to the far side; `=<rx>,<ry>` marches to
/// that cell. Unset, empty or `0` leaves the army standing.
fn parse_debug_spawn_march(raw: &str) -> Option<DebugSpawnMarch> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "0" {
        return None;
    }
    let enabled_tokens = ["1", "true", "yes", "on"];
    if enabled_tokens
        .iter()
        .any(|v| trimmed.eq_ignore_ascii_case(v))
    {
        return Some(DebugSpawnMarch::FarSide);
    }
    let (rx, ry) = trimmed.split_once(',')?;
    let (Ok(rx), Ok(ry)) = (rx.trim().parse::<u16>(), ry.trim().parse::<u16>()) else {
        log::warn!("Debug spawn march '{raw}' is neither an enable switch nor an rx,ry cell");
        return None;
    };
    Some(DebugSpawnMarch::Cell(rx, ry))
}

/// Every cell ordered by how near it stands to `anchor`, ties broken by cell so
/// the order is total and reproducible. The stress spawn walks this until each
/// type's quota is placed: an occupied or impassable cell costs a step, not a
/// unit.
pub(crate) fn cells_by_distance_from(cells: &[(u16, u16)], anchor: (u16, u16)) -> Vec<(u16, u16)> {
    let (ax, ay) = (i32::from(anchor.0), i32::from(anchor.1));
    let mut ordered = cells.to_vec();
    ordered.sort_unstable_by_key(|&(rx, ry)| {
        let (dx, dy) = (i32::from(rx) - ax, i32::from(ry) - ay);
        (dx * dx + dy * dy, rx, ry)
    });
    ordered
}

/// Build a texture atlas from pre-loaded theater data and the terrain grid.
/// `terrain_deformation` is the scenario rules' `[CombatDamage]
/// TerrainDeformation=`.
pub(crate) fn build_tile_atlas(
    asset_manager: &AssetManager,
    lookup: &theater::TilesetLookup,
    palette: &Palette,
    _ext: &str,
    grid: &TerrainGrid,
    terrain_deformation: bool,
    gpu: &GpuContext,
    batch: &BatchRenderer,
) -> Option<TileAtlas> {
    let cell_pairs: Vec<(i32, u8)> = grid
        .cells
        .iter()
        .map(|c| (c.tile_id as i32, c.sub_tile))
        .collect();
    let mut needed: HashSet<TileKey> = theater::collect_used_tiles(&cell_pairs);
    // Always include tile_id 0 (clear ground) — used as fallback for missing tiles.
    needed.insert(TileKey {
        tile_id: 0,
        sub_tile: 0,
        variant: 0,
    });
    // Inject every bridge middle variant × all sub_tiles so the atlas holds
    // them before a live bridge publication rewrites a cell's tile; the
    // tactical draw keeps the load-time tile for anything not resident.
    if let Some(table) = &grid.bridge_middle_tiles {
        let before = needed.len();
        theater::inject_bridge_middle_tiles(&mut needed, table, lookup, asset_manager);
        log::info!(
            "Atlas pre-load: injected {} bridge middle TileKeys",
            needed.len() - before,
        );
    }
    // Terrain deformation stamps clear and ramp tiles, and its LAT and slope
    // fixups pick neighbours' tiles, that the map may never use.
    if terrain_deformation && !grid.deformation_tiles.is_empty() {
        let before = needed.len();
        for &tile_id in &grid.deformation_tiles {
            if let Err(error) =
                theater::inject_template_tiles(&mut needed, tile_id, lookup, asset_manager)
            {
                log::debug!("Deformation tile_id {tile_id} not pre-loaded: {error}");
            }
        }
        log::info!(
            "Atlas pre-load: injected {} terrain deformation TileKeys",
            needed.len() - before,
        );
    }
    // The Firestorm ice chain cracks, breaks and regrows any of its three
    // families' tiles (docs/en/ts-ice.md).
    if !grid.ice_tiles.is_empty() {
        let before = needed.len();
        for &tile_id in &grid.ice_tiles {
            if let Err(error) =
                theater::inject_template_tiles(&mut needed, tile_id, lookup, asset_manager)
            {
                log::debug!("Ice tile_id {tile_id} not pre-loaded: {error}");
            }
        }
        log::info!(
            "Atlas pre-load: injected {} ice TileKeys",
            needed.len() - before,
        );
    }
    log::info!("Map uses {} unique tile keys", needed.len());

    let images: HashMap<TileKey, TileImage> =
        theater::load_tile_images(asset_manager, lookup, palette, &needed);
    // VERA's HD art terrain collection: every tile of the theater, not only
    // the map's, for the offline upscaler (`render::hd_terrain`).
    if std::env::var_os("VERA20K_HD_DUMP_TERRAIN").is_some() {
        let mut all: HashSet<TileKey> = HashSet::new();
        for tile_id in 0..lookup.len().min(usize::from(u16::MAX)) {
            let _ = theater::inject_template_tiles(&mut all, tile_id as u16, lookup, asset_manager);
        }
        let every = theater::load_tile_images(asset_manager, lookup, palette, &all);
        crate::render::hd_terrain::dump_tiles(every.values());
    }
    if images.is_empty() {
        log::warn!("No tile images loaded — falling back to single tile");
        return None;
    }

    let atlas: TileAtlas = tile_atlas::build_atlas(gpu.device(), gpu.queue(), batch, &images);
    log::info!("Atlas built: {} tiles", atlas.tile_count());
    Some(atlas)
}

/// Fallback theater extension from theater name when load_theater fails.
pub(crate) fn theater_ext_for(theater_name: &str) -> &'static str {
    crate::map::theater::theater_extension(theater_name).unwrap_or("tem")
}

/// Match-load rules for a test, through the path a match load takes: the cold
/// startup selection (`load_startup_rules`), then the noncampaign scenario
/// rebuild on its process owner (`load_scenario`). Returns the
/// rules, the processed INI, the fixed ARTMD snapshot and the native receipt
/// that binds a stock-offline prefix plan.
///
/// Retail starts from RULESMD.INI, then processes optional LANGRULE.INI, the
/// selected mode INI, and finally the scenario/map INI. RA2 RULES.INI is not a
/// base layer in the active Yuri's Revenge path.
#[cfg(test)]
pub(crate) fn load_rules_with_merged_ini(
    asset_manager: &AssetManager,
    mode_rules_override: Option<&IniFile>,
    map_rules_overrides: Option<&IniFile>,
) -> Option<(
    RuleSet,
    IniFile,
    IniFile,
    crate::rules::process_owner::NativeScenarioRulesReceipt,
)> {
    load_rules_with_prefix_for_test(
        asset_manager,
        crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(mode_rules_override),
        map_rules_overrides,
    )
}

/// Same production owner as the ordinary fixture; the generated launch snapshot
/// explicitly preserves Full_Init's RMG admission instead of inferring it from INI.
#[cfg(test)]
pub(crate) fn load_rules_with_prefix_for_test(
    asset_manager: &AssetManager,
    prefix: crate::rules::process_owner::NativeScenarioRulesPrefix<'_>,
    map_rules_overrides: Option<&IniFile>,
) -> Option<(
    RuleSet,
    IniFile,
    IniFile,
    crate::rules::process_owner::NativeScenarioRulesReceipt,
)> {
    let audio = crate::rules::audio_sources::AudioDefinitions::select(asset_manager);
    let mut native_owner = load_startup_rules(
        asset_manager,
        std::sync::Arc::clone(audio.sounds()),
        std::sync::Arc::clone(audio.eva()),
    )?;
    let no_map = IniFile::from_str("");
    let (rules, processed_ini, fixed_art_ini, receipt) = native_owner
        .load_scenario(prefix, map_rules_overrides.unwrap_or(&no_map))
        .map_err(|error| log::warn!("Failed native noncampaign rules rebuild: {error}"))
        .ok()?
        .into_parts();
    Some((rules, processed_ini, fixed_art_ini, receipt))
}

/// Install the process-selected ART metadata before terrain construction or
/// saved-cell rebinding. RulesLoad675210 restores type state, while the
/// hierarchy/theater loaders rebind resident images (LoadContent67E730).
/// Keep the same gameplay ART projection and marking dimensions on both routes.
pub(crate) fn bind_rules_art_metadata(
    rules: &mut RuleSet,
    fixed_art: &IniFile,
    assets: &AssetManager,
    theater_ext: &str,
    theater_name: &str,
) {
    // ARTMD is read the way the game's Rules were (`ares_switch::ares_way`).
    let _ares_way = crate::rules::ares_switch::read_ares_way(rules.reads_ares_way());
    // This load's art problems, shown once its match has loaded
    // (`input::messages::post_art_problems`), start here.
    crate::rules::art_problems::begin();
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(fixed_art);
    adopt_game_folder_pictures(&mut art, assets, theater_ext, theater_name);
    rules.install_art_data(art);
    let (populated, fallback) = rules.populate_anim_frame_dims(assets, theater_ext, theater_name);
    log::info!("Anim frame dims: {populated} populated, {fallback} fallback (defaults to 30x30)");
}

/// The largest game-folder art INI [`adopt_game_folder_pictures`] reads.
const GAME_FOLDER_ART_MAX: usize = 64 << 20;

/// VERA (docs/en/picture-model-art.md, "Pictures a game folder declares"): a
/// game whose art is not the game folder's own (a mod's `artmd.ini`, or
/// RA2 Mode's art) draws the pictures the game folder's art root and
/// `artmd.ini` declare for the sections whose SHP neither the mod nor the
/// game folder holds ([`ArtRegistry::adopt_game_folder_pictures`]), the
/// first file declaring a section winning. A picture pack leaves out the
/// SHPs its pictures replace, so without this those sections draw nothing.
fn adopt_game_folder_pictures(
    art: &mut crate::rules::art_data::ArtRegistry,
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
pub(crate) fn bind_rules_asset_closure(
    rules: &mut RuleSet,
    roots: &[String],
    authored_anim_roots: &[String],
    assets: &AssetManager,
    theater_ext: &str,
    theater_name: &str,
    terrain_phase: crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase,
) -> anyhow::Result<()> {
    // The asset closures follow the way the game's Rules were read.
    let _ares_way = crate::rules::ares_switch::read_ares_way(rules.reads_ares_way());
    rules.bind_scheduler_anim_assets(roots, assets, theater_ext, theater_name);
    // The strict pass replaces the scheduler set; tolerant bindings must follow.
    let tolerant_roots = tolerant_anim_class_roots(rules);
    let unbound = rules.bind_anim_class_assets(&tolerant_roots, assets, theater_ext, theater_name);
    crate::rules::effect_asset_catalog::log_unbound_combat_explosion_roots(unbound);
    rules.bind_anim_class_assets(authored_anim_roots, assets, theater_ext, theater_name);
    rules.bind_effect_assets(assets, theater_ext, theater_name);
    rules.bind_building_buildup_assets(assets, theater_name);
    rules.bind_building_rubble_assets(assets, theater_ext, theater_name);
    rules.bind_terrain_assets(assets, theater_ext, terrain_phase);
    rules.bind_alpha_images(assets);
    Ok(())
}

/// Palette variants reachable from scenario-start crate CellAnim before the
/// post-map placer has constructed those AnimObjects. Initial atlases are built
/// earlier in the loading funnel, so live-object discovery alone is too late.
pub(crate) fn startup_crate_anim_remap_keys(
    rules: &RuleSet,
) -> HashSet<sprite_atlas::AnimRemapKey> {
    let overlay_registry = rules.overlay_registry();
    [
        rules.crate_rules.wood_crate_img.as_deref(),
        rules.crate_rules.crate_img.as_deref(),
        rules.crate_rules.water_crate_img.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|name| overlay_registry.id_for_name(name))
    .filter_map(|overlay_id| {
        let flags = overlay_registry.flags(overlay_id)?;
        let anim = flags.cell_anim.as_deref()?;
        // This is speculative prefetch, not a reached Mark: an unused
        // cold-null Image needs no palette. Actual CellAnim Mark is checked.
        let Ok(Some(type_id)) =
            overlay_registry.tiberium_type_for_overlay(&rules.tiberium_types, overlay_id)
        else {
            return None;
        };
        let tiberium = rules.tiberium_types.get(type_id)?;
        let color = u8::try_from(tiberium.color_scheme() / 2)
            .ok()
            .map(crate::rules::house_colors::HouseColorIndex)?;
        Some((
            anim.trim().to_ascii_uppercase(),
            sprite_atlas::ShpPaletteContext::SelectedScheme,
            color,
        ))
    })
    .filter(|(anim, _, _)| !anim.is_empty())
    .collect()
}

#[path = "presentation_jobs.rs"]
mod presentation_jobs;
pub(crate) use presentation_jobs::PresentationAtlasJob;

pub(crate) struct PreparedManifest {
    unit_atlas: Option<UnitAtlas>,
    sprite_work: Option<sprite_atlas::PreparedSpriteAtlas>,
    palette_set: Option<crate::render::palette_textures::PaletteSet>,
}

/// The presentation-side atlas bundle the app builds AFTER GPU-free scenario
/// construction (F09): derived from immutable resources plus the constructed
/// simulation, never fed back into it.
pub(crate) struct PresentationManifest {
    pub(crate) unit_atlas: Option<UnitAtlas>,
    pub(crate) sprite_atlas: Option<SpriteAtlas>,
    pub(crate) palette_set: Option<crate::render::palette_textures::PaletteSet>,
}

/// Build the voxel and SHP sprite atlases, and the palette set, for a fully
/// constructed simulation. A load builds them once; sprites the world needs
/// later go onto the atlases' growth pages. Fails when the map's data cannot
/// build the sprite atlas.
pub(crate) fn build_presentation_manifest(
    sim: &Simulation,
    asset_manager: &AssetManager,
    gpu: &GpuContext,
    batch: &BatchRenderer,
    theater_ext: &str,
    theater_name: &str,
    rules: Option<&RuleSet>,
    house_colors: &HouseColorMap,
    theater_unit_palette: Option<&Palette>,
    theater_iso_palette: Option<&Palette>,
) -> anyhow::Result<PresentationManifest> {
    prepare_presentation_manifest(
        sim,
        asset_manager,
        gpu,
        batch,
        theater_ext,
        theater_name,
        rules,
        house_colors,
        theater_unit_palette,
        theater_iso_palette,
    )
    .finish(gpu, batch)
}

pub(crate) fn prepare_presentation_manifest(
    sim: &Simulation,
    asset_manager: &AssetManager,
    gpu: &GpuContext,
    _batch: &BatchRenderer,
    theater_ext: &str,
    theater_name: &str,
    rules: Option<&RuleSet>,
    house_colors: &HouseColorMap,
    theater_unit_palette: Option<&Palette>,
    theater_iso_palette: Option<&Palette>,
) -> PreparedManifest {
    let art = rules.map(RuleSet::art);
    // `load_theater_unit_and_iso_palettes` owns both theater palettes:
    // `load_theater` publishes them and mid-match atlas growth re-reads them.
    // Without a loaded theater nothing renders, so no entity atlas is built.
    let palette = theater_unit_palette;
    // The world's voxel models, admitted without drawing a picture: each is
    // drawn the first time a frame shows it.
    let mut unit_atlas = None;
    if palette.is_some() {
        unit_atlas::admit_world_and_image_models(
            &mut unit_atlas,
            sim.entities(),
            sim.ext_module_images(),
            asset_manager,
            rules,
            Some(sim.interner()),
            gpu.device().limits().max_texture_dimension_2d,
        );
    }
    // Mid-match growth collects the same coverage; only the scenario-start
    // crate remaps are load-only.
    let mut coverage = sprite_atlas::EntityAtlasCoverage::collect(sim, rules, house_colors);
    if let Some(rules) = rules {
        coverage
            .anim_remap_keys
            .extend(startup_crate_anim_remap_keys(rules));
    }
    let sprite_work = palette.map(|pal| {
        sprite_atlas::prepare_sprite_atlas(
            gpu.device().limits().max_texture_dimension_2d,
            sim.entities(),
            sim.has_any_miner(),
            asset_manager,
            pal,
            theater_ext,
            theater_name,
            rules,
            art,
            house_colors,
            &coverage.extra_types,
            &coverage.anim_remap_keys,
            &coverage.cell_drawer_type_ids,
            &coverage.frozen_keys,
            theater_iso_palette,
            None, // initial build — no existing cache
            Some(sim.interner()),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            &coverage.anim_demand,
        )
    });
    // Init_Game52BFCE..52C075 builds the global 53-row plain Convert
    // from the literal UNITSNO.PAL (8260D8), even in a temperate scenario.
    // VoxelAnim749E32..749E78 selects it for unowned pieces; never replace
    // it with the theater palette, whose debris-band entries differ.
    let global_palette = asset_manager
        .get_ref("UNITSNO.PAL")
        .and_then(|bytes| Palette::from_bytes(bytes).ok());
    // Build PaletteSet from active houses and voxel Bullet type Colors.
    // Row0 remains the no-remap fallback; type-owned rows do not require a house.
    let default_ramps = crate::rules::house_colors::HouseColorRamps::default();
    let house_ramps: &crate::rules::house_colors::HouseColorRamps = rules
        .map(|r| &r.house_color_ramps)
        .unwrap_or(&default_ramps);
    let palette_set: Option<crate::render::palette_textures::PaletteSet> =
        palette.zip(global_palette.as_ref()).map(|(pal, global)| {
            let active = voxel_palette_demand(house_colors, rules);
            crate::render::palette_textures::PaletteSet::new(gpu, pal, global, house_ramps, &active)
        });
    PreparedManifest {
        unit_atlas,
        sprite_work,
        palette_set,
    }
}

/// Read the mod's `veraui.ini` (loose in the game or mod folder, or in a mod
/// MIX) for the match being loaded. The match lays the player's own file
/// over it and reports what either refuses (`presentation::player_layout`).
fn read_match_layouts(asset_manager: &AssetManager) -> Option<crate::rules::ini_parser::IniFile> {
    let (bytes, source) = asset_manager.get_with_source_ref(crate::ui::match_layout::FILE_NAME)?;
    log::info!(
        "Interface layout file {} found in {source}",
        crate::ui::match_layout::FILE_NAME
    );
    // `LoadFromStraw` drops a last line that has no line break.
    let mut complete = Vec::with_capacity(bytes.len() + 1);
    complete.extend_from_slice(bytes);
    complete.push(b'\n');
    crate::rules::ini_parser::IniFile::from_bytes(&complete).ok()
}

/// Complete the common presentation preparation after the caller's world is
/// ready. Fresh loading builds terrain/entity/overlay parts at its existing
/// milestones, then finishes here after its post-map tail; saved loading can
/// prepare all parts from its validated incoming world without constructors.
/// No simulation state, HVA metadata, AI registry or overlay frame is written.
/// Optional missing assets retain the ordinary fresh-load fallback policy;
/// all returned resources belong to the incoming world, never the outgoing one.
pub(crate) fn finish_presentation_assets(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    asset_manager: &mut AssetManager,
    simulation: &Simulation,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    lighting_config: &crate::map::lighting::LightingConfig,
    detail_level: u32,
    tile_atlas: Option<TileAtlas>,
    manifest: PresentationManifest,
    overlays: crate::app::frontend::skirmish::OverlayPresentationAssets,
    house_color_map: HouseColorMap,
    csf: Option<crate::assets::csf_file::CsfFile>,
) -> anyhow::Result<crate::app::loading::init::PresentationLoadAssets> {
    // These nested MIXes live inside local.mix/localmd.mix and are not
    // auto-extracted by the two-level archive discovery pass.
    for cameo_mix in ["cameomd.mix", "cameo.mix"] {
        match asset_manager.load_nested(cameo_mix) {
            Ok(()) => log::info!("Loaded nested {cameo_mix} for sidebar cameo icons"),
            Err(_) => log::debug!("{cameo_mix} not found (optional)"),
        }
    }
    let sidebar_cameo_atlas = build_sidebar_cameo_atlas(gpu, batch, asset_manager, Some(rules));
    let match_layout_ini = read_match_layouts(asset_manager);
    #[cfg(feature = "phobos")]
    let uimd_bytes = asset_manager.get_ref("UIMD.INI");
    #[cfg(feature = "phobos")]
    let sw_sidebar_ui = uimd_bytes
        .map(crate::rules::phobos_sw_sidebar::SuperWeaponSidebarUi::from_uimd_bytes)
        .unwrap_or_default();
    // The same loaded `uimd.ini` carries the pause-menu switch; Phobos reads
    // both from `[Sidebar]` at startup.
    #[cfg(feature = "phobos")]
    let center_pause_menu_background = uimd_bytes
        .map(crate::rules::phobos_pause_menu::PauseMenuUi::from_uimd_bytes)
        .unwrap_or_default()
        .center_background;
    #[cfg(feature = "phobos")]
    let sw_sidebar_art = sw_sidebar_ui
        .enabled
        .then(|| {
            crate::render::sw_sidebar_art::build_sw_sidebar_art(
                gpu,
                batch,
                asset_manager,
                rules,
                simulation.session().scenario_side(),
            )
        })
        .flatten();
    let sidebar_chrome = crate::render::sidebar_chrome::build_sidebar_chrome_set(
        gpu,
        batch,
        asset_manager,
        rules,
        simulation.session().scenario_side(),
        crate::app::presentation::sidebar_render::project_sidebar_side(
            Some(simulation),
            crate::app::match_runtime::state::scenario_local_owner(simulation),
            rules.ares(),
        ),
        match_layout_ini.as_ref(),
    )?;
    // `Game_LoadUI_LoadSideData` (0x1002F4A0) hands the local side's
    // `GraphicalText.Image=` / `.Palette=` to the overlay slot writer at
    // 0x1002ECC0 on every game load, freeing the previous match's surfaces
    // first. Only a side that names one of the two keys differs from the
    // process InitGame art, so the override atlas belongs to this world.
    // Only when Ares plays in the game (`RuleSet::ares`).
    let outcome_banner_side_art = if rules.ares() {
        let (image, palette) = rules
            .side_graphical_text(simulation.session().scenario_side())
            .unwrap_or((None, None));
        if image.is_some() || palette.is_some() {
            crate::app::presentation::outcome_banner::OutcomeBannerArt::build_for_side(
                gpu,
                batch,
                asset_manager,
                image,
                palette,
            )
        } else {
            None
        }
    } else {
        None
    };
    // `[EndGameScreens]` may name the local player's own country a win/lose
    // card. It takes the retail `GRFXTXT` banner's slot in the tactical
    // viewport, so it is built with the world like the banner art above; the
    // player's Custom End Game Banner switch is read when it is drawn.
    let end_game_banner = {
        let country = simulation
            .session()
            .current_house()
            .and_then(|house| simulation.houses().get(&house))
            .and_then(|house| house.country())
            .map(|country| simulation.resolve(country).to_owned());
        match country {
            Some(country) => crate::app::presentation::outcome_banner::EndGameBanner::build(
                gpu,
                batch,
                asset_manager,
                rules.end_game_screens(),
                &country,
            ),
            None => {
                if !rules.end_game_screens().is_empty() {
                    log::warn!(
                        "[EndGameScreens]: no local country at load; the retail end-game banner stays"
                    );
                }
                None
            }
        }
    };
    let fnt_file = crate::render::shell_ui_style_assets::load_game_font(asset_manager);
    let building_zshape =
        crate::render::building_zshape::BuildingZShape::load(gpu, batch, asset_manager);
    if building_zshape.is_none() {
        log::warn!("BUILDNGZ.SHA not loaded: building bodies write flat depth");
    }
    // Ares draws every cursor through the scenario's [MouseCursors] list
    // (`render::cursor_atlas`, hook 0x5BDC8C).
    let software_cursor = if crate::app::input::ares_cursor::draws_through_list(rules) {
        crate::render::cursor_atlas::build_ares_software_cursor(
            gpu,
            batch,
            asset_manager,
            rules.ares_mouse_cursors(),
            crate::render::interface_picture::PictureSizes::Art(rules.art()),
        )
    } else {
        crate::render::cursor_atlas::build_software_cursor(
            gpu,
            batch,
            asset_manager,
            crate::render::interface_picture::PictureSizes::Art(rules.art()),
        )
    };
    if software_cursor.is_some() {
        log::info!("Software cursor loaded from mouse.sha — OS cursor will be hidden");
    } else {
        log::warn!("Software cursor NOT loaded (mouse.sha missing?) — using OS cursor");
    }
    let lighting_grid = crate::app::presentation::lighting::rebuild_lighting_grid_from_sim(
        resolved_terrain,
        lighting_config,
        Some(simulation),
        detail_level,
    );
    Ok(crate::app::loading::init::PresentationLoadAssets {
        tile_atlas,
        building_zshape,
        unit_atlas: manifest.unit_atlas,
        palette_set: manifest.palette_set,
        sprite_atlas: manifest.sprite_atlas,
        overlay_atlas: overlays.overlay_atlas,
        bridge_atlas: overlays.bridge_atlas,
        sidebar_cameo_atlas,
        sidebar_chrome,
        match_layout_ini,
        #[cfg(feature = "phobos")]
        sw_sidebar_ui,
        #[cfg(feature = "phobos")]
        center_pause_menu_background,
        #[cfg(feature = "phobos")]
        sw_sidebar_art,
        outcome_banner_side_art,
        end_game_banner,
        software_cursor,
        overlay_names: overlays.overlay_names,
        overlay_radar_colors: overlays.overlay_radar_colors,
        house_color_map,
        lighting_grid,
        csf,
        fnt_file,
    })
}

#[cfg(all(test, tests_app))]
#[path = "init_helpers_retail_placement_oracle_tests.rs"]
mod retail_placement_oracle_tests;

#[cfg(all(test, tests_app))]
#[path = "init_helpers_retail_buildup_tests.rs"]
mod retail_buildup_tests;

/// ColorScheme rows used by voxel objects, independently of active house
/// colors. Bullet468210 selects its type's retained Color, so a Kirov bomb
/// can require LightGold even when no house uses that scheme.
fn voxel_palette_demand(
    house_colors: &HouseColorMap,
    rules: Option<&RuleSet>,
) -> Vec<crate::rules::house_colors::HouseColorIndex> {
    use crate::rules::house_colors::HouseColorIndex;
    let mut colors: Vec<_> = house_colors.values().copied().collect();
    if let Some(rules) = rules {
        // The team-colour view (Alt+T) paints enemy houses in colours no
        // active house carries, so their ramp rows must be uploaded up front
        // like the relation bands' are.
        colors.extend(rules.enemy_team_palette.entries().iter().copied());
        colors.extend(
            rules
                .projectiles_iter()
                .filter(|kind| kind.voxel)
                .filter_map(|kind| {
                    let index = u8::try_from(kind.color_scheme() / 2).ok()?;
                    Some(HouseColorIndex(index))
                }),
        );
    }
    colors.sort_by_key(|color| color.0);
    colors.dedup();
    colors
}

#[cfg(all(test, tests_app))]
mod tests {
    /// Building animations are tolerant roots, and only those the rules
    /// register as AnimTypes: art sections no rules list names (retail
    /// `[CAARAY]`) must not become required assets.
    #[test]
    fn building_anims_are_tolerant_roots_when_registered() {
        use crate::rules::art_data::ArtRegistry;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[Animations]\n0=KNOWN_A\n[General]\nWarpOut=MYWARP\n",
        ))
        .expect("rules");
        let art = ArtRegistry::from_ini(&IniFile::from_str(
            "[BLDG]\nActiveAnim=KNOWN_A\n[GHOST]\nActiveAnim=GHOST_A\n",
        ));

        rules.install_art_data(art);
        let roots = super::tolerant_anim_class_roots(&rules);

        assert!(roots.iter().any(|root| root == "KNOWN_A"));
        assert!(roots.iter().any(|root| root == "MYWARP"));
        assert!(
            !roots.iter().any(|root| root == "GHOST_A"),
            "an unregistered art animation is no root at all: {roots:?}"
        );
        let strict = crate::map::resolved_terrain::scheduler_anim_roots(&rules, &[]);
        assert!(
            !strict.iter().any(|root| root == "KNOWN_A"),
            "building animations must not be required assets"
        );
    }

    use crate::map::resolved_terrain::{TerrainTileAnimation, scheduler_anim_roots};
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::process_owner::NativeRulesProcessOwner;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn gsi_13_04_scheduler_roots_include_generic_resolved_tile_names() {
        let ini = IniFile::from_str(
            "[General]\nDamageFireTypes=FIRE_A,FIRE_B\nWake=WAKE1\n\
             [Animations]\n0=crate_spark\n\
             [OverlayTypes]\n0=STARTBOX\n[STARTBOX]\nCellAnim=crate_spark\n\
             [CrateRules]\nCrateImg=STARTBOX\nWoodCrateImg=STARTBOX\nWaterCrateImg=STARTBOX\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let tiles = vec![
            TerrainTileAnimation {
                rx: 4,
                ry: 1,
                anim_name: "custom_falls".to_string(),
                world_x: 0,
                world_y: 0,
                world_z: 0,
                z_adjust: 0,
            },
            TerrainTileAnimation {
                rx: 2,
                ry: 3,
                anim_name: "CUSTOM_MOUTH".to_string(),
                world_x: 0,
                world_y: 0,
                world_z: 0,
                z_adjust: 0,
            },
        ];

        assert_eq!(
            scheduler_anim_roots(&rules, &tiles),
            vec![
                "CRATE_SPARK",
                "CUSTOM_FALLS",
                "CUSTOM_MOUTH",
                "FIRE_A",
                "FIRE_B",
                // [General] Wake=: constructed as a scheduler AnimClass by the
                // drive locomotor, so it is bound with the roots.
                "WAKE1"
            ]
        );
    }

    const RULES_BASE: &str = "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\n\
        [General]\nBuildSpeed=.7\n[CombatDamage]\nC4Delay=.03\n";

    /// AT-9: a map embedding [General]/[CombatDamage] overrides lands those
    /// values in RuleSet, including a sim-consumed path (C4 delay ticks).
    #[test]
    fn map_ini_overrides_rules_values() {
        let mut layers = RulesLayerStack::new(IniFile::from_str(RULES_BASE));
        let map = IniFile::from_str(
            "[Basic]\nName=Fixture\n[General]\nBuildSpeed=1\n[CombatDamage]\nC4Delay=.06\n",
        );
        layers.push(
            crate::rules::native_processing::RulesLayerKind::Scenario,
            map,
        );
        let rules = RuleSet::from_rules_layers(&layers).expect("ordered rules parse");
        // The map's C4Delay=.06 overrides the base: ftol(.06 * 900) is 53.
        assert_eq!(rules.c4_delay_frames(), 53);
        // BuildSpeed: the map's 1 overrides the base .7.
        assert_eq!(
            rules.production.build_speed,
            crate::util::native_x87::NativeF64Bits::ONE
        );
    }

    fn retail_rulesmd_with_bullet_reader_triggers() -> Option<IniFile> {
        let mut rulesmd = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini")?;
        // ChemLauncher and Grenade are retail weapons whose projectiles this
        // rules fixture needs to allocate before the BulletType body reads.
        rulesmd.merge(&IniFile::from_str(
            "[E1]\nPrimary=ChemLauncher\nSecondary=Grenade\n",
        ));
        Some(rulesmd)
    }

    #[test]
    fn projectile_rule_state_retains_stock_reader_fields() {
        let Some(rulesmd) = retail_rulesmd_with_bullet_reader_triggers() else {
            return;
        };
        let rules = RuleSet::from_ini(&rulesmd).expect("retail RULESMD through production reader");

        assert!(
            rules
                .projectile("ChemMissile")
                .expect("stock ChemMissile projectile")
                .proximity
        );
        assert!(
            rules
                .projectile("Lobbed")
                .expect("stock Lobbed projectile")
                .bouncy
        );
    }

    #[test]
    fn projectile_rule_state_retains_bools_across_invalid_and_missing_pass_keys() {
        let Some(rulesmd) = retail_rulesmd_with_bullet_reader_triggers() else {
            return;
        };
        let patch =
            IniFile::from_str("[ChemMissile]\nProximity=invalid\n[Lobbed]\nFixtureOnly=1\n");
        let mut layers = RulesLayerStack::new(rulesmd);
        layers.push(
            crate::rules::native_processing::RulesLayerKind::Scenario,
            patch,
        );
        let rules = RuleSet::from_rules_layers(&layers).expect("retail layered rules parse");

        assert!(
            rules
                .projectile("ChemMissile")
                .expect("stock ChemMissile projectile")
                .proximity,
            "the map pass's invalid value retains the prior stock Proximity=yes"
        );
        assert!(
            rules
                .projectile("Lobbed")
                .expect("stock Lobbed projectile")
                .bouncy,
            "the map pass's section without Bouncy retains the prior stock Bouncy=yes"
        );
    }

    /// The match load's rules path over in-memory layers: cold startup, then
    /// the noncampaign scenario rebuild.
    fn scenario_rules(
        rulesmd: IniFile,
        langrule: IniFile,
        mode: &IniFile,
        map: &IniFile,
    ) -> (RuleSet, IniFile, IniFile) {
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            rulesmd,
            Some(langrule),
            IniFile::from_str(""),
            Default::default(),
            Default::default(),
        )
        .expect("cold startup");
        let (rules, processed_ini, fixed_art, _receipt) = owner
            .load_scenario(
                crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(mode)),
                map,
            )
            .expect("noncampaign scenario rebuild")
            .into_parts();
        (rules, processed_ini, fixed_art)
    }

    #[test]
    fn mode_override_processes_after_langrule_before_map() {
        let rulesmd = IniFile::from_str("[General]\nBuildSpeed=.7\nFlightLevel=1500\n");
        let langrule = IniFile::from_str("[General]\nBuildSpeed=.58\n");
        let mode = IniFile::from_str("[General]\nBuildSpeed=1\nFlightLevel=1200\n");
        let map = IniFile::from_str("[General]\nFlightLevel=900\n");
        let (_rules, ini, _fixed_art) = scenario_rules(rulesmd, langrule, &mode, &map);

        let general = ini.section("General").unwrap();
        assert_eq!(general.get_for_test("BuildSpeed"), Some("1"));
        assert_eq!(general.get_for_test("FlightLevel"), Some("900"));
    }

    /// AT-12 (RC-4): type/weapon/warhead resolution reproduces the engine's
    /// outcomes for the three awkward cases.
    /// - **Forward reference:** the [HTNK] object names `Primary=120mm`, that
    ///   weapon names `Warhead=AP`, and both sections appear LATER in the file.
    ///   The engine resolves from a fully-parsed section table, so order is
    ///   irrelevant — both must resolve.
    /// - **Case-duplicate name:** [HTNK] is redefined as [htnk] further down.
    ///   One record per case-insensitive name, last definition wins
    ///   (Strength 200, not 100), and lookup is case-insensitive.
    /// - **Sectionless registry entry:** GHOST is listed in [VehicleTypes] but
    ///   has no [GHOST] section. The registry allocation pass still creates its
    ///   constructor-default record before the later body-read pass.
    #[test]
    fn resolution_order_matches_engine() {
        let ini = IniFile::from_str(
            "[General]\nBuildSpeed=.7\n\
             [VehicleTypes]\n0=HTNK\n1=GHOST\n\
             [HTNK]\nStrength=100\nPrimary=120mm\n\
             [120mm]\nDamage=50\nWarhead=AP\n\
             [AP]\nVerses=100%,100%,100%\n\
             [htnk]\nStrength=200\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("fixture rules parse");

        // Forward-referenced weapon + its warhead both resolved.
        assert!(rules.weapon("120mm").is_some(), "forward-referenced weapon");
        assert!(rules.warhead("AP").is_some(), "forward-referenced warhead");

        // Raw section lookup is exact. Type lookup is case-insensitive, but
        // only the exact [HTNK] body named by the registry is processed.
        assert!(rules.object("htnk").is_some());
        assert_eq!(rules.object("HTNK").map(|o| o.strength), Some(100));

        // Registry allocation precedes the body-read pass, so a sectionless
        // entry retains its constructor-default record.
        assert!(rules.object("GHOST").is_some());
    }

    /// AT-11 (RC-3): every ported scalar default that maps to a verified
    /// RulesClass constructor default falls back to THAT value when the key is
    /// absent from the INI. Constructor defaults verified from the binary
    /// (immediate stores inside the RulesClass ctor; doubles cross-checked
    /// against RULESCLASS_CONSTRUCTOR_DEFAULTS.csv): FlightLevel=500,
    /// GrowthRate=2.0 min, RepairStep=5, RepairPercent=25%, BuildSpeed=1.0,
    /// ParachuteMaxFallRate=-3, ParadropRadius=1024, URepairRate=.016 min
    /// (retained double), C4Delay=.03 min (→27 ticks).
    ///
    /// Retail rulesmd.ini always supplies its own value for each, so these
    /// fallbacks fire only for a non-retail INI missing the key — matching the
    /// ctor default is behaviour-neutral in real play and faithful to gamemd's
    /// key-absent path.
    ///
    /// EXCLUDED: `VeteranSight` (its constructor default is UNCHECKED; the
    /// field now reads the `double` retail authors) and `GapRadius` (no
    /// RulesClass ctor field in the verified offset map to flip to).
    #[test]
    fn ported_defaults_match_ctor_csv() {
        // Sections contain only an inert fixture key: every recognized key
        // below is absent, so each field takes its fallback default.
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nFixtureOnly=1\n[CombatDamage]\nFixtureOnly=1\n",
        ))
        .expect("empty-section rules parse");

        // [General] scalar fallbacks == ctor defaults.
        assert_eq!(rules.general.flight_level, 500, "FlightLevel");
        assert_eq!(
            rules.general.parachute_max_fall_rate, -3,
            "ParachuteMaxFallRate"
        );
        assert_eq!(rules.general.paradrop_radius, 1024, "ParadropRadius");
        assert_eq!(rules.general.repair_step, 5, "RepairStep");
        assert_eq!(rules.general.repair_percent, 0.25, "RepairPercent (.25)");
        assert_eq!(
            rules.general.unit_repair_rate.to_bits(),
            0x3f90_624d_d2f1_a9fc,
            "URepairRate constructor double .016"
        );
        assert_eq!(rules.general.growth_rate_minutes, 2.0, "GrowthRate");

        assert_eq!(
            rules.production.build_speed,
            crate::util::native_x87::NativeF64Bits::ONE,
            "BuildSpeed 1.0"
        );

        // [CombatDamage] C4Delay .03 min -> a 26-frame fuse.
        assert_eq!(rules.c4_delay_frames(), 26, "C4Delay .03 min");
    }

    /// The processed-rules component of the diagnostic/snapshot compatibility
    /// hash is sensitive to a map's *value* overrides — closing the gap
    /// where a registry-only hash let a map override [General]/[CombatDamage]
    /// values without changing the hash, so a diagnostic/snapshot recorded under
    /// the map could play back against base rules undetected.
    #[test]
    fn rules_hash_reflects_map_value_overrides() {
        let no_override = RuleSet::from_ini(&IniFile::from_str(RULES_BASE)).expect("parse");

        let mut with_override = RulesLayerStack::new(IniFile::from_str(RULES_BASE));
        with_override.push(
            crate::rules::native_processing::RulesLayerKind::Scenario,
            IniFile::from_str("[General]\nBuildSpeed=2\n"),
        );
        let overridden = RuleSet::from_rules_layers(&with_override).expect("parse");

        assert_ne!(
            no_override.source_ini_hash(),
            overridden.source_ini_hash(),
            "a map BuildSpeed override must change the rules hash"
        );
    }
}

#[test]
fn voxel_palette_demand_keeps_kirov_type_color_without_a_matching_house() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let blue = crate::rules::house_colors::HouseColorIndex(8);
    let gold = crate::rules::house_colors::HouseColorIndex(0);
    let houses = HouseColorMap::from([("Americans".to_owned(), blue)]);
    let colors = voxel_palette_demand(&houses, Some(&battle.rules));
    assert!(colors.contains(&blue));
    assert!(
        colors.contains(&gold),
        "Bullet type Color must be uploaded without a LightGold house"
    );
}
