//! App state transitions: map loading into InGame, screen clearing.
//!
//! Extracted from app.rs for file-size limits.

use crate::app::frontend::shell_art::ShellArt;
use crate::app::match_runtime::sim_host::SimWrite;
use std::collections::{BTreeMap, HashMap};

use crate::app::loading::init;
use crate::app::presentation::render;
use crate::map::basic::BasicSection;
use crate::map::houses::HouseRoster;
use crate::render::radar::minimap::MinimapRenderer;
use crate::render::selection_overlay::SelectionOverlay;
use crate::ui::game_screen::GameScreen;

use crate::app::AppState;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};

/// Background clear color for menu screens (dark blue).
const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.02,
    g: 0.04,
    b: 0.12,
    a: 1.0,
};

/// Mirror the authoritative speed into BBB's copy: when a complete Simulation
/// replaces the app's live match (fresh-map handoff and in-scenario load),
/// after a local change, and before BBB's init or the LAN host's options read
/// it, since another player's speed event changes only the world.
pub(crate) fn sync_in_game_options_speed_from_sim(
    match_state: &mut crate::app::match_runtime::state::MatchState,
) {
    let world = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
    mirror_world_speed(match_state.match_presentation.in_game_options_mut(), world);
}

/// [`sync_in_game_options_speed_from_sim`] on `options`: `world`'s speed after
/// its next frame's speed events, when it has a selectable one.
pub(crate) use crate::app::input::in_game_options::mirror_world_speed;

pub(crate) fn fallback_map_load_result() -> init::MapLoadResult {
    init::MapLoadResult {
        pending_atlases: None,
        scenario: init::ScenarioLoadInputs {
            campaign_names: None,
            startup: crate::app::match_bootstrap::LoadingStartup::Generic {
                selected_map_file: "fallback".to_string(),
            },
            map_source: crate::map::source::LoadedMapSource::LegacyFallback {
                label: "fallback".to_string(),
            },
            map_hash: None,
            basic: BasicSection::default(),
            ranking: crate::map::ranking::RankingSection::default(),
            terrain_grid: None,
            resolved_terrain: None,
            simulation: None,
            overlays: Vec::new(),
            terrain_objects: Vec::new(),
            house_roster: HouseRoster::default(),
            rules: None,
            map_lighting_config: crate::map::lighting::LightingConfig::default(),
            theater_name: "TEMPERATE".to_string(),
            theater_ext: "tem".to_string(),
            sandbox_full_visibility: false,
            opening_view_cell: None,
            camera_anchor_x: 0.0,
            camera_anchor_y: 0.0,
            ui_modules: Default::default(),
        },
        presentation: init::PresentationLoadAssets {
            tile_atlas: None,
            building_zshape: None,
            unit_atlas: None,
            palette_set: None,
            sprite_atlas: None,
            overlay_atlas: None,
            bridge_atlas: None,
            sidebar_cameo_atlas: None,
            sidebar_chrome: None,
            match_layout_ini: None,
            sw_sidebar_ui: crate::rules::phobos_sw_sidebar::SuperWeaponSidebarUi::default(),
            weeds_counter_ui: Default::default(),
            center_pause_menu_background: false,
            sw_sidebar_art: None,
            outcome_banner_side_art: None,
            end_game_banner: None,
            software_cursor: None,
            overlay_names: BTreeMap::new(),
            overlay_radar_colors: Default::default(),
            house_color_map: HashMap::new(),
            lighting_grid: crate::map::lighting::CellLightGrid::new(),
            csf: None,
            fnt_file: None,
        },
        asset_manager: None,
    }
}

/// App-only projections transferred with a new runtime. This bundle has no
/// gameplay authority: its source values belong to the loaded map/resources.
pub(crate) struct MapPresentationInputs {
    pub(crate) campaign_names: Option<crate::rules::campaign_loading::CampaignScenarioNames>,
    pub(crate) basic: BasicSection,
    pub(crate) ranking: crate::map::ranking::RankingSection,
    pub(crate) source: crate::map::source::LoadedMapSource,
    pub(crate) map_hash: Option<u64>,
    pub(crate) terrain_grid: Option<crate::map::terrain::TerrainGrid>,
    pub(crate) overlays: Vec<crate::map::overlay::OverlayEntry>,
    pub(crate) terrain_objects: Vec<crate::map::overlay::TerrainObject>,
    pub(crate) house_roster: HouseRoster,
    pub(crate) lighting_config: crate::map::lighting::LightingConfig,
    /// Present only for a fresh map, from before authored Overlay admission.
    pub(crate) lighting_events: Option<Vec<crate::sim::light_sources::LightingEvent>>,
    pub(crate) theater_name: String,
    pub(crate) theater_ext: String,
}

/// Install the complete map presentation after its runtime and process assets
/// are available. Fresh startup and saved restoration share this replacement;
/// route-specific input, sidebar order, waterlines and timers stay outside it.
/// Missing map-owned surfaces replace the old ones with absence, so a different
/// map can never inherit the outgoing geometry or shroud dimensions.
/// The cameo status strip's labels and Ares hook 6CC2B0's, only when Ares
/// plays in the game (`RuleSet::ares`): resolved with the incoming world and
/// after the string table's labels change, instead of with every sidebar draw.
pub(crate) fn resolve_status_texts(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &crate::app::strings::Strings,
) {
    let ares_status_texts =
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules())
            .filter(|rules| rules.ares())
            .map(|rules| {
                crate::app::presentation::sidebar_build::ares_status_texts(rules, |label| {
                    strings.text(label)
                })
            });
    let status_texts = crate::app::presentation::state::StatusTexts::resolve(strings);
    match_state
        .match_presentation
        .sidebar_mut()
        .set_status_texts(status_texts, ares_status_texts);
}

