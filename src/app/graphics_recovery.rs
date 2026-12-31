//! The browser's answer to a lost WebGL context (`web::graphics_loss`): once
//! the browser gives the context back, the graphics are built again on a new
//! device while the match goes on, its simulation and network untouched. The
//! renderers are made as at startup (`RendererParts`), the shells' art is left
//! for its screens to build again as they do after a match, and the match's
//! art is read again the way a fresh load reads it, against the live world:
//! only the GPU half of a load, nothing the world has since changed. The
//! sprite atlas is drawn over several event-loop passes, as a fresh load
//! draws it (`PresentationAtlasJob`), so the network keeps being served.
//!
//! When the browser keeps the context away, loses it again and again, or the
//! rebuilt graphics still meet an error, the match goes to the launcher
//! instead (`web::graphics_lost`), which reloads the page and returns to the
//! match as after any crash. VERA browser behavior: the desktop game closes
//! on a lost device (`App::close_after_graphics_loss`).

use std::{cell::RefCell, rc::Rc};

use anyhow::Context as _;
use winit::event_loop::ActiveEventLoop;

use super::{App, AppState};
use crate::app::loading::init::PresentationLoadAssets;
use crate::app::loading::init_helpers::PresentationAtlasJob;
use crate::render::gpu::GpuContext;
use crate::sim::snapshot::saved_local_view::{SavedRadarEvents, SavedRadarHousing};

/// How long the browser may keep a lost context before the launcher reloads.
const RESTORE_WAIT_MS: f64 = 10_000.0;
/// Rebuilds a page makes before a further loss goes to the launcher.
const MAX_REBUILDS: u32 = 3;

type PendingDevice = Rc<RefCell<Option<anyhow::Result<GpuContext>>>>;

/// The match's art on the new device, waiting for its sprite atlas.
struct PendingArt {
    assets: PresentationLoadAssets,
    job: PresentationAtlasJob,
    radar_events: Option<SavedRadarEvents>,
    radar_housing: Option<SavedRadarHousing>,
    started: f64,
}

/// The rebuild's progress on this page (`DeviceLoss`).
#[derive(Default)]
pub(super) struct Recovery {
    /// The new device, while the browser makes it.
    device: Option<PendingDevice>,
    /// The match's art, while its sprite atlas is drawn.
    art: Option<PendingArt>,
    rebuilds: u32,
    /// The launcher has the match: nothing more is tried on this page.
    handed_over: bool,
}

enum Step {
    Wait,
    RequestDevice,
    Build(anyhow::Result<GpuContext>),
    DrawAtlas(PendingArt),
    GiveUp(String),
}

impl Recovery {
    /// This pass's step, the context lost for `lost_for` ms.
    fn next_step(&mut self, lost_for: f64) -> Step {
        if self.handed_over {
            return Step::Wait;
        }
        if let Some(art) = self.art.take() {
            return Step::DrawAtlas(art);
        }
        if let Some(device) = &self.device {
            let made = device.borrow_mut().take();
            return match made {
                Some(made) => {
                    self.device = None;
                    Step::Build(made)
                }
                None => Step::Wait,
            };
        }
        if crate::web::graphics_loss::restored() {
            if self.rebuilds >= MAX_REBUILDS {
                return Step::GiveUp(format!(
                    "the WebGL context was lost {} times",
                    self.rebuilds + 1
                ));
            }
            return Step::RequestDevice;
        }
        if lost_for > RESTORE_WAIT_MS {
            Step::GiveUp(format!(
                "the browser did not restore the WebGL context in {} s",
                RESTORE_WAIT_MS / 1000.0
            ))
        } else {
            Step::Wait
        }
    }
}

