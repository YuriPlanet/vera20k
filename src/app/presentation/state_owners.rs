//! Closed sub-owners composed inside [`super::state::MatchPresentationState`].
//!
//! Every struct here keeps all fields private so `MatchPresentationState` has
//! zero open slots and exposes narrow domain operations + disjoint borrows.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::app::presentation::layout_parts::{PartsHuds, StockParts};
use crate::app::presentation::outcome_banner::{
    BannerHuds, EndGameBanner, OutcomeBannerPresentation,
};
use crate::app::presentation::render::draw_plan_lowering::PlannedObjects;
use crate::app::presentation::sidebar_build::{
    AresStatusTexts, CameoStatusLabels, ChromePaint, SidebarHuds,
};
use crate::app::presentation::state::{
    StatusTexts, TouchHudRects, relation_house_colors, team_house_colors,
};
use crate::app::presentation::text_hud::TextHud;
use crate::map::houses::{HouseColorMap, HouseRoster};
use crate::map::overlay::{OverlayEntry, TerrainObject};
use crate::map::terrain::TerrainGrid;
use crate::render::batch::{BatchRenderer, SpriteInstance};
use crate::render::beacon_art::BeaconArt;
use crate::render::bridge_atlas::BridgeAtlas;
use crate::render::building_zshape::BuildingZShape;
use crate::render::entity_atlas_growth::{EntityAtlasCheck, EntityAtlasGrowth, GrowthSource};
use crate::render::overlay_atlas::{OverlayAtlas, OverlayRadarColors};
use crate::render::palette_textures::PaletteSet;
use crate::render::pixel_fx_sparkles::PixelFxCells;
use crate::render::radar::anim::RadarAnimState;
use crate::render::radar::minimap::MinimapRenderer;
use crate::render::selection_overlay::SelectionOverlay;
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::sidebar_cameo_atlas::SidebarCameoAtlas;
use crate::render::sidebar_chrome::{ResolvedSidebarChromeIdentity, SidebarChromeSet};
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::sw_sidebar_art::SwSidebarArt;
use crate::render::terrain_instances::{TerrainDrawGrid, TerrainInstances};
use crate::render::tile_atlas::TileAtlas;
use crate::render::unit_atlas::UnitAtlas;
use crate::sim::anim_class::AnimId;
use crate::sim::snapshot::saved_local_view::SavedRadarHousing;
use crate::ui::added_parts::AddedPart;
use crate::ui::match_layout::MatchLayoutFile;
use crate::ui::shell::in_game_options_state::InGameOptionsState;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::ui::sidebar::{PowerBarAnimState, SidebarChromeLayoutSpec, SidebarTab};

/// Plain-data bundle of GPU/art atlases installed atomically on world load or
/// graphics device recovery.
pub struct WorldAtlasInstall {
    pub tile_atlas: Option<TileAtlas>,
    pub building_zshape: Option<BuildingZShape>,
    pub unit_atlas: Option<UnitAtlas>,
    pub palette_set: Option<PaletteSet>,
    pub sprite_atlas: Option<SpriteAtlas>,
    pub overlay_atlas: Option<OverlayAtlas>,
    pub bridge_atlas: Option<BridgeAtlas>,
    pub sidebar_cameo_atlas: Option<SidebarCameoAtlas>,
    pub sidebar_chrome: Option<SidebarChromeSet>,
    pub outcome_banner_side_art: Option<crate::app::outcome_banner_art::OutcomeBannerArt>,
    pub end_game_banner: Option<EndGameBanner>,
    pub sw_sidebar_art: Option<SwSidebarArt>,
    pub software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
}

/// Closed owner for per-match GPU atlases, cursors, shroud buffer, and worker
/// atlas growth state.
pub struct MatchAtlases {
    tile_atlas: Option<TileAtlas>,
    building_zshape: Option<BuildingZShape>,
    unit_atlas: Option<UnitAtlas>,
    palette_set: Option<PaletteSet>,
    sprite_atlas: Option<SpriteAtlas>,
    atlas_growth: EntityAtlasGrowth,
    atlas_check: EntityAtlasCheck,
    atlas_refresh_owed: bool,
    overlay_atlas: Option<OverlayAtlas>,
    bridge_atlas: Option<BridgeAtlas>,
    sidebar_cameo_atlas: Option<SidebarCameoAtlas>,
    sidebar_chrome: Option<SidebarChromeSet>,
    outcome_banner_side_art: Option<crate::app::outcome_banner_art::OutcomeBannerArt>,
    end_game_banner: Option<EndGameBanner>,
    sw_sidebar_art: Option<SwSidebarArt>,
    beacon_art: Option<BeaconArt>,
    selection_overlay: Option<SelectionOverlay>,
    shroud_buffer: Option<ShroudBuffer>,
    software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    ra2_shell_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
}

impl MatchAtlases {
    pub(crate) fn new(
        software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
        ra2_shell_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    ) -> Self {
        Self {
            tile_atlas: None,
            building_zshape: None,
            unit_atlas: None,
            palette_set: None,
            sprite_atlas: None,
            atlas_growth: Default::default(),
            atlas_check: Default::default(),
            atlas_refresh_owed: false,
            overlay_atlas: None,
            bridge_atlas: None,
            sidebar_cameo_atlas: None,
            sidebar_chrome: None,
            outcome_banner_side_art: None,
            end_game_banner: None,
            sw_sidebar_art: None,
            beacon_art: None,
            selection_overlay: None,
            shroud_buffer: None,
            software_cursor,
            ra2_shell_cursor,
        }
    }

    pub(crate) fn install_shell_cursors(
        &mut self,
        software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
        ra2_shell_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    ) {
        self.software_cursor = software_cursor;
        self.ra2_shell_cursor = ra2_shell_cursor;
    }

    pub(crate) fn install_world_atlases(&mut self, install: WorldAtlasInstall) {
        self.atlas_growth.cancel();
        self.atlas_check = Default::default();
        self.atlas_refresh_owed = false;
        self.tile_atlas = install.tile_atlas;
        self.building_zshape = install.building_zshape;
        self.unit_atlas = install.unit_atlas;
        self.palette_set = install.palette_set;
        self.sprite_atlas = install.sprite_atlas;
        self.overlay_atlas = install.overlay_atlas;
        self.bridge_atlas = install.bridge_atlas;
        self.sidebar_cameo_atlas = install.sidebar_cameo_atlas;
        self.sidebar_chrome = install.sidebar_chrome;
        self.outcome_banner_side_art = install.outcome_banner_side_art;
        self.end_game_banner = install.end_game_banner;
        self.sw_sidebar_art = install.sw_sidebar_art;
        self.software_cursor = install.software_cursor;
    }

    pub fn replace_selection_overlay(&mut self, overlay: SelectionOverlay) {
        self.selection_overlay = Some(overlay);
    }

    pub fn install_post_map_gpu(
        &mut self,
        selection_overlay: Option<SelectionOverlay>,
        beacon_art: Option<BeaconArt>,
        shroud_buffer: Option<ShroudBuffer>,
    ) {
        self.selection_overlay = selection_overlay;
        self.beacon_art = beacon_art;
        self.shroud_buffer = shroud_buffer;
    }

    pub(crate) fn drop_world_map_atlases(&mut self) {
        self.atlas_growth.cancel();
        self.sprite_atlas = None;
        self.unit_atlas = None;
        self.tile_atlas = None;
        self.overlay_atlas = None;
        self.bridge_atlas = None;
    }

    #[cfg(target_os = "horizon")]
    pub(crate) fn drop_secondary_match_gpu(&mut self) {
        self.atlas_check = Default::default();
        self.building_zshape = None;
        self.palette_set = None;
        self.sidebar_cameo_atlas = None;
        self.sidebar_chrome = None;
        self.outcome_banner_side_art = None;
        self.end_game_banner = None;
        self.selection_overlay = None;
        self.beacon_art = None;
        self.shroud_buffer = None;
        self.sw_sidebar_art = None;
    }