pub(crate) fn install_world_presentation(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &mut crate::app::strings::Strings,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    map: MapPresentationInputs,
    assets: init::PresentationLoadAssets,
) {
    if let Some(names) = map.campaign_names {
        match_state.campaign_names = names;
    }
    match_state
        .map_meta
        .install(map.basic, map.ranking, Some(map.source), map.map_hash);
    match_state.match_presentation.map_view_mut().install_map(
        map.terrain_grid,
        map.overlays,
        map.terrain_objects,
        assets.overlay_names,
        assets.overlay_radar_colors,
        map.theater_name,
        map.theater_ext,
    );
    shell_rules.retain_preview_overlays(
        match_state
            .sim_runtime
            .runtime()
            .map(|runtime| runtime.resources.rules.retain_overlay_registry()),
    );

    let detail_rules = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| runtime.resources.rules.general.detail.clone());
    match_state
        .match_presentation
        .reset_for_world_load(detail_rules.as_ref());
    renderer.performance_overlay.clear_simulation_rate();
    sync_in_game_options_speed_from_sim(match_state);

    match_state.match_presentation.install_world_atlases(
        crate::app::presentation::state_owners::WorldAtlasInstall {
            tile_atlas: assets.tile_atlas,
            building_zshape: assets.building_zshape,
            unit_atlas: assets.unit_atlas,
            palette_set: assets.palette_set,
            sprite_atlas: assets.sprite_atlas,
            overlay_atlas: assets.overlay_atlas,
            bridge_atlas: assets.bridge_atlas,
            sidebar_cameo_atlas: assets.sidebar_cameo_atlas,
            sidebar_chrome: assets.sidebar_chrome,
            outcome_banner_side_art: assets.outcome_banner_side_art,
            end_game_banner: assets.end_game_banner,
            sw_sidebar_art: assets.sw_sidebar_art,
            software_cursor: assets.software_cursor,
        },
    );
    renderer.unit_frame.reset_world_art();
    // Android's Touch Controls box as the battle begins: the touch overlay,
    // or the original sidebar and command bar, for the whole battle, so the
    // layout never changes under the player. The overlay's battlefield fills
    // the window; the original keeps the Options page's shape.
    #[cfg(target_os = "android")]
    {
        crate::touch_hud::set_enabled(settings.touch_controls());
        crate::app::App::sync_zoom_pass(platform, renderer, settings);
    }
    // The side's layout, the mod's with the player's own over it, sizes the
    // sidebar, and with it the battlefield, from the world's first frame.
    crate::app::presentation::player_layout::install(
        platform,
        config,
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        settings,
        assets.match_layout_ini,
    );
    match_state.menus.set_center_pause_menu_background(assets.center_pause_menu_background);
    match_state
        .match_presentation
        .set_weeds_counter_ui(assets.weeds_counter_ui);
    match_state
        .match_presentation
        .sidebar_mut()
        .configure_sw_sidebar_for_load(assets.sw_sidebar_ui);
    resolve_status_texts(match_state, rules_source, shell_rules, strings);
    // `Game_LoadUI_LoadSideData` resolves the dialog background pair once per
    // game load. The shell chrome atlas carries the three side slots, so a
    // changed pair drops it and the next paint rebuilds with the side's art;
    // the process-lifetime slot 0 (`PUDLGBGN`) is not part of the hook, which
    // runs only when Ares plays in the game (`RuleSet::ares`).
    if crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules())
        .is_some_and(|rules| rules.ares())
    {
        let side = match_state
            .sim_runtime
            .runtime()
            .map_or(-1, |runtime| runtime.simulation.session().scenario_side());
        shell_art.use_dialog_background(process_assets.side_dialog_background(side));
    }
    // GAME.FNT is process artwork, so retain the established process fallback
    // when optional font preparation did not produce a replacement, and keep
    // the font itself, with the text it has laid out and drawn, when the
    // scenario read the same bytes: a new font would build GAME.FNT's
    // outline faces again (`FntFont::build`) and draw every glyph into an
    // empty atlas.
    if let Some(ref fnt) = assets.fnt_file {
        renderer.use_game_font(fnt);
    }

    // The final sidebar projection resolves incoming side/radar authority.
    // `RadarClass::Init_Clear @ 0x00652DE0` starts each scenario offline at
    // frame 0, outside any movie mode, with TacticalMapAvailable clear.
    match_state.match_presentation.radar_mut().reset_for_load();
    // VERA relation and team colours start each scenario off, in the player
    // colours; the launch team cache belongs to the match that just ended.
    match_state
        .match_presentation
        .colors_mut()
        .install_world(assets.house_color_map, map.house_roster);
    // VERA's Super Weapon Building Timers and Convenience Help start each
    // scenario from their saved switches; hotkeys flip them from there.
    match_state.match_presentation.apply_scenario_start_toggles(
        &match_state.sim_runtime,
        settings.superweapon_building_timers(),
        settings.convenience_help(),
    );
    strings.install_world(assets.csf, match_state.map_meta.source());

    let live = match_state.sim_runtime.runtime().and_then(|runtime| {
        runtime
            .view()
            .resolved_terrain()
            .map(|terrain| (terrain, &runtime.simulation))
    });
    let detail_level = match_state.match_presentation.in_game_options().detail_level;
    match_state
        .match_presentation
        .effects_mut()
        .lighting_mut()
        .install(
            assets.lighting_grid,
            map.lighting_config,
            detail_level,
            live,
            map.lighting_events.as_deref(),
        );
    let world_only = platform.capture.world_only_preview();
    if !world_only {
        let minimap = build_minimap(renderer, match_state);
        match_state.match_presentation.radar_mut().set_minimap(minimap);
    }
    // This atlas also supplies unit rank marks and water and ore sparkles,
    // which can appear in a picture with nothing selected.
    let selection_overlay = Some(build_selection_overlay(
        renderer,
        match_state,
        process_assets,
    ));
    let beacon_art = if world_only {
        None
    } else {
        build_beacon_art(
            renderer,
            match_state,
            crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
            process_assets,
        )
    };
    let shroud_buffer =
        build_shroud_buffer(config, renderer, frontend, match_state, process_assets);
    match_state
        .match_presentation
        .atlases_mut()
        .install_post_map_gpu(selection_overlay, beacon_art, shroud_buffer);
    match_state
        .match_presentation
        .ensure_surface_palette(process_assets.manager());
}

/// The radar's minimap of the match's terrain, at the playfield the map
/// holds now. Built when the world is installed and, in the browser, again on
/// the device that replaces a lost WebGL context (`App::recover_graphics`).
pub(crate) fn build_minimap(
    renderer: &crate::app::renderer_state::RendererState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<MinimapRenderer> {
    // Current MapClass authority, including restored/triggered LocalSize,
    // reaches camera and minimap before either route positions its view.
    let (playfield_bounds, playfield_revision) =
        crate::app::input::camera::playfield_presentation_authority(&match_state.sim_runtime);
    match_state
        .match_presentation
        .map_view()
        .terrain_grid()
        .map(|grid| {
            let runtime = match_state.sim_runtime.runtime();
            let overlay_registry =
                runtime.map(|runtime| runtime.resources.rules.overlay_registry());
            let rules = runtime.map(|runtime| &runtime.resources.rules);
            let map_view = match_state.match_presentation.map_view();
            let overlay_data = build_minimap_overlay_data(
                map_view.overlays().as_slice(),
                map_view.terrain_objects(),
                overlay_registry,
                rules,
            );
            MinimapRenderer::new(
                renderer.gpu.device(),
                renderer.gpu.queue(),
                &renderer.batch_renderer,
                grid,
                runtime.map(|runtime| {
                    crate::render::radar::current_cell::CurrentRadarCellAuthority::new(
                        runtime.simulation.resolved_terrain(),
                        runtime.simulation.overlay_grid(),
                        Some(&runtime.resources.rules),
                    )
                }),
                &overlay_data,
                map_view.overlay_radar_colors(),
                map_view.theater_name(),
                playfield_bounds,
                playfield_revision,
            )
        })
}

/// Read the pointers, and in a match its pips and markers, again: VERA's HD art
/// went on or off, and with it their pictures (`render::interface_picture`).
pub(crate) fn reload_interface_pictures(
    renderer: &crate::app::renderer_state::RendererState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    match_state: &mut crate::app::match_runtime::state::MatchState,
) {
    use crate::render::cursor_atlas as cursors;
    use crate::render::interface_picture::PictureSizes;
    let Some(assets) = process_assets.manager() else {
        return;
    };
    let (gpu, batch) = (&renderer.gpu, &renderer.batch_renderer);
    let rules = match_state.sim_runtime.rules();
    let sizes = rules.map_or_else(
        || process_assets.shell_cursor_picture_sizes(),
        |rules| PictureSizes::Art(rules.art()),
    );
    let atlases = match_state.match_presentation.atlases();
    let match_cursor = atlases.software_cursor().is_some().then(|| {
        let ares = rules.filter(|rules| crate::app::input::ares_cursor::draws_through_list(rules));
        match ares {
            Some(rules) => cursors::build_ares_software_cursor(
                gpu,
                batch,
                assets,
                rules.ares_mouse_cursors(),
                sizes,
            ),
            None => cursors::build_software_cursor(gpu, batch, assets, sizes),
        }
    });
    let menu_cursor = atlases
        .has_ra2_shell_cursor()
        .then(|| cursors::build_ra2_shell_cursor(gpu, batch, assets, sizes));
    let markers = atlases
        .selection_overlay()
        .is_some()
        .then(|| build_selection_overlay(renderer, match_state, process_assets));
    let presentation = &mut match_state.match_presentation;
    presentation.install_shell_cursors(match_cursor.flatten(), menu_cursor.flatten());
    if let Some(markers) = markers {
        presentation
            .atlases_mut()
            .replace_selection_overlay(markers);
    }
}

/// The selection overlay with the match's interface pictures; see [`build_minimap`].
pub(crate) fn build_selection_overlay(
    renderer: &crate::app::renderer_state::RendererState,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
) -> SelectionOverlay {
    // The interface pictures take `PictureSize=` from the match's art.
    let picture_sizes = match_state.sim_runtime.runtime().map_or(
        crate::render::interface_picture::PictureSizes::None,
        |runtime| {
            crate::render::interface_picture::PictureSizes::Art(runtime.resources.rules.art())
        },
    );
    let mut selection_overlay = SelectionOverlay::new(
        &renderer.gpu,
        &renderer.batch_renderer,
        process_assets.manager(),
        picture_sizes,
    );
    // Phobos DigitalDisplay `Shape=`/`Palette=` assets, retained once per match
    // like `DigitalDisplayTypeClass`'s SHP pointers.
    if let Some(assets) = process_assets.manager()
        && let Some(rules) = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.resources.rules)
        && rules.phobos()
    {
        selection_overlay.load_digital_display_shapes(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            assets,
            rules.digital_display_types().types(),
            crate::render::interface_picture::PictureSizes::Art(rules.art()),
        );
    }
    // Ares/Phobos `Insignia` SHPs, retained once per match like the
    // TechnoTypeExt's SHPStruct pointers.
    if let Some(assets) = process_assets.manager()
        && let Some(rules) = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.resources.rules)
    {
        selection_overlay.load_insignia_shapes(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            assets,
            rules,
        );
    }
    // Phobos shield-board SHPs named by the type or global `Pips.Background`,
    // retained once per match like the ShieldTypeClass's SHP pointers.
    if let Some(assets) = process_assets.manager()
        && let Some(rules) = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.resources.rules)
        && rules.phobos()
    {
        selection_overlay.load_shield_backgrounds(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            assets,
            rules,
        );
    }
    // Kratos `HealthText` custom digit SHPs (`UseSHP=yes`), retained once per
    // match like Kratos's cached SHPStruct pointers.
    if let Some(assets) = process_assets.manager()
        && let Some(rules) = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.resources.rules)
        && rules.kratos()
    {
        selection_overlay.load_health_text_shapes(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            assets,
            rules,
        );
        selection_overlay.load_building_range_shapes(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            assets,
            rules,
        );
    }
    // Ares `IvanBomb.Image` SHPs, retained once per match like the
    // WeaponTypeExt's SHPStruct pointers, when the Rules were read the Ares
    // way: the bomb clock draws them then (`techno_extras_for_parent`).
    if let Some(assets) = process_assets.manager()
        && let Some(rules) = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.resources.rules)
        && rules.ares_form()
    {
        selection_overlay.load_ares_bomb_images(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            assets,
            rules,
        );
    }
    selection_overlay
}

