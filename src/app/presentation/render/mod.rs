//! In-game rendering and draw-pass orchestration.
//!
//! `render_game()` is the per-frame entry point. It runs a 7-phase pipeline:
//!
//! 1. **World instances** — terrain tiles, map overlays, bridges, VXL units,
//!    SHP buildings/infantry, their bracket commands, AnimClass objects,
//!    damage fires, fog snapshots
//! 2. **Debug instances** — pathgrid, cell grid, heightmap overlays (toggled by hotkey)
//! 3. **Shroud ABuffer** - CPU shroud buffer rebuilt before UI overlays sample it
//! 4. **UI instances** - minimap dots, health bars, placement preview
//! 5. **Sidebar instances** - chrome, cameos, text, minimap rect, radar animation
//! 6. **Upload** - all instance vectors uploaded to GPU buffer pool
//! 7. **Draw** - render pass created, draw calls dispatched in layer order
//!
//! ## Sub-modules
//! - `build_instances` — phase 1-4 builders: named functions + structs per phase
//! - `draw_passes` — phase 6: render pass creation and GPU draw call dispatch
//! - `merge_passes` — replay retained native object layers across atlas textures
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::PlatformState;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{
    PresentationFrontend, PresentationMatch, PresentationMatchMut,
};
use crate::app::ui_sound::{UiSounds, play_ui_sounds};

#[cfg(all(test, tests_app_presentation_render))]
mod anim_translucency_gpu_tests;
#[cfg(all(test, tests_app_presentation_render))]
mod bridge_shadow_gpu_tests;
mod build_instances;
mod building_anim_depth;
#[cfg(all(test, tests_app_presentation_render))]
mod building_bracket_gpu_tests;
#[cfg(all(test, tests_app_presentation_render))]
mod building_shadow_gpu_tests;
#[cfg(all(test, tests_app_presentation_render))]
mod building_slot_native_gpu_tests;
#[cfg(all(test, tests_app_presentation_render))]
mod building_viewport_bounds_tests;
#[path = "../replay_hud.rs"]
mod replay_hud;
mod draw_passes;
#[cfg(all(test, tests_app_presentation_render))]
mod magnetic_wave_gpu_tests;
mod object_extras;
#[cfg(all(test, tests_app_presentation_render))]
mod parachute_native_gpu_tests;
#[cfg(all(test, tests_app_presentation_render))]
mod parachute_owner_color_gpu_tests;
#[cfg(all(test, tests_app_presentation_render))]
mod placement_gpu_tests;
#[cfg(all(test, tests_app_presentation_render))]
mod status_gpu_tests;
#[cfg(all(test, tests_app_presentation_render))]
mod target_laser_gpu_tests;
pub use draw_passes::draw_software_cursor;
#[cfg(test)]
pub(crate) use draw_passes::{draw_bridge_shadows, draw_pooled_cell_bodies};
pub mod draw_plan_lowering;
mod merge_passes;
pub(crate) mod minimap_transaction;
mod object_stages;
#[cfg(all(test, tests_app_presentation_render))]
mod object_stages_gpu_tests;

use crate::app::renderer_state::RendererState;
use crate::ui::game_screen::GameScreen;
use crate::util::time::Instant;
use anyhow::Result;

// Re-export shared types so any remaining `use crate::app::presentation::render::Foo` imports still compile.
// New code should import from `crate::app::types` directly.
pub use crate::app::types::*;

use crate::app::input::commands::preferred_local_owner_name;
use crate::ui::sidebar::SidebarView;

/// Disjoint owner borrows for one battlefield render pass (`render_game`).
pub struct GameRenderCtx<'a> {
    pub platform: &'a PlatformState,
    pub config: &'a crate::app::config::Config,
    pub renderer: &'a mut RendererState,
    pub diag: &'a crate::app::diagnostics::state::DiagnosticsState,
    pub shell_art: &'a crate::app::frontend::shell_art::ShellArt,
    pub frontend: PresentationFrontend<'a>,
    pub match_state: PresentationMatchMut<'a>,
    pub software_cursor_active: bool,
    pub shell_rules: &'a crate::app::shell_rules::ShellRules,
    pub process_assets: &'a crate::app::process_assets::ProcessAssets,
    pub strings: &'a crate::app::strings::Strings,
    pub audio: &'a mut crate::app::audio_runtime::AppAudioRuntime,
    pub settings: &'a crate::app::persistence::options_profile::RetailOptionsProfile,
    pub random: &'a crate::app::process_random::ProcessRandom,
}

pub(crate) use build_instances::tactical_world_view;
#[cfg(test)]
pub(crate) use build_instances::tactical_world_viewport;
use build_instances::{DebugInstances, SidebarInstances, UiInstances, WorldInstances};

/// Exact sidebar-related instance counts emitted by the production render path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GameRenderInstanceCounts {
    pub minimap: usize,
    pub viewport_rect: usize,
    pub radar_animation: usize,
    pub sidebar_text: usize,
}

impl GameRenderInstanceCounts {
    fn from_lengths(
        minimap: usize,
        viewport_rect: usize,
        radar_animation: usize,
        sidebar_text: usize,
    ) -> Self {
        Self {
            minimap,
            viewport_rect,
            radar_animation,
            sidebar_text,
        }
    }
}

use crate::app::diagnostics::state::RenderPhases;

#[cfg(feature = "perf")]
use crate::app::diagnostics::perf_recorder::RenderPerfStats;

/// Output retained from one production game render.
///
/// The counts are observation-only evidence derived from the same vectors
/// uploaded and dispatched this frame.
pub struct GameRenderOutput {
    /// The revision of the sidebar view this render drew, `None` when it drew
    /// none. The view stays with its owner ([`Self::drawn_sidebar_view`]).
    sidebar_view_revision: Option<u64>,
    pub rendered_verdict: Option<crate::sim::house_state::HouseOutcomeKind>,
    pub instance_counts: GameRenderInstanceCounts,
    pub times: GameRenderTimes,
    pub particle_draws: Option<Vec<crate::app::presentation::instances::ParticleDrawObservation>>,
    /// Phase spans of this render, for the dashboard's meter and the performance panel.
    pub phases: Option<RenderPhases>,
    /// Particle build and GPU pass/packed counters for the `perf` CSV.
    #[cfg(feature = "perf")]
    pub perf_stats: RenderPerfStats,
    /// The frame of this render's software cursor sprite, for a zoomed
    /// match's window pass (`window_ui::draw_battlefield`).
    pub software_cursor: Option<crate::app::presentation::ui_overlays::SoftwareCursorDraw>,
}

impl GameRenderOutput {
    /// The sidebar view this render drew, read from the retained projection:
    /// `None` when the render drew no sidebar, or when the projection's view
    /// has changed since and the drawn one is gone.
    pub fn drawn_sidebar_view<'s>(
        &self,
        presentation: &'s MatchPresentationState,
    ) -> Option<&'s SidebarView> {
        let projection = presentation.sidebar().projection();
        projection.view_at(self.sidebar_view_revision?)
    }
}

/// Actual HUD update inputs observed by the frame owner, and the radar draw
/// input consumed here. The distinct ordinary clock epochs remain unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameRenderTimes {
    pub radar_ms: u64,
    pub tooltip_ms: u64,
    pub message_ms: Option<u64>,
}

/// Whether this render measures its phases: for an attached dashboard, while
/// the performance panel shows its Most CPU row, or always in a perf build.
// `diag` is read only with the telemetry dashboard.
#[cfg_attr(not(feature = "telemetry-dashboard"), allow(unused_variables))]
fn render_phases_wanted(performance_overlay: &PerformanceOverlay, diag: &DiagnosticsState) -> bool {
    if cfg!(feature = "perf") {
        return true;
    }
    #[cfg(feature = "telemetry-dashboard")]
    if diag.telemetry_observer.active() {
        return true;
    }
    performance_overlay.is_visible()
}