impl App {
    /// Each event-loop pass: nothing while the graphics work; while they are
    /// lost, wait for the browser to restore the context, make the new
    /// device, and build the graphics on it, or hand the match to the
    /// launcher.
    pub(super) fn recover_graphics(state: &mut AppState, event_loop: &ActiveEventLoop) {
        if let Some(fault) = crate::web::graphics_loss::take_fault() {
            Self::hand_graphics_to_launcher(state.device_loss.recovery_mut(), &fault);
            return;
        }
        let Some(lost_for) = crate::web::graphics_loss::lost_for_ms() else {
            return;
        };
        let step = state.device_loss.recovery_mut().next_step(lost_for);
        match step {
            Step::Wait => {}
            Step::RequestDevice => {
                log::info!("Making a new graphics device for the restored WebGL context");
                let pending: PendingDevice = Rc::default();
                let (slot, window) = (pending.clone(), state.renderer.gpu.window());
                let display = event_loop.owned_display_handle();
                wasm_bindgen_futures::spawn_local(async move {
                    let made = GpuContext::new_browser(window.clone(), display).await;
                    *slot.borrow_mut() = Some(made);
                    window.request_redraw();
                });
                state.device_loss.recovery_mut().device = Some(pending);
            }
            Step::Build(Err(error)) => {
                Self::hand_graphics_to_launcher(
                    state.device_loss.recovery_mut(),
                    &format!("no new graphics device: {error:#}"),
                );
            }
            Step::Build(Ok(gpu)) => {
                // Lost again while the device was made: wait for the next restore.
                if crate::web::graphics_loss::context_lost() {
                    log::warn!("The WebGL context was lost again before the graphics were built");
                    return;
                }
                match Self::start_rebuild(state, gpu) {
                    Ok(Some(art)) => state.device_loss.recovery_mut().art = Some(art),
                    Ok(None) => Self::finish_rebuild(state, js_sys::Date::now()),
                    Err(error) => Self::hand_graphics_to_launcher(
                        state.device_loss.recovery_mut(),
                        &format!("the graphics could not be built again: {error:#}"),
                    ),
                }
            }
            Step::DrawAtlas(mut art) => {
                if crate::web::graphics_loss::context_lost() {
                    log::warn!("The WebGL context was lost again while the graphics were built");
                    return;
                }
                let gpu = &state.renderer.gpu;
                match art
                    .job
                    .poll(gpu, &state.renderer.batch_renderer, &mut art.assets)
                {
                    Ok(false) => {
                        state.renderer.gpu.window().request_redraw();
                        state.device_loss.recovery_mut().art = Some(art);
                    }
                    Ok(true) => {
                        let started = art.started;
                        match Self::install_match_art(state, art) {
                            Ok(()) => Self::finish_rebuild(state, started),
                            Err(error) => Self::hand_graphics_to_launcher(
                                state.device_loss.recovery_mut(),
                                &format!("the match's art could not be built again: {error:#}"),
                            ),
                        }
                    }
                    Err(error) => Self::hand_graphics_to_launcher(
                        state.device_loss.recovery_mut(),
                        &format!("the sprite atlas could not be drawn again: {error:#}"),
                    ),
                }
            }
            Step::GiveUp(reason) => {
                Self::hand_graphics_to_launcher(state.device_loss.recovery_mut(), &reason)
            }
        }
    }

    /// The launcher reloads the page and returns to the match; until then
    /// the match runs on undrawn, still in its network game.
    fn hand_graphics_to_launcher(recovery: &mut Recovery, reason: &str) {
        recovery.art = None;
        let first = !std::mem::replace(&mut recovery.handed_over, true);
        if first {
            log::error!("Graphics lost for good ({reason}); the launcher reloads the page");
            crate::web::graphics_lost(reason);
        }
    }

    fn finish_rebuild(state: &mut AppState, started: f64) {
        if crate::web::graphics_loss::context_lost() {
            log::warn!("The WebGL context was lost again while the graphics were built");
            return;
        }
        crate::web::graphics_loss::rebuilt();
        let recovery = state.device_loss.recovery_mut();
        recovery.rebuilds += 1;
        let rebuilds = recovery.rebuilds;
        log::info!(
            "Graphics built again on a new device in {:.0} ms (rebuild {rebuilds} of this page)",
            js_sys::Date::now() - started
        );
        state.renderer.gpu.window().request_redraw();
    }