/// The beacons' art in each House's colours; see [`build_minimap`].
pub(crate) fn build_beacon_art(
    renderer: &crate::app::renderer_state::RendererState,
    match_state: &crate::app::match_runtime::state::MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &crate::app::process_assets::ProcessAssets,
) -> Option<crate::render::beacon_art::BeaconArt> {
    // Full_Init 687BB2 -> Init_BeaconArt 4309D0, after 68781F mounted the
    // side's MIX group; each row's ColorScheme is its House's (+0x16054),
    // whose Convert Init_Theater rebuilt from UNIT%s.PAL (534D77).
    let beacon_side = crate::app::presentation::sidebar_render::current_sidebar_side(
        &match_state.sim_runtime,
        rules,
    );
    let sidebar = match_state.match_presentation.atlases().sidebar_chrome();
    process_assets.manager().and_then(|assets| {
        let runtime = match_state.sim_runtime.runtime()?;
        let sim = &runtime.simulation;
        let colors = match_state.match_presentation.house_color_map();
        let ramps: Vec<_> = sim
            .houses()
            .order()
            .iter()
            .map(|house| {
                let index = colors
                    .get(sim.interner().resolve(*house))
                    .copied()
                    .unwrap_or(crate::rules::house_colors::NO_REMAP);
                *runtime.resources.rules.house_color_ramps.ramp(index)
            })
            .collect();
        let unit_palette = crate::map::theater::load_theater_unit_and_iso_palettes(
            assets,
            match_state.match_presentation.map_view().theater_name(),
        )
        .map(|(unit, _)| unit);
        Some(crate::render::beacon_art::BeaconArt::new(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            assets,
            beacon_side,
            sidebar,
            unit_palette.as_ref(),
            &ramps,
            crate::render::interface_picture::PictureSizes::Art(runtime.resources.rules.art()),
        ))
    })
}

/// The shroud and fog buffer over the map's cells; see [`build_minimap`].
pub(crate) fn build_shroud_buffer(
    config: &crate::app::config::Config,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
) -> Option<crate::render::shroud_buffer::ShroudBuffer> {
    process_assets.manager().and_then(|assets| {
        // The shroud also shades the outer edge of a fully revealed map.
        // Read its actual cell dimensions even when no path grid exists.
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        let grid = sim.resolved_terrain()?;
        let shp =
            crate::assets::shp_file::ShpFile::from_bytes(assets.get_ref("shroud.shp")?).ok()?;
        let (frame_pixels, cw, ch) = crate::render::shroud_buffer::extract_shp_brightness(&shp);
        let mut buffer = crate::render::shroud_buffer::ShroudBuffer::new(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            [
                renderer.render_width(frontend.chrome.screen()),
                renderer.render_height(frontend.chrome.screen()),
            ],
            [grid.width(), grid.height()],
            frame_pixels,
            [cw, ch],
            crate::render::shroud_buffer::SHROUD_EDGE_LUT,
        );
        buffer.set_translucent_fog(
            renderer.gpu.queue(),
            config.translucent_fog_enabled(sim.session()),
        );
        // Cell47EFE0/47F250 use FOG.SHP's raw A bytes when Scenario0x1000
        // is set. It belongs to this same tactical source, not a sprite atlas.
        let fog = crate::assets::shp_file::ShpFile::from_bytes(assets.get_ref("fog.shp")?).ok()?;
        let (frames, width, height) = crate::render::shroud_buffer::extract_shp_brightness(&fog);
        buffer.install_fog_frames(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            frames,
            [width, height],
        );
        Some(buffer)
    })
}

/// Complete StartScenario's successful ReadScenario boundary. Basic.Action
/// executes before the tactical video-mode/timing handoff. Its existing movie
/// owner suspends/resumes audio; the later Theme queue/Stop(true) belongs to
/// apply_map_load_result (683E4D..683E66), after this movie returns.
pub(crate) fn finish_fresh_scenario_read(state: &mut AppState, mut result: init::MapLoadResult) {
    assert!(
        result.pending_atlases.is_none(),
        "install requires completed presentation"
    );
    // Read_INI_Basic689FD6/689FF4 retains these two buffers across fresh
    // ClearScene reads. Saved restoration instead installs the saved values
    // directly through install_world_presentation; it must not inherit here.
    result
        .scenario
        .basic
        .resolve_retained_destinations(state.match_state.map_meta.basic());
    let action_movie = result.scenario.startup.campaign().and_then(|startup| {
        // Start_Scenario683D9C tests its DL argument before the movie.
        if !startup.plays_action_movie() {
            return None;
        }
        let name = result.scenario.basic.action.as_deref()?;
        let movies = state.process_assets.native_rules()?.movies();
        movies.name(movies.find_index(name)).map(str::to_owned)
    });
    if let Some(movie) = action_movie {
        if let Some(manager) = result.asset_manager.take() {
            state.process_assets.return_from_loading(manager);
        }
        crate::app::loading::pump::clear_loading_state(
            &mut state.renderer,
            &mut state.loading,
            &mut state.process_assets,
        );
        crate::app::App::fullscreen_movie(
            state,
            crate::app::shell_driver::MovieStep::Start(
                &movie,
                crate::app::shell_driver::MovieReturn::CampaignLoaded(Box::new(result)),
            ),
        );
    } else {
        apply_map_load_result(state, result);
    }
}

/// The local House whose dropship loadout screen opens before the first frame,
/// if any. Live watchers and observer (spectator) Houses never choose a loadout.
/// A saved game made while choosing opens it again, locked when the House has
/// already accepted.
fn dropship_opening_house(
    sim: &crate::sim::world::Simulation,
    restored: bool,
) -> Option<crate::sim::intern::InternedId> {
    if restored && !sim.dropship_phase_pending_or_active() {
        return None;
    }
    let session = sim.session();
    if session.is_watching() || session.replay_observer() {
        return None;
    }
    let house = if session.execution_topology().is_lockstep() {
        sim.control_projection().local_command_house()?
    } else {
        session.current_house()?
    };
    let loadouts = session.dropship_loadouts();
    (loadouts.opens_at_start(house)
        && !session.is_observer_house(house)
        && (restored || !loadouts.has_committed(house)))
    .then_some(house)
}