    pub fn atlas_growth_published(&self) -> u64 {
        self.atlas_growth.published()
    }

    pub fn drop_device_art(&mut self) {
        self.atlas_growth.cancel();
        self.atlas_check = Default::default();
        self.tile_atlas = None;
        self.building_zshape = None;
        self.unit_atlas = None;
        self.palette_set = None;
        self.sprite_atlas = None;
        self.overlay_atlas = None;
        self.bridge_atlas = None;
        self.sidebar_cameo_atlas = None;
        self.sidebar_chrome = None;
        self.outcome_banner_side_art = None;
        self.end_game_banner = None;
        self.software_cursor = None;
        self.ra2_shell_cursor = None;
        self.selection_overlay = None;
        self.beacon_art = None;
        self.shroud_buffer = None;
        self.sw_sidebar_art = None;
    }

    pub(crate) fn bind_hd_twins(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        zoom: f32,
        hd_art_on: bool,
    ) {
        crate::render::hd_art::bind_hd_twins(
            device,
            queue,
            batch,
            self.sprite_atlas.as_mut(),
            self.tile_atlas.as_mut(),
            self.overlay_atlas.as_mut(),
            self.bridge_atlas.as_mut(),
            zoom,
            hd_art_on,
        );
    }

    pub(crate) fn check_for_miss(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        house_colors: &HouseColorMap,
    ) -> bool {
        let miss = self.atlas_check.finds_miss(
            sim,
            rules,
            self.sprite_atlas.as_ref(),
            self.unit_atlas.as_ref(),
            house_colors,
        );
        if !miss {
            self.atlas_check.checked(sim, house_colors);
        }
        miss
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "entity atlas growth requires map/world inputs"
    )]
    pub(crate) fn admit_and_grow(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        asset_manager: &crate::assets::asset_manager::AssetManager,
        house_colors: &HouseColorMap,
        theater_name: &str,
        theater_ext: &str,
        max_texture_dimension_2d: u32,
    ) {
        crate::render::unit_atlas::admit_world_and_image_models(
            &mut self.unit_atlas,
            sim.entities(),
            sim.ext_module_images(),
            asset_manager,
            Some(rules),
            Some(sim.interner()),
            max_texture_dimension_2d,
        );
        self.atlas_growth.start(
            &GrowthSource {
                sim,
                rules: Some(rules),
                asset_manager,
                house_colors,
                theater_name,
                theater_ext,
                max_texture_dimension_2d,
            },
            self.sprite_atlas.as_ref(),
        );
        self.atlas_check.checked(sim, house_colors);
    }

    pub(crate) fn publish_growth<'q>(
        &mut self,
        device: &wgpu::Device,
        queue: impl FnOnce() -> &'q wgpu::Queue,
        batch: &BatchRenderer,
        wait: bool,
    ) -> bool {
        self.atlas_growth
            .publish(device, queue, batch, &mut self.sprite_atlas, wait)
    }

    pub fn atlas_check_mut(&mut self) -> &mut EntityAtlasCheck {
        &mut self.atlas_check
    }

    pub fn atlas_refresh_owed(&self) -> bool {
        self.atlas_refresh_owed
    }

    pub(crate) fn set_atlas_refresh_owed(&mut self, owed: bool) {
        self.atlas_refresh_owed = owed;
    }

    pub(crate) fn shell_cursor(&self) -> Option<&crate::app::presentation::render::SoftwareCursor> {
        self.ra2_shell_cursor
            .as_ref()
            .or(self.software_cursor.as_ref())
    }

    pub fn set_ra2_shell_cursor(
        &mut self,
        cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    ) {
        self.ra2_shell_cursor = cursor;
    }

    pub fn has_ra2_shell_cursor(&self) -> bool {
        self.ra2_shell_cursor.is_some()
    }

    pub fn tile_atlas(&self) -> Option<&TileAtlas> {
        self.tile_atlas.as_ref()
    }

    pub(crate) fn building_zshape(&self) -> Option<&BuildingZShape> {
        self.building_zshape.as_ref()
    }

    pub fn unit_atlas(&self) -> Option<&UnitAtlas> {
        self.unit_atlas.as_ref()
    }

    pub(crate) fn unit_atlas_mut(&mut self) -> Option<&mut UnitAtlas> {
        self.unit_atlas.as_mut()
    }

    pub fn palette_set(&self) -> Option<&PaletteSet> {
        self.palette_set.as_ref()
    }

    pub fn sprite_atlas(&self) -> Option<&SpriteAtlas> {
        self.sprite_atlas.as_ref()
    }

    pub(crate) fn sprite_atlas_slot_mut(&mut self) -> &mut Option<SpriteAtlas> {
        &mut self.sprite_atlas
    }

    pub fn overlay_atlas(&self) -> Option<&OverlayAtlas> {
        self.overlay_atlas.as_ref()
    }

    pub(crate) fn bridge_atlas(&self) -> Option<&BridgeAtlas> {
        self.bridge_atlas.as_ref()
    }

    pub fn sidebar_cameo_atlas(&self) -> Option<&SidebarCameoAtlas> {
        self.sidebar_cameo_atlas.as_ref()
    }

    pub(crate) fn sidebar_cameo_atlas_mut(&mut self) -> Option<&mut SidebarCameoAtlas> {
        self.sidebar_cameo_atlas.as_mut()
    }

    pub fn sidebar_chrome(&self) -> Option<&SidebarChromeSet> {
        self.sidebar_chrome.as_ref()
    }

    pub(crate) fn sidebar_chrome_mut(&mut self) -> Option<&mut SidebarChromeSet> {
        self.sidebar_chrome.as_mut()
    }

    pub(crate) fn outcome_banner_side_art(
        &self,
    ) -> Option<&crate::app::outcome_banner_art::OutcomeBannerArt> {
        self.outcome_banner_side_art.as_ref()
    }

    pub(crate) fn end_game_banner(&self) -> Option<&EndGameBanner> {
        self.end_game_banner.as_ref()
    }

    pub(crate) fn sw_sidebar_art(&self) -> Option<&SwSidebarArt> {
        self.sw_sidebar_art.as_ref()
    }

    pub(crate) fn beacon_art(&self) -> Option<&BeaconArt> {
        self.beacon_art.as_ref()
    }

    pub fn selection_overlay(&self) -> Option<&SelectionOverlay> {
        self.selection_overlay.as_ref()
    }

    pub fn shroud_buffer(&self) -> Option<&ShroudBuffer> {
        self.shroud_buffer.as_ref()
    }

    pub fn shroud_buffer_mut(&mut self) -> Option<&mut ShroudBuffer> {
        self.shroud_buffer.as_mut()
    }

    pub fn software_cursor(&self) -> Option<&crate::app::presentation::render::SoftwareCursor> {
        self.software_cursor.as_ref()
    }
}

/// Closed owner for loaded map geometry, overlay indices, radar colors, and
/// theater identity.
pub struct MapTerrainPresentation {
    terrain_grid: Option<TerrainDrawGrid>,
    overlays: crate::app::presentation::overlay_index::OverlayRenderIndex,
    terrain_objects: Vec<TerrainObject>,
    overlay_names: BTreeMap<crate::rules::overlay_types::OverlayId, String>,
    overlay_radar_colors: OverlayRadarColors,
    theater_name: String,
    theater_ext: String,
}

impl Default for MapTerrainPresentation {
    fn default() -> Self {
        Self {
            terrain_grid: None,
            overlays: Default::default(),
            terrain_objects: Vec::new(),
            overlay_names: BTreeMap::new(),
            overlay_radar_colors: OverlayRadarColors::default(),
            theater_name: "TEMPERATE".to_string(),
            theater_ext: "tem".to_string(),
        }
    }
}