    /// The renderers on `gpu`, after the old device's resources are gone so
    /// a phone never holds two sets, and the match's art up to its sprite
    /// atlas, which the next passes draw. `None` when no match is shown.
    fn start_rebuild(state: &mut AppState, gpu: GpuContext) -> anyhow::Result<Option<PendingArt>> {
        let started = js_sys::Date::now();
        if state.loading.is_loading() {
            anyhow::bail!("lost while a match was loading");
        }
        if state.movie_player.is_playing() || state.startup.shows_splash() {
            anyhow::bail!("lost while a movie played");
        }
        // What outlives the old device: the radar's alerts and its housing.
        let radar = state.match_state.match_presentation.radar();
        let radar_events = radar.minimap().map(|minimap| minimap.saved_radar_events());
        let radar_housing = radar.radar_anim().map(|radar| radar.saved_housing());
        Self::drop_device_art(state);

        let parts = crate::app::renderer_state::RendererParts::new(&gpu)?;
        let fnt = state
            .process_assets
            .manager()
            .and_then(crate::render::shell_ui_style_assets::load_game_font);
        let mut bit_font = match fnt.as_ref() {
            Some(fnt) => crate::render::bit_font::BitFont::from_fnt(
                gpu.device(),
                gpu.queue(),
                &parts.batch_renderer,
                fnt,
            ),
            None => crate::render::bit_font::BitFont::without_fnt(
                gpu.device(),
                gpu.queue(),
                &parts.batch_renderer,
            ),
        };
        bit_font.set_noto(state.settings.font().uses_noto());
        if crate::util::ra2_launch::enabled() {
            let cursor = state.process_assets.manager().and_then(|assets| {
                crate::render::cursor_atlas::build_ra2_shell_cursor(
                    &gpu,
                    &parts.batch_renderer,
                    assets,
                    state.process_assets.shell_cursor_picture_sizes(),
                )
            });
            state
                .match_state
                .match_presentation
                .atlases_mut()
                .set_ra2_shell_cursor(cursor);
        }
        let outcome_banner_art = state.process_assets.manager().and_then(|assets| {
            crate::app::outcome_banner_art::OutcomeBannerArt::build(
                &gpu,
                &parts.batch_renderer,
                assets,
            )
        });
        let mut renderer = crate::app::renderer_state::RendererState::assemble(
            gpu,
            parts,
            bit_font,
            outcome_banner_art,
        );
        renderer
            .unit_frame
            .recover_images(&mut state.renderer.unit_frame);
        state.renderer = renderer;
        Self::sync_present_mode(&state.platform, &mut state.renderer.gpu, &state.settings);
        Self::sync_zoom_pass(&state.platform, &mut state.renderer, &state.settings);

        if state.match_state.sim_runtime.runtime().is_none()
            || state
                .match_state
                .match_presentation
                .map_view()
                .terrain_grid()
                .is_none()
        {
            Self::refresh_sidebar(state);
            return Ok(None);
        }
        let mut manager = state
            .process_assets
            .lease_for_loading()
            .context("the game files are lent out")?;
        let read = Self::read_match_art(state, &mut manager);
        state.process_assets.return_from_loading(manager);
        let (assets, job) = read?;
        Ok(Some(PendingArt {
            assets,
            job,
            radar_events,
            radar_housing,
            started,
        }))
    }

    fn refresh_sidebar(state: &mut AppState) {
        let frontend_view = state
            .frontend
            .presentation_view(state.match_state.session_mode());
        crate::app::presentation::sidebar_render::refresh_sidebar_projection(
            &state.platform,
            &state.renderer,
            &state.diag,
            frontend_view,
            &mut state.match_state.presentation_mut(),
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
        );
    }

    /// Drop what holds the old device's resources outside the renderer
    /// owner. The shells' art is built again by the screen that shows it.
    fn drop_device_art(state: &mut AppState) {
        state.shell_art.drop_device_art();
        let frontend = &mut state.frontend;
        crate::app::frontend::main_menu_shell_render::clear_ra2ts_movie_session(
            &mut frontend.main_menu,
        );
        frontend.campaign_shell.set_art(None);
        frontend.wol_art.clear();
        frontend.scores.set_score_art(None);
        frontend.scores.set_campaign_score_art(None);
        state.match_state.match_presentation.drop_device_art();
        if let Some(modules) = state.match_state.ui_modules.as_mut() {
            modules.forget_art();
        }
    }