/// Opens the local player's loadout screen when the match asks for one, with
/// its music and, in a new match, `DropshipStartEVA`. [`dropship_screen_page`]
/// puts it in front.
pub(crate) fn open_dropship_screen(
    platform: &crate::app::PlatformState,
    replays: &crate::app::recent_replays::ReplayPage,
    renderer: &crate::app::renderer_state::RendererState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    restored: bool,
) {
    // A map picture (`app::map_picture`) draws the battlefield alone, and nobody
    // is there to choose.
    if platform.capture.map_picture() {
        return;
    }
    // Also a replay opened with `--replay` or rendered to video, which the
    // Replays page did not start.
    let replaying = match_state.match_diagnostics.is_replay_playback() || replays.playing();
    // Observers, watchers and replays see every player's picks over the match
    // (`app::dropship_overlay`).
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return;
    };
    let opening = (!replaying)
        .then(|| dropship_opening_house(&runtime.simulation, restored))
        .flatten();
    let Some(house) = opening else { return };
    // `DropshipType=Sidebar` draws the side's sidebar art.
    let sidebar = crate::app::presentation::sidebar_render::current_sidebar_chrome(
        match_state.presentation_view(),
        Some(&runtime.resources.rules),
    )
    .map(|atlas| (atlas, match_state.match_presentation.sidebar_layout_spec()));
    let screen = crate::app::dropship_screen::DropshipScreen::new(
        runtime,
        house,
        renderer,
        process_assets.manager(),
        sidebar,
    );
    // `DropshipTheme` music when set, else the edition's `LOADING` track; the
    // look is `DropshipStyle`.
    let theme = screen.opening_music_theme().to_owned();
    let eva = screen
        .opening_eva()
        .filter(|_| !restored)
        .map(str::to_owned);
    match_state.dropship_screen = Some(screen);
    let Some(assets) = process_assets.manager() else {
        return;
    };
    let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    audio.play_theme(&theme, assets, wall_ms);
    if let (Some(eva), Some(sfx), Some(catalog)) = (
        eva,
        audio.sfx_player.as_mut(),
        process_assets.audio_catalog(),
    ) {
        let _ = sfx.play_eva(&eva, None, catalog.eva(), assets, catalog.index());
    }
}

/// The menu state that follows the loadout screen after a match starts or a
/// saved game loads: the screen in front while there is one, and not left in
/// front without one. `None` when the menus stand as they should.
pub(crate) fn dropship_screen_page(
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<crate::ui::pause_menu::InGameMenuState> {
    use crate::ui::pause_menu::InGameMenuState;
    let shown = match_state.menus.in_game_menu() == InGameMenuState::DropshipLoadout;
    if match_state.dropship_screen.is_some() {
        Some(InGameMenuState::DropshipLoadout)
    } else {
        shown.then_some(InGameMenuState::Closed)
    }
}

pub(crate) fn apply_map_load_result(state: &mut AppState, result: init::MapLoadResult) {
    // Retiring Radar may record a service input after the outgoing frame.
    // Publish that frame before the retire/reset sequence.
    crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
    retire_outgoing_presentation(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
    );
    // Only fresh startup cancels its outgoing scenario-owned request. Saved
    // loading preserves the process Theme state until ThemeLoad721040.
    state.audio.cancel_scenario_theme_request();
    let startup = result.scenario.startup;
    let returns_scenario_rng_to_multiplayer_shell =
        !state.frontend.replays.playing() && startup.launch_session().is_some();
    reset_loaded_scenario_timeline(
        &mut state.diag,
        &mut state.renderer,
        &mut state.match_state,
        &mut state.loading,
        &mut state.process_assets,
    );

    // Close the outgoing diagnostic timeline before replacing its runtime.
    crate::app::match_runtime::sim_tick_driver::close_replay_segment_for_new_timeline(state);
    reset_match_for_incoming_scenario(
        &mut state.frontend,
        &mut state.match_state,
        &state.shell_rules,
        &mut state.audio,
    );
    install_loaded_simulation(
        &state.platform,
        &mut state.frontend,
        &mut state.match_state,
        &mut state.process_assets,
        &mut state.audio,
        &mut state.random,
        result.scenario.simulation,
        result.scenario.rules,
        result.scenario.resolved_terrain,
        result.asset_manager,
    );
    install_loaded_world_presentation(
        &state.platform,
        &state.config,
        &mut state.renderer,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.match_state,
        &mut state.shell_rules,
        &state.process_assets,
        &mut state.strings,
        &state.settings,
        MapPresentationInputs {
            campaign_names: result.scenario.campaign_names,
            basic: result.scenario.basic,
            ranking: result.scenario.ranking,
            source: result.scenario.map_source,
            map_hash: result.scenario.map_hash,
            terrain_grid: result.scenario.terrain_grid,
            overlays: result.scenario.overlays,
            terrain_objects: result.scenario.terrain_objects,
            house_roster: result.scenario.house_roster,
            lighting_config: result.scenario.map_lighting_config,
            lighting_events: None,
            theater_name: result.scenario.theater_name,
            theater_ext: result.scenario.theater_ext,
        },
        result.presentation,
    );
    configure_loaded_view_and_chrome(
        &mut state.platform,
        &mut state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.shell_rules,
        &state.process_assets,
        &mut state.audio,
        &state.settings,
        &state.external_launch,
        (
            result.scenario.camera_anchor_x,
            result.scenario.camera_anchor_y,
        ),
        result.scenario.opening_view_cell,
        result.scenario.sandbox_full_visibility,
    );
    install_ui_modules_and_scenario_theme(
        &state.platform,
        &state.config,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
        result.scenario.ui_modules,
        startup.allows_player_copilot(),
    );
    let is_replay_startup = matches!(
        startup,
        crate::app::match_bootstrap::LoadingStartup::Replay { .. }
    );
    let is_network_startup = matches!(
        startup,
        crate::app::match_bootstrap::LoadingStartup::Network(_)
    );
    let (installation, initial_replay_effects) = acknowledge_scenario_startup(
        &state.platform,
        &state.config,
        &state.frontend,
        &mut state.match_state,
        &state.shell_rules,
        &mut state.process_assets,
        &mut state.audio,
        &mut state.external_launch,
        startup,
    );
    match installation {
        Ok(()) => {
            enter_installed_scenario(
                &mut state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.match_state,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.persistence,
                &mut state.settings,
                is_replay_startup,
            );
            if !initial_replay_effects.is_empty() {
                crate::app::match_runtime::sim_tick_driver::apply_trigger_effects(
                    state,
                    &initial_replay_effects,
                    false,
                );
            }
            finish_installed_scenario_startup(
                &mut state.frontend,
                returns_scenario_rng_to_multiplayer_shell,
            );
            // A dashboard launch waits here, at the match's first frame, until
            // the dashboard asks it to start (`app::match_hold`).
            crate::app::match_hold::arm(state);
        }
        Err(err) => {
            if is_network_startup {
                super::pump::give_up_start(
                    state.renderer.gpu.device_lost().is_some(),
                    state.match_state.lan_service.as_mut(),
                    &state.match_state.session,
                    state.frontend.wol.as_mut(),
                    &err,
                );
            }
            let err = err.to_string();
            reject_scenario_startup(&mut state.frontend, &mut state.match_state, err);
        }
    }
    refresh_loaded_sidebar_projection(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
    );
}

/// Retires outgoing match presentation (pause/narrative, radar movie, chrono
/// screen, selection navigation) and presents the blank game-mode frame.
#[allow(clippy::too_many_arguments)]
fn retire_outgoing_presentation(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    match_state
        .match_presentation
        .effects_mut()
        .reset_pause_and_narrative();
    let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let rules_source =
        crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
    let frontend_view = frontend.presentation_view(match_state.session_mode());
    crate::app::radar_movie::retire(
        platform,
        renderer,
        diag,
        frontend_view,
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        settings,
        wall_ms,
    );
    crate::app::chrono_screen::retire(
        frontend.chrome.screen(),
        &mut match_state.presentation_mut(),
        audio,
        wall_ms,
    );
    crate::app::input::dispatch::selection_navigation::reset_for_world_replacement(
        &mut match_state.input,
    );
    // Start_Scenario 00683D21 completes Read_Scenario before switching video
    // mode at 00683DF3. VERA keeps the window the player gave it: the match
    // takes the zoom pass's source size, already current for this window.
    crate::app::loading::pump::present_game_mode_blank(platform, renderer, match_state);
}

/// Resets the incoming scenario's elapsed clock, telemetry and loading screen
/// state before the outgoing diagnostic replay timeline is closed.
fn reset_loaded_scenario_timeline(
    diag: &mut crate::app::diagnostics::state::DiagnosticsState,
    renderer: &mut crate::app::renderer_state::RendererState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    loading: &mut crate::app::loading::pump::LoadingScreen,
    process_assets: &mut crate::app::process_assets::ProcessAssets,
) {
    // A loaded world is not timed until the launch handoff reaches InGame.
    match_state.scenario_elapsed_clock.reset();
    #[cfg(feature = "telemetry-dashboard")]
    crate::app::telemetry_capture::reset_observation(diag, match_state);
    #[cfg(not(feature = "telemetry-dashboard"))]
    let _ = diag;
    crate::app::loading::pump::clear_loading_state(renderer, loading, process_assets);
}

/// Resets scenario-exit runtime state (including screen shake) and stops
/// outgoing SFX before replacing or dropping the simulation.
fn reset_match_for_incoming_scenario(
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
) {
    // VERA improvement (`[General] ResetScenarioScreenShake=`, default true)
    // and NPatch (#2931): clear residual screen shake on scenario transitions.
    let reset_screen_shake =
        crate::app::should_reset_scenario_screen_shake(crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                frontend.chrome.shell_route(),
                frontend.chrome.screen(),
            ),
            shell_rules,
            match_state.sim_runtime.rules(),
        ));
    crate::app::reset_scenario_exit_runtime(frontend, match_state, audio, reset_screen_shake);
    if let Some(sfx) = audio.sfx_player.as_mut() {
        // Every committed replacement retires outgoing sources, including a
        // generic fallback with no incoming world. Cancellation precedes both
        // dropping the world and installing a fresh Main continuation.
        sfx.stop_all();
    }
}