impl MapTerrainPresentation {
    #[allow(clippy::too_many_arguments, reason = "atomic map presentation handoff")]
    pub fn install_map(
        &mut self,
        terrain_grid: Option<TerrainGrid>,
        overlays: Vec<OverlayEntry>,
        terrain_objects: Vec<TerrainObject>,
        overlay_names: BTreeMap<crate::rules::overlay_types::OverlayId, String>,
        overlay_radar_colors: OverlayRadarColors,
        theater_name: String,
        theater_ext: String,
    ) {
        self.terrain_grid = terrain_grid.map(TerrainDrawGrid::new);
        self.overlays.replace_from_source(overlays);
        self.terrain_objects = terrain_objects;
        self.overlay_names = overlay_names;
        self.overlay_radar_colors = overlay_radar_colors;
        self.theater_name = theater_name;
        self.theater_ext = theater_ext;
    }

    pub fn terrain_grid(&self) -> Option<&TerrainGrid> {
        self.terrain_draw_grid().map(TerrainDrawGrid::grid)
    }

    pub(crate) fn terrain_draw_grid(&self) -> Option<&TerrainDrawGrid> {
        self.terrain_grid.as_ref()
    }

    pub fn terrain_rect(&self) -> Option<(f32, f32, f32, f32)> {
        self.terrain_grid().map(|grid| {
            (
                grid.origin_x,
                grid.origin_y,
                grid.world_width,
                grid.world_height,
            )
        })
    }

    pub fn overlays(&self) -> &crate::app::presentation::overlay_index::OverlayRenderIndex {
        &self.overlays
    }

    pub fn overlays_mut(
        &mut self,
    ) -> &mut crate::app::presentation::overlay_index::OverlayRenderIndex {
        &mut self.overlays
    }

    pub fn terrain_objects(&self) -> &[TerrainObject] {
        &self.terrain_objects
    }

    pub(crate) fn overlay_names(
        &self,
    ) -> &BTreeMap<crate::rules::overlay_types::OverlayId, String> {
        &self.overlay_names
    }

    pub fn overlay_radar_colors(&self) -> &OverlayRadarColors {
        &self.overlay_radar_colors
    }

    pub fn theater_name(&self) -> &str {
        &self.theater_name
    }

    pub(crate) fn theater_ext(&self) -> &str {
        &self.theater_ext
    }
}

/// Closed owner for house color maps, roster, and presentation-only relation
/// and team recolor toggles.
#[derive(Default)]
pub struct HouseColorPresentation {
    house_color_map: HouseColorMap,
    house_roster: HouseRoster,
    relation_colors: bool,
    team_colors: bool,
    team_by_owner: Option<HashMap<String, Option<u8>>>,
    relation_color_map: Option<HouseColorMap>,
    relation_color_generation: u64,
}

impl HouseColorPresentation {
    pub fn install_world(&mut self, color_map: HouseColorMap, roster: HouseRoster) {
        self.house_color_map = color_map;
        self.house_roster = roster;
        self.relation_colors = false;
        self.team_colors = false;
        self.team_by_owner = None;
        self.relation_color_map = None;
    }

    pub fn house_color_map(&self) -> &HouseColorMap {
        &self.house_color_map
    }

    pub fn house_roster(&self) -> &HouseRoster {
        &self.house_roster
    }

    pub(crate) fn effective_house_color_map(&self) -> &HouseColorMap {
        self.relation_color_map
            .as_ref()
            .unwrap_or(&self.house_color_map)
    }

    pub(crate) fn relation_color_generation(&self) -> u64 {
        self.relation_color_generation
    }

    pub fn recolor_active(&self) -> bool {
        self.relation_colors || self.team_colors
    }

    pub fn team_colors_enabled(&self) -> bool {
        self.team_colors
    }

    pub fn toggle_relation_colors(&mut self) -> bool {
        self.relation_colors = !self.relation_colors;
        if self.relation_colors {
            self.team_colors = false;
        }
        self.relation_colors
    }

    pub fn toggle_team_colors(&mut self) -> bool {
        self.team_colors = !self.team_colors;
        if self.team_colors {
            self.relation_colors = false;
        }
        self.team_colors
    }

    pub fn has_team_by_owner(&self) -> bool {
        self.team_by_owner.is_some()
    }

    pub fn ensure_team_by_owner(&mut self, build: impl FnOnce() -> HashMap<String, Option<u8>>) {
        if self.team_colors && self.team_by_owner.is_none() {
            self.team_by_owner = Some(build());
        }
    }

    pub(crate) fn colour_override(
        &self,
        sim: &crate::sim::world::Simulation,
        local_owner: Option<&str>,
        enemy_teams: &crate::rules::team_colors::EnemyTeamPalette,
    ) -> Option<HouseColorMap> {
        if self.team_colors {
            team_house_colors(
                sim,
                &self.house_color_map,
                local_owner,
                self.team_by_owner.as_ref(),
                enemy_teams,
            )
        } else if self.relation_colors {
            relation_house_colors(sim, &self.house_color_map, local_owner)
        } else {
            None
        }
    }

    pub(crate) fn set_colour_override(&mut self, map: Option<HouseColorMap>) {
        if map != self.relation_color_map {
            self.relation_color_map = map;
            self.relation_color_generation = self.relation_color_generation.wrapping_add(1);
        }
    }

    pub fn recoloured_house_count(&self) -> usize {
        self.relation_color_map.as_ref().map_or(0, |map| {
            map.iter()
                .filter(|(owner, color)| self.house_color_map.get(*owner) != Some(*color))
                .count()
        })
    }
}

/// Closed owner for radar minimap, housing animation, radar movies, insets,
/// provenance, and operational state.
#[derive(Default)]
pub struct RadarPresentation {
    minimap: Option<MinimapRenderer>,
    radar_anim: Option<RadarAnimState>,
    radar_movies: crate::app::radar_movie::RadarMovies,
    radar_animation_source: Option<ResolvedSidebarChromeIdentity>,
    radar_content_insets: Option<[u32; 4]>,
    has_radar: bool,
    loaded_radar_housing: Option<SavedRadarHousing>,
}

impl RadarPresentation {
    pub fn reset_for_load(&mut self) {
        self.radar_anim = None;
        self.radar_animation_source = None;
        self.radar_content_insets = None;
        self.has_radar = false;
        self.loaded_radar_housing = None;
    }

    pub fn drop_device_art(&mut self) {
        self.minimap = None;
        self.radar_anim = None;
        self.radar_animation_source = None;
        self.radar_content_insets = None;
    }