    /// Install the match's art, its sprite atlas drawn: only the GPU
    /// resources, as lighting, layouts, colours and strings stay the world's.
    fn install_match_art(state: &mut AppState, art: PendingArt) -> anyhow::Result<()> {
        let PendingArt {
            assets: built,
            radar_events,
            radar_housing,
            ..
        } = art;
        state.match_state.match_presentation.install_world_atlases(
            crate::app::presentation::state_owners::WorldAtlasInstall {
                tile_atlas: built.tile_atlas,
                building_zshape: built.building_zshape,
                unit_atlas: built.unit_atlas,
                palette_set: built.palette_set,
                sprite_atlas: built.sprite_atlas,
                overlay_atlas: built.overlay_atlas,
                bridge_atlas: built.bridge_atlas,
                sidebar_cameo_atlas: built.sidebar_cameo_atlas,
                sidebar_chrome: built.sidebar_chrome,
                outcome_banner_side_art: built.outcome_banner_side_art,
                end_game_banner: built.end_game_banner,
                sw_sidebar_art: built.sw_sidebar_art,
                software_cursor: built.software_cursor,
            },
        );
        // The scenario's own GAME.FNT, as the world's install chose it.
        if let Some(fnt) = &built.fnt_file {
            state.renderer.use_game_font(fnt);
        }
        // The radar housing comes back as a load restores it, silent.
        state
            .match_state
            .match_presentation
            .radar_mut()
            .set_loaded_radar_housing(radar_housing);

        use crate::app::loading::transitions as built_with;
        let mut minimap = built_with::build_minimap(&state.renderer, &state.match_state);
        if let (Some(minimap), Some(events)) = (minimap.as_mut(), radar_events) {
            minimap
                .restore_radar_events(crate::render::radar::ClientRadarEvents::from_saved(events)?);
        }
        state
            .match_state
            .match_presentation
            .radar_mut()
            .set_minimap(minimap);
        let selection_overlay = Some(built_with::build_selection_overlay(
            &state.renderer,
            &state.match_state,
            &state.process_assets,
        ));
        let beacon_art = built_with::build_beacon_art(
            &state.renderer,
            &state.match_state,
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            &state.process_assets,
        );
        let shroud_buffer = built_with::build_shroud_buffer(
            &state.config,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.process_assets,
        );
        state
            .match_state
            .match_presentation
            .atlases_mut()
            .install_post_map_gpu(selection_overlay, beacon_art, shroud_buffer);
        Self::refresh_sidebar(state);
        Ok(())
    }

    /// The match's art read again against the live world, as a fresh load
    /// reads it, with its sprite atlas still to draw.
    fn read_match_art(
        state: &AppState,
        assets: &mut crate::assets::asset_manager::AssetManager,
    ) -> anyhow::Result<(PresentationLoadAssets, PresentationAtlasJob)> {
        use crate::app::loading::init_helpers;
        let runtime = state
            .match_state
            .sim_runtime
            .runtime()
            .context("no simulation")?;
        let simulation = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let presentation = &state.match_state.match_presentation;
        let (gpu, batch) = (&state.renderer.gpu, &state.renderer.batch_renderer);
        let theater_name = simulation.session().theater().to_owned();
        let bundled_ice = runtime
            .resources
            .terrain_template
            .as_ref()
            .is_some_and(|terrain| terrain.uses_bundled_ice());
        let theater = crate::map::theater::load_theater_with_bundled_ice(
            assets,
            &theater_name,
            bundled_ice,
            false,
        )?
        .with_context(|| format!("cannot load theater {theater_name}"))?;
        let terrain_grid = presentation
            .map_view()
            .terrain_grid()
            .context("no terrain grid")?;
        let terrain = simulation
            .resolved_terrain()
            .context("no resolved terrain")?;
        let tile_atlas = init_helpers::build_tile_atlas(
            assets,
            &theater.lookup,
            &theater.iso_palette,
            theater.extension,
            terrain_grid,
            rules.combat_damage.terrain_deformation,
            gpu,
            batch,
        );
        let (manifest, job) = init_helpers::prepare_presentation_manifest(
            simulation,
            assets,
            gpu,
            batch,
            theater.extension,
            &theater_name,
            Some(rules),
            presentation.house_color_map(),
            Some(&theater.unit_palette),
            Some(&theater.iso_palette),
        )
        .start_loading(gpu, batch)?;
        let overlays = crate::app::frontend::skirmish::build_overlay_presentation(
            terrain.has_high_bridge_tiles(),
            presentation.map_view().overlays().as_slice(),
            presentation.map_view().terrain_objects(),
            assets,
            gpu,
            batch,
            theater.extension,
            &theater_name,
            rules,
            presentation.house_color_map(),
            Some(&theater.iso_palette),
            Some(&theater.unit_palette),
            Some(&theater.tiberium_palette),
            Some(&crate::render::sprite_atlas_demand::sim_match_object_types(
                simulation, rules,
            )),
        );
        let assets = init_helpers::finish_presentation_assets(
            false,
            gpu,
            batch,
            assets,
            simulation,
            rules,
            terrain,
            presentation.effects().lighting().saved_config(),
            presentation.in_game_options().detail_level,
            tile_atlas,
            manifest,
            overlays,
            presentation.house_color_map().clone(),
            None,
        )?;
        Ok((assets, job))
    }
}