/// Installs the incoming simulation (or drops the outgoing one on fallback),
/// synchronizes process-global MapGen/GameMode handoffs, binds EVA context,
/// and returns any leased asset manager from the loading pipeline.
#[allow(clippy::too_many_arguments)]
fn install_loaded_simulation(
    platform: &crate::app::PlatformState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &mut crate::app::process_assets::ProcessAssets,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    random: &mut crate::app::process_random::ProcessRandom,
    simulation: Option<crate::sim::world::Simulation>,
    rules: Option<crate::rules::ruleset::RuleSet>,
    resolved_terrain: Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    asset_manager: Option<crate::assets::asset_manager::AssetManager>,
) {
    let incoming = simulation.zip(rules);
    if incoming.is_some() {
        // The inactive load has inherited this process cursor. Only a world
        // actually installed here retires cold MapGen transport; failed and
        // cancelled attempts retain it in RandomMapGenerationRetention.
        frontend
            .skirmish_aux
            .random_map_retention_mut()
            .discard_pending_mapgen_on_simulation_install();
    } else if let Some(outgoing) = match_state.sim_runtime.take_runtime() {
        match_state.match_presentation.retire_frame();
        // The generic fallback drops its resident Simulation. MapGen is
        // process-global in gamemd, so retain its cursor before that drop.
        let continuation = outgoing.simulation.mapgen_continuation_for_fresh_load();
        frontend
            .skirmish_aux
            .random_map_retention_mut()
            .publish_mapgen_continuation(None, continuation);
        // GameMode is process-global too; the shell takes it back.
        match_state
            .session
            .retake_mode_from_world(outgoing.simulation.session().game_mode());
    }
    let runtime = incoming.map(|(mut simulation, rules)| {
        simulation.install_fresh_process_main(random.main());
        simulation.publish_scenario_started();
        if platform.capture.scenario_purpose() == crate::sim::runtime::ScenarioPurpose::Play {
            simulation.batch_path_searches();
            simulation.batch_target_scans();
            simulation.sleep_idle_objects_in_match();
        }
        simulation.present_effect_anims();
        simulation.separate_turn_streams(true);
        crate::sim::runtime::SimRuntime {
            simulation,
            resources: crate::sim::runtime::SimResources {
                terrain_template: resolved_terrain,
                rules,
            }
            .into(),
        }
    });
    match_state
        .sim_runtime
        .install_for(runtime, platform.capture.scenario_purpose());
    if let Some(runtime) = match_state.sim_runtime.runtime() {
        match_state
            .session
            .hand_mode_to_world(runtime.simulation.session().game_mode());
    }
    crate::app::audio_runtime::bind_match_eva_context(match_state.sim_runtime.runtime(), audio);
    // Only an actually-carried lease returns. A fallback result must not wipe
    // the process-sticky manager already restored by its failure path.
    if let Some(manager) = asset_manager {
        process_assets.return_from_loading(manager);
    }
}

/// Installs the loaded world's map presentation after its runtime is installed;
/// the incoming world's pending lighting events are attached to `map` here.
#[allow(clippy::too_many_arguments)]
fn install_loaded_world_presentation(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &mut crate::app::strings::Strings,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    mut map: MapPresentationInputs,
    assets: init::PresentationLoadAssets,
) {
    map.lighting_events = match_state
        .sim_runtime
        .write_sim(SimWrite::Presentation)
        .map(|runtime| runtime.simulation.take_lighting_events());
    let rules_source = crate::app::shell_rules::RulesSource::of(
        frontend.chrome.shell_route(),
        frontend.chrome.screen(),
    );
    install_world_presentation(
        platform,
        config,
        renderer,
        shell_art,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        settings,
        map,
        assets,
    );
}