    pub(crate) fn paint_radar_movie_parts_mut(
        &mut self,
    ) -> (
        &mut crate::app::radar_movie::RadarMovies,
        Option<&mut RadarAnimState>,
    ) {
        (&mut self.radar_movies, self.radar_anim.as_mut())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "radar animation install forwards GPU + source metadata"
    )]
    pub(crate) fn install_or_replace_radar_anim(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        frames: Vec<Vec<u8>>,
        width: u32,
        height: u32,
        identity: ResolvedSidebarChromeIdentity,
        insets: [u32; 4],
    ) -> bool {
        if let Some(radar) = self.radar_anim.as_mut() {
            if !radar.replace_frames(device, queue, batch, frames, width, height) {
                self.radar_anim = None;
            }
        } else {
            self.radar_anim = RadarAnimState::new(device, queue, batch, frames, width, height);
            if let Some(radar) = self.radar_anim.as_mut() {
                match self.loaded_radar_housing.take() {
                    Some(saved) => radar.restore_saved_housing(saved),
                    None => radar.restore_availability(self.has_radar),
                }
            }
        }
        self.radar_animation_source = Some(identity);
        self.radar_content_insets = Some(insets);
        self.radar_anim.is_some()
    }

    pub(crate) fn install_radar_anim(
        &mut self,
        anim: Option<RadarAnimState>,
        source: Option<ResolvedSidebarChromeIdentity>,
        insets: Option<[u32; 4]>,
    ) {
        self.radar_anim = anim;
        self.radar_animation_source = source;
        self.radar_content_insets = insets;
    }

    pub(crate) fn retain_online_content(
        &mut self,
        minimap_quads: &[SpriteInstance],
        overlay_quads: impl Iterator<Item = SpriteInstance>,
        origin: [f32; 2],
    ) {
        if let (Some(radar), Some(mm)) = (self.radar_anim.as_mut(), self.minimap.as_ref()) {
            radar.retain_online_content(
                mm.native_map_texture(),
                mm.white_texture(),
                minimap_quads,
                overlay_quads,
                origin,
            );
        }
    }

    pub(crate) fn tactical_radar_parts_mut(&mut self) -> (&mut bool, Option<&mut RadarAnimState>) {
        (&mut self.has_radar, self.radar_anim.as_mut())
    }

    pub(crate) fn tick_radar_parts_mut(
        &mut self,
    ) -> (
        Option<&mut MinimapRenderer>,
        &mut bool,
        Option<&mut RadarAnimState>,
    ) {
        (
            self.minimap.as_mut(),
            &mut self.has_radar,
            self.radar_anim.as_mut(),
        )
    }

    pub fn minimap(&self) -> Option<&MinimapRenderer> {
        self.minimap.as_ref()
    }

    pub fn minimap_mut(&mut self) -> Option<&mut MinimapRenderer> {
        self.minimap.as_mut()
    }

    pub fn minimap_slot_mut(&mut self) -> &mut Option<MinimapRenderer> {
        &mut self.minimap
    }

    pub fn set_minimap(&mut self, minimap: Option<MinimapRenderer>) {
        self.minimap = minimap;
    }

    pub fn radar_anim(&self) -> Option<&RadarAnimState> {
        self.radar_anim.as_ref()
    }

    pub(crate) fn radar_anim_mut(&mut self) -> Option<&mut RadarAnimState> {
        self.radar_anim.as_mut()
    }

    pub fn radar_movies(&self) -> &crate::app::radar_movie::RadarMovies {
        &self.radar_movies
    }

    pub(crate) fn radar_movies_mut(&mut self) -> &mut crate::app::radar_movie::RadarMovies {
        &mut self.radar_movies
    }

    pub(crate) fn reset_radar_movies(&mut self) {
        self.radar_movies = Default::default();
    }

    pub fn radar_animation_source(&self) -> Option<&ResolvedSidebarChromeIdentity> {
        self.radar_animation_source.as_ref()
    }

    pub fn radar_content_insets(&self) -> Option<[u32; 4]> {
        self.radar_content_insets
    }

    pub fn has_radar(&self) -> bool {
        self.has_radar
    }

    pub fn set_has_radar(&mut self, has_radar: bool) {
        self.has_radar = has_radar;
    }

    pub fn set_loaded_radar_housing(&mut self, housing: Option<SavedRadarHousing>) {
        self.loaded_radar_housing = housing;
    }
}

/// Closed owner for sidebar projection, gadgets, power bar, layouts, custom
/// added parts, superweapon bars, and cameo status labels.
pub struct SidebarPresentation {
    power_bar_anim: PowerBarAnimState,
    sidebar_gadget_state: SidebarGadgetState,
    in_game_chrome: crate::app::input::chrome_input::InGameChrome,
    sidebar_projection: crate::app::sidebar_projection::SidebarProjectionState,
    active_sidebar_tab: SidebarTab,
    sidebar_layout_spec: SidebarChromeLayoutSpec,
    match_layouts: MatchLayoutFile,
    mod_layout_ini: Option<crate::rules::ini_parser::IniFile>,
    player_layout_text: Vec<u8>,
    layout_edit: Option<crate::app::input::layout_edit::LayoutEditState>,
    added_parts: Arc<[AddedPart]>,
    stock_parts: StockParts,
    added_grid_scroll: Vec<usize>,
    status_texts: StatusTexts,
    ares_status_texts: Option<AresStatusTexts>,
    sw_sidebar: crate::app::presentation::sw_sidebar::SwSidebarState,
    per_factory_bar: crate::app::presentation::per_factory_bar::PerFactoryBarState,
    left_sw_bar: crate::app::presentation::left_sw_bar::LeftSwBarState,
    touch_hud_rects: TouchHudRects,
}

impl SidebarPresentation {
    pub(crate) fn new(
        sidebar_layout_spec: SidebarChromeLayoutSpec,
        sw_required_significance: i32,
    ) -> Self {
        Self {
            power_bar_anim: PowerBarAnimState::new(),
            sidebar_gadget_state: SidebarGadgetState::new(),
            in_game_chrome: Default::default(),
            sidebar_projection: Default::default(),
            active_sidebar_tab: SidebarTab::default_active_tab(),
            sidebar_layout_spec,
            match_layouts: MatchLayoutFile::none(),
            mod_layout_ini: None,
            player_layout_text: Vec::new(),
            layout_edit: None,
            added_parts: Default::default(),
            stock_parts: Default::default(),
            added_grid_scroll: Vec::new(),
            status_texts: Default::default(),
            ares_status_texts: None,
            sw_sidebar: crate::app::presentation::sw_sidebar::SwSidebarState {
                required_significance: sw_required_significance,
                ..Default::default()
            },
            per_factory_bar: Default::default(),
            left_sw_bar: Default::default(),
            touch_hud_rects: Default::default(),
        }
    }

    /// Apply one reconcile pass's native initialization/AddCameo/Recalculate
    /// transitions, then keep the active tab valid for the current layout.
    /// The experimental six-tab split counts, availability and empty-subtab
    /// fallback are decided by the retained strips, not by the render path or
    /// the view builder.
    pub(crate) fn apply_cameo_transitions(
        &mut self,
        transitions: crate::ui::sidebar::cameo_order::CameoTransitions,
    ) {
        let six_tabs = self.sidebar_layout_spec.six_tabs;
        self.sidebar_projection.model.set_six_tabs(six_tabs);
        for tab in SidebarTab::all() {
            if let Some(disabled) = transitions.tab_button_disabled(tab) {
                self.sidebar_gadget_state
                    .set_tab_disabled(tab.tab_index(), disabled);
            }
        }
        if let Some(destination) = transitions.active_tab_destination() {
            self.active_sidebar_tab = destination;
        }
        self.normalize_active_tab(six_tabs);
    }

    fn normalize_active_tab(&mut self, six_tabs: bool) {
        self.active_sidebar_tab = self
            .sidebar_projection
            .model
            .six_tab_active_tab(self.active_sidebar_tab, six_tabs);
    }

    pub(crate) fn layout_spec_and_gadgets_mut(
        &mut self,
    ) -> (&SidebarChromeLayoutSpec, &mut SidebarGadgetState) {
        (&self.sidebar_layout_spec, &mut self.sidebar_gadget_state)
    }

    pub(crate) fn status_texts(&self) -> &StatusTexts {
        &self.status_texts
    }