/// Render one in-game frame: terrain, units, overlays, UI, sidebar.
///
/// Orchestrates the 7-phase pipeline described in the module doc.
/// Each phase is a named function call — see `build_instances` for details.
pub fn render_game<S>(
    state: &mut GameRenderCtx<'_>,
    encoder: &mut wgpu::CommandEncoder,
    times: GameRenderTimes,
    cadence: crate::app::presentation::tactical_composite::CompositeCadence,
    prepare_surrender: impl FnOnce(&mut RendererState, PresentationMatch<'_>) -> S,
    draw_surrender: impl for<'a> FnOnce(
        &'a S,
        &mut wgpu::RenderPass<'a>,
        &'a RendererState,
        &'a crate::app::frontend::shell_art::ShellArt,
        &GameScreen,
    ),
) -> Result<GameRenderOutput> {
    // The draw reads the live world whenever no world copy stands
    // (`SimHost::presentation`). The process's Dummy is the simulation's
    // state: while this thread draws, a lookup that misses stamps a private
    // word instead, so a peer that draws a frame and one that does not stay
    // in step. No frame runs inside the draw
    // (`Simulation::debug_assert_dummy_attached`).
    let _drawing = state.process_assets.shared_cell_dummy.detach();
    // Phase accounting for the dashboard's render breakdown and the performance panel's
    // Most CPU row. One clock read per phase boundary; the spans are handed
    // back on `GameRenderOutput` and never written into the world here.
    let render_started =
        render_phases_wanted(&state.renderer.performance_overlay, state.diag).then(Instant::now);
    let (sw, sh) = (
        state.renderer.render_width(state.frontend.screen) as f32,
        state.renderer.render_height(state.frontend.screen) as f32,
    );
    state.renderer.ensure_depth_target((sw as u32, sh as u32));
    // What this picture draws of the world (`presentation::frame`).
    state.match_state.match_presentation.request_frame_data(
        state.match_state.sim_runtime,
        state.match_state.input,
        state.settings,
        state.match_state.match_diagnostics.traced_actor(),
    );
    state
        .match_state
        .match_presentation
        .ensure_frame(state.match_state.sim_runtime);
    // The sidebar chrome of the side the local player draws, built on the
    // frame that first needs it (`SidebarChromeSet::ensure_side`).
    let rules_source = state.frontend.rules_source;
    crate::app::presentation::sidebar_render::ensure_current_sidebar_chrome(
        state.renderer,
        &mut state.match_state,
        rules_source,
        state.shell_rules,
        state.process_assets,
    );
    let after_snapshot = render_started.map(|_| Instant::now());

    // Trigger action 0x28 mutates scroll/radar authority inside the committed
    // sim frame. Install and clamp it before constructing any world instances,
    // so contraction/expansion is visible in this very presentation frame.
    // RESIDUAL: gamemd does not clamp here. ResizePlayerView 0x006E21E0 only
    // rewrites LocalSize, and Tactical__AI 0x006D2540 clamps (0x006D8640) only
    // while a pan runs or the requested view moves. Retail maps grow LocalSize
    // around the view (ALL06, SOV03) or jump the camera in the same trigger
    // (SOV01 SP3.6, action 112); only SOV01's SP4.5b and base-gained shrinks
    // can leave the view outside, until the player scrolls. VERA moves it at once.
    let hd_art_on = crate::app::presentation::sidebar_surface::hd_art_on(state.settings).0;
    if let Some(zoom) = crate::render::hd_switch::capture_zoom() {
        state.match_state.input.set_zoom_immediate(zoom);
    }
    let zooms_in = state.match_state.input.zoom_level()
        * state.renderer.frame_scale(state.frontend.screen)
        > 1.0;
    // The stable pictures keep their subpixel coverage from first use.
    // Their second texture is only needed once the camera can sample it.
    if let Some(atlas) = state.match_state.match_presentation.atlases_mut().unit_atlas_mut() {
        atlas.set_hd_voxels(zooms_in);
    }
    state.renderer.unit_frame.set_hd_voxels(zooms_in);
    // When Follow Camera is active and motion interpolation is running, glide
    // the draw camera smoothly with the followed unit's interpolated anchor
    // instead of stepping at simulation tick rate.
    let spectator_camera = {
        #[cfg(feature = "telemetry-dashboard")]
        {
            state.renderer.spectator_view_size().is_some()
        }
        #[cfg(not(feature = "telemetry-dashboard"))]
        {
            false
        }
    };
    let follow_world_pt = (!spectator_camera)
        .then(|| state.match_state.input.follow_target())
        .flatten()
        .filter(|_| {
            state
                .match_state
                .match_presentation
                .effects()
                .unit_motion()
                .sampling()
        })
        .and_then(|follow_id| {
            let rt = state.match_state.sim_runtime.presentation()?;
            if !rt.simulation.entities().is_selected(follow_id) {
                return None;
            }
            let frame = state
                .match_state
                .match_presentation
                .frame(state.match_state.sim_runtime)?;
            let entity = frame.object(follow_id)?;
            if !entity.is_object_alive() {
                return None;
            }
            state
                .match_state
                .match_presentation
                .effects()
                .unit_motion()
                .follow_world_point(entity)
        });
    if let Some(world_pt) = follow_world_pt {
        let (input, world) = state.match_state.camera_mut();
        crate::app::input::camera::center_camera_on_world_point(
            state.platform,
            state.renderer,
            state.frontend.screen,
            input,
            world,
            state.settings,
            (world_pt[0], world_pt[1]),
        );
    }
    let (input, world) = state.match_state.camera_mut();
    crate::app::input::camera::clamp_camera_to_playable_area(
        state.platform,
        state.renderer,
        input,
        world,
        state.settings,
        sw,
        sh,
    );
    // Publish the final view once: world instances, CPU A admission and GPU
    // palette sampling must use this frame's clamped camera and zoom.
    //
    // One camera draws the battlefield at the window's pixels at every zoom
    // (`docs/en/zoom-one-pass.md`): the composition is the frame's rect in the
    // window, the world camera's zoom is the wheel zoom times the Options
    // scale `frame_scale`, and the UI camera scales the frame's pixels by
    // `frame_scale`. World pixels stay `frame / z`: what the instances, the
    // A plane, the Z rows and the stores below count in. Without an Options
    // zoom (`frame_scale` 1) the composition is the frame and, at wheel zoom
    // 1, every draw is the original's.
    let frame_scale = state.renderer.frame_scale(state.frontend.screen);
    let (target_width, target_height) = state.renderer.composition_size(state.frontend.screen);
    state.renderer.batch_renderer.update_match_camera(
        state.renderer.gpu.queue(),
        [target_width as f32, target_height as f32],
        [
            state.match_state.input.camera_x(),
            state.match_state.input.camera_y(),
        ],
        state.match_state.input.zoom_level() * frame_scale,
        frame_scale,
        crate::app::presentation::instances::depth_axis(state.match_state.match_presentation),
    );
    let world_camera = state.renderer.batch_renderer.camera_uniform();
    state
        .match_state
        .match_presentation
        .effects_mut()
        .unit_motion_mut()
        .set_draw_camera(world_camera.camera_pos, world_camera.zoom);
    update_native_z_origin(
        state.platform,
        state.renderer,
        state.frontend.screen,
        state.match_state.as_view(),
        state.settings,
    );

    let local_owner = preferred_local_owner_name(state.match_state.sim_runtime);
    let sandbox = state.match_state.sandbox_full_visibility();
    // Effective viewport in world pixels — zoom shrinks what's visible.
    let z = state.match_state.input.zoom_level();
    let vsw = sw / z;
    let vsh = sh / z;

    let world_camera = state.renderer.batch_renderer.camera_uniform();
    // VERA's radar coverage, off by default. The minimap and the draw passes
    // below read what it works out here.
    crate::app::presentation::radar_coverage::present(state, times.radar_ms, world_camera);

    // Phase 1: Build game-world instances (terrain, overlays, entities).
    let phase1_started = render_started.map(|_| Instant::now());
    #[cfg(feature = "perf")]
    let world_cpu = crate::app::diagnostics::perf_recorder::CpuStart::now();
    // The selection in order and the cursor's pick each walk every object;
    // the draw reads them once (TacticalPick 6DA380 runs once per frame).
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let cursor_targets = state
        .match_state
        .as_view()
        .cursor_targets(state.config, rules);
    // A selected building is in the selection, so only its few members are
    // asked, not every record of the frame.
    let selected_building = state
        .match_state
        .match_presentation
        .frame(state.match_state.sim_runtime)
        .is_some_and(|frame| {
            let selected_structure = |entity: &crate::app::presentation::frame::ObjectRecord| {
                entity.category().is_structure()
                    && entity.selected
            };
            let found = cursor_targets
                .selected
                .iter()
                .any(|&id| frame.object(id).is_some_and(selected_structure));
            // A pending selection lists input's order before the frame has
            // selected it, so only a committed one must agree with the records.
            debug_assert!(
                state.match_state.input.selection_order_pending()
                    || found == frame.objects().any(selected_structure),
                "a selected building is missing from the selection"
            );
            found
        });
    // FileSystem52BE61..52BFCE's PALETTE.PAL plain N53 Convert is shared
    // by Bolt, action lines, and the selected Building's 15/12 bracket colors.
    state
        .match_state
        .match_presentation
        .ensure_surface_palette(state.process_assets.manager());
    let teammate_selected = state.settings.teammate_cursors()
        && state
            .match_state
            .match_presentation
            .teammate_cursors()
            .selections(crate::app::match_runtime::frame_pacer::wall_clock_ms())
            .any(|(_, ids)| !ids.is_empty());
    let surface_palette = (selected_building
        || teammate_selected
        || !state
            .match_state
            .match_presentation
            .effects()
            .electric_bolts()
            .is_empty())
    .then(|| {
        state
            .match_state
            .match_presentation
            .surface_palette()
            .expect("ready tactical assets include PALETTE.PAL")
    });
    let bolt_palette =
        surface_palette.map(crate::render::electric_bolt::ElectricBoltPalette::from_palette);
    let bracket_palette = surface_palette.map(|palette| {
        [15_u8, 12].map(|index| {
            let color = palette.color(index);
            crate::render::palette_light::PaletteLight::plain(53, 1000).rgb565(
                [color.r, color.g, color.b],
                index,
                127,
            )
        })
    });
    // VERA-only, experimental: the page declared models draw on this frame,
    // at the camera's scale.
    let active_rules = crate::app::shell_rules::active_rules(
        rules_source,
        state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    crate::app::presentation::instances::begin_model_frame(
        state.renderer,
        state
            .match_state
            .match_presentation
            .atlases_mut()
            .sprite_atlas_slot_mut(),
        active_rules,
        world_camera.zoom,
    );
    // HD art's pictures of voxel units.
    crate::app::presentation::instances::load_hd_voxels(
        state.renderer,
        state
            .match_state
            .match_presentation
            .atlases_mut()
            .sprite_atlas_slot_mut(),
        active_rules,
        state.process_assets,
        world_camera.zoom,
        hd_art_on,
    );
    let atlases = state.match_state.match_presentation.atlases_mut();
    let (device, batch) = (state.renderer.gpu.device(), &state.renderer.batch_renderer);
    // VERA's HD art (`render::hd_switch`) is sampled inside the ordinary
    // blitters while the camera is at 100% or zoomed in with it on.
    atlases.bind_hd_twins(
        device,
        state.renderer.gpu.queue(),
        batch,
        world_camera.zoom,
        hd_art_on,
    );
    // VERA-only, experimental (docs/en/zoom-one-pass.md): picture frames of art
    // above 1x stream in at their own resolution while the camera zooms in.
    #[cfg(picture_budget)]
    if let Some(sprites) = atlases.sprite_atlas()
        && let Some(runtime) = state.match_state.sim_runtime.presentation()
    {
        warm_factory_products(sprites, runtime.view().simulation());
    }
    if let Some(sprites) = atlases.sprite_atlas_slot_mut().as_mut() {
        sprites.stream_pictures(device, state.renderer.gpu.queue(), batch, world_camera.zoom);
    }
    // Every battlefield, including a captured frame, uses the same lighting.
    // Prepare it before the instance builders choose their palette inputs.
    {
        let lighting = state.match_state.match_presentation.effects().lighting();
        state.renderer.smooth_lightmap.sync(
            state.renderer.gpu.device(),
            state.renderer.gpu.queue(),
            lighting.lightmap_dimensions(),
            lighting.scenario_rgb_f32(),
            lighting.scheme_rgb_f32(),
            lighting.smooth_override_active(),
            lighting.source_revision(),
            || lighting.active_point_lights(),
        );
    }
    let mut world = build_instances::build_world_instances(
        state.platform,
        state.config,
        state.renderer,
        state.diag,
        state.frontend.screen,
        &mut state.match_state,
        rules_source,
        state.shell_rules,
        state.process_assets,
        state.strings,
        state.settings,
        vsw,
        vsh,
        bracket_palette,
        &cursor_targets,
    );
    // The skip table the bodies just built name, before any of this picture's
    // command buffers (`PassSubmission` submits inside the draw passes).
    state
        .renderer
        .unit_frame
        .zshape_skips()
        .upload(&state.renderer.batch_renderer, state.renderer.gpu.queue());
    let tile_pips = state
        .match_state
        .match_presentation
        .atlases()
        .selection_overlay()
        .and_then(|overlay| overlay.pips())
        .is_some_and(|pips| pips.is_native_sheet());
    for layer in &mut world.object_layers {
        object_extras::defer_health_to_frame(layer, world_camera, z);
        if tile_pips {
            object_extras::tile_health_pips(layer);
        }
        object_extras::prepare_status_batches(
            layer,
            world_camera,
            state.renderer.terrain_draw_renderer.stage_tile_grid_mut(),
        );
    }
    let after_world = render_started.map(|_| Instant::now());
    #[cfg(feature = "perf")]
    let world_cpu = world_cpu.elapsed();

    // Phase 2: Build debug overlay instances (pathgrid, cell grid, heightmap).
    let debug = build_instances::build_debug_instances(
        &state.diag.overlays,
        state.match_state.as_view(),
        &state.renderer.bit_font,
        vsw,
        vsh,
    );
    let after_debug = render_started.map(|_| Instant::now());

    // A map picture can deliberately show scenery outside the playfield.
    // In a match the border and the shroud use the same world rectangle.
    let map_area = if state.platform.capture.map_picture() {
        None
    } else {
        crate::app::input::camera::tactical_view_area(state.match_state.sim_runtime)
    };
    // Phase 3: Recompose the shroud ABuffer on the GPU, recorded into this
    // frame's encoder ahead of every reader: world blitters, surface lines
    // and A-gated surface stores all sample the same plane.
    // F10 cone: the render feed reads through SimView getters. This site
    // holds `&mut state.shroud_buffer`, so it keeps the field chain and views
    // the runtime directly for split borrows.
    let shroud_frame = (!sandbox)
        .then(|| {
            state
                .match_state
                .match_presentation
                .frame(state.match_state.sim_runtime)
        })
        .flatten();
    if let Some(shroud_buf) = state
        .match_state
        .match_presentation
        .atlases_mut()
        .shroud_buffer_mut()
        && !sandbox
        && let (Some(rt), Some(owner)) =
            (state.match_state.sim_runtime.presentation(), &local_owner)
    {
        let view = rt.view();
        let owner_id = view.interner().get(owner).unwrap_or_default();
        // Rendering may perform native Dummy lookups without changing the
        // simulation's retained Dummy coordinate or its fog cache bytes.
        let cells = view
            .resolved_terrain()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        let fog_options = crate::render::shroud_buffer::FogDrawOptions {
            fog_of_war: view.session().game_options().fog_of_war,
            current_house_defeated: view
                .session()
                .current_house()
                .and_then(|house| view.houses().get(&house))
                .is_some_and(|house| house.is_defeated()),
        };
        shroud_buf.set_world_clip(map_area.map(|(x, y, w, h)| [x, y, w, h].map(|v| v as i32)));
        shroud_buf.set_alpha_shapes(
            shroud_frame
                .as_deref()
                .into_iter()
                .flat_map(|frame| frame.scene.alpha_shapes.iter().cloned()),
        );
        shroud_buf.rebuild_if_needed(
            state.renderer.gpu.device(),
            state.renderer.gpu.queue(),
            encoder,
            view.fog(),
            owner_id,
            state.match_state.input.camera_x(),
            state.match_state.input.camera_y(),
            target_width,
            target_height,
            state.renderer.batch_renderer.camera_uniform().zoom,
            cells.as_ref(),
            fog_options,
            times.radar_ms,
        );
        shroud_buf.animate_mist(state.renderer.gpu.queue(), view.session().uses_match_fog());
    }

    // One A plane feeds the world palette blitters, surface lines and A-gated
    // surface stores. Its view identity is stable until resize/map replacement;
    // sandbox uses neutral A without rebuilding or copying the live plane.
    let shroud = (!sandbox)
        .then_some(state.match_state.match_presentation.atlases().shroud_buffer())
        .flatten();
    state
        .renderer
        .batch_renderer
        .bind_shroud(state.renderer.gpu.device(), shroud);
    state.renderer.batch_renderer.bind_smooth_lightmap(
        state.renderer.gpu.device(),
        Some(&state.renderer.smooth_lightmap),
    );
    state
        .renderer
        .terrain_draw_renderer
        .set_smooth_lighting(state.renderer.smooth_lightmap.is_enabled());
    state
        .renderer
        .terrain_draw_renderer
        .bind_surface_line_a(state.renderer.gpu.device(), shroud);
    let after_shroud = render_started.map(|_| Instant::now());

    // One tactical composite per Main_Tick (`tactical_composite`): the
    // effects below step `steps` times, and every draw shows the last one,
    // with the lines that read the clock held at that composite's time.
    let chrono_holds = state
        .match_state
        .match_presentation
        .effects()
        .chrono_screen()
        .overrides_tactical_draw();
    let tactical_composite = state
        .match_state
        .match_presentation
        .effects_mut()
        .tactical_composite_mut();
    let steps = tactical_composite.begin_draw(cadence, times.radar_ms, chrono_holds);
    let clock_ms = tactical_composite.clock_ms();
    // RadarClass::Draw 653100 runs in the composite and consumes timeGetTime
    // buckets. The frame owner supplies wall time normally, or the map
    // diagnostic's recorded OS input.
    let housing_settled = state
        .match_state
        .match_presentation
        .radar_mut()
        .radar_anim_mut()
        .is_some_and(|radar| radar.tick(steps, times.radar_ms));
    if housing_settled {
        crate::app::radar_movie::end_radar_sound_loop(&mut state.audio);
    }
    // Ares DisplayCredits ages its labels in the same composite, unless the
    // chrono screen's 4F4480 interception suppresses it. Empty unless the
    // sim emitted Ares bounty text, so this runs in every game.
    if !chrono_holds {
        let credits = state
            .match_state
            .match_presentation
            .flying_credits_mut();
        for _ in 0..steps {
            credits.step();
        }
    }
    // Kratos `PrintRollingText` runs in `GScreenClass_Render_Late` (`0x4F4583`)
    // on every rendered frame, independent of the tactical composite skipped
    // by the chrono screen's `0x4F4480` interception. Lifetime still follows
    // the native frame clock; rolling and visibility checks run once per draw.
    if let Some(rt) = state.match_state.sim_runtime.runtime() {
        let damage_frame =
            crate::app::presentation::kratos_damage_text::last_completed_native_frame(
                rt.simulation.session().binary_frame(),
            );
        let sim = rt.simulation.client_world();
        let camera = [
            state.match_state.input.camera_x(),
            state.match_state.input.camera_y(),
        ];
        let zoom = state.match_state.input.zoom_level();
        let (target_width, target_height) =
            state.renderer.composition_size(state.frontend.screen);
        let bound = crate::app::presentation::kratos_damage_text::damage_text_bound(
            target_width,
            target_height,
            state.renderer.frame_scale(state.frontend.screen),
        );
        state.match_state.match_presentation.damage_text_mut().step(
            sim, damage_frame, camera, zoom, bound,
        );
    }

    let world_only_preview = state.platform.capture.world_only_preview();
    let (ui, sidebar, after_ui) = if world_only_preview {
        (
            Default::default(),
            Default::default(),
            render_started.map(|_| Instant::now()),
        )
    } else {
        // Phase 4: Prepare the minimap and build UI instances (selection, health, placement).
        build_instances::prepare_minimap(
            state.platform,
            state.renderer,
            state.frontend.screen,
            &mut state.match_state,
            rules_source,
            state.shell_rules,
            state.settings,
        );
        let ui = build_instances::build_ui_instances(
            state.platform,
            state.config,
            state.renderer,
            state.software_cursor_active,
            state.frontend.screen,
            &mut state.match_state,
            rules_source,
            state.shell_rules,
            state.process_assets,
            state.settings,
            clock_ms as u32,
            &cursor_targets,
        );
        let after_ui = render_started.map(|_| Instant::now());

        // Phase 5: Build sidebar instances, once the smooth sidebar's copies
        // follow this frame's draw scale.
        crate::app::presentation::sidebar_render::prepare_smooth_sidebar(
            state.platform,
            state.renderer,
            state.frontend,
            &mut state.match_state,
            rules_source,
            state.shell_rules,
            state.settings,
        );
        let sidebar = build_instances::build_sidebar_instances(
            state.platform,
            state.renderer,
            state.frontend.screen,
            &mut state.match_state,
            rules_source,
            state.shell_rules,
            state.strings,
            state.settings,
        );
        build_instances::update_minimap(
            state.config,
            state.renderer,
            &mut state.match_state,
            local_owner.as_deref(),
        );
        (ui, sidebar, after_ui)
    };
    // Place the drawer only once both the factory queue and client panels
    // have their frame-pixel bounds. Their paint order stays unchanged.
    crate::app::ui_modules::paint::build(
        state.renderer,
        state.frontend.screen,
        &mut state.match_state,
        rules_source,
        state.shell_rules,
        state.process_assets,
        state.strings,
    );
    crate::app::presentation::unit_panel::present(state, &cursor_targets.selected);
    let after_sidebar = render_started.map(|_| Instant::now());

    // Phase 6: Upload all instances to GPU buffer pool.
    let rendered_verdict = upload_to_gpu(state, encoder, &world, &debug, &ui, &sidebar, map_area);
    let after_upload = render_started.map(|_| Instant::now());
    state
        .match_state
        .match_presentation
        .huds_mut()
        .return_cell_body_scratch(world.cell_bodies);

    // A single immutable upload serves System body slots and the distinct
    // late5FFFA0 vector. Neither phase can rewrite another light's slot.
    let mut combat_lights = Vec::new();
    for layer in &mut world.object_layers {
        layer.light_record_base = combat_lights.len();
        combat_lights.extend_from_slice(&layer.light_records);
    }
    let persistent_light_start = combat_lights.len();
    let match_sight = state
        .match_state
        .sim_runtime
        .presentation()
        .and_then(|runtime| {
            crate::app::presentation::instances::MatchEffectSight::new(&runtime.simulation, sandbox)
        });
    {
        let presentation = &state.match_state.match_presentation;
        combat_lights.extend(
            presentation
                .effects()
                .combat_lights()
                .draw_records(&mut presentation.detail_mut())
                .into_iter()
                .filter(|draw| match_sight.is_none_or(|s| s.shows(draw.coord.x, draw.coord.y))),
        );
    }
    let persistent_lights = persistent_light_start..combat_lights.len();
    if let Some(runtime) = state.match_state.sim_runtime.presentation() {
        state.renderer.combat_light_renderer.set_spotlight_radius(
            state.renderer.gpu.queue(),
            runtime.resources.rules.general.spotlight.radius,
        );
    }
    state.renderer.combat_light_renderer.prepare(
        &state.renderer.gpu,
        &combat_lights,
        world_camera,
    );
    let after_lights = render_started.map(|_| Instant::now());
    let composition_view = state.renderer.combat_light_renderer.composition_view();
    if !world_only_preview {
        // The sidebar and its bar draw into their own surfaces at the Sidebar
        // size.
        let sidebar_frame = crate::app::presentation::sidebar_surface::sidebar_frame(
            state.platform,
            state.settings,
            state.renderer,
            state.frontend.screen,
            state.match_state.match_presentation.sidebar_layout_spec(),
        );
        let renderer = &mut state.renderer;
        let gpu = &renderer.gpu;
        if let Some(surface) = renderer.sidebar_surface.as_mut() {
            surface.set_frame(gpu.device(), gpu.queue(), sidebar_frame);
        }
        let surface = renderer.sidebar_surface.get_or_insert_with(|| {
            crate::app::presentation::sidebar_surface::SidebarSurface::new(
                gpu.device(),
                gpu.queue(),
                gpu.surface_format(),
                &renderer.batch_renderer,
                sidebar_frame,
            )
        });
        surface.write_cameras(gpu.queue(), renderer.batch_renderer.ui_camera_uniform());
        surface.prepare_packed(gpu.device(), &renderer.terrain_draw_renderer);
    }
    state.renderer.terrain_draw_renderer.prepare(
        state.renderer.gpu.device(),
        state.renderer.combat_light_renderer.composition_texture(),
        state.renderer.depth_target.view(),
        state.renderer.batch_renderer.camera_uniform(),
    );
    let effects_started = render_started.map(|_| Instant::now());

    // Tactical6D4673 -> LineTrail556D40 updates once per actual composite.
    // It reads committed Bullet coordinates even when no simulation tick ran.
    // The ring belongs to presentation and survives only until it fades or loads.
    let viewport = tactical_surface_line_viewport(
        state.platform,
        state.renderer,
        state.frontend.screen,
        state.match_state.as_view(),
        state.settings,
    );
    let armed_super_weapon = state
        .match_state
        .input
        .armed_super_weapon_type()
        .map(str::to_owned);
    let armed_building = state
        .match_state
        .input
        .armed_building_type()
        .map(str::to_owned);
    let cursor_cell = if (armed_super_weapon.is_some() || armed_building.is_some())
        && !crate::app::input::camera::cursor_outside_map(
            state.match_state.input,
            state.match_state.sim_runtime,
        )
    {
        Some(crate::app::input::camera::screen_point_to_world_cell(
            state.match_state.input,
            state.match_state.sim_runtime,
            state.match_state.input.cursor_x(),
            state.match_state.input.cursor_y(),
        ))
    } else {
        None
    };
    let sim_runtime = state.match_state.sim_runtime.presentation();
    let simulation = sim_runtime.map(|runtime| &runtime.simulation);
    let rules = sim_runtime
        .map(|runtime| &runtime.resources.rules)
        .or(state.shell_rules.rules());
    let show_power_plant_enhancer_range = rules.is_some_and(|rules| {
        rules.phobos()
            && rules.power_plant_enhancer.show_range
            && state
                .match_state
                .match_presentation
                .toggles()
                .show_power_plant_enhancer_range()
    });
    let radial_frame = state
        .match_state
        .match_presentation
        .frame(state.match_state.sim_runtime);
    let (effects, colors, toggles, detail, flying_credits) =
        state.match_state.match_presentation.effects_draw_parts_mut();
    let radials = {
        let (_, target_lines, placement_range_pulse, superweapon_range_pulse, electric_bolts) =
            effects.radial_parts_mut();
        let radials = crate::app::presentation::radial_indicators::build(
            simulation,
            radial_frame.as_deref(),
            rules,
            &cursor_targets.selected,
            armed_super_weapon.as_deref(),
            armed_building.as_deref(),
            cursor_cell,
            show_power_plant_enhancer_range,
            target_lines.unit_action_lines_enabled(),
            placement_range_pulse,
            superweapon_range_pulse,
            colors.house_color_map(),
            viewport,
            clock_ms,
            steps,
        );
        // EBolt4C2830 moves each owned bolt to its Unit's FLH before drawing it,
        // once per composite; the owner reads take no Main draw, so they run
        // ahead of the borrow.
        if steps > 0 {
            electric_bolts.follow_owners(state.match_state.sim_runtime);
        }
        radials
    };
    // Tactical6D4669 LaserDraw550240 precedes6D466E EBolt, then6D4673
    // trails, even when this composite ran no Logic. Their shared process
    // Main requests happen here once; GPU uploads only read resolved colors.
    let mut main = crate::app::process_random::process_main_draws(state.random.main());
    let sim = state
        .match_state
        .sim_runtime
        .presentation()
        .map(|runtime| runtime.view().simulation());
    let viewer = local_owner
        .as_deref()
        .and_then(|name| sim?.interner().get(name));
    let conceal_objects =
        sim.is_some_and(|sim| state.config.fog_conceals_objects(sim.session()));
    // Use the same authoritative cell visibility as object admission. The
    // shaded screen A plane can include edge blends and height projection;
    // its brightness is not a separate visibility decision.
    let effect_hidden = |x: i32, y: i32| {
        if let Some(sight) = match_sight {
            return !sight.shows(x, y);
        }
        let (rx, ry) = crate::app::presentation::instances::lepton_cell(x, y);
        conceal_objects
            && !sandbox
            && sim.is_some_and(|sim| {
                crate::app::presentation::instances::translucent_fog_conceals_cell(
                    viewer,
                    Some(sim.fog()),
                    rx,
                    ry,
                    crate::app::presentation::instances::effective_fog_of_war(sim, viewer),
                    sim.resolved_terrain(),
                )
            })
    };
    let beam_visible = |from, to: crate::sim::projectile::ProjectileCoord| {
        match_sight.map_or_else(
            || !effect_hidden(to.x, to.y),
            |sight| sight.shows_beam(from, to),
        )
    };
    // Each composite runs Tactical's order: LaserDraw550240 (6D4669) and
    // EBolt (6D466E) request process Main, then the Airstrike shades follow
    // with the action stores (6D48F1), then LineTrail556D40 (6D4673) and the
    // radiation beams. A draw that owes no composite steps none of them.
    let frame_rate = detail.frame_rate();
    let phobos = state
        .match_state
        .sim_runtime
        .presentation()
        .is_some_and(|runtime| runtime.resources.rules.phobos());
    let (
        frame_cache,
        lasers,
        electric_bolts,
        airstrike_shades,
        line_trails,
        radiation_beams,
        tactical_composite,
    ) = effects.composite_parts_mut();
    let trail_frame = frame_cache.frame(state.match_state.sim_runtime);
    for _ in 0..steps {
        lasers.composite(&mut main);
        electric_bolts.composite(viewport, bolt_palette, &mut main, |birth| {
            beam_visible(birth.from, birth.to)
        });
        airstrike_shades.step(&ui.tactical_line_calls, &main, phobos);
        line_trails.composite(
            |id| Some(sim?.projectiles().get(id)?.position()),
            |owner, [newer, older]| {
                if !conceal_objects || sandbox {
                    return true;
                }
                let Some(sim) = sim else {
                    return true;
                };
                if let (Some(bullet), Some(frame)) = (
                    owner.and_then(|id| sim.projectiles().get(id)),
                    trail_frame.as_deref(),
                ) {
                    let visible = |coord: crate::sim::projectile::ProjectileCoord| {
                        !crate::app::presentation::instances::translucent_fog_conceals_bullet(
                            sim,
                            frame,
                            bullet,
                            [coord.x, coord.y, coord.z],
                            local_owner.as_deref(),
                            viewer,
                            crate::app::presentation::instances::effective_fog_of_war(sim, viewer),
                        )
                    };
                    return visible(newer) && (match_sight.is_none() || visible(older));
                }
                beam_visible(older, newer)
            },
        );
        radiation_beams.composite(frame_rate, viewport, &main, |birth| {
            beam_visible(birth.from, birth.to)
        });
    }
    // The effects above that age or take Main draws in each composite count
    // while any is alive, shown or not; the lines and rings that read the
    // composite's clock or pulse count while drawn.
    let animated = !lasers.is_empty()
        || !electric_bolts.is_empty()
        || !line_trails.is_empty()
        || !radiation_beams.is_empty()
        || !ui.tactical_line_calls.is_empty()
        || ui.target_line_animated
        || !radials.draws.is_empty();
    // Empty unless the sim emitted Ares bounty text, so this runs in every game.
    let animated = animated || !flying_credits.is_empty();
    tactical_composite.record_contents(animated);
    let bolt_lines = electric_bolts.shown(viewport.camera);
    // Uploads consume these resolved commands and cannot take further random draws.
    let tactical_draws = crate::app::presentation::airstrike_lines::composite(
        &ui.tactical_line_calls,
        clock_ms as u32,
        airstrike_shades,
        viewport,
        |from, to| match_sight.is_none_or(|sight| sight.shows_link(from, to)),
    );
    let segments = line_trails.shown();
    let beam_draws = radiation_beams.shown(viewport.camera);
    let terrain = &mut state.renderer.terrain_draw_renderer;
    let gpu = &state.renderer.gpu;
    terrain.begin_surface_lines();
    terrain.set_surface_line_subpixel_offset(surface_line_subpixel_offset(viewport, world_camera));
    let laser_draws = lasers
        .draws()
        .filter(|draw| beam_visible(draw.from, draw.to));
    let detail_level = toggles.in_game_options().detail_level;
    let surface_effects = terrain.prepare_surface_lines(
        gpu.device(),
        gpu.queue(),
        laser_draws,
        bolt_lines
            .iter()
            .copied()
            .map(crate::render::surface_line::SurfaceDraw::Line),
        segments,
        beam_draws,
        &radials.draws,
        viewport,
        |color| {
            if matches!(color, crate::render::laser::LaserDrawColor::House(_)) {
                detail.frame_rate() >= detail.minimum_frame_rate() && detail_level != 0
            } else {
                // General550611 reads only Options.DetailLevel; its
                // explicit-color arm never queries or changes FPS policy.
                detail_level != 0
            }
        },
    );
    let tactical_lines = terrain.prepare_surface_lines(
        gpu.device(),
        gpu.queue(),
        std::iter::empty(),
        tactical_draws.iter().copied(),
        &[],
        &[],
        &[],
        viewport,
        |_| false,
    );
    for layer in &mut world.object_layers {
        layer.line_batches = layer
            .surface_draws
            .iter()
            .map(|lines| {
                terrain.prepare_surface_lines(
                    gpu.device(),
                    gpu.queue(),
                    std::iter::empty(),
                    lines.iter().copied(),
                    &[],
                    &[],
                    &[],
                    viewport,
                    |_| false,
                )
            })
            .collect();
    }
    for layer in &mut world.object_layers {
        for run in &mut layer.extras_runs {
            if let draw_plan_lowering::ObjectExtrasRun::Lines { lines, batch, .. } = run {
                *batch = terrain.prepare_surface_lines(
                    gpu.device(),
                    gpu.queue(),
                    std::iter::empty(),
                    layer.extras_lines[lines.clone()]
                        .iter()
                        .copied()
                        .map(crate::render::surface_line::SurfaceDraw::Line),
                    &[],
                    &[],
                    &[],
                    viewport,
                    |_| false,
                );
            }
        }
    }

    let ion_blasts = crate::app::presentation::ion_blasts::draws(
        state.platform,
        state.renderer,
        state.frontend.screen,
        state.match_state.as_view(),
        state.settings,
    );
    let camera_exact = [
        state.match_state.input.camera_x(),
        state.match_state.input.camera_y(),
    ];
    let ion_blast_offset = aligned_subpixel_offset(world_camera, camera_exact.map(f32::floor));
    state
        .renderer
        .terrain_draw_renderer
        .prepare_ion_blasts_with_offset(
            state.renderer.gpu.device(),
            state.renderer.gpu.queue(),
            &ion_blasts,
            world_camera.zoom,
            ion_blast_offset,
        );
    let after_effects = render_started.map(|_| Instant::now());
    #[cfg(feature = "perf")]
    let encoding_cpu = crate::app::diagnostics::perf_recorder::CpuStart::now();

    // Phase 7: Dispatch draw calls in render order.
    draw_passes::dispatch_draw_passes(
        state.platform,
        state.renderer,
        state.shell_art,
        state.frontend.screen,
        &mut state.match_state,
        rules_source,
        state.shell_rules,
        state.process_assets,
        state.settings,
        encoder,
        &composition_view,
        &draw_passes::DrawPassData {
            cell_body_draws: &world.cell_body_draws,
            terrain: &world.terrain.normal,
            smudge: &world.smudge,
            smudge_cuts: &world.smudge_cuts,
            smudge_pages: &world.smudge_pages,
            bridge_shadows: &world.bridge_body_shadow,
            projected_bridge_shadow_count: world.projected_bridge_shadow_count,
            object_layers: &world.object_layers,
            fogged_objects: &world.fogged_objects,
            building_status_text: &world.building_status_text,
            building_range_shape: ui.building_range_shape.as_deref(),
            surface_effects,
            tactical_lines,
            persistent_lights,
            sidebar_unavailable: &sidebar.unavailable,
            sidebar_flash: &sidebar.flash,
            sidebar_gclock: &sidebar.gclock,
            minimap: &sidebar.minimap,
            viewport_rect: &sidebar.viewport_rect,
            smooth_chrome: sidebar.smooth_chrome,
            smooth_command_bar: sidebar.smooth_command_bar,
            module_field_sheets: &world.module_field.sheet_runs,
        },
        prepare_surrender,
        draw_surrender,
    );
    let finished = render_started.map(|_| Instant::now());
    #[cfg(feature = "perf")]
    let encoding_cpu = encoding_cpu.elapsed();
    // The bounded submissions made while recording belong to the hand-off;
    // the frame owner adds its final submission and present.
    let submitted = state.renderer.terrain_draw_renderer.frame_submit_time();
    {
        let renderer = &mut state.renderer;
        renderer.pass_log.note(
            &renderer.gpu,
            &mut renderer.performance_overlay,
            renderer.terrain_draw_renderer.closed_passes(),
            renderer.terrain_draw_renderer.submissions(),
            render_started
                .zip(finished)
                .map(|(started, finished)| finished.duration_since(started)),
        );
    }
    let phases = render_started.map(|render_started| RenderPhases {
        snapshot: after_snapshot.unwrap().duration_since(render_started),
        terrain: world.spans.terrain,
        objects: world.spans.objects,
        world: after_world
            .unwrap()
            .duration_since(phase1_started.unwrap())
            .saturating_sub(world.spans.terrain + world.spans.objects),
        debug: after_debug.unwrap().duration_since(after_world.unwrap()),
        shroud: after_shroud.unwrap().duration_since(after_debug.unwrap()),
        ui: after_ui.unwrap().duration_since(after_shroud.unwrap()),
        sidebar: after_sidebar.unwrap().duration_since(after_ui.unwrap()),
        upload: after_upload.unwrap().duration_since(after_sidebar.unwrap()),
        lights: after_lights.unwrap().duration_since(after_upload.unwrap()),
        effects: after_effects
            .unwrap()
            .duration_since(effects_started.unwrap()),
        draw_calls: finished
            .unwrap()
            .duration_since(after_effects.unwrap())
            .saturating_sub(submitted),
        handoff: submitted,
        other: phase1_started
            .unwrap()
            .duration_since(after_snapshot.unwrap())
            + effects_started
                .unwrap()
                .duration_since(after_lights.unwrap()),
    });
    #[cfg(feature = "perf")]
    let perf_stats = {
        let packed = state.renderer.terrain_draw_renderer.packed_frame_stats();
        RenderPerfStats {
            picture_cpu: None,
            world_cpu,
            encoding_cpu,
            acquire: crate::util::time::Duration::ZERO,
            handoff_wait: crate::util::time::Duration::ZERO,
            object_plans: world.object_plans,
            display_effects: world.display_effects,
            render_particles: world.particle_build.build_time,
            particles_drawn: world.particle_build.particles_drawn,
            translucent_particles_drawn: world.particle_build.translucent_particles_drawn,
            render_passes: state.renderer.terrain_draw_renderer.closed_passes(),
            render_submissions: state.renderer.terrain_draw_renderer.submissions() + 1,
            packed_stages: packed.stages,
            packed_waves: packed.waves,
            packed_passes: packed.passes,
            packed_pieces: packed.pieces,
        }
    };
    state
        .match_state
        .match_presentation
        .huds_mut()
        .return_terrain_scratch(std::mem::take(&mut world.terrain));
    Ok(GameRenderOutput {
        instance_counts: sidebar.emitted_instance_counts(),
        sidebar_view_revision: sidebar.view_revision,
        rendered_verdict,
        times,
        particle_draws: world.particle_draws,
        phases,
        #[cfg(feature = "perf")]
        perf_stats,
        software_cursor: ui.software_cursor_draw,
    })
}

/// Upload the Z buffer's row 0, the tactical view's top, and the rows the Z
/// seed has panned with this frame's view, before any world instance takes
/// them. Shader row coordinates are unscaled world pixels; scissor uses
/// target pixels. Native zoom1 is exact, and scaled views preserve that unit
/// frame.
fn update_native_z_origin(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
) {
    let (_, y, width, height) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let zoom = match_state.input.zoom_level();
    let origin_y = (y as f32 / zoom).floor();
    let camera = renderer.batch_renderer.camera_uniform().camera_pos;
    let pan = renderer.native_z_seed.frame([
        camera[0] as i32,
        (camera[1] + origin_y) as i32,
        (width as f32 / zoom) as i32,
        (height as f32 / zoom) as i32,
    ]);
    renderer
        .batch_renderer
        .update_native_z_origin(renderer.gpu.queue(), origin_y, pan);
}

/// The tactical surface object-layer DSurface stores address: logical
/// (unzoomed) pixels from the floored camera, clipped to the tactical rect.
///
/// Its camera is the world point at the battlefield's corner, as gamemd's
/// tactical position is: the surface-line owners project to client points
/// from it and add the clip's corner for the surface point. The stored camera
/// is the frame corner's, so it comes in by the battlefield's corner.
///
/// The line and wave stores take their depth from the surface row less the
/// clip's row, on top of this origin (`4BEF03`). A sprite's depth goes by its
/// row in the battlefield, so the origin carries the clip's row twice and a
/// line keeps its depth against the objects wherever a layout puts the
/// battlefield. The original's clip starts at row 0. Its seed is the panned
/// one (`native_z::ZSeed`).
///
/// The logical pixels are world pixels, the frame's divided by the wheel
/// zoom. The battlefield is drawn at the window's pixels
/// (`docs/en/zoom-one-pass.md`), each logical pixel a block of the world
/// camera's zoom (the wheel zoom times the Options scale), so the viewport
/// takes the camera's zoom (the stores' zoom mode, 1 at the original's).
pub(crate) fn tactical_surface_line_viewport(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
) -> crate::render::surface_line::SurfaceLineViewport {
    let z = match_state.input.zoom_level();
    let (x, y, w, h) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let mut clip = [x, y, w, h].map(|v| (v as f32 / z) as i32);
    let camera = surface_line_camera(
        [match_state.input.camera_x(), match_state.input.camera_y()],
        [x, y, w, h],
        z,
    );
    let world_camera = renderer.batch_renderer.camera_uniform();
    if world_camera.zoom > 1.0 {
        let origin = [(camera[0] - clip[0]) as f32, (camera[1] - clip[1]) as f32];
        let offset = aligned_subpixel_offset(world_camera, origin);
        clip[2] += ((-offset[0]).max(0.0) / world_camera.zoom).ceil() as i32;
        clip[3] += ((-offset[1]).max(0.0) / world_camera.zoom).ceil() as i32;
    }
    crate::render::surface_line::SurfaceLineViewport {
        camera,
        clip,
        z_origin_y: (2 * clip[1]).wrapping_sub(renderer.native_z_seed.pan()),
        // The wheel zoom times the Options scale (`render_game`).
        zoom: world_camera.zoom,
    }
}

/// The camera the surface-line owners project from: the floored world point
/// at the battlefield's corner. `camera` is the stored one, the frame
/// corner's; `tactical` is the battlefield in frame pixels.
pub(crate) fn surface_line_camera(camera: [f32; 2], tactical: [u32; 4], zoom: f32) -> [i32; 2] {
    [
        camera[0] + tactical[0] as f32 / zoom,
        camera[1] + tactical[1] as f32 / zoom,
    ]
    .map(|v| v.floor() as i32)
}

/// Target-pixel shift aligning a pass whose logical coordinates are relative to
/// integer `origin` (typically a floored camera) with `world_camera`'s exact
/// projected lattice `(world - world_camera.camera_pos) * zoom + subpixel_offset`.
/// Zero when `world_camera.zoom <= 1.0`.
pub(crate) fn aligned_subpixel_offset(
    world_camera: crate::render::batch::CameraUniform,
    origin: [f32; 2],
) -> [f32; 2] {
    if world_camera.zoom > 1.0 {
        [
            (origin[0] - world_camera.camera_pos[0]) * world_camera.zoom
                + world_camera.subpixel_offset[0],
            (origin[1] - world_camera.camera_pos[1]) * world_camera.zoom
                + world_camera.subpixel_offset[1],
        ]
    } else {
        [0.0, 0.0]
    }
}

/// Target-pixel shift aligning floored surface-line logical coordinates
/// (`viewport.camera - viewport.clip[0..2]`) with the zoomed world camera.
fn surface_line_subpixel_offset(
    viewport: crate::render::surface_line::SurfaceLineViewport,
    world_camera: crate::render::batch::CameraUniform,
) -> [f32; 2] {
    let origin = [
        (viewport.camera[0] - viewport.clip[0]) as f32,
        (viewport.camera[1] - viewport.clip[1]) as f32,
    ];
    aligned_subpixel_offset(world_camera, origin)
}

/// Cover the space outside the playable rectangle even for observers and
/// fully revealed maps. These four bands use the terrain's world projection,
/// so they meet its edges at fractional wheel and UI scales too.
fn map_border(
    view: crate::app::presentation::target_lines::TacticalViewport,
    (x, y, w, h): (f32, f32, f32, f32),
) -> Vec<crate::render::batch::SpriteInstance> {
    let [left, top] = view.camera.map(|v| v as f32);
    let right = left + view.clip[2] as f32;
    let bottom = top + view.clip[3] as f32;
    let x0 = x.clamp(left, right);
    let y0 = y.clamp(top, bottom);
    let x1 = (x + w).clamp(x0, right);
    let y1 = (y + h).clamp(y0, bottom);
    let mut bands = Vec::new();
    for [l, t, r, b] in [
        [left, top, right, y0],
        [left, y1, right, bottom],
        [left, y0, x0, y1],
        [x1, y0, right, y1],
    ] {
        if l < r && t < b {
            bands.push(crate::render::batch::SpriteInstance {
                position: [l, t],
                size: [r - l, b - t],
                uv_size: [1.0; 2],
                tint: [0.0; 3],
                alpha: 1.0,
                ..Default::default()
            });
        }
    }
    bands
}

#[cfg(all(test, tests_app_presentation_render))]
#[test]
fn map_border_covers_only_the_space_outside_the_playfield() {
    let view = tactical_world_viewport([-125., -60.], [25, 10, 300, 180]);
    for (x, y, w, h) in [
        (-100., -50., 300., 180.),
        (-150., -100., 500., 380.),
        (-90., -40., 260., 130.),
        (-120., 0., 200., 300.),
        (250., 0., 100., 100.),
    ] {
        let bands = map_border(view, (x, y, w, h));
        assert!(bands.len() <= 4);
        for band in &bands {
            assert_eq!(band.tint, [0.0; 3]);
            assert_eq!(band.alpha, 1.);
        }
        for row in -50..130 {
            for col in -100..200 {
                let (px, py) = (col as f32, row as f32);
                let covered = bands
                    .iter()
                    .filter(|band| {
                        let [l, t] = band.position;
                        px >= l && px < l + band.size[0] && py >= t && py < t + band.size[1]
                    })
                    .count();
                assert_eq!(
                    covered,
                    usize::from(px < x || px >= x + w || py < y || py >= y + h)
                );
            }
        }
    }
}

#[cfg(all(test, tests_app_presentation_render))]
#[test]
fn aligned_subpixel_offset_locks_floored_passes_to_world_camera() {
    use bytemuck::Zeroable;
    let world = 350.0_f32;
    for zoom in [1.03_f32, 1.5, 1.6, 2.0, 3.03, 4.0] {
        for cam in [300.0_f32, 300.25, 300.49, 300.51, 300.75, 300.99, 301.01] {
            let rounded = cam.round() + 0.0;
            let sub = crate::render::batch::camera_subpixel_offset([cam, 0.0], [rounded, 0.0], zoom);
            let world_camera = crate::render::batch::CameraUniform {
                camera_pos: [rounded, 0.0],
                zoom,
                subpixel_offset: sub,
                ..crate::render::batch::CameraUniform::zeroed()
            };
            let floored = cam.floor();
            let [aligned, _] = aligned_subpixel_offset(world_camera, [floored, 0.0]);
            let world_target = (world - rounded) * zoom + sub[0];
            let floored_target = (world - floored) * zoom + aligned;
            assert!(
                (world_target - floored_target).abs() < 1e-4,
                "zoom={zoom} cam={cam}: world={world_target} vs floored={floored_target}"
            );
        }
    }
}

#[cfg(all(test, tests_app_presentation_render))]
#[test]
fn map_border_with_subpixel_margin_covers_shifted_viewport_edges() {
    // At zoom 4 with subpixel_offset = +2 or -2, expanding the world view
    // covers target pixels [0, target_w) with zero unmasked edge slivers.
    for sub in [-2.0_f32, 2.0] {
        let base = tactical_world_viewport([100.0, 50.0], [0, 0, 200, 100]);
        let view = build_instances::expand_tactical_view_for_subpixel(base, [sub, sub]);
        // Playfield starts inside the view so left/top/right/bottom border bands exist.
        let bands = map_border(view, (120.0, 60.0, 160.0, 80.0));
        let zoom = 4.0_f32;
        let shift = 1.0 / 64.0;
        let covers_target = |tx: f32, ty: f32| {
            bands.iter().any(|band| {
                let x0 = (band.position[0] - 100.0) * zoom + shift + sub;
                let y0 = (band.position[1] - 50.0) * zoom + shift + sub;
                let x1 = (band.position[0] + band.size[0] - 100.0) * zoom + shift + sub;
                let y1 = (band.position[1] + band.size[1] - 50.0) * zoom + shift + sub;
                tx + 0.5 >= x0 && tx + 0.5 < x1 && ty + 0.5 >= y0 && ty + 0.5 < y1
            })
        };
        assert!(covers_target(0.0, 0.0), "top-left corner uncovered for sub={sub}");
        assert!(covers_target(799.0, 399.0), "bottom-right corner uncovered for sub={sub}");
    }
}

/// Upload all per-frame instance vectors to the GPU buffer pool.
///
/// The pool reuses GPU buffers across frames to avoid per-frame allocation.
/// Buffer names here must match the keys used in `draw_passes::dispatch_draw_passes`.
fn upload_to_gpu(
    state: &mut GameRenderCtx<'_>,
    encoder: &mut wgpu::CommandEncoder,
    world: &WorldInstances,
    debug: &DebugInstances,
    ui: &UiInstances,
    sidebar: &SidebarInstances,
    map_area: Option<(f32, f32, f32, f32)>,
) -> Option<crate::sim::house_state::HouseOutcomeKind> {
    // A zoomed match draws the battlefield's screen-fixed text below, with
    // the boxes and frames behind it, at the window's pixels
    // (`window_ui`): its producers lay out in the frame and emit for the
    // window.
    let rules_source = state.frontend.rules_source;
    let window_raster = crate::app::presentation::window_ui::battlefield_raster(
        state.renderer,
        state.frontend.screen,
        state.match_state.as_view(),
    );
    let frame_raster = state
        .renderer
        .bit_font
        .set_raster(window_raster.unwrap_or(crate::render::bit_font::TextRaster::NATIVE));

    // A5 chat/system message lines (GAME.FNT atlas) — chat draws before the
    // tooltip (O10). Prepare once: nonsilent TextLabel72A4A0 advances its
    // raw-wall reveal and requests typing audio once per successful paint.
    // Keep the row's existing opaque black background behind its glyphs.
    // Android posts its one-shot touch-to-chat line first.
    #[cfg(target_os = "android")]
    if *state.frontend.screen == crate::ui::game_screen::GameScreen::InGame {
        let session_mode = state.match_state.session_mode();
        let settings_dir = state
            .config
            .game_config()
            .map(|config| config.paths.settings_dir().to_path_buf());
        let mut ctx = state.match_state.message_ctx_match_rules(
            state.platform,
            state.renderer,
            state.diag,
            state.frontend,
            state.settings,
        );
        crate::app::input::messages::maybe_post_chat_hint(
            &mut ctx,
            session_mode,
            settings_dir.as_deref(),
        );
    }
    let mut sounds = UiSounds::default();
    let wall_ms = state
        .match_state
        .match_diagnostics
        .presentation_now_ms(state.diag, state.match_state.sim_runtime) as u32;
    crate::app::input::messages::advance_messages(
        state.match_state.messages,
        state.frontend.screen,
        wall_ms,
        &mut sounds,
    );
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            rules_source,
            state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
    let show_messages = crate::app::presentation::field_parts::shows(
        state.match_state.match_presentation,
        crate::ui::field_layout::FieldPart::Messages,
    );
    let mut message_hud = state
        .match_state
        .match_presentation
        .huds_mut()
        .take_message_hud();
    // The experimental chat box sits at the battlefield's bottom left. It
    // takes typing in a network match, and online it can add buddies.
    if state.match_state.messages.chat_box_on() {
        let can_type = state.match_state.session_mode().is_network();
        let online_buddies = state.frontend.online_buddies;
        state
            .match_state
            .messages
            .chat_box_mut()
            .set_modes(can_type, online_buddies);
    }
    let chat_box_scene = state.match_state.messages.chat_box_on().then(|| {
        let (x, y, w, h) = crate::app::input::camera::tactical_viewport_px(
            state.platform,
            state.renderer,
            state.frontend.screen,
            state.match_state.match_presentation.sidebar_layout_spec(),
            state.settings,
        );
        crate::app::presentation::messages_render::ChatBoxScene {
            chat_box: state.match_state.messages.chat_box(),
            tactical: crate::ui::chat_box::BoxRect::new(x as i32, y as i32, w as i32, h as i32),
            owns_edit: state.match_state.messages.box_owns_edit(),
            now_ms: state
                .match_state
                .match_diagnostics
                .presentation_now_ms(state.diag, state.match_state.sim_runtime),
        }
    });
    let (mut message_fill, mut message_text, chat_box_drawn) =
        crate::app::presentation::messages_render::build_message_instances(
            &state.platform.ime,
            &state.renderer.bit_font,
            state.frontend.screen,
            state.match_state.messages.list(),
            show_messages,
            [state.match_state.input.camera_x(), state.match_state.input.camera_y()],
            chat_box_scene,
            &mut message_hud,
        );
    match chat_box_drawn {
        Some(drawn) => {
            let chat_box = state.match_state.messages.chat_box_mut();
            chat_box.set_rows(drawn.counted.key, &drawn.counted.rows);
            chat_box.set_drawn(drawn.layout, drawn.names);
        }
        None => state.match_state.messages.chat_box_mut().clear_drawn(),
    }
    state
        .match_state
        .match_presentation
        .huds_mut()
        .return_message_hud(message_hud);
    if *state.frontend.screen == GameScreen::InGame
        && let Some(time) = state.match_state.match_diagnostics.replay_time()
        && let Some(bar) = state.match_state.match_diagnostics.replay_bar(
            crate::app::input::camera::tactical_viewport_px(
                state.platform, state.renderer, state.frontend.screen,
                state.match_state.match_presentation.sidebar_layout_spec(), state.settings,
            ),
            state.renderer.bit_font.cell_height() as i32,
        )
    {
        let mut names = Vec::new();
        if let Some(runtime) = state.match_state.sim_runtime.presentation() {
            let sources = crate::app::match_protocol::house_ui::HouseUiSources::new(
                state.match_state.match_presentation.house_color_map(),
                state.match_state.sim_runtime.rules(),
                state.strings.table(),
                "Computer",
            );
            let sim = &runtime.simulation;
            for (owner, name) in state.match_state.match_diagnostics.controller_names() {
                if let Some(id) = sim.interner().get(owner) {
                    names.push((name.as_str(), sources.text_rgb(sim, id)));
                }
            }
        }
        replay_hud::draw(
            bar, time, &state.renderer.bit_font,
            [state.match_state.input.camera_x(), state.match_state.input.camera_y()],
            &names, &mut message_fill, &mut message_text,
        );
    }
    let verdict =
        crate::app::presentation::outcome_banner::visible_verdict(state.match_state.as_view());
    let mut banner_huds = state
        .match_state
        .match_presentation
        .huds_mut()
        .take_outcome_banner_huds();
    let (mut outcome_shape, mut outcome_text) = match verdict {
        Some(kind) => crate::app::presentation::outcome_banner::instances(
            state.platform,
            state.renderer,
            state.frontend.screen,
            state.match_state.as_view(),
            state.strings,
            state.settings,
            kind,
            &mut banner_huds,
        ),
        None => {
            banner_huds.clear();
            Default::default()
        }
    };
    state
        .match_state
        .match_presentation
        .huds_mut()
        .return_outcome_banner_huds(banner_huds);
    let rendered_verdict =
        verdict.filter(|_| !outcome_shape.is_empty() || !outcome_text.is_empty());

    // A4 in-game tooltip: built before the pool borrow (it reads &AppState);
    // fill (darken texture) + text (GAME.FNT atlas), drawn after the chat
    // overlay and before the software cursor (O10).
    let mut tooltip_hud = state
        .match_state
        .match_presentation
        .huds_mut()
        .take_tooltip_hud();
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let (mut tooltip_fill, mut tooltip_border, mut tooltip_text, tooltip_sticky) =
        crate::app::input::tooltips::build_tooltip_instances(
            state.renderer,
            state.frontend.screen,
            state.match_state.as_view(),
            rules,
            &mut tooltip_hud,
        );
    if state
        .match_state
        .match_presentation
        .unit_panel()
        .over_controls(
            state.match_state.input.cursor_x(),
            state.match_state.input.cursor_y(),
        )
    {
        tooltip_fill.clear();
        tooltip_border.clear();
        tooltip_text.clear();
    }
    if let Some([w, h]) = tooltip_sticky {
        state
            .match_state
            .match_presentation
            .tooltips_mut()
            .record_sticky_size(w, h);
    }
    state
        .match_state
        .match_presentation
        .huds_mut()
        .return_tooltip_hud(tooltip_hud);
    // The layout edit mode's outlines and names share the tooltip's lanes:
    // over the whole frame, sidebar included.
    {
        let mut edit_hud = state
            .match_state
            .match_presentation
            .huds_mut()
            .take_layout_edit_hud();
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let (fills, borders, texts) = crate::app::input::layout_edit::instances(
            state.platform,
            state.renderer,
            state.frontend,
            state.match_state.as_view(),
            rules,
            state.strings,
            state.settings,
            &mut edit_hud,
        );
        state
            .match_state
            .match_presentation
            .huds_mut()
            .return_layout_edit_hud(edit_hud);
        tooltip_fill.extend(fills);
        tooltip_border.extend(borders);
        tooltip_text.extend(texts);
    }

    // TacticalClass::Draw's timer lines, which follow the PixelFX sparkles:
    // their step (the Supers' blinks, the dock's rows and hit areas) runs
    // first, then the drawing reads it.
    crate::app::presentation::super_timers::update_super_timers(
        state.platform,
        state.renderer,
        state.diag,
        state.frontend.screen,
        &mut state.match_state,
        rules_source,
        state.shell_rules,
        state.strings,
        state.settings,
    );
    let mut timer_hud = state
        .match_state
        .match_presentation
        .huds_mut()
        .take_super_timer_hud();
    let (mut super_timer_fill, mut super_timer_text) =
        crate::app::presentation::super_timers::build_super_timer_instances(
            state.platform,
            state.renderer,
            state.frontend.screen,
            state.match_state.as_view(),
            state.settings,
            &mut timer_hud,
        );
    state
        .match_state
        .match_presentation
        .huds_mut()
        .return_super_timer_hud(timer_hud);
    // Ares' release note and FPS counter follow the timer lines (hook
    // 0x6D4B25) in their lanes: black boxes, then text.
    {
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let (boxes, texts) = crate::app::presentation::ares_tactical_text::build_instances(
            state.platform,
            state.renderer,
            state.frontend.screen,
            state.match_state.as_view(),
            rules,
            state.strings,
            state.settings,
        );
        super_timer_fill.extend(boxes);
        super_timer_text.extend(texts);
    }
    // The buttons and texts the side's layout adds over the battlefield
    // share the timers' lanes: white boxes, then text, inside its clip.
    {
        let side_text = state
            .match_state
            .match_presentation
            .sidebar_layout_spec()
            .side_text;
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let placed = crate::app::presentation::layout_parts::placed(
            state.platform,
            state.renderer,
            state.frontend.screen,
            state.match_state.as_view(),
            rules,
            state.strings,
            state.settings,
        );
        let layout_parts = &mut state
            .match_state
            .match_presentation
            .huds_mut()
            .added_part_huds_mut()
            .field;
        layout_parts.draw(
            &placed,
            crate::render::sidebar_text::native_outline_from(side_text),
            [
                state.match_state.input.camera_x(),
                state.match_state.input.camera_y(),
            ],
            &state.renderer.bit_font,
        );
        super_timer_fill.extend_from_slice(layout_parts.boxes());
        super_timer_text.extend_from_slice(layout_parts.texts());
    }

    state.renderer.bit_font.set_raster(frame_raster);
    // A subscribed whole-map viewer draws the battlefield alone
    // (`telemetry_map_view`): its picture must carry no screen-anchored UI.
    #[cfg(feature = "telemetry-dashboard")]
    let map_picture = state.diag.map_view.is_active();
    #[cfg(not(feature = "telemetry-dashboard"))]
    let map_picture = false;
    // These layers are anchored to the screen, not the world: the picture
    // would otherwise carry the same banner, message row and timers at its
    // centre. Normal matches never set this flag, so their UI is unchanged.
    if map_picture {
        message_fill.clear();
        message_text.clear();
        outcome_shape.clear();
        outcome_text.clear();
        tooltip_fill.clear();
        tooltip_border.clear();
        tooltip_text.clear();
        super_timer_fill.clear();
        super_timer_text.clear();
    }
    // The experimental bars over the battlefield are screen-anchored too:
    // the left support powers bar (`left_sw_*`) and the per-factory bar
    // (`per_factory_*`) upload nothing for a whole-map picture.
    let no_left_sw_bar = crate::app::presentation::left_sw_bar::LeftSwBarInstances::default();
    let no_per_factory_bar =
        crate::app::presentation::per_factory_bar::PerFactoryBarInstances::default();
    let (left_sw_bar, per_factory_bar) = if map_picture {
        (&no_left_sw_bar, &no_per_factory_bar)
    } else {
        (&sidebar.left_sw_bar, &sidebar.per_factory)
    };
    let [
        message_fill,
        tooltip_fill,
        tooltip_border,
        super_timer_fill,
    ] = [
        message_fill,
        tooltip_fill,
        tooltip_border,
        super_timer_fill,
    ]
    .map(|quads| match window_raster {
        Some(raster) => quads.into_iter().map(|quad| raster.quad(quad)).collect(),
        None => quads,
    });
    // The software cursor follows them into the window, last. A whole-map
    // picture carries no cursor: it would sit at the map's centre in every
    // published frame.
    let software_cursor: std::borrow::Cow<'_, [crate::render::batch::SpriteInstance]> =
        if map_picture {
            Vec::new().into()
        } else {
            match crate::app::presentation::window_ui::zoom_raster(
                state.renderer,
                state.frontend.screen,
                state.match_state.input,
            ) {
                Some(raster) => ui
                    .software_cursor
                    .iter()
                    .map(|quad| raster.quad(*quad))
                    .collect(),
                None => ui.software_cursor.as_slice().into(),
            }
        };

    // Beacon label boxes share the map label camera with their glyphs.
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let (beacon_label_fill, beacon_label_outline, beacon_label_text) =
        crate::app::presentation::beacon_labels::instances(
            state.platform,
            state.renderer,
            state.diag,
            state.frontend.screen,
            state.match_state.as_view(),
            rules,
            state.settings,
        );
    let teammate_cursors =
        crate::app::presentation::teammate_cursor_marks::instances(
            &state.renderer.bit_font,
            state.match_state.as_view(),
            rules,
            state.settings,
            crate::app::match_runtime::frame_pacer::wall_clock_ms(),
        );

    // Ares DisplayCredits' labels draw when Ares plays, the answer under
    // which the sim pays a bounty (`sim::combat::record_kill`).
    let ares = crate::app::shell_rules::active_rules(
        rules_source,
        state.shell_rules,
        state.match_state.sim_runtime.rules(),
    )
    .is_some_and(|rules| rules.ares());
    let bounty_text = if ares {
        let presentation = &*state.match_state.match_presentation;
        if presentation.effects().chrono_screen().overrides_tactical_draw() {
            Vec::new()
        } else {
            let (left, top, width, height) = crate::app::input::camera::tactical_viewport_px(
                state.platform,
                state.renderer,
                state.frontend.screen,
                state.match_state.match_presentation.sidebar_layout_spec(),
                state.settings,
            );
            presentation.flying_credits().build_instances(
                &state.renderer.bit_font,
                [
                    state.match_state.input.camera_x(),
                    state.match_state.input.camera_y(),
                ],
                state.match_state.input.zoom_level(),
                [left, top, width, height],
            )
        }
    } else {
        Vec::new()
    };

    // The sidebar's streams scroll with the UI camera, and its text with it
    // unless a raster already placed that on the surface.
    let ui_camera = state.renderer.batch_renderer.ui_camera_uniform().camera_pos;
    let text_camera = if matches!(
        crate::app::presentation::window_ui::sidebar_column_text(
            state.platform,
            state.renderer,
            state.frontend.screen,
            state.match_state.as_view(),
            state.settings
        ),
        crate::app::presentation::sidebar_surface::ColumnText::Surface(Some(_))
    ) {
        [0.0; 2]
    } else {
        ui_camera
    };

    let kratos_damage_text = if map_picture
        || !crate::app::shell_rules::active_rules(
            rules_source,
            state.shell_rules,
            state.match_state.sim_runtime.rules(),
        )
        .is_some_and(|rules| rules.kratos())
    {
        crate::app::presentation::kratos_damage_text::DamageTextInstances::default()
    } else {
        let (target_width, target_height) = state.renderer.composition_size(state.frontend.screen);
        let bound = crate::app::presentation::kratos_damage_text::damage_text_bound(
            target_width,
            target_height,
            state.renderer.frame_scale(state.frontend.screen),
        );
        let presentation = &*state.match_state.match_presentation;
        presentation.damage_text().build_instances(
            &state.renderer.bit_font,
            presentation.atlases().selection_overlay(),
            [
                state.match_state.input.camera_x(),
                state.match_state.input.camera_y(),
            ],
            state.match_state.input.zoom_level(),
            bound,
            ui_camera,
        )
    };

    let border = map_area.map_or_else(Vec::new, |area| {
        let view = tactical_world_view(
            state.platform,
            state.renderer,
            state.frontend.screen,
            state.match_state.as_view(),
            state.settings,
        );
        map_border(view, area)
    });

    // Recorded ahead of every pass that draws them (`InstanceBufferPool::
    // record_uploads`).
    let renderer = &mut state.renderer;
    let mut pool = renderer
        .instance_pool
        .record_uploads(renderer.gpu.device(), encoder);

    // Debug overlays
    pool.upload("debug_pathgrid", &debug.pathgrid);
    pool.upload("debug_cell_grid", &debug.cell_grid);
    pool.upload("debug_path", &debug.path);
    pool.upload("debug_foot_stroke", &debug.foot_stroke);
    pool.upload("debug_foot_nodes", &debug.foot_nodes);
    pool.upload("debug_foot_text", &debug.foot_text);
    pool.upload("debug_heightmap", &debug.heightmap);

    // Terrain + overlays
    pool.upload("terrain", &world.terrain.normal);
    pool.upload("cell_body", &world.cell_bodies);
    pool.upload(
        "building_status_text",
        &world.building_status_text.instances,
    );
    pool.upload("fogged_objects", &world.fogged_objects.instances);
    pool.upload_voxel_tables(&renderer.batch_renderer, renderer.unit_frame.voxel_tables());
    for (layer, objects) in world.object_layers.iter().enumerate() {
        pool.upload_page("object_layer", layer, &objects.instances);
        pool.upload_page("object_extras", layer, &objects.extras_instances);
    }
    pool.upload("overlay_bridge_body_shadow", &world.bridge_body_shadow);
    // Smudges: drawn inside the terrain layer, before the cell bodies,
    // matching the native per-cell tile-then-smudge dispatch.
    pool.upload("smudge", &world.smudge);

    // Residual effects keep their existing uploads and pass ownership.
    pool.upload("cell_sparkles", &world.cell_sparkles);
    pool.upload("map_border", &border);
    pool.upload("module_field_fill", &world.module_field.fills);
    pool.upload("module_field_art", &world.module_field.pictures);
    pool.upload("module_field_sheets", &world.module_field.sheet_pictures);
    pool.upload("module_field_text", &world.module_field.text);
    // The parts' pictures come from the sidebar's atlas and zoom with the frame.
    pool.upload(
        "layout_field_art",
        state
            .match_state
            .match_presentation
            .huds()
            .added_part_huds()
            .field
            .pictures(),
    );
    pool.upload("super_timer_fill", &super_timer_fill);
    pool.upload("super_timer_text", &super_timer_text);
    if ares {
        pool.upload("bounty_text", &bounty_text);
    }
    pool.upload("damage_text", &kratos_damage_text.text);
    for (name, instances) in &kratos_damage_text.shapes {
        pool.upload_named(name, instances);
    }

    // UI overlays
    pool.upload("ice_charge_clocks", &ui.ice_charge_clocks);
    for (house, beacons) in ui.beacons.iter().enumerate() {
        pool.upload_page("beacons", house, beacons);
    }
    pool.upload("beacon_label_fill", &beacon_label_fill);
    pool.upload("beacon_label_outline", &beacon_label_outline);
    pool.upload("beacon_label_text", &beacon_label_text);
    pool.upload("teammate_cursor_arrows", &teammate_cursors.arrows);
    pool.upload("teammate_cursor_fill", &teammate_cursors.fills);
    pool.upload("teammate_cursor_border", &teammate_cursors.borders);
    pool.upload("teammate_cursor_names", &teammate_cursors.names);
    pool.upload("drag", ui.drag.as_slice().as_flattened());
    pool.upload("ground_marks", &ui.ground_marks);
    pool.upload_strokes("ground_strokes", &ui.ground_strokes);
    pool.upload("software_cursor", &software_cursor);
    pool.upload("placement", &ui.placement);
    pool.upload_strokes("building_range_lines", &ui.building_range_lines);
    pool.upload("building_range_shapes", &ui.building_range_shapes);
    pool.upload("placement_ghost", &ui.placement_ghost);
    pool.upload_strokes("factory_rally_first", &ui.factory_rally_first);
    pool.upload_strokes("target_lines", &ui.target_line);
    pool.upload_strokes("factory_rally_second", &ui.factory_rally_second);

    // Sidebar + minimap
    pool.upload_following("minimap", &sidebar.minimap, ui_camera);
    pool.upload_following("viewport_rect", &sidebar.viewport_rect, ui_camera);
    pool.upload_following(
        "radar_content_boundary",
        &sidebar.content_boundary,
        ui_camera,
    );
    pool.upload_following("sidebar_chrome", &sidebar.chrome, ui_camera);
    pool.upload_following("command_bar", &sidebar.command_bar, ui_camera);
    pool.upload_following("radar_anim", &sidebar.radar_anim, ui_camera);
    pool.upload_following("sidebar_cameo", &sidebar.cameo, ui_camera);
    pool.upload_following("sidebar_cameo_hover", &sidebar.cameo_hover, ui_camera);
    pool.upload_following("sidebar_unavailable", &sidebar.unavailable, ui_camera);
    pool.upload_following("sidebar_flash", &sidebar.flash, ui_camera);
    pool.upload_following("sidebar_gclock", &sidebar.gclock, ui_camera);
    pool.upload_following("sidebar_queue_overlay", &sidebar.queue_overlay, ui_camera);
    pool.upload_following("sidebar_queue_text", &sidebar.queue_text, text_camera);
    pool.upload_following("sidebar_label_overlay", &sidebar.label_overlay, ui_camera);
    pool.upload_following("sidebar_label_text", &sidebar.label_text, text_camera);
    pool.upload_following("sidebar_cameo_overlay", &sidebar.cameo_overlay, ui_camera);
    pool.upload_following("sidebar_text", &sidebar.text, text_camera);
    pool.upload_following("left_sw_chrome_fill", &left_sw_bar.chrome_fill, ui_camera);
    pool.upload_following("left_sw_chrome_text", &left_sw_bar.chrome_text, ui_camera);
    pool.upload_following("left_sw_cameo", &left_sw_bar.cameo, ui_camera);
    pool.upload_following("left_sw_gclock", &left_sw_bar.gclock, ui_camera);
    pool.upload_following("left_sw_overlay", &left_sw_bar.overlay, ui_camera);
    pool.upload_following("left_sw_text", &left_sw_bar.text, ui_camera);
    pool.upload_following("left_sw_badge_fill", &left_sw_bar.badge_fill, ui_camera);
    pool.upload_following("left_sw_badge_text", &left_sw_bar.badge_text, ui_camera);
    // Phobos SuperWeaponSidebar: screen-fixed, its positions carry the camera.
    // A whole-map picture carries no screen-anchored UI (`map_picture`).
    for (key, lane) in [
        ("sw_sidebar_chrome", &sidebar.sw_sidebar_chrome),
        ("sw_sidebar_cameo", &sidebar.sw_sidebar_cameo),
        ("sw_sidebar_darken", &sidebar.sw_sidebar_darken),
        ("sw_sidebar_gclock", &sidebar.sw_sidebar_gclock),
        ("sw_sidebar_hover", &sidebar.sw_sidebar_hover),
        ("sw_sidebar_overlay", &sidebar.sw_sidebar_overlay),
        ("sw_sidebar_text", &sidebar.sw_sidebar_text),
    ] {
        let lane: &[crate::render::batch::SpriteInstance] = if map_picture { &[] } else { lane };
        pool.upload_following(key, lane, ui_camera);
    }
    // VERA `PerFactoryQueues=yes`: the bottom production bar, screen-fixed.
    let bar = per_factory_bar;
    pool.upload_following("per_factory_fill", &bar.fill, ui_camera);
    pool.upload_following("per_factory_art", &bar.art, ui_camera);
    pool.upload_following("per_factory_cameo", &bar.cameo, ui_camera);
    pool.upload_following("per_factory_over", &bar.over, ui_camera);
    pool.upload_following("per_factory_text", &bar.text, ui_camera);
    pool.upload("per_factory_tag_fill", &bar.tag_fill);
    pool.upload("per_factory_tag_text", &bar.tag_text);
    pool.upload_following("per_factory_card_fill", &bar.card_fill, ui_camera);
    pool.upload_following("per_factory_card_cameo", &bar.card_cameo, ui_camera);
    pool.upload_following("per_factory_card_text", &bar.card_text, ui_camera);
    for (key, layer) in state.match_state.match_presentation.unit_panel().layers() {
        pool.upload_following(key, if map_picture { &[] } else { layer }, ui_camera);
    }
    pool.upload("message_text", &message_text);
    pool.upload("message_fill", &message_fill);
    pool.upload("outcome_shape", &outcome_shape);
    pool.upload("outcome_text", &outcome_text);
    pool.upload("tooltip_fill", &tooltip_fill);
    pool.upload("tooltip_border", &tooltip_border);
    pool.upload("tooltip_text", &tooltip_text);
    if let Some(ui) = state.match_state.ui_modules.as_ref() {
        crate::app::ui_modules::paint::upload(ui, &mut pool);
    }
    rendered_verdict
}

/// The browser build's picture budget (`render/sprite_atlas_budget.rs`):
/// the picture frames of every product a factory has at least three
/// quarters built stay on their pages, and those off them are read, so the
/// product draws the moment it leaves the factory. The product is made at
/// production start and waits in limbo, drawn by nothing, so its frames are
/// otherwise the first a full budget empties, and a new unit (a Rocketeer)
/// stays invisible until they are read again. A building's build-up
/// (`{type}_MAKE`) is warmed with it. Reads the simulation only; a few
/// factories, each a map lookup or two.
#[cfg(picture_budget)]
fn warm_factory_products(
    sprites: &crate::render::sprite_atlas::SpriteAtlas,
    sim: &crate::sim::world::Simulation,
) {
    const WARM_FROM: u16 = crate::sim::production::PRODUCTION_STEPS * 3 / 4;
    for factory in sim.production().factories().iter_insertion_ordered() {
        let Some(object) = factory.object().filter(|_| factory.progress() >= WARM_FROM) else {
            continue;
        };
        let type_id = sim.interner().resolve(object.type_id);
        sprites.warm_type(type_id);
        sprites.warm_type(&smol_str::format_smolstr!("{type_id}_MAKE"));
    }
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    include!("../render_tests.rs");
}