/// Initializes scenario unit-frame caches, sidebar/power/credits projection,
/// fog view, camera & view bookmarks, message list, and input/pacer state.
#[allow(clippy::too_many_arguments)]
fn configure_loaded_view_and_chrome(
    platform: &mut crate::app::PlatformState,
    renderer: &mut crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    external_launch: &crate::app::external_launch::ExternalLaunch,
    camera_anchor: (f32, f32),
    opening_view_cell: Option<(u16, u16)>,
    sandbox_full_visibility: bool,
) {
    if let Some(rules) = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            frontend.chrome.shell_route(),
            frontend.chrome.screen(),
        ),
        shell_rules,
        match_state.sim_runtime.rules(),
    ) {
        renderer.unit_frame.start_scenario(rules);
    }
    match_state.match_presentation.clear_waterlines();
    // Fresh SidebarClass admission silently seeds its first projection.
    // ClearScene685573 -> Mouse5BDF50 -> Sidebar6A5030 -> Power63F730:
    // fresh matches clear the retained Power fields. The saved-load route
    // shares install_world_presentation but has a distinct NoInit contract.
    let wall_ms = crate::app::diagnostics::state::radar_presentation_ms(
        diag,
        match_state.sim_runtime.committed_tick(),
    );
    match_state
        .match_presentation
        .sidebar_mut()
        .power_bar_anim_mut()
        .reset(wall_ms);
    match_state
        .match_presentation
        .sidebar_mut()
        .projection_mut()
        .model
        .reset_cameo_seed();
    let owner = match_state.local_player_owner().map(str::to_owned);
    match_state
        .match_presentation
        .sidebar_mut()
        .projection_mut()
        .model
        .start_scenario_credits_counter(owner.as_deref());
    if let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {
        runtime
            .simulation
            .set_input_delay_ticks(match_state.control.configured_input_delay_ticks());
        if let Some(owner) = owner.as_deref() {
            runtime
                .simulation
                .prepare_match_fog_view(owner, &runtime.resources.rules);
        }
    }

    // Map load hands over a world anchor point; the transition applies the
    // active tactical rectangle and live zoom.
    let (tactical_x, tactical_y, tactical_width, tactical_height) =
        crate::app::input::camera::tactical_viewport_px(
            platform,
            renderer,
            frontend.chrome.screen(),
            match_state.match_presentation.sidebar_layout_spec(),
            settings,
        );
    let (centring_width, centring_height) = crate::app::input::camera::tactical_centring_size(
        platform,
        renderer,
        frontend.chrome.screen(),
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let (camera_x, camera_y) = crate::app::input::camera::tactical_camera_top_left(
        camera_anchor,
        centring_width as f32,
        centring_height as f32,
        match_state.input.zoom_level(),
    );
    crate::app::input::camera::reset_camera_for_new_scenario(&mut match_state.input);
    match_state.input.cursor_visibility_mut().reset();
    crate::app::input::camera::set_camera_position(&mut match_state.input, (camera_x, camera_y));
    if external_launch.is_external()
        && let Some((rx, ry)) = crate::app::spawn_frame_cost::requested_view()
        && match_state
            .sim_runtime
            .runtime()
            .and_then(|rt| rt.simulation.resolved_terrain())
            .is_some_and(|terrain| terrain.cell(rx, ry).is_some())
    {
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::center_camera_on_cell(
            platform,
            renderer,
            frontend.chrome.screen(),
            input,
            world,
            settings,
            rx,
            ry,
        );
        log::info!("Measured battle camera at ({rx}, {ry})");
    }
    // gamemd's scenario reader fills all four camera bookmarks with the opening
    // view cell, so F1 before any Ctrl+F1 is a valid "go home".
    let (input, world) = match_state.camera_mut();
    crate::app::input::camera::seed_view_bookmarks_from_opening_view(
        platform,
        renderer,
        frontend.chrome.screen(),
        input,
        world,
        settings,
        opening_view_cell,
    );
    match_state.input.reset_targeting_for_new_world();
    match_state
        .match_presentation
        .sidebar_mut()
        .reset_tab_and_bars();
    // The match's chrome: the sidebar's and the command bar's nodes, which
    // take their clicks and draw them, until the match ends.
    crate::app::input::chrome_input::build_for_match(&mut match_state.match_presentation);
    // Read_Scenario's Init (`0x00684AC9`). Start_Scenario then changes video
    // mode when the game size differs from the shell's (`0x00683DB8..0x00683DF3`):
    // Change_Video_Mode's Set_View_Dimensions (`0x005610EC`) Inits the empty
    // list again and SetWidth leaves it 6 px wider. VERA's match takes the
    // window's size, so a match frame other than the 800x600 shell stands for
    // that switch.
    let mut message_list = crate::ui::messages::MessageList::scenario();
    let shell = crate::app::persistence::options_profile::RETAIL_SHELL_SIZE;
    if (
        renderer.render_width(frontend.chrome.screen()),
        renderer.render_height(frontend.chrome.screen()),
    ) != (shell.width, shell.height)
    {
        message_list.set_width(tactical_width as i32);
    }
    match_state.messages.replace_list(message_list);
    let mut sounds = UiSounds::default();
    let rules_source = crate::app::shell_rules::RulesSource::of(
        frontend.chrome.shell_route(),
        frontend.chrome.screen(),
    );
    {
        let mode = match_state.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            platform,
            renderer,
            diag,
            frontend.chrome.screen(),
            scroll_text,
            match_state.match_presentation.sidebar_layout_spec(),
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            match_state.match_presentation.house_color_map(),
            rules,
            &mut match_state.messages,
            settings,
        );
        crate::app::input::messages::post_layout_problem(
            &mut ctx,
            &mut sounds,
            match_state
                .match_presentation
                .sidebar()
                .match_layouts()
                .problems(),
        );
        crate::app::input::messages::post_art_problems(&mut ctx, &mut sounds);
    }
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                frontend.chrome.shell_route(),
                frontend.chrome.screen(),
            ),
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        process_assets.audio_catalog(),
        &mut audio.sfx_player,
        sounds,
    );
    match_state.messages.reset_chat();
    // Clear_Scene6851F0 -> 534450 resets BeaconManagerClass (53499B).
    // Display Init_Clear4A88C0 clears +11B0..+11B2, not beacon mode +11B4.
    match_state.match_presentation.reset_beacons();
    match_state.match_presentation.reset_teammate_cursors();
    match_state
        .match_presentation
        .sidebar_mut()
        .gadgets_mut()
        .clear_for_new_scenario();
    match_state.input.cancel_minimap_press();
    match_state
        .input
        .tactical_mouse_mut()
        .reset_for_new_view();
    match_state.input.clear_held_keys();
    match_state.input.set_cursor_position(
        tactical_x as f32 + tactical_width as f32 * 0.5,
        tactical_y as f32 + tactical_height as f32 * 0.5,
    );
    platform.frame_pacer.reset_for_new_world();
    match_state
        .network_quality
        .reset(platform.frame_pacer.total_render_deferrals());
    match_state
        .input
        .set_queued_order_mode(render::OrderMode::Move);
    match_state.match_audio.reset_for_new_match();
    match_state
        .control
        .set_sandbox_full_visibility(sandbox_full_visibility);
}

/// Installs match UI modules and binds/requests the scenario opening theme.
#[allow(clippy::too_many_arguments)]
fn install_ui_modules_and_scenario_theme(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ui_modules: crate::app::ui_modules::UiModuleSources,
    allows_player_copilot: bool,
) {
    // The match's client modules, now that the world, its rules modules and
    // its chrome exist: loaded and `client_init` run here, `client_on_start`
    // with the first frame the match draws (`ui_modules::render_frame`).
    let mod_key = frontend
        .mods
        .active()
        .map(|active| crate::app::mods::name_and_version(active.dir.path(), &active.folder).0)
        .unwrap_or_else(|| "RA2".to_owned());
    let frontend_view = frontend.presentation_view(match_state.session_mode());
    let mut ui_ctx = crate::app::ui_modules::UiModuleCtx {
        platform,
        config,
        renderer,
        diag,
        frontend: frontend_view,
        match_state: match_state.presentation_mut(),
        shell_rules,
        process_assets,
        strings,
        sfx_player: &mut audio.sfx_player,
        settings,
    };
    crate::app::ui_modules::install(&mut ui_ctx, &mod_key, ui_modules, allows_player_copilot);

    // `Start_Scenario @ 0x00683AB0` after `Read_Scenario`: `[Basic] Theme`
    // resolves through `From_Name` (`0x004758F0`); -1 -> `Stop(fade=1)` of the
    // LOADING stream, else `Queue_Song(index)`. `Main_Tick` then issues
    // `Queue_Song(-2)` and the audio pump's AI picks the first allowed track
    // once the fade lands. Theme AI borrows the installed process Main cursor;
    // `Is_Allowed`'s `Side=` gate compares the local player's side.
    let music_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    crate::app::audio_runtime::bind_match_theme_context(
        match_state.sim_runtime.runtime(),
        match_state.local_player_owner(),
        process_assets,
        audio,
    );
    if let Some(assets) = process_assets.manager() {
        audio.request_scenario_theme(
            match_state.map_meta.basic().theme.as_deref(),
            assets,
            music_now_ms,
        );
    }
}