    pub(crate) fn status_labels(&self) -> CameoStatusLabels<'_> {
        CameoStatusLabels {
            ready: &self.status_texts.ready,
            hold: &self.status_texts.hold,
            charging: &self.status_texts.charging,
            active: &self.status_texts.active,
            ares: self.ares_status_texts.as_ref(),
        }
    }

    pub fn set_status_texts(
        &mut self,
        status_texts: StatusTexts,
        ares_status_texts: Option<AresStatusTexts>,
    ) {
        self.status_texts = status_texts;
        self.ares_status_texts = ares_status_texts;
    }

    pub fn configure_sw_sidebar_for_load(
        &mut self,
        sw_sidebar_ui: crate::rules::phobos_sw_sidebar::SuperWeaponSidebarUi,
    ) {
        let significance = self.sw_sidebar.required_significance;
        self.sw_sidebar.configure(sw_sidebar_ui, significance);
        self.sidebar_projection.model.reset_sw_sidebar();
        self.left_sw_bar.reset();
    }

    pub fn reset_tab_and_bars(&mut self) {
        self.set_active_tab(SidebarTab::default_active_tab());
        self.per_factory_bar.reset();
    }

    pub(crate) fn replace_added_parts(&mut self, added: Option<Arc<[AddedPart]>>) {
        match added {
            Some(added) if !Arc::ptr_eq(&added, &self.added_parts) => self.added_parts = added,
            None if !self.added_parts.is_empty() => self.added_parts = Default::default(),
            _ => {}
        }
    }

    pub(crate) fn set_stock_parts(&mut self, stock_parts: StockParts) {
        self.stock_parts = stock_parts;
    }

    pub(crate) fn install_layout_sources(
        &mut self,
        mod_layout_ini: Option<crate::rules::ini_parser::IniFile>,
        player_layout_text: Vec<u8>,
    ) {
        self.mod_layout_ini = mod_layout_ini;
        self.player_layout_text = player_layout_text;
        self.layout_edit = None;
    }

    pub(crate) fn set_match_layouts(&mut self, layouts: MatchLayoutFile) {
        self.match_layouts = layouts;
    }

    pub fn power_bar_anim(&self) -> &PowerBarAnimState {
        &self.power_bar_anim
    }

    pub fn power_bar_anim_mut(&mut self) -> &mut PowerBarAnimState {
        &mut self.power_bar_anim
    }

    pub fn set_power_bar_anim(&mut self, power: PowerBarAnimState) {
        self.power_bar_anim = power;
    }

    pub fn gadgets(&self) -> &SidebarGadgetState {
        &self.sidebar_gadget_state
    }

    pub fn gadgets_mut(&mut self) -> &mut SidebarGadgetState {
        &mut self.sidebar_gadget_state
    }

    pub fn in_game_chrome(&self) -> &crate::app::input::chrome_input::InGameChrome {
        &self.in_game_chrome
    }

    pub(crate) fn in_game_chrome_mut(
        &mut self,
    ) -> &mut crate::app::input::chrome_input::InGameChrome {
        &mut self.in_game_chrome
    }

    pub fn projection(&self) -> &crate::app::sidebar_projection::SidebarProjectionState {
        &self.sidebar_projection
    }

    pub fn projection_mut(
        &mut self,
    ) -> &mut crate::app::sidebar_projection::SidebarProjectionState {
        &mut self.sidebar_projection
    }

    pub fn reset_projection(&mut self) {
        self.sidebar_projection = Default::default();
    }

    pub fn active_tab(&self) -> SidebarTab {
        self.active_sidebar_tab
    }

    pub fn set_active_tab(&mut self, tab: SidebarTab) {
        self.active_sidebar_tab = tab.normalize(self.sidebar_layout_spec.six_tabs);
    }

    /// The tab a tab command switches to, or `None` when it has no entries.
    /// With the experimental six tabs 3, 4 and 5 are Vehicles, Aircraft and
    /// Naval. The layout's own mode decides, not the player's option: a layout
    /// that keeps four tabs keeps their one unit tab, 3.
    pub(crate) fn command_tab(&self, index: i32) -> Option<SidebarTab> {
        let model = &self.sidebar_projection.model;
        if !self.sidebar_layout_spec.six_tabs {
            return model.selectable_tab(index);
        }
        let unit_tab = match index {
            3 => SidebarTab::Vehicle,
            4 => SidebarTab::Aircraft,
            5 => SidebarTab::Naval,
            _ => return model.selectable_tab(index),
        };
        model.six_tab_has_entries(unit_tab).then_some(unit_tab)
    }

    /// The tab index the unit-tab key (R) selects. With the experimental six
    /// tabs it cycles: the next enabled one of Vehicles (3), Aircraft (4) and
    /// Naval (5) after the current one, `back` (Shift) going the other way, or
    /// the first enabled one from any other tab. Otherwise the unit tab, 3.
    pub fn unit_tab_cycle_index(&self, back: bool) -> i32 {
        const CYCLE: [i32; 3] = [3, 4, 5];
        if !self.sidebar_layout_spec.six_tabs {
            return 3;
        }
        let enabled = |index: &i32| self.command_tab(*index).is_some();
        let current = self.active_sidebar_tab.tab_index() as i32;
        let Some(at) = CYCLE.iter().position(|&index| index == current) else {
            return CYCLE.into_iter().find(enabled).unwrap_or(3);
        };
        (1..CYCLE.len())
            .map(|step| if back { CYCLE.len() - step } else { step })
            .map(|step| CYCLE[(at + step) % CYCLE.len()])
            .find(enabled)
            .unwrap_or(current)
    }

    pub(crate) fn layout_spec(&self) -> &SidebarChromeLayoutSpec {
        &self.sidebar_layout_spec
    }

    pub(crate) fn set_layout_spec(&mut self, spec: SidebarChromeLayoutSpec) {
        self.sidebar_layout_spec = spec;
        self.sidebar_projection.model.set_six_tabs(spec.six_tabs);
        self.normalize_active_tab(spec.six_tabs);
    }

    pub fn match_layouts(&self) -> &MatchLayoutFile {
        &self.match_layouts
    }

    pub(crate) fn mod_layout_ini(&self) -> Option<&crate::rules::ini_parser::IniFile> {
        self.mod_layout_ini.as_ref()
    }

    pub(crate) fn player_layout_text(&self) -> &[u8] {
        &self.player_layout_text
    }

    pub(crate) fn set_player_layout_text(&mut self, text: Vec<u8>) {
        self.player_layout_text = text;
    }

    pub(crate) fn layout_edit(&self) -> Option<&crate::app::input::layout_edit::LayoutEditState> {
        self.layout_edit.as_ref()
    }

    pub(crate) fn layout_edit_mut(
        &mut self,
    ) -> &mut Option<crate::app::input::layout_edit::LayoutEditState> {
        &mut self.layout_edit
    }

    pub(crate) fn added_parts(&self) -> &Arc<[AddedPart]> {
        &self.added_parts
    }

    pub(crate) fn stock_parts(&self) -> &StockParts {
        &self.stock_parts
    }

    pub(crate) fn added_grid_scroll(&self) -> &[usize] {
        &self.added_grid_scroll
    }

    pub(crate) fn added_grid_scroll_mut(&mut self) -> &mut Vec<usize> {
        &mut self.added_grid_scroll
    }

    pub(crate) fn sw_sidebar(&self) -> &crate::app::presentation::sw_sidebar::SwSidebarState {
        &self.sw_sidebar
    }

    pub(crate) fn sw_sidebar_mut(
        &mut self,
    ) -> &mut crate::app::presentation::sw_sidebar::SwSidebarState {
        &mut self.sw_sidebar
    }

    pub(crate) fn per_factory_bar(
        &self,
    ) -> &crate::app::presentation::per_factory_bar::PerFactoryBarState {
        &self.per_factory_bar
    }

    pub fn per_factory_bar_mut(
        &mut self,
    ) -> &mut crate::app::presentation::per_factory_bar::PerFactoryBarState {
        &mut self.per_factory_bar
    }

    pub(crate) fn left_sw_bar(&self) -> &crate::app::presentation::left_sw_bar::LeftSwBarState {
        &self.left_sw_bar
    }

    pub fn left_sw_bar_mut(
        &mut self,
    ) -> &mut crate::app::presentation::left_sw_bar::LeftSwBarState {
        &mut self.left_sw_bar
    }

    pub(crate) fn left_sw_bar_and_labels_mut(
        &mut self,
    ) -> (
        &mut crate::app::presentation::left_sw_bar::LeftSwBarState,
        CameoStatusLabels<'_>,
    ) {
        let labels = CameoStatusLabels {
            ready: &self.status_texts.ready,
            hold: &self.status_texts.hold,
            charging: &self.status_texts.charging,
            active: &self.status_texts.active,
            ares: self.ares_status_texts.as_ref(),
        };
        (&mut self.left_sw_bar, labels)
    }

    pub(crate) fn touch_hud_rects(&self) -> &TouchHudRects {
        &self.touch_hud_rects
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn touch_hud_rects_mut(&mut self) -> &mut TouchHudRects {
        &mut self.touch_hud_rects
    }

    pub(crate) fn layout_edit_and_text_mut(
        &mut self,
    ) -> (
        &mut Option<crate::app::input::layout_edit::LayoutEditState>,
        &mut Vec<u8>,
        &Option<crate::rules::ini_parser::IniFile>,
        &mut MatchLayoutFile,
    ) {
        (
            &mut self.layout_edit,
            &mut self.player_layout_text,
            &self.mod_layout_ini,
            &mut self.match_layouts,
        )
    }
}

/// Closed owner for superweapon timers, blinks, dock fold/scroll, and hidden
/// ChronoPlacement anim IDs.
#[derive(Default)]
pub struct SuperTimersPresentation {
    hidden_super_anims: BTreeSet<AnimId>,
    super_timer_blinks: crate::app::presentation::super_timers::TimerBlinks,
    super_timer_next_flip_ms: Option<u64>,
    super_timer_dock: crate::app::presentation::super_timers::TimerDock,
    super_timer_frame: crate::app::presentation::super_timers::TimerFrame,
}

impl SuperTimersPresentation {
    pub(crate) fn begin_frame(&mut self) {
        self.super_timer_frame.texts.clear();
        self.super_timer_frame.toggle = None;
        self.super_timer_dock.clear_hits();
        self.super_timer_next_flip_ms = None;
    }

    pub(crate) fn reset_for_load(&mut self) {
        self.hidden_super_anims.clear();
        self.super_timer_blinks.clear();
        self.super_timer_next_flip_ms = None;
        self.super_timer_dock.reset();
    }

    pub(crate) fn hidden_super_anims(&self) -> &BTreeSet<AnimId> {
        &self.hidden_super_anims
    }

    pub fn hidden_super_anims_mut(&mut self) -> &mut BTreeSet<AnimId> {
        &mut self.hidden_super_anims
    }

    pub(crate) fn next_flip_ms(&self) -> Option<u64> {
        self.super_timer_next_flip_ms
    }

    pub(crate) fn dock(&self) -> &crate::app::presentation::super_timers::TimerDock {
        &self.super_timer_dock
    }

    pub(crate) fn dock_mut(&mut self) -> &mut crate::app::presentation::super_timers::TimerDock {
        &mut self.super_timer_dock
    }

    pub(crate) fn frame(&self) -> &crate::app::presentation::super_timers::TimerFrame {
        &self.super_timer_frame
    }

    pub(crate) fn update_parts_mut(
        &mut self,
    ) -> (
        &mut crate::app::presentation::super_timers::TimerBlinks,
        &mut Option<u64>,
        &mut crate::app::presentation::super_timers::TimerDock,
        &mut crate::app::presentation::super_timers::TimerFrame,
    ) {
        (
            &mut self.super_timer_blinks,
            &mut self.super_timer_next_flip_ms,
            &mut self.super_timer_dock,
            &mut self.super_timer_frame,
        )
    }
}

/// Closed owner for transient visual effects, frame cache, unit motion,
/// lighting, tactical composite, narrative/pause/chrono/commander runtimes.
pub struct MatchEffectsPresentation {
    frame_cache: crate::app::presentation::frame_cache::PresentationFrameCache,
    unit_motion: crate::app::presentation::unit_motion::UnitMotion,
    lighting: crate::app::presentation::lighting::MatchLighting,
    line_trails: crate::app::presentation::line_trails::LineTrails,
    laser_trails: crate::app::presentation::laser_trails::LaserTrails,
    lasers: crate::app::presentation::lasers::Lasers,
    talk_bubble: crate::app::presentation::talk_bubble::TalkBubble,
    electric_bolts: crate::app::presentation::electric_bolts::ElectricBolts,
    radiation_beams: crate::app::presentation::radiation_beams::RadiationBeams,
    tactical_composite: crate::app::presentation::tactical_composite::TacticalComposite,
    airstrike_shades: crate::app::presentation::airstrike_lines::AirstrikeShades,
    placement_range_pulse: crate::app::presentation::radial_indicators::RangePulse,
    superweapon_range_pulse: crate::app::presentation::radial_indicators::RangePulse,
    pixel_fx: PixelFxCells,
    combat_lights: crate::app::presentation::combat_lights::CombatLightRuntime,
    screen_shake: crate::app::presentation::screen_shake::ScreenShakeState,
    target_lines: crate::app::presentation::target_lines::TargetLineState,
    commander_feedback: crate::app::commander_feedback::CommanderFeedback,
    chrono_screen: crate::app::chrono_screen::ChronoScreenPresentation,
    scenario_pause: crate::app::match_runtime::scenario_pause::ScenarioPauseClock,
    narrative_sync: crate::app::match_runtime::narrative_sync::NarrativeSync,
    outcome_banner_presentation: OutcomeBannerPresentation,
}

impl MatchEffectsPresentation {
    pub(crate) fn new(
        high_terrain_lift: crate::render::locomotor_visual::HighTerrainLift,
        target_lines: crate::app::presentation::target_lines::TargetLineState,
    ) -> Self {
        Self {
            frame_cache: crate::app::presentation::frame_cache::PresentationFrameCache::new(
                high_terrain_lift,
            ),
            unit_motion: Default::default(),
            lighting: Default::default(),
            line_trails: Default::default(),
            laser_trails: Default::default(),
            lasers: Default::default(),
            talk_bubble: Default::default(),
            electric_bolts: Default::default(),
            radiation_beams: Default::default(),
            tactical_composite: Default::default(),
            airstrike_shades: Default::default(),
            placement_range_pulse: Default::default(),
            superweapon_range_pulse: Default::default(),
            pixel_fx: Default::default(),
            combat_lights: Default::default(),
            screen_shake: Default::default(),
            target_lines,
            commander_feedback: Default::default(),
            chrono_screen: Default::default(),
            scenario_pause: Default::default(),
            narrative_sync: Default::default(),
            outcome_banner_presentation: Default::default(),
        }
    }

    pub(crate) fn reset_for_load(&mut self) {
        self.unit_motion.clear();
        self.combat_lights.clear();
        self.lasers.clear_on_load();
        self.talk_bubble.clear_on_load();
        self.electric_bolts.clear_on_load();
        self.airstrike_shades = Default::default();
        self.pixel_fx.clear_on_load();
        self.line_trails.clear_on_load();
        self.laser_trails.clear_on_load();
    }

    /// Phobos `LaserTrailClass::Serialize` state owned by live presentation
    /// objects, frozen for the player save envelope.
    pub fn saved_laser_trails(&self) -> Option<crate::sim::snapshot::SavedLaserTrails> {
        self.laser_trails.saved_state()
    }

    /// Install the saved Phobos trail state after a load resets the effects
    /// owner. The simulation and rules validate ids and resolve trail types.
    pub fn restore_saved_laser_trails(
        &mut self,
        saved: &crate::sim::snapshot::SavedLaserTrails,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        self.laser_trails.restore_saved(saved, sim, rules);
    }

    pub fn reset_pause_and_narrative(&mut self) {
        self.scenario_pause = Default::default();
        self.narrative_sync = Default::default();
    }

    pub fn frame_cache(&self) -> &crate::app::presentation::frame_cache::PresentationFrameCache {
        &self.frame_cache
    }

    pub fn frame_cache_mut(
        &mut self,
    ) -> &mut crate::app::presentation::frame_cache::PresentationFrameCache {
        &mut self.frame_cache
    }

    pub fn unit_motion(&self) -> &crate::app::presentation::unit_motion::UnitMotion {
        &self.unit_motion
    }

    pub fn unit_motion_mut(&mut self) -> &mut crate::app::presentation::unit_motion::UnitMotion {
        &mut self.unit_motion
    }

    pub fn lighting(&self) -> &crate::app::presentation::lighting::MatchLighting {
        &self.lighting
    }

    pub fn lighting_mut(&mut self) -> &mut crate::app::presentation::lighting::MatchLighting {
        &mut self.lighting
    }

    pub fn line_trails_mut(&mut self) -> &mut crate::app::presentation::line_trails::LineTrails {
        &mut self.line_trails
    }

    pub fn lasers(&self) -> &crate::app::presentation::lasers::Lasers {
        &self.lasers
    }

    pub fn lasers_mut(&mut self) -> &mut crate::app::presentation::lasers::Lasers {
        &mut self.lasers
    }