/// Acknowledges the loading startup contract (campaign, skirmish, network,
/// replay, legacy, or generic), returning the installation result and any
/// initial replay trigger effects.
#[allow(clippy::too_many_arguments)]
fn acknowledge_scenario_startup(
    platform: &crate::app::PlatformState,
    config: &crate::app::config::Config,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut crate::app::process_assets::ProcessAssets,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    external_launch: &mut crate::app::external_launch::ExternalLaunch,
    startup: crate::app::match_bootstrap::LoadingStartup,
) -> (
    anyhow::Result<()>,
    Vec<crate::sim::trigger_runtime::TriggerEffect>,
) {
    let mut initial_replay_effects = Vec::new();
    let installation = match startup {
        crate::app::match_bootstrap::LoadingStartup::Campaign(prepared) => {
            let installed = match_state.startup.acknowledge_campaign(
                &prepared,
                match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
                matches!(frontend.chrome.screen(), GameScreen::Loading),
            );
            // GameExit::Victory (`0x00685D7A`), the restart (`0x00686506`)
            // and the defeat retry (`0x0068639A`) write the carry-over record
            // back after Start_Scenario through `0x004C6210`.
            if installed.is_ok()
                && let Some(record) = prepared.carry_over()
                && let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Lifecycle)
            {
                runtime
                    .simulation
                    .restore_campaign_carry_over(record, &runtime.resources.rules);
            }
            installed.map_err(anyhow::Error::msg)
        }
        crate::app::match_bootstrap::LoadingStartup::Accepted(prepared) => match_state
            .startup
            .acknowledge(
                prepared,
                match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
                matches!(frontend.chrome.screen(), GameScreen::Loading),
            )
            .map_err(anyhow::Error::msg),
        crate::app::match_bootstrap::LoadingStartup::Network(prepared) => {
            match_state.session.assert_network_start(&prepared);
            match_state.startup.clear();
            // A co-op continuation's GameExit tail (`0x00685D7A` victory,
            // `0x0068639A` defeat) restores the record after Start_Scenario.
            if let Some(record) = prepared.carry_over()
                && let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Lifecycle)
            {
                runtime
                    .simulation
                    .restore_campaign_carry_over(record, &runtime.resources.rules);
            }
            let connected =
                crate::app::lan_service::relay_holds_place(match_state.lan_service.as_ref());
            let installed = crate::app::lan_service::install_gameplay(
                platform.capture.running(),
                config.game_config(),
                &mut match_state.lan_service,
                &mut match_state.live_network,
                &match_state.session,
                &mut match_state.sim_runtime,
                &mut match_state.network_quality,
                process_assets,
            );
            if installed.is_ok() {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    frontend.chrome.shell_route(),
                    frontend.chrome.screen(),
                );
                install_watcher(
                    platform,
                    match_state,
                    rules_source,
                    shell_rules,
                    &mut audio.sfx_player,
                );
                // Only this seat's approved guest owns controller shortcuts.
                // The UI modules were initialized before the LAN session.
                if !match_state.is_watching()
                    && match_state.live_network.as_ref().is_some_and(|live| {
                        live.local_automation_guest().is_some()
                    })
                {
                    match_state.input.set_controller_keys(true);
                    crate::app::ui_modules::rebind_game_keys(
                        &mut match_state.ui_modules,
                        &match_state.input,
                    );
                }
            }
            // The connection was lost while the match loaded.
            installed.map_err(|error| {
                if connected {
                    error
                } else {
                    super::part::LoadPart::Network.failed(error)
                }
            })
        }
        crate::app::match_bootstrap::LoadingStartup::Replay { .. }
        | crate::app::match_bootstrap::LoadingStartup::AuthoredCampaignReplay { .. } => {
            match_state.startup.clear();
            let playback = match (
                match_state.sim_runtime.write_sim(SimWrite::Lifecycle),
                match_state.map_meta.source(),
                match_state.map_meta.hash(),
            ) {
                (Some(runtime), Some(source), Some(map_hash)) => match_state
                    .match_diagnostics
                    .install_playback(runtime, source, map_hash),
                _ => Err(anyhow::anyhow!(
                    "replay loader did not install an authored world"
                )),
            };
            match playback {
                Ok(effects) => initial_replay_effects = effects,
                Err(error) => {
                    log::error!("Replay startup failed: {error:#}");
                    if !frontend.replays.playing() {
                        let message = if matches!(
                            startup,
                            crate::app::match_bootstrap::LoadingStartup::AuthoredCampaignReplay { .. }
                        ) {
                            crate::i18n::tr("VERA:CampaignReplayUnavailable")
                        } else {
                            format!("Replay startup failed: {error:#}")
                        };
                        external_launch.replace_failure(message);
                    }
                }
            }
            // A rejected replay is a frozen inspection view, never a fresh
            // playable match. Its diagnostics owner blocks every tick/input.
            Ok(())
        }
        crate::app::match_bootstrap::LoadingStartup::UnverifiedLegacy { session, .. } => {
            match_state.startup.install_legacy(session);
            Ok(())
        }
        crate::app::match_bootstrap::LoadingStartup::Generic { .. } => {
            match_state.startup.clear();
            Ok(())
        }
    };
    (installation, initial_replay_effects)
}

/// Starts the installed scenario's runtime presentation: elapsed clock, modal
/// latch, InGame screen, replay observer view, in-game shell pictures, and the
/// dropship loadout menu when present.
#[allow(clippy::too_many_arguments)]
fn enter_installed_scenario(
    platform: &mut crate::app::PlatformState,
    config: &crate::app::config::Config,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut crate::app::frontend::state::FrontendState,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    persistence: &crate::app::persistence::PersistenceState,
    settings: &mut crate::app::persistence::options_profile::RetailOptionsProfile,
    is_replay_startup: bool,
) {
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    match_state.scenario_elapsed_clock.start(now_ms);
    // Main_Game 0x0048CE7E: State_Machine's admission latch.
    match_state.menus.set_modal_latch(true);
    frontend.chrome.set_screen(GameScreen::InGame);
    let cli_skirmish_replay = !platform.capture.running()
        && is_replay_startup
        && match_state.match_diagnostics.is_replay_playback();
    if frontend.replays.playing() || cli_skirmish_replay {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            frontend.chrome.shell_route(),
            frontend.chrome.screen(),
        );
        crate::app::input_driver::begin_replay_observer_view(
            platform,
            match_state,
            rules_source,
            shell_rules,
            &mut audio.sfx_player,
        );
    }
    // The skirmish shell's chrome atlas draws nothing in a match until
    // the in-game menu or a network dialog opens: the menu's opening
    // (`App::enter_in_game_menu_state`) and the frame loop build it
    // again then, and the shell's return to its page builds it as
    // every entry does (`App::ensure_skirmish_shell_chrome`). The main
    // menu's chrome atlas likewise: the first shell screen after the
    // match builds it again (`App::ensure_main_menu_shell_chrome`).
    shell_art.release_chrome();
    // VERA: the picture behind the match's menus, which the match
    // keeps until it retires (`App::retire_finished_scenario`).
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            frontend.chrome.shell_route(),
            frontend.chrome.screen(),
        ),
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    crate::app::frontend::skirmish_shell_render::prepare_in_game_pictures(
        renderer,
        shell_art,
        shell_layout,
        &match_state.sim_runtime,
        &match_state.match_presentation,
        rules,
        (config.game_config()).map(|config| config.paths.settings_dir()),
    );
    // Start_Scenario -> Dropship_Screen (0x004B6C30), before the first
    // simulation frame. The picks enter the synchronized command path.
    open_dropship_screen(
        platform,
        &frontend.replays,
        renderer,
        process_assets,
        audio,
        match_state,
        false,
    );
    if let Some(page) = dropship_screen_page(match_state) {
        let source = crate::app::shell_rules::RulesSource::of(
            frontend.chrome.shell_route(),
            frontend.chrome.screen(),
        );
        crate::app::App::enter_in_game_menu_state(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            page,
        );
    }
}

/// Announces the installed scenario and marks the multiplayer shell's RNG
/// handoff pending after the startup acknowledgement succeeded.
fn finish_installed_scenario_startup(
    frontend: &mut crate::app::frontend::state::FrontendState,
    returns_scenario_rng_to_multiplayer_shell: bool,
) {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    crate::web::match_started();
    if returns_scenario_rng_to_multiplayer_shell {
        frontend
            .multiplayer_shell_runtime
            .mark_gameplay_scenario_return_pending();
    }
    log::info!("Transitioned to InGame after scenario installation");
}

/// Clears the rejected startup state and presents the startup-rejected result
/// screen.
fn reject_scenario_startup(
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    err: String,
) {
    match_state.startup.clear();
    frontend.chrome.set_screen(GameScreen::MissionResult {
        title: crate::i18n::tr("VERA:StartupRejected"),
        detail: err.clone(),
    });
    log::error!("Scenario installation rejected startup: {err}");
}

/// Refreshes the sidebar projection from the loaded scenario's frontend view
/// and active rules.
#[allow(clippy::too_many_arguments)]
fn refresh_loaded_sidebar_projection(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    let rules_source = crate::app::shell_rules::RulesSource::of(
        frontend.chrome.shell_route(),
        frontend.chrome.screen(),
    );
    let frontend_view = frontend.presentation_view(match_state.session_mode());
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        platform,
        renderer,
        diag,
        frontend_view,
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        settings,
    );
}

/// VERA watching (docs/en/Networking.md "Watching"): the live session that
/// `install_gameplay` made says whether this game watches its match. Its world
/// is then a watcher's before its first frame: it sends nothing, starts on the
/// observer's view with the whole map and radar (`begin_watching_on_observers_view`),
/// and Tab cycles through the active players' views and back
/// (`match_runtime::watching`).
fn install_watcher(
    platform: &crate::app::PlatformState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
) {
    if !match_state.is_watching() {
        return;
    }
    if let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {
        runtime.simulation.install_watcher();
    }
    crate::app::input_driver::begin_watching_on_observers_view(
        platform,
        match_state,
        rules_source,
        shell_rules,
        sfx_player,
    );
}

/// Build overlay classification data for the minimap from map overlay entries.
///
pub(crate) use crate::app::presentation::overlay_index::build_minimap_overlay_data;