    /// Phobos LaserTrail history and the three effect stores it submits
    /// segments to, borrowed together for the per-tick update.
    pub fn laser_trail_parts_mut(
        &mut self,
    ) -> (
        &mut crate::app::presentation::laser_trails::LaserTrails,
        &mut crate::app::presentation::lasers::Lasers,
        &mut crate::app::presentation::electric_bolts::ElectricBolts,
        &mut crate::app::presentation::radiation_beams::RadiationBeams,
    ) {
        (
            &mut self.laser_trails,
            &mut self.lasers,
            &mut self.electric_bolts,
            &mut self.radiation_beams,
        )
    }

    pub fn talk_bubble(&self) -> &crate::app::presentation::talk_bubble::TalkBubble {
        &self.talk_bubble
    }

    pub fn talk_bubble_mut(&mut self) -> &mut crate::app::presentation::talk_bubble::TalkBubble {
        &mut self.talk_bubble
    }

    pub fn electric_bolts(&self) -> &crate::app::presentation::electric_bolts::ElectricBolts {
        &self.electric_bolts
    }

    pub fn electric_bolts_mut(
        &mut self,
    ) -> &mut crate::app::presentation::electric_bolts::ElectricBolts {
        &mut self.electric_bolts
    }

    pub fn radiation_beams(&self) -> &crate::app::presentation::radiation_beams::RadiationBeams {
        &self.radiation_beams
    }

    pub fn radiation_beams_mut(
        &mut self,
    ) -> &mut crate::app::presentation::radiation_beams::RadiationBeams {
        &mut self.radiation_beams
    }

    pub fn tactical_composite(
        &self,
    ) -> &crate::app::presentation::tactical_composite::TacticalComposite {
        &self.tactical_composite
    }

    pub fn tactical_composite_mut(
        &mut self,
    ) -> &mut crate::app::presentation::tactical_composite::TacticalComposite {
        &mut self.tactical_composite
    }

    pub(crate) fn radial_parts_mut(
        &mut self,
    ) -> (
        &crate::app::presentation::frame_cache::PresentationFrameCache,
        &crate::app::presentation::target_lines::TargetLineState,
        &mut crate::app::presentation::radial_indicators::RangePulse,
        &mut crate::app::presentation::radial_indicators::RangePulse,
        &mut crate::app::presentation::electric_bolts::ElectricBolts,
    ) {
        (
            &self.frame_cache,
            &self.target_lines,
            &mut self.placement_range_pulse,
            &mut self.superweapon_range_pulse,
            &mut self.electric_bolts,
        )
    }

    pub(crate) fn composite_parts_mut(
        &mut self,
    ) -> (
        &crate::app::presentation::frame_cache::PresentationFrameCache,
        &mut crate::app::presentation::lasers::Lasers,
        &mut crate::app::presentation::electric_bolts::ElectricBolts,
        &mut crate::app::presentation::airstrike_lines::AirstrikeShades,
        &mut crate::app::presentation::line_trails::LineTrails,
        &mut crate::app::presentation::radiation_beams::RadiationBeams,
        &mut crate::app::presentation::tactical_composite::TacticalComposite,
    ) {
        (
            &self.frame_cache,
            &mut self.lasers,
            &mut self.electric_bolts,
            &mut self.airstrike_shades,
            &mut self.line_trails,
            &mut self.radiation_beams,
            &mut self.tactical_composite,
        )
    }

    pub(crate) fn pixel_fx_mut(&mut self) -> &mut PixelFxCells {
        &mut self.pixel_fx
    }

    pub fn combat_lights(&self) -> &crate::app::presentation::combat_lights::CombatLightRuntime {
        &self.combat_lights
    }

    pub fn combat_lights_mut(
        &mut self,
    ) -> &mut crate::app::presentation::combat_lights::CombatLightRuntime {
        &mut self.combat_lights
    }

    pub fn screen_shake(&self) -> &crate::app::presentation::screen_shake::ScreenShakeState {
        &self.screen_shake
    }

    pub fn screen_shake_mut(
        &mut self,
    ) -> &mut crate::app::presentation::screen_shake::ScreenShakeState {
        &mut self.screen_shake
    }

    pub fn target_lines(&self) -> &crate::app::presentation::target_lines::TargetLineState {
        &self.target_lines
    }

    pub fn target_lines_mut(
        &mut self,
    ) -> &mut crate::app::presentation::target_lines::TargetLineState {
        &mut self.target_lines
    }

    pub(crate) fn painted_anchors_and_target_lines_mut(
        &mut self,
    ) -> (
        &crate::app::types::PaintedAnchors,
        &mut crate::app::presentation::target_lines::TargetLineState,
    ) {
        (self.unit_motion.painted_anchors(), &mut self.target_lines)
    }

    pub fn commander_feedback(&self) -> &crate::app::commander_feedback::CommanderFeedback {
        &self.commander_feedback
    }

    pub(crate) fn commander_feedback_mut(
        &mut self,
    ) -> &mut crate::app::commander_feedback::CommanderFeedback {
        &mut self.commander_feedback
    }

    pub(crate) fn set_commander_feedback(
        &mut self,
        feedback: crate::app::commander_feedback::CommanderFeedback,
    ) {
        self.commander_feedback = feedback;
    }

    pub fn chrono_screen(&self) -> &crate::app::chrono_screen::ChronoScreenPresentation {
        &self.chrono_screen
    }

    pub fn chrono_screen_mut(
        &mut self,
    ) -> &mut crate::app::chrono_screen::ChronoScreenPresentation {
        &mut self.chrono_screen
    }

    pub(crate) fn reset_chrono_screen(&mut self) {
        self.chrono_screen = Default::default();
    }

    pub fn scenario_pause(&self) -> &crate::app::match_runtime::scenario_pause::ScenarioPauseClock {
        &self.scenario_pause
    }

    pub fn scenario_pause_mut(
        &mut self,
    ) -> &mut crate::app::match_runtime::scenario_pause::ScenarioPauseClock {
        &mut self.scenario_pause
    }

    pub fn set_scenario_pause(
        &mut self,
        pause: crate::app::match_runtime::scenario_pause::ScenarioPauseClock,
    ) {
        self.scenario_pause = pause;
    }

    pub fn narrative_sync(&self) -> &crate::app::match_runtime::narrative_sync::NarrativeSync {
        &self.narrative_sync
    }

    pub fn narrative_sync_mut(
        &mut self,
    ) -> &mut crate::app::match_runtime::narrative_sync::NarrativeSync {
        &mut self.narrative_sync
    }

    pub fn narrative_and_pause_mut(
        &mut self,
    ) -> (
        &mut crate::app::match_runtime::narrative_sync::NarrativeSync,
        &mut crate::app::match_runtime::scenario_pause::ScenarioPauseClock,
    ) {
        (&mut self.narrative_sync, &mut self.scenario_pause)
    }

    pub fn outcome_banner_presentation_mut(&mut self) -> &mut OutcomeBannerPresentation {
        &mut self.outcome_banner_presentation
    }

    pub fn reset_outcome_banner_presentation(&mut self) {
        self.outcome_banner_presentation = Default::default();
    }
}

/// Closed owner for presentation-only display toggles, Phobos/Ares display
/// switches, and in-game options projection.
pub struct MatchDisplayToggles {
    superweapon_building_timers: bool,
    convenience_help: bool,
    ares_fps_counter: bool,
    digital_display_enabled: bool,
    show_placement_preview: bool,
    #[cfg(feature = "phobos")]
    show_flash_on_selecting: bool,
    show_power_plant_enhancer_range: bool,
    show_weeds_counter: bool,
    type_select_use_ifv_mode: bool,
    hide_laser_trail_effects: bool,
    priority_deploy_filtering: bool,
    weeds_counter_ui: crate::rules::phobos_weeds_counter::WeedsCounterUi,
    in_game_options: InGameOptionsState,
}