/// Clear the screen to the background color (no depth buffer).
pub(crate) fn clear_screen(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Clear Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
}

#[cfg(all(test, tests_app))]
mod game_speed_tests {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn loaded_lobby_speed_projection_includes_due_transition() {
        let mut sim = Simulation::new();
        let owner = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.queue_command(CommandEnvelope::new(
            owner,
            1,
            Command::SetGameSpeed { speed: 4 },
        ));

        assert_eq!(sim.projected_in_game_options_speed(), Some(4));
    }

    /// The dropship screen opens only for a local playing House. An observer
    /// (spectator) House or a live watcher view never gets a loadout screen.
    #[test]
    fn observer_house_or_live_watcher_does_not_open_the_dropship_screen() {
        use crate::map::basic::parse_basic_section;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nCost=200\nTechLevel=1\n",
        ))
        .unwrap();
        let basic = parse_basic_section(&IniFile::from_str("[Basic]\nStartingDropships=1\n"));

        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Player");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim.read_map_dropship_loadouts(&basic, &rules);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        assert_eq!(super::dropship_opening_house(&sim, false), Some(owner));

        // A save made while choosing opens it again.
        assert_eq!(super::dropship_opening_house(&sim, true), Some(owner));
        sim.session_mut_for_test().set_tick_for_test(90);
        assert_eq!(super::dropship_opening_house(&sim, true), None, "a battle");
        sim.session_mut_for_test().set_tick_for_test(0);
        // A seated observer House has no loadout screen.
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![owner]);
        assert_eq!(super::dropship_opening_house(&sim, false), None);

        // A live watcher never gets a loadout screen either, even with a
        // normal playing House as its current view.
        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Player");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim.read_map_dropship_loadouts(&basic, &rules);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.install_watcher();
        assert_eq!(super::dropship_opening_house(&sim, false), None);
    }

    /// Production boundary for every watched match (lobby and external launch
    /// alike): `install_watcher` starts in Observer Mode with whole-map sight
    /// and tactical radar, and `input_driver::watching_key(Tab)` cycles
    /// through each active human player and back to Observer Mode.
    #[test]
    fn install_watcher_starts_in_observer_mode_and_tab_cycles_players_and_back() {
        use std::net::{Ipv4Addr, SocketAddr};
        use std::num::NonZeroU32;
        use winit::dpi::PhysicalSize;
        use winit::keyboard::KeyCode;

        use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
        use crate::app::match_runtime::sim_host::SimHost;
        use crate::app::match_runtime::state::{MatchControlState, MatchState};
        use crate::app::presentation::state::{MatchPresentationInit, MatchPresentationState};
        use crate::app::shell_rules::{RulesSource, ShellRules};
        use crate::app::frontend::startup_options::ScreenSize;
        use crate::app::state::{PlatformState, PlatformWindow};
        use crate::net::live_commands::{LiveCommandMode, LiveCommandSession, StartupAgreement};
        use crate::net::reliable::{LanConnectionConfig, LanConnections, RetryTiming};
        use crate::net::udp::{LanUdpTransport, UdpBindConfig};
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::with_seed(11);
        let [ann, bob] = ["Ann", "Bob"].map(|name| {
            let id = sim.intern(name);
            sim.houses_mut_for_test()
                .register(HouseState::new(id, 0, None, true, 0, 10));
            id
        });
        let sim_session = sim.session_mut_for_test();
        sim_session.set_game_mode(ScenarioGameMode::Wol);
        sim_session.set_current_house_for_test(Some(ann));

        let mut sim_runtime = SimHost::without_drivers_for_test();
        sim_runtime.install(Some(SimRuntime::from_simulation(sim)));

        let profile: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let launch: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(launch, false, Some(7), false)
            .unwrap();
        session
            .admit_local_network_watcher(SocketAddr::from((Ipv4Addr::LOCALHOST, 30_011)))
            .unwrap();

        let bind = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let transport = LanUdpTransport::bind(
            UdpBindConfig {
                primary: bind,
                alternate: bind,
            },
            LanConnections::new(
                LanConnectionConfig::default(),
                RetryTiming::LAN_GUEST_COMPLETED_GLOBAL,
            ),
        )
        .unwrap();
        let rate = NonZeroU32::new(1).unwrap();
        let agreement =
            StartupAgreement::new([(0, 0)], [0], 1, 10, 30, rate, 0, 0, "", "").unwrap();
        let live =
            LiveCommandSession::new(agreement, transport, 0, 1, rate, LiveCommandMode::Wol, None)
                .unwrap();

        let platform = PlatformState::new(
            PlatformWindow::headless(PhysicalSize::new(1024, 768)),
            false,
            None,
            ScreenSize {
                width: 1024,
                height: 768,
            },
            "test",
            "test".into(),
        );
        let mut match_state = MatchState {
            campaign_names: Default::default(),
            session,
            network_wait: Default::default(),
            network_failure: None,
            live_network: Some(live),
            lan_service: None,
            startup: Default::default(),
            sim_runtime,
            input: crate::app::input::state::MatchInputState::new(Default::default()),
            messages: Default::default(),
            match_presentation: MatchPresentationState::new(MatchPresentationInit {
                high_terrain_lift: crate::render::locomotor_visual::HighTerrainLift::Native,
                sidebar_layout_spec: Default::default(),
                tooltips: Default::default(),
                in_game_options: Default::default(),
                target_lines: Default::default(),
                digital_display_enabled: false,
                show_placement_preview: false,
                #[cfg(feature = "phobos")]
                show_flash_on_selecting: false,
                show_power_plant_enhancer_range: false,
                show_weeds_counter: false,
                type_select_use_ifv_mode: false,
                superweapon_sidebar_required_significance: 0,
                software_cursor: None,
                ra2_shell_cursor: None,
            }),
            menus: Default::default(),
            match_audio: Default::default(),
            match_diagnostics: Default::default(),
            network_quality: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_timing: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_history: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            report_history: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_tick_rate: Default::default(),
            map_meta: Default::default(),
            control: MatchControlState::new(0),
            scenario_outcome: None,
            scenario_exit: None,
            dropship_screen: None,
            scenario_elapsed_clock: Default::default(),
            ui_modules: None,
            cheat_panel: Default::default(),
            cheat_rpc: Default::default(),
        };
        let shell_rules = ShellRules::new(None);
        let mut sfx_player = None;

        super::install_watcher(
            &platform,
            &mut match_state,
            RulesSource::MatchThenShell,
            &shell_rules,
            &mut sfx_player,
        );

        let session_view = |ms: &MatchState| {
            let s = ms.sim_runtime.runtime().unwrap().simulation.session();
            (
                s.watcher_observes(),
                s.current_house(),
                ms.control.sandbox_full_visibility(),
                ms.match_presentation.radar().has_radar(),
            )
        };
        assert_eq!(session_view(&match_state), (true, Some(ann), true, true));

        let press_tab = |ms: &mut MatchState, sfx: &mut Option<crate::audio::sfx::SfxPlayer>| {
            assert!(crate::app::input_driver::watching_key(
                &platform,
                ms,
                RulesSource::MatchThenShell,
                &shell_rules,
                sfx,
                KeyCode::Tab,
                true,
                false,
            ));
            // Key repeat and release are consumed without advancing again.
            assert!(crate::app::input_driver::watching_key(
                &platform,
                ms,
                RulesSource::MatchThenShell,
                &shell_rules,
                sfx,
                KeyCode::Tab,
                true,
                true,
            ));
            assert!(crate::app::input_driver::watching_key(
                &platform,
                ms,
                RulesSource::MatchThenShell,
                &shell_rules,
                sfx,
                KeyCode::Tab,
                false,
                false,
            ));
        };

        press_tab(&mut match_state, &mut sfx_player);
        assert_eq!(session_view(&match_state), (false, Some(ann), false, false));

        press_tab(&mut match_state, &mut sfx_player);
        assert_eq!(session_view(&match_state), (false, Some(bob), false, false));

        press_tab(&mut match_state, &mut sfx_player);
        assert_eq!(session_view(&match_state), (true, Some(bob), true, true));

        press_tab(&mut match_state, &mut sfx_player);
        assert_eq!(session_view(&match_state), (false, Some(ann), false, false));
    }
}