impl MatchDisplayToggles {
    pub(crate) fn new(
        in_game_options: InGameOptionsState,
        digital_display_enabled: bool,
        show_placement_preview: bool,
        #[cfg(feature = "phobos")] show_flash_on_selecting: bool,
        show_power_plant_enhancer_range: bool,
        show_weeds_counter: bool,
        type_select_use_ifv_mode: bool,
        hide_laser_trail_effects: bool,
        priority_deploy_filtering: bool,
    ) -> Self {
        Self {
            superweapon_building_timers: false,
            convenience_help: false,
            ares_fps_counter: false,
            digital_display_enabled,
            show_placement_preview,
            #[cfg(feature = "phobos")]
            show_flash_on_selecting,
            show_power_plant_enhancer_range,
            show_weeds_counter,
            type_select_use_ifv_mode,
            hide_laser_trail_effects,
            priority_deploy_filtering,
            weeds_counter_ui: Default::default(),
            in_game_options,
        }
    }

    pub(crate) fn apply_scenario_start(
        &mut self,
        superweapon_building_timers: bool,
        convenience_help: bool,
    ) {
        self.superweapon_building_timers = superweapon_building_timers;
        self.convenience_help = convenience_help;
    }

    pub(crate) fn superweapon_building_timers(&self) -> bool {
        self.superweapon_building_timers
    }

    pub fn toggle_superweapon_building_timers(&mut self) -> bool {
        self.superweapon_building_timers = !self.superweapon_building_timers;
        self.superweapon_building_timers
    }

    pub(crate) fn convenience_help(&self) -> bool {
        self.convenience_help
    }

    pub(crate) fn toggle_convenience_help(&mut self) -> bool {
        self.convenience_help = !self.convenience_help;
        self.convenience_help
    }

    pub fn ares_fps_counter(&self) -> bool {
        self.ares_fps_counter
    }

    pub fn show_weeds_counter(&self) -> bool {
        self.show_weeds_counter
    }

    pub fn type_select_use_ifv_mode(&self) -> bool {
        self.type_select_use_ifv_mode
    }

    /// Phobos `[Phobos] HideLaserTrailEffects`: loaded once at startup and
    /// held for the match, like the native client-global option.
    pub fn hide_laser_trail_effects(&self) -> bool {
        self.hide_laser_trail_effects
    }

    pub fn priority_deploy_filtering(&self) -> bool {
        self.priority_deploy_filtering
    }

    pub fn weeds_counter_ui(&self) -> crate::rules::phobos_weeds_counter::WeedsCounterUi {
        self.weeds_counter_ui
    }

    pub fn set_weeds_counter_ui(&mut self, ui: crate::rules::phobos_weeds_counter::WeedsCounterUi) {
        self.weeds_counter_ui = ui;
    }

    pub(crate) fn toggle_ares_fps_counter(&mut self) -> bool {
        self.ares_fps_counter = !self.ares_fps_counter;
        self.ares_fps_counter
    }

    pub(crate) fn digital_display_enabled(&self) -> bool {
        self.digital_display_enabled
    }

    pub(crate) fn show_placement_preview(&self) -> bool {
        self.show_placement_preview
    }

    pub(crate) fn show_flash_on_selecting(&self) -> bool {
        #[cfg(feature = "phobos")]
        {
            self.show_flash_on_selecting
        }
        #[cfg(not(feature = "phobos"))]
        {
            false
        }
    }

    pub(crate) fn show_power_plant_enhancer_range(&self) -> bool {
        self.show_power_plant_enhancer_range
    }

    pub(crate) fn in_game_options(&self) -> &InGameOptionsState {
        &self.in_game_options
    }

    pub(crate) fn in_game_options_mut(&mut self) -> &mut InGameOptionsState {
        &mut self.in_game_options
    }
}

/// Closed owner for retained HUD drawing trees and per-frame reusable scratch
/// instance buffers.
pub struct MatchHudTrees {
    outcome_banner_huds: BannerHuds,
    layout_edit_hud: TextHud,
    tooltip_hud: TextHud,
    message_hud: TextHud,
    super_timer_hud: TextHud,
    added_part_huds: PartsHuds,
    minimap_hud: crate::app::presentation::picture_hud::AreaHud,
    chrome_paint: ChromePaint,
    sidebar_huds: SidebarHuds,
    object_scratch: PlannedObjects,
    cached_cell_body_instances: Vec<SpriteInstance>,
    cached_terrain_instances: TerrainInstances,
}

impl MatchHudTrees {
    pub(crate) fn new() -> Self {
        Self {
            outcome_banner_huds: Default::default(),
            layout_edit_hud: Default::default(),
            tooltip_hud: Default::default(),
            message_hud: TextHud::named("Messages"),
            super_timer_hud: TextHud::named("Timers"),
            added_part_huds: Default::default(),
            minimap_hud: Default::default(),
            chrome_paint: Default::default(),
            sidebar_huds: Default::default(),
            object_scratch: PlannedObjects::default(),
            cached_cell_body_instances: Vec::new(),
            cached_terrain_instances: TerrainInstances::default(),
        }
    }

    pub(crate) fn take_outcome_banner_huds(&mut self) -> BannerHuds {
        std::mem::take(&mut self.outcome_banner_huds)
    }

    pub(crate) fn return_outcome_banner_huds(&mut self, huds: BannerHuds) {
        self.outcome_banner_huds = huds;
    }

    pub(crate) fn take_layout_edit_hud(&mut self) -> TextHud {
        std::mem::take(&mut self.layout_edit_hud)
    }

    pub(crate) fn return_layout_edit_hud(&mut self, hud: TextHud) {
        self.layout_edit_hud = hud;
    }

    pub(crate) fn take_tooltip_hud(&mut self) -> TextHud {
        std::mem::take(&mut self.tooltip_hud)
    }

    pub(crate) fn return_tooltip_hud(&mut self, hud: TextHud) {
        self.tooltip_hud = hud;
    }

    pub(crate) fn take_message_hud(&mut self) -> TextHud {
        std::mem::take(&mut self.message_hud)
    }

    pub(crate) fn return_message_hud(&mut self, hud: TextHud) {
        self.message_hud = hud;
    }

    pub(crate) fn take_super_timer_hud(&mut self) -> TextHud {
        std::mem::take(&mut self.super_timer_hud)
    }

    pub(crate) fn return_super_timer_hud(&mut self, hud: TextHud) {
        self.super_timer_hud = hud;
    }

    pub(crate) fn added_part_huds(&self) -> &PartsHuds {
        &self.added_part_huds
    }

    pub(crate) fn added_part_huds_mut(&mut self) -> &mut PartsHuds {
        &mut self.added_part_huds
    }

    pub(crate) fn minimap_hud_mut(
        &mut self,
    ) -> &mut crate::app::presentation::picture_hud::AreaHud {
        &mut self.minimap_hud
    }

    pub(crate) fn chrome_paint_mut(&mut self) -> &mut ChromePaint {
        &mut self.chrome_paint
    }

    pub(crate) fn take_sidebar_huds(&mut self) -> SidebarHuds {
        std::mem::take(&mut self.sidebar_huds)
    }

    pub(crate) fn return_sidebar_huds(&mut self, huds: SidebarHuds) {
        self.sidebar_huds = huds;
    }

    pub(crate) fn take_object_scratch(&mut self) -> PlannedObjects {
        std::mem::take(&mut self.object_scratch)
    }

    pub(crate) fn return_object_scratch(&mut self, plan: PlannedObjects) {
        debug_assert!(plan.is_empty());
        self.object_scratch = plan;
    }

    pub(crate) fn take_cell_body_scratch(&mut self) -> Vec<SpriteInstance> {
        std::mem::take(&mut self.cached_cell_body_instances)
    }

    pub(crate) fn return_cell_body_scratch(&mut self, instances: Vec<SpriteInstance>) {
        self.cached_cell_body_instances = instances;
    }

    pub(crate) fn take_terrain_scratch(&mut self) -> TerrainInstances {
        std::mem::take(&mut self.cached_terrain_instances)
    }

    pub(crate) fn return_terrain_scratch(&mut self, instances: TerrainInstances) {
        self.cached_terrain_instances = instances;
    }
}
