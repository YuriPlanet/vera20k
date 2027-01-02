//! Draw pass dispatch — creates the wgpu render pass and issues all draw calls in order.
//!
//! Separated from the instance-building phase in mod.rs so the orchestrator stays focused
//! on *what* to render while this module handles *how* to submit it to the GPU.
//!
//! ## Dependency rules
//! - Internal to `presentation::render` — only called from mod.rs via `dispatch_draw_passes()`.

use crate::app::PlatformState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::instances::{CellBodyAtlas, CellBodyDraw};
use crate::app::presentation::sidebar_render::{begin_main_load_pass, begin_main_pass};
use crate::app::presentation::sidebar_surface::{
    SIDEBAR_STREAMS, SidebarPart, SidebarPicture, SidebarRedraw, TEXT_LAYERS, VIEWPORT_OUTLINE,
};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::ui_overlays::software_cursor_texture;
use crate::app::presentation::world::{PresentationMatch, PresentationMatchMut};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::render::batch::{BatchRenderer, BatchTexture, InstanceBufferPool, SpriteInstance};
use crate::render::bridge_atlas::BridgeAtlas;
use crate::render::overlay_atlas::OverlayAtlas;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::ui::game_screen::GameScreen;

use super::merge_passes;
use crate::app::terrain_picture::{
    GroundFrame, TERRAIN_STREAMS, TerrainDraws, TerrainInputs, TerrainStep,
};

/// One isolated pass for the Phobos placement preview artwork. The texture is
/// owned by a `RefCell` cache, so the pass must end inside this call and the
/// caller recreates its own pass afterwards.
fn draw_placement_ghost_pass(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    clip: [u32; 4],
    batch: &BatchRenderer,
    texture: &BatchTexture,
    buffer: &wgpu::Buffer,
    count: u32,
) {
    let mut pass = begin_main_load_pass(encoder, view, depth);
    pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
    batch.draw_with_buffer_passthrough(&mut pass, texture, buffer, count);
}

/// Data from the instance-building phase that the draw pass needs beyond the
/// client's owners.
///
/// These are local variables in `render_game()` that can't be accessed through the owners
/// because they're computed fresh each frame and (for the merge passes) need CPU-side
/// depth values that match the uploaded GPU buffers.
pub(super) struct DrawPassData<'a> {
    pub cell_body_draws: &'a [CellBodyDraw],
    /// The ground's instances, as uploaded to the `terrain` and `smudge`
    /// streams.
    pub terrain: &'a [SpriteInstance],
    pub smudge: &'a [SpriteInstance],
    /// Per smudge, the terrain tiles drawn before it.
    pub smudge_cuts: &'a [u32],
    /// Per smudge, the overlay atlas page (`0` = primary 1x/2x, `1` = compact 4x).
    pub smudge_pages: &'a [u8],
    pub bridge_shadows: &'a [SpriteInstance],
    pub projected_bridge_shadow_count: u32,
    pub object_layers: &'a [super::draw_plan_lowering::ObjectLayerPass; 5],
    pub fogged_objects: &'a super::draw_plan_lowering::ObjectLayerPass,
    pub building_status_text:
        &'a crate::app::presentation::ui_overlays::BuildingStatusTextInstances,
    /// Kratos `BuildingRange.Mode=SHP` atlas file name for the frame's
    /// `building_range_shapes` stream, when that mode drew.
    pub building_range_shape: Option<&'a str>,
    pub surface_effects: crate::render::terrain_draw::SurfaceLineBatch,
    pub tactical_lines: crate::render::terrain_draw::SurfaceLineBatch,
    pub persistent_lights: std::ops::Range<usize>,
    pub sidebar_unavailable: &'a [SpriteInstance],
    pub sidebar_flash: &'a [SpriteInstance],
    pub sidebar_gclock: &'a [SpriteInstance],
    /// The quad that shows the minimap's composition, if any.
    pub minimap: &'a [SpriteInstance],
    /// The radar's viewport outline over it.
    pub viewport_rect: &'a [SpriteInstance],
    /// `SidebarInstances::smooth_chrome` and `smooth_command_bar`.
    pub smooth_chrome: bool,
    pub smooth_command_bar: bool,
    /// The sheet of each run of the `module_field_sheets` stream: the
    /// picture files over the battlefield (`ui_modules::field`).
    pub module_field_sheets: &'a [(u16, std::ops::Range<u32>)],
}

/// Draw the sidebar into its own surface, as gamemd draws `g_SidebarSurface`
/// before `SidebarClass::BlitToScreen` (`6A70E0`) copies it to the screen,
/// and the command bar into the bar's. Their layers are in layout space
/// (`ui::sidebar::frame`), drawn with each surface's camera at its own pixels.
///
/// SidebarClass::Draw @ 0x006A6C30 paints background, gadgets, strip, and
/// power before PowerClass::Draw reaches RadarClass::Draw @ 0x00653100.
/// Radar state/chrome preparation then precedes Update @ 0x00656EC0, whose
/// content blit, viewport rectangle, and generated-content boundary are the
/// final retained radar writes in that order.
fn draw_sidebar_surface(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    data: &DrawPassData<'_>,
) {
    // A replay video asked for a HUD-free picture still runs the ordinary
    // presentation frame; only its surface copies are withheld.
    #[cfg(feature = "video")]
    if renderer.video.hides_ui() {
        return;
    }
    encode_radar_pictures(renderer, match_state.match_presentation, encoder);
    // The column's text draws here only where its pixels are the window's.
    let text_in_surface = matches!(
        crate::app::presentation::window_ui::sidebar_column_text(
            platform,
            renderer,
            screen,
            match_state.as_view(),
            settings
        ),
        crate::app::presentation::sidebar_surface::ColumnText::Surface(_)
    );
    let side_index = crate::app::presentation::sidebar_render::current_sidebar_side(
        match_state.sim_runtime,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
    );
    let presentation = &*match_state.match_presentation;
    let atlases = presentation.atlases();
    let chrome = atlases
        .sidebar_chrome()
        .and_then(|set| set.resolve_side(side_index))
        .map(|resolved| resolved.atlas);
    // Instances moved to the smooth sidebar's chrome copy draw from it.
    let chrome_texture = |smooth: bool| {
        chrome.and_then(|atlas| {
            if smooth {
                atlas.smooth_texture()
            } else {
                Some(&atlas.texture)
            }
        })
    };
    let cameo_overlay_tex = renderer.bit_font.darken_texture().or_else(|| {
        atlases
            .selection_overlay()
            .map(|o| o.white_texture())
    });
    let Some(surface) = renderer.sidebar_surface.as_mut() else {
        return;
    };
    let batch = &renderer.batch_renderer;
    let pool = &renderer.instance_pool;
    let minimap = presentation.radar().minimap();
    let radar_anim = presentation.radar().radar_anim();
    let darken = chrome.and_then(|atlas| atlas.darken.as_ref());
    let outline_on_minimap = data
        .minimap
        .first()
        .and_then(|quad| surface.column_area(quad))
        .is_some_and(|area| surface.quads_within(area, data.viewport_rect));
    let redraw = surface.redraw_for(SidebarPicture {
        streams: SIDEBAR_STREAMS
            .iter()
            .filter(|stream| text_in_surface || !TEXT_LAYERS.contains(stream))
            .map(|stream| pool.generation(stream))
            .collect(),
        textures: [
            chrome_texture(data.smooth_chrome),
            chrome_texture(data.smooth_command_bar),
            atlases
                .sidebar_cameo_atlas()
                .map(|atlas| atlas.sidebar_texture()),
            atlases
                .selection_overlay()
                .map(|overlay| overlay.white_texture()),
            darken.map(|mask| &mask.texture),
            cameo_overlay_tex,
            chrome.and_then(|atlas| atlas.gclock_texture.as_ref()),
            Some(renderer.bit_font.atlas()),
            radar_anim.map(|ra| ra.texture()),
            minimap.map(|m| m.map_texture()),
            minimap.map(|m| m.white_texture()),
        ]
        .iter()
        .map(|texture| texture.map(|texture| texture.bind_group.clone()))
        .collect(),
        radar: [
            minimap.map_or(0, |m| m.picture_generation()),
            radar_anim.map_or(0, |ra| ra.picture_generation()),
        ],
        coverage: presentation.radar_coverage().picture(),
        outline: pool.generation(VIEWPORT_OUTLINE),
        outline_on_minimap,
        text_in_surface,
    });
    let surface = &*surface;
    let minimap_area = match redraw {
        SidebarRedraw::Nothing => return,
        SidebarRedraw::Minimap => {
            let area = data.minimap.first().and_then(|q| surface.column_area(q));
            let Some(area) = area else { return };
            Some(area)
        }
        SidebarRedraw::Whole => None,
    };
    let coverage_area = place_minimap_coverage(
        &renderer.radar_coverage,
        renderer.gpu.queue(),
        surface,
        minimap,
        data.minimap,
    );
    // The strip's own layers and the bar stay clear of the minimap's quad.
    let whole = minimap_area.is_none();
    let camera = surface.camera(SidebarPart::Column);
    let text_camera = surface.text_camera();
    let mut pass = match minimap_area {
        Some(area) => surface.begin_area_pass(encoder, area),
        None => surface.begin_pass(SidebarPart::Column, encoder, super::CLEAR_COLOR),
    };
    let mut draw = |tex: Option<&BatchTexture>, key: &'static str| {
        draw_pooled_with_camera(&mut pass, batch, camera, pool, tex, key);
    };
    draw(chrome_texture(data.smooth_chrome), "sidebar_chrome");
    draw(
        atlases
            .sidebar_cameo_atlas()
            .map(|atlas| atlas.sidebar_texture()),
        "sidebar_cameo",
    );
    // StripDraw6A9AF8 outlines the hovered slot before its masks.
    draw(
        atlases
            .selection_overlay()
            .map(|overlay| overlay.white_texture()),
        "sidebar_cameo_hover",
    );
    drop(pass);

    // Original StripDraw: icon6A9A3E -> unavailable4016A9B46 -> flash404
    //6A9BC0. All packed operations share one owner and preserve sidebar Z.
    for (key, instances, texture, kind) in [
        (
            "sidebar_unavailable",
            data.sidebar_unavailable,
            darken.map(|mask| &mask.texture),
            crate::render::terrain_draw::PackedSpriteKind::IndexMask,
        ),
        (
            "sidebar_flash",
            data.sidebar_flash,
            darken.map(|mask| &mask.texture),
            crate::render::terrain_draw::PackedSpriteKind::UiPalette,
        ),
    ] {
        if whole
            && let (Some((buffer, count)), Some(texture)) = (pool.get(key), texture)
            && count > 0
        {
            assert_eq!(count as usize, instances.len());
            surface.draw_packed_layer(
                &mut renderer.terrain_draw_renderer,
                encoder,
                batch,
                buffer,
                instances,
                texture,
                kind,
            );
        }
    }

    if whole {
        // Count badge rect/fill6A9D0C/6A9D4C and glyph6A9D7B precede
        // the clock. Its404 packed destination read includes these pixels.
        let mut pass = surface.begin_load_pass(SidebarPart::Column, encoder);
        let text = |pass: &mut wgpu::RenderPass<'_>, key| {
            if text_in_surface {
                let atlas = Some(renderer.bit_font.atlas());
                draw_pooled_with_camera(pass, batch, text_camera, pool, atlas, key);
            }
        };
        draw_pooled_with_camera(
            &mut pass,
            batch,
            camera,
            pool,
            cameo_overlay_tex,
            "sidebar_queue_overlay",
        );
        text(&mut pass, "sidebar_queue_text");
        // Ready and Super labels6A9D94 also precede the clock6A9E97.
        draw_pooled_with_camera(
            &mut pass,
            batch,
            camera,
            pool,
            cameo_overlay_tex,
            "sidebar_label_overlay",
        );
        text(&mut pass, "sidebar_label_text");
    }
    if whole
        && let (Some((buffer, count)), Some(texture)) = (
            pool.get("sidebar_gclock"),
            chrome.and_then(|atlas| atlas.gclock_texture.as_ref()),
        )
        && count > 0
    {
        assert_eq!(count as usize, data.sidebar_gclock.len());
        surface.draw_packed_layer(
            &mut renderer.terrain_draw_renderer,
            encoder,
            batch,
            buffer,
            data.sidebar_gclock,
            texture,
            crate::render::terrain_draw::PackedSpriteKind::UiPalette,
        );
    }
    // The production HOLD label6AA014 is the only text after the clock.
    let mut pass = surface.begin_load_pass(SidebarPart::Column, encoder);
    if let Some([x, y, width, height]) = minimap_area {
        pass.set_scissor_rect(x, y, width, height);
    }
    let mut draw = |camera, tex: Option<&BatchTexture>, key: &'static str| {
        draw_pooled_with_camera(&mut pass, batch, camera, pool, tex, key);
    };
    draw(camera, cameo_overlay_tex, "sidebar_cameo_overlay");
    if text_in_surface {
        draw(text_camera, Some(renderer.bit_font.atlas()), "sidebar_text");
    }
    draw(camera, radar_anim.map(|ra| ra.texture()), "radar_anim");
    draw(camera, minimap.map(|m| m.map_texture()), "minimap");
    if let Some([x, y, width, height]) = coverage_area {
        pass.set_scissor_rect(x, y, width, height);
        renderer.radar_coverage.draw_minimap(&mut pass);
        let (size, _) = surface.column_size();
        let [x, y, width, height] = minimap_area.unwrap_or([0, 0, size.0, size.1]);
        pass.set_scissor_rect(x, y, width, height);
    }
    let white = minimap.map(|m| m.white_texture());
    draw_pooled_with_camera(&mut pass, batch, camera, pool, white, "viewport_rect");
    draw_pooled_with_camera(
        &mut pass,
        batch,
        camera,
        pool,
        white,
        "radar_content_boundary",
    );
    drop(pass);
    if !whole {
        return;
    }

    // The bottom command bar (6D0A20) shares the chrome art.
    let mut pass = surface.begin_pass(SidebarPart::Bar, encoder, super::CLEAR_COLOR);
    draw_pooled_with_camera(
        &mut pass,
        batch,
        surface.camera(SidebarPart::Bar),
        pool,
        chrome_texture(data.smooth_command_bar),
        "command_bar",
    );
}

/// Place VERA's radar coverage on the minimap, if both show; the column's
/// pixels it may draw on.
fn place_minimap_coverage(
    coverage: &crate::render::radar_coverage::RadarCoverageRenderer,
    queue: &wgpu::Queue,
    surface: &crate::app::presentation::sidebar_surface::SidebarSurface,
    minimap: Option<&crate::render::radar::minimap::MinimapRenderer>,
    quads: &[SpriteInstance],
) -> Option<[u32; 4]> {
    let quad = quads
        .first()
        .filter(|_| coverage.has_minimap_sheet() || coverage.has_contacts())?;
    let (origin, cell) = minimap?.map_projection_over(surface.column_rect(quad))?;
    let ((width, height), scale) = surface.column_size();
    coverage.prepare_minimap(
        queue,
        crate::render::radar_coverage::CoverageView {
            target_size: [width as f32, height as f32],
            origin,
            cell,
            level: 0.0,
            // Finer lines than the battlefield's suit so small a map.
            ui_scale: 0.7 * scale,
            icon_radius: 1.85 * scale,
            z_origin: 0,
        },
    );
    surface.column_area(quad)
}

/// The radar's pictures for this frame: the minimap's composition
/// (`RadarClass::Update @ 0x00656EC0`), then the housing's paints
/// (`RadarClass::Draw @ 0x00653100`), whose retained online draw samples it.
/// Every frame encodes them, sidebar drawn or not, so neither waits a frame.
fn encode_radar_pictures(
    renderer: &RendererState,
    presentation: &mut MatchPresentationState,
    encoder: &mut wgpu::CommandEncoder,
) {
    let radar = presentation.radar_mut();
    if let Some(minimap) = radar.minimap_mut() {
        minimap.encode_composition(renderer.gpu.device(), encoder);
    }
    if let Some(radar_anim) = radar.radar_anim_mut() {
        radar_anim.encode_paints(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            encoder,
        );
    }
}

/// Create the main render pass and dispatch all draw calls in the correct order.
///
/// The frame has two regions, matching the native composition: the **tactical
/// viewport**, scissored to the frame minus the sidebar column, and the
/// **chrome**, which owns the whole frame and goes down last. Steps 1–10 below
/// are tactical; the screen-fixed block at the end copies in the sidebar's
/// surface (`draw_sidebar_surface`) and releases the scissor.
///
/// Tactical submission: terrain, the cell body sweep, overlay shadows and
/// railings, native Ground parents, particles and upper-layer bodies, then
/// debug and UI. World blitters sample the shared ABuffer. A bridge body split stays within its unit parent.
pub(super) fn dispatch_draw_passes<S>(
    platform: &PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    data: &DrawPassData<'_>,
    prepare_surrender: impl FnOnce(&mut RendererState, PresentationMatch<'_>) -> S,
    draw_surrender: impl for<'a> FnOnce(
        &'a S,
        &mut wgpu::RenderPass<'a>,
        &'a RendererState,
        &'a ShellArt,
        &GameScreen,
    ),
) {
    #[cfg(feature = "video")]
    let replay_hide_ui = renderer.video.hides_ui();
    #[cfg(not(feature = "video"))]
    let replay_hide_ui = false;
    // The voxel pictures this frame drew on first use, and the posed voxel
    // images the world draws sample.
    if let Some(atlas) = match_state.match_presentation.atlases_mut().unit_atlas_mut() {
        atlas.upload(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
        );
    }
    renderer.unit_frame.encode(
        &renderer.gpu,
        &renderer.batch_renderer,
        process_assets.manager(),
        encoder,
    );
    // The sidebar's surface is complete before the frame begins; the
    // screen-fixed block copies it in.
    draw_sidebar_surface(
        platform,
        renderer,
        screen,
        match_state,
        rules_source,
        shell_rules,
        settings,
        encoder,
        data,
    );
    let pool: &InstanceBufferPool = &renderer.instance_pool;
    let pose_cache = renderer.unit_frame.poses();
    let world_depth = renderer.depth_target.view().clone();

    // Everything from here to the screen-fixed chrome block is battlefield: it
    // belongs to the tactical viewport and must not be able to paint a pixel
    // into the sidebar column. The native engine gets that for free — the
    // battlefield composes into its own surface and every object draw is handed
    // the intersection of its screen rect with the tactical rect as a clip. VERA
    // composes into one target, so the scissor is what enforces it.
    //
    // Keep the native surface boundary independent of chrome coverage. The
    // ordinary sidebar now uses the resolved stock side archive, real source
    // canvas heights, and one pixel per source pixel in every theme.
    //
    // The battlefield's rect is in the composition's pixels, the window's
    // (`docs/en/zoom-one-pass.md`); the frame's own without an Options zoom.
    let [tac_x, tac_y, tac_w, tac_h] = renderer.frame_to_composition(
        screen,
        crate::app::input::camera::tactical_viewport_px(
            platform,
            renderer,
            screen,
            match_state.match_presentation.sidebar_layout_spec(),
            settings,
        ),
    );
    if let Some(ground) = match_state
        .match_presentation
        .atlases()
        .tile_atlas()
        .and_then(|atlas| atlas.ground())
    {
        ground.see(data.terrain);
    }
    let ground = GroundFrame {
        terrain: data.terrain,
        smudge: data.smudge,
        a_plane: match_state.match_presentation.atlases().shroud_buffer(),
    };
    // Remembered buildings are part of the kept ground. VERA's radar coverage
    // lies on that ground, so with it they are drawn after it instead.
    let fogged_with_ground: &[_] = if renderer.radar_coverage.has_ground_sheet() {
        &[]
    } else {
        &data.fogged_objects.runs
    };
    let terrain_step = {
        let presentation = &match_state.match_presentation;
        let atlases = presentation.atlases();
        let batch = &renderer.batch_renderer;
        let overlay_atlas = atlases.overlay_atlas();
        let inputs = TerrainInputs {
            streams: TERRAIN_STREAMS.map(|stream| pool.generation(stream)),
            camera: batch.camera_uniform(),
            camera_group: batch.camera_bind_group().clone(),
            a_plane: atlases
                .shroud_buffer()
                .map_or(0, |shroud| shroud.generation()),
            smooth_light: renderer.smooth_lightmap.generation(),
            tactical: [tac_x, tac_y, tac_w, tac_h],
            fogged_sources: fogged_sources(presentation, batch, fogged_with_ground),
            atlases: [
                atlases
                    .tile_atlas()
                    .map(|atlas| atlas.zdepth_bind_group.clone()),
                overlay_atlas.map(|atlas| atlas.texture.bind_group.clone()),
                overlay_atlas.and_then(|atlas| atlas.zshape_bind_group().cloned()),
                atlases
                    .bridge_atlas()
                    .map(|atlas| atlas.texture.for_shadow().bind_group.clone()),
            ],
            twin_art: [
                atlases
                    .tile_atlas()
                    .map_or(0, |atlas| atlas.hd_generation()),
                overlay_atlas
                    .map_or(0, |atlas| atlas.hd_generation())
                    .wrapping_add(
                        atlases
                            .bridge_atlas()
                            .map_or(0, |atlas| atlas.hd_generation() << 32),
                    ),
            ],
            targets: [view.texture().clone(), world_depth.texture().clone()],
        };
        let draws = TerrainDraws {
            cell_bodies: data.cell_body_draws,
            fogged_runs: fogged_with_ground,
        };
        renderer
            .terrain_picture
            .step(renderer.gpu.device(), inputs, draws, ground)
    };
    if terrain_step == TerrainStep::Restore {
        renderer.terrain_picture.restore(encoder);
    } else {
        let mut pass = match terrain_step {
            TerrainStep::Shift(shift) => {
                // The clear leaves the strips as a full draw would start them.
                drop(begin_main_pass(encoder, view, &world_depth));
                renderer
                    .terrain_draw_renderer
                    .note_external_passes(encoder, 1);
                renderer
                    .terrain_picture
                    .shift(renderer.gpu.queue(), encoder, &world_depth, shift);
                renderer
                    .terrain_draw_renderer
                    .note_external_passes(encoder, 1);
                begin_main_load_pass(encoder, view, &world_depth)
            }
            TerrainStep::Draw { .. } => begin_main_pass(encoder, view, &world_depth),
            TerrainStep::Restore => unreachable!(),
        };
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
        for [x, y, width, height] in terrain_step.ground_areas([tac_x, tac_y, tac_w, tac_h]) {
            if width == 0 || height == 0 {
                continue;
            }
            pass.set_scissor_rect(x, y, width, height);
            // --- Step 1: Terrain tiles (Z-depth pipeline for per-pixel depth
            // from TMP Z-data), each cell's smudge right after its tile ---
            draw_tiles_and_smudges(
                &mut pass,
                &renderer.batch_renderer,
                pool,
                &match_state.match_presentation,
                data.smudge_cuts,
                data.smudge_pages,
            );
        }
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
        let keep_ground = matches!(
            terrain_step,
            TerrainStep::Draw {
                keep_ground: true,
                ..
            }
        );
        let has_fogged = !fogged_with_ground.is_empty();
        if keep_ground || has_fogged {
            drop(pass);
            renderer
                .terrain_draw_renderer
                .note_external_passes(encoder, 1);
            if keep_ground {
                renderer
                    .terrain_picture
                    .keep_ground(renderer.gpu.device(), encoder, ground);
            }
            // Native base terrain draws fogged objects after tiles/smudges and
            // before cell content and buildings.
            if has_fogged {
                draw_fogged_objects(
                    encoder,
                    view,
                    &world_depth,
                    &mut renderer.terrain_draw_renderer,
                    [tac_x, tac_y, tac_w, tac_h],
                    &renderer.batch_renderer,
                    pool.get("fogged_objects"),
                    data.fogged_objects,
                    match_state.match_presentation.atlases(),
                    pose_cache,
                );
            }
            // --- Step 2: The cell body sweep (SHP depth read + write) ---
            if pool.get("cell_body").is_some_and(|(_, count)| count > 0) {
                {
                    let mut cell_pass = begin_main_load_pass(encoder, view, &world_depth);
                    cell_pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
                    draw_pooled_cell_bodies(
                        &mut cell_pass,
                        &renderer.batch_renderer,
                        pool,
                        match_state.match_presentation.atlases().overlay_atlas(),
                        match_state.match_presentation.atlases().bridge_atlas(),
                        "cell_body",
                        data.cell_body_draws,
                    );
                }
                renderer
                    .terrain_draw_renderer
                    .note_external_passes(encoder, 1);
            }
        } else {
            draw_pooled_cell_bodies(
                &mut pass,
                &renderer.batch_renderer,
                pool,
                match_state.match_presentation.atlases().overlay_atlas(),
                match_state.match_presentation.atlases().bridge_atlas(),
                "cell_body",
                data.cell_body_draws,
            );
            drop(pass);
            renderer
                .terrain_draw_renderer
                .note_external_passes(encoder, 1);
        }
        if let TerrainStep::Draw {
            keep_whole: true, ..
        } = terrain_step
        {
            renderer
                .terrain_picture
                .keep(renderer.gpu.device(), encoder);
        }
    }

    // Sample the finished terrain before drawing any remembered buildings
    // or command marks. The radar edge must stay underneath both.
    if renderer.radar_coverage.has_ground_sheet() {
        renderer.radar_coverage.draw_sheet(
            renderer.gpu.device(),
            encoder,
            view,
            &world_depth,
            [tac_x, tac_y, tac_w, tac_h],
        );
        renderer
            .terrain_draw_renderer
            .note_external_passes(encoder, 1);
        draw_fogged_objects(
            encoder,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            pool.get("fogged_objects"),
            data.fogged_objects,
            match_state.match_presentation.atlases(),
            pose_cache,
        );
    }

    let bracket_tex = match_state
        .match_presentation
        .atlases()
        .selection_overlay()
        .map(|o| o.white_texture());
    // VERA ground marks (the formation line's dots, the ferry's pick-up and
    // drop circles) lie on the ground. They follow the kept terrain picture,
    // so are never stored in it, and precede the building bases and every
    // object, which cover them. Remembered buildings are in that picture, so
    // the marks cover them. Surface stores: no Z read or write.
    let has_ground_marks =
        bracket_tex.is_some() && pool.get("ground_marks").is_some_and(|(_, count)| count > 0);
    let has_ground_strokes = pool.get("ground_strokes").is_some_and(|(_, count)| count > 0);
    if has_ground_marks || has_ground_strokes {
        {
            let mut pass = begin_main_load_pass(encoder, view, &world_depth);
            pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
            if has_ground_marks {
                draw_pooled_surface_lines(
                    &mut pass,
                    &renderer.batch_renderer,
                    pool,
                    bracket_tex,
                    "ground_marks",
                );
            }
            if has_ground_strokes {
                draw_pooled_surface_strokes(&mut pass, &renderer.batch_renderer, pool, "ground_strokes");
            }
        }
        renderer
            .terrain_draw_renderer
            .note_external_passes(encoder, 1);
    }

    // Shadows halve the destination after overlay bodies. Only native
    // overlays also store the shadow depth.
    if !data.bridge_shadows.is_empty() {
        draw_bridge_shadows(
            encoder,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            pool.get("overlay_bridge_body_shadow"),
            data.bridge_shadows,
            data.projected_bridge_shadow_count,
            match_state
                .match_presentation
                .atlases()
                .bridge_atlas()
                .map(|atlas| atlas.texture.for_shadow()),
        );
    }

    // Static trees and building bases draw into the background before the
    // first rally pass and Display object sweep.
    for (phase, runs) in [
        (
            merge_passes::ObjectDrawPhase::StaticTree,
            &data.object_layers[2].static_tree_runs,
        ),
        (
            merge_passes::ObjectDrawPhase::BuildingBase,
            &data.object_layers[2].building_base_runs,
        ),
    ] {
        if runs.is_empty() {
            continue;
        }
        merge_passes::draw_native_object_pass(
            encoder,
            phase,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            pool.get_page("object_layer", 2),
            &data.object_layers[2],
            match_state.match_presentation.atlases().overlay_atlas(),
            match_state.match_presentation.atlases().unit_atlas(),
            Some(pose_cache),
            match_state.match_presentation.atlases().sprite_atlas(),
            match_state.match_presentation.atlases().palette_set(),
            match_state
                .match_presentation
                .atlases()
                .building_zshape()
                .map_or(renderer.batch_renderer.default_zshape_bind_group(), |z| {
                    &z.bind_group
                }),
            None,
            None,
        );
    }

    // First rally pass before the Display object loop.
    if pool
        .get("factory_rally_first")
        .is_some_and(|(_, count)| count > 0)
    {
        {
            let mut pass = begin_main_load_pass(encoder, view, &world_depth);
            pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
            draw_pooled_surface_strokes(
                &mut pass,
                &renderer.batch_renderer,
                pool,
                "factory_rally_first",
            );
        }
        renderer
            .terrain_draw_renderer
            .note_external_passes(encoder, 1);
    }
    // IonBlast ripples terrain pixels after the first rally pass and before
    // the Display object loop.
    if renderer.terrain_draw_renderer.has_ion_blasts() {
        renderer
            .terrain_draw_renderer
            .draw_ion_blasts(encoder, view);
    }

    // --- Step 5: Retained Display layers 0..3 ---
    for layer in 0..=3 {
        merge_passes::draw_native_object_pass(
            encoder,
            super::merge_passes::ObjectDrawPhase::Display,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            pool.get_page("object_layer", layer),
            &data.object_layers[layer],
            match_state.match_presentation.atlases().overlay_atlas(),
            match_state.match_presentation.atlases().unit_atlas(),
            Some(pose_cache),
            match_state.match_presentation.atlases().sprite_atlas(),
            match_state.match_presentation.atlases().palette_set(),
            match_state
                .match_presentation
                .atlases()
                .building_zshape()
                .map_or(renderer.batch_renderer.default_zshape_bind_group(), |z| {
                    &z.bind_group
                }),
            match_state
                .match_presentation
                .atlases()
                .selection_overlay()
                .zip(
                    pool.get_page("object_extras", layer)
                        .map(|(buffer, _)| buffer),
                )
                .map(|(overlay, buffer)| (overlay, buffer, Some(renderer.bit_font.atlas()))),
            Some(&mut renderer.combat_light_renderer),
        );
        if layer == 2 {
            // Tactical6D9427 admits this BuildingClass::Array sweep only
            // after Ground2, before Air3/Top4 and the late Extras sweep.
            // The backing and glyphs share the label camera at every zoom.
            super::object_extras::draw_building_status_text(
                encoder,
                view,
                &world_depth,
                &mut renderer.terrain_draw_renderer,
                [tac_x, tac_y, tac_w, tac_h],
                &renderer.batch_renderer,
                match_state.match_presentation.atlases().selection_overlay(),
                pool.get("building_status_text").map(|(buffer, _)| buffer),
                Some(renderer.bit_font.atlas()),
                &data.building_status_text.runs,
                renderer.batch_renderer.surface_camera_bind_group(),
            );
        }
    }

    // (There is no separate building-turret pass. gamemd draws a building's
    // voxel turret inside the building's retained Display slot, after the
    // body. Atlas page changes preserve that parent and its piece order.)

    // The distinct retained Top4 follows the Layer3 families.
    let layer = 4;
    merge_passes::draw_native_object_pass(
        encoder,
        super::merge_passes::ObjectDrawPhase::Display,
        view,
        &world_depth,
        &mut renderer.terrain_draw_renderer,
        [tac_x, tac_y, tac_w, tac_h],
        &renderer.batch_renderer,
        pool.get_page("object_layer", layer),
        &data.object_layers[layer],
        match_state.match_presentation.atlases().overlay_atlas(),
        match_state.match_presentation.atlases().unit_atlas(),
        Some(pose_cache),
        match_state.match_presentation.atlases().sprite_atlas(),
        match_state.match_presentation.atlases().palette_set(),
        match_state
            .match_presentation
            .atlases()
            .building_zshape()
            .map_or(renderer.batch_renderer.default_zshape_bind_group(), |z| {
                &z.bind_group
            }),
        match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .zip(
                pool.get_page("object_extras", layer)
                    .map(|(buffer, _)| buffer),
            )
            .map(|(overlay, buffer)| (overlay, buffer, Some(renderer.bit_font.atlas()))),
        Some(&mut renderer.combat_light_renderer),
    );

    // --- Step 8: Debug overlays ---
    // Drawn above entities, below fog and UI, in a pass that opens only while
    // one of them is on.
    const DEBUG_OVERLAYS: [&str; 7] = [
        "debug_pathgrid",
        "debug_cell_grid",
        "debug_path",
        "debug_foot_stroke",
        "debug_foot_nodes",
        "debug_foot_text",
        "debug_heightmap",
    ];
    if DEBUG_OVERLAYS.iter().any(|&key| pool.get(key).is_some()) {
        let mut pass = begin_main_load_pass(encoder, view, &world_depth);
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
        // Use filled-diamond texture so cells appear as isometric diamonds, not rectangles.
        let debug_diamond_tex = match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .map(|o| o.diamond_filled_texture());
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            debug_diamond_tex,
            "debug_pathgrid",
        );
        let grid_tex = match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .map(|o| o.diamond_outline_texture());
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            grid_tex,
            "debug_cell_grid",
        );
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            debug_diamond_tex,
            "debug_path",
        );
        // Numbered foot route. The stroke wants the solid white texture: on a
        // one-pixel-wide line the iso diamond's transparent corners leave a dotted
        // trail. Nodes mark cells, so the diamond stays right for them. The step
        // indices are GAME.FNT glyphs — a third texture, hence a third batch.
        let white_tex = match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .map(|o| o.white_texture());
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            white_tex,
            "debug_foot_stroke",
        );
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            debug_diamond_tex,
            "debug_foot_nodes",
        );
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "debug_foot_text",
        );
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            debug_diamond_tex,
            "debug_heightmap",
        );
    }

    // A is consumed by each world blitter, before storing its source color.
    // Native surface stores and destination shadows must not be multiplied
    // again after object drawing (493DF0/4990E0 versus4C0750/497390).

    // Native6D8DB0 completes its visible-Techno DrawExtras sweep before
    // returning to Tactical. Unit6F5190 submits rank, health, brackets and
    // pips here, before effects6D4664, BandBox6D46BD and action6D4750.
    // Evidence: tools/procedural_drawing_oracle/action_lines instruction packet.
    // Native6D9789: the later Extras sweep uses the same Display order,
    // completed body destination and live Z;4BFD30 never writes that Z.
    for (layer, objects) in data.object_layers.iter().enumerate() {
        super::object_extras::draw_object_extras(
            encoder,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            match_state.match_presentation.atlases().selection_overlay(),
            pool.get_page("object_extras", layer)
                .map(|(buffer, _)| buffer),
            Some(renderer.bit_font.atlas()),
            objects,
        );
    }
    // Original6D4664 -> Spotlight5FFFA0 edits the destination after the first
    // rally pass. Preserve this overlap, including the rally's black shadow.
    // The lights edit in persistent-vector order, many to a pass.
    let records: Vec<_> = data.persistent_lights.clone().collect();
    let passes = renderer.combat_light_renderer.draw_records(
        encoder,
        [tac_x, tac_y, tac_w, tac_h],
        &records,
    );
    renderer
        .terrain_draw_renderer
        .note_external_passes(encoder, passes);

    // Tactical LaserDraw550240, EBolt, LineTrail556D40, then selected
    // radial indicators6D467F edit the destination and
    // samples the same native Z authority as bridge/object rendering. End the
    // attachment pass while the ordered RGB565 stores execute, then load it.
    renderer
        .terrain_draw_renderer
        .draw_surface_lines(encoder, view, &[data.surface_effects]);
    let mut pass = begin_main_load_pass(encoder, view, &world_depth);
    pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);

    // Ares Tactical_Draw_FlyingStrings hooks 6D4684, right after the radial
    // indicators 6D467F and before BeaconManager 6D46B6, and draws the copied
    // signed credit labels (->10064430) with the shared GAME.FNT passthrough.
    if crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules())
        .is_some_and(|rules| rules.ares())
    {
        draw_pooled_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            renderer.batch_renderer.surface_camera_bind_group(),
            pool,
            Some(renderer.bit_font.atlas()),
            "bounty_text",
        );
    }

    if let Some((buffer, count)) = pool.get("ice_charge_clocks")
        && count > 0
        && let Some(strip) = match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .and_then(|overlay| overlay.bomb_clock())
    {
        renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            strip.texture(),
            buffer,
            count,
        );
    }
    // BeaconManager Draw 430AC0 (6D46B6) precedes BandBox. Its flags 600
    // bypass A and Z; each House row has its own Convert strip.
    if let Some(art) = match_state.match_presentation.atlases().beacon_art() {
        for house in 0..art.house_count() {
            if let (Some(strip), Some((buffer, count))) =
                (art.tactical_strip(house), pool.get_page("beacons", house))
            {
                renderer.batch_renderer.draw_with_buffer_passthrough(
                    &mut pass,
                    strip.texture(),
                    buffer,
                    count,
                );
            }
        }
    }
    // BeaconClass::Draw 430250's label boxes (`beacon_labels`): black fill,
    // House-colour outline, then GAME.FNT text.
    let beacon_label_solid = match_state
        .match_presentation
        .atlases()
        .selection_overlay()
        .map(|overlay| overlay.white_texture());
    let teammate_arrow = match_state
        .match_presentation
        .atlases()
        .software_cursor()
        .and_then(crate::app::presentation::teammate_cursor_marks::arrow)
        .map(|(frame, _)| &frame.texture);
    for (texture, key) in [
        (beacon_label_solid, "beacon_label_fill"),
        (beacon_label_solid, "beacon_label_outline"),
        (Some(renderer.bit_font.atlas()), "beacon_label_text"),
        // VERA's teammate cursors (`teammate_cursor_marks`).
        (teammate_arrow, "teammate_cursor_arrows"),
        (beacon_label_solid, "teammate_cursor_fill"),
        (beacon_label_solid, "teammate_cursor_border"),
        (Some(renderer.bit_font.atlas()), "teammate_cursor_names"),
    ] {
        draw_pooled_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            renderer.batch_renderer.surface_camera_bind_group(),
            pool,
            texture,
            key,
        );
    }
    // BandBox6DA180 is between the two rally passes (native6D46BD), in
    // frame pixels through the UI camera at every zoom
    // (`docs/en/zoom-one-pass.md`).
    let drag_tex = match_state
        .match_presentation
        .atlases()
        .selection_overlay()
        .map(|o| o.drag_texture());
    draw_pooled_ui_passthrough(&mut pass, &renderer.batch_renderer, pool, drag_tex, "drag");
    // Tactical6D46CF redraws rally pixels whose ABuffer sample is zero.
    draw_pooled_surface_strokes(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        "factory_rally_second",
    );
    // BuildingPlacement_OverlayRenderer 0x006D5030(1) at 0x006D46D8 draws
    // the PLACE cells after the second rally pass and before PlanMgr
    // (0x006D46DD) and the line walk (0x006D4750), so lines cross over them.
    // Cell47EC90 flags20600 -> plain Convert/RLE4960A0: opaque stores,
    // world camera, neither A nor Z reads/writes. The shared neutral-A surface
    // binding and passthrough pipeline implement that material directly.
    if let (Some(shape), Some((buffer, count))) = (
        match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .and_then(|overlay| overlay.placement_shape()),
        pool.get("placement"),
    ) {
        renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            shape.texture(),
            buffer,
            count,
        );
    }
    // Kratos `BuildingRange` (`TacticalClass_Draw_Placement_Recheck 0x6D5116`)
    // runs after stock PLACE cells and before the Phobos ghost (`0x6D528A`).
    draw_pooled_surface_strokes(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        "building_range_lines",
    );
    if let Some(name) = data.building_range_shape
        && let Some((buffer, count)) = pool.get("building_range_shapes")
        && count > 0
        && let Some(shape) = match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .and_then(|overlay| overlay.building_range_shape(name))
    {
        renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            shape.texture(),
            buffer,
            count,
        );
    }
    // Phobos placement preview artwork (`0x6D528A`), after the PLACE cells.
    // The texture lives behind the cache's RefCell borrow, so end this pass
    // before releasing the guard and recreate it for the following stages.
    if let Some((buffer, count)) = pool.get("placement_ghost")
        && count > 0
    {
        {
            let art = match_state
                .match_presentation
                .placement_preview_art();
            if let Some(texture) = art.current_texture() {
                drop(pass);
                draw_placement_ghost_pass(
                    encoder,
                    view,
                    &world_depth,
                    [tac_x, tac_y, tac_w, tac_h],
                    &renderer.batch_renderer,
                    texture,
                    buffer,
                    count,
                );
                pass = begin_main_load_pass(encoder, view, &world_depth);
                pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
            }
        }
    }

    // Original6D4750 and6D47BF/6D47F6 interleave action/control lines.
    // The selected Techno's vt+438 (Foot4DC060) runs
    // AFTER rally pass1 at6D46CF. Its solid surface stores do not read/write Z.
    // See tools/procedural_drawing_oracle/rally-caller.instructions.json.
    draw_pooled_surface_strokes(&mut pass, &renderer.batch_renderer, pool, "target_lines");
    //6D4750..6D48F1: when Airstrike beams exist, the same ordered surface
    // batch contains action rectangles and the beams between object visits.
    if !data.tactical_lines.is_empty() {
        drop(pass);
        renderer
            .terrain_draw_renderer
            .draw_surface_lines(encoder, view, &[data.tactical_lines]);
        pass = begin_main_load_pass(encoder, view, &world_depth);
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
    }
    // --- Step 10.5: PixelFX water/ore sparkles ---
    // gamemd writes these opaque one-pixel effects at the tactical tail, after
    // object/effect/status/action/placement drawing and before screen-fixed
    // chrome. In VERA the global shroud translation must therefore run first.
    // The passthrough pipeline bypasses depth; an empty buffer when
    // `[Options] DetailLevel=0` short-circuits at count == 0.
    if let (Some(overlay), Some((buf, count))) = (
        match_state.match_presentation.atlases().selection_overlay(),
        pool.get("cell_sparkles"),
    ) {
        renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            overlay.white_texture(),
            buf,
            count,
        );
    }

    renderer.radar_coverage.draw_air_beams(&mut pass);
    // Contacts lie above terrain effects, but the deferred health strips,
    // map border and screen controls remain on top of them.
    if renderer.radar_coverage.has_contacts() {
        renderer.radar_coverage.draw_contacts(&mut pass);
    }
    drop(pass);
    let frame_depth = renderer.depth_target.view();
    let health_cameras = data
        .object_layers
        .iter()
        .any(|layer| !layer.frame_health.is_empty())
        .then(|| {
            renderer.batch_renderer.create_frame_world_cameras(
                renderer.gpu.device(),
                renderer.batch_renderer.camera_uniform().zoom,
                (!match_state.sandbox_full_visibility())
                    .then_some(match_state.match_presentation.atlases().shroud_buffer())
                    .flatten(),
            )
        });
    let mut pass = begin_main_load_pass(encoder, view, frame_depth);
    pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
    if let Some(cameras) = &health_cameras {
        for (layer, objects) in data.object_layers.iter().enumerate() {
            super::object_extras::draw_frame_health(
                &mut pass,
                &renderer.batch_renderer,
                match_state.match_presentation.atlases().selection_overlay(),
                pool.get_page("object_extras", layer)
                    .map(|(buffer, _)| buffer),
                objects,
                [&cameras[0], &cameras[1]],
            );
        }
    }
    // Mask off-map scenery and effects after every world layer, including
    // health strips. Timers, controls and other screen UI remain visible.
    if let (Some(overlay), Some((buffer, count))) = (
        match_state.match_presentation.atlases().selection_overlay(),
        pool.get("map_border"),
    ) {
        renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            overlay.white_texture(),
            buffer,
            count,
        );
    }
    // A zoomed match draws the battlefield's screen-fixed text, with its
    // boxes, at the window's pixels after the zoom (`window_ui`); their
    // layers are left out of the frame.
    let text_in_frame = crate::app::presentation::window_ui::battlefield_raster(
        renderer,
        screen,
        match_state.as_view(),
    )
    .is_none();
    // --- Step 10.6: timer lines ---
    // TacticalClass::Draw's Scenario, Super and blackout timers
    // (`0x006D4941..0x006D4B25`) follow the sparkles: black boxes, then text,
    // screen-fixed but clipped to the tactical view. Ares' bottom-left lines
    // (hook `0x006D4B25`) follow them in the same lanes.
    if text_in_frame {
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            match_state
                .match_presentation
                .atlases()
                .selection_overlay()
                .map(|o| o.white_texture()),
            "super_timer_fill",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "super_timer_text",
        );
    }

    // VERA: the mod's and the map's status templates over the battlefield
    // (`ui_modules::field`), after its objects and timers, clipped to the
    // view and zoomed with it.
    if match_state.ui_modules.is_some() {
        let white = match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .map(|o| o.white_texture());
        let pictures = match_state
            .ui_modules
            .as_ref()
            .and_then(|ui| ui.picture_texture());
        let field_camera = renderer.batch_renderer.surface_camera_bind_group();
        for (texture, key) in [(white, "module_field_fill"), (pictures, "module_field_art")] {
            draw_pooled_passthrough(
                &mut pass,
                &renderer.batch_renderer,
                field_camera,
                pool,
                texture,
                key,
            );
        }
        // The picture files, each run from its sheet.
        draw_module_field_sheets(
            &mut pass,
            renderer,
            match_state.ui_modules.as_ref(),
            pool,
            data.module_field_sheets,
        );
        draw_pooled_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            field_camera,
            pool,
            Some(renderer.bit_font.atlas()),
            "module_field_text",
        );
    }

    // TacticalDraw6D4B25->6D4E20 is its last battlefield draw: centred
    // GRFXTXT frame, or white text if the shape/converter is unavailable.
    // Keep the tactical clip and draw before sidebar copy/Chrono capture.
    // The atlas comes from the same selector the instances did: a country
    // card drawn through the retail `GRFXTXT` texture samples the wrong
    // picture at the right coordinates.
    draw_pooled_ui(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        crate::app::presentation::outcome_banner::texture(
            &renderer.outcome_banner_art,
            match_state.as_view(),
            settings,
        ),
        "outcome_shape",
    );
    if text_in_frame {
        draw_pooled_ui(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "outcome_text",
        );
    }
    // VERA: the pictures of the buttons a layout adds over the battlefield,
    // from the sidebar's picture atlas, after the tactical view's own last
    // draw: screen-fixed, clipped to the view, and zoomed with the frame.
    draw_pooled_ui_passthrough(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        crate::app::presentation::sidebar_render::current_sidebar_chrome(
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
        )
        .map(|atlas| &atlas.texture),
        "layout_field_art",
    );

    // Original4F4480's53BAE0 gate skips tactical redraw during ChronoScreen,
    // but sidebar/UI still follow. Surface stores therefore precede chrome.
    drop(pass);
    let bar_under = crate::app::presentation::sidebar_surface::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
    )
    .places()
    .bar == Some(crate::ui::sidebar::Edge::Bottom);
    // The warp turns the battlefield's rows at the composition's pixels; the
    // bar's rows under it are the frame's 32, scaled.
    match_state
        .match_presentation
        .effects_mut()
        .chrono_screen_mut()
        .draw_tactical(
        &renderer.gpu,
        encoder,
        renderer.game_frame_texture(),
        [tac_x, tac_y, tac_w, tac_h],
        bar_under.then(|| {
            (crate::ui::sidebar::BOTTOM_STRIP_HEIGHT_PX as f32
                * renderer.frame_scale(screen))
            .round() as u32
        }),
    );
    // Screen-fixed chrome is withheld as a whole for a HUD-free replay video:
    // the sidebar copy, messages, tooltips and window-level text all follow
    // here. Tactical drawing above is untouched.
    if replay_hide_ui {
        return;
    }
    let surrender_overlay = prepare_surrender(renderer, match_state.as_view());
    let frame_depth = renderer.depth_target.view();
    let pool: &InstanceBufferPool = &renderer.instance_pool;
    let mut pass = begin_main_load_pass(encoder, view, frame_depth);

    let (target_width, target_height) = renderer.composition_size(screen);
    // Rolling numbers stay over the battlefield effects and under the
    // fixed controls, tooltips and surrender dialog.
    let kratos = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    )
    .is_some_and(|rules| rules.kratos());
    if kratos
        && let Some([x, y, w, h]) =
            crate::app::presentation::kratos_damage_text::damage_text_scissor(
                [tac_x, tac_y, tac_w, tac_h],
                target_height,
                renderer.frame_scale(screen),
            )
    {
        pass.set_scissor_rect(x, y, w, h);
        let overlay = match_state.match_presentation.atlases().selection_overlay();
        if let Some(overlay) = overlay {
            for (name, buffer, count) in pool.named_buffers() {
                if let Some(shape) = overlay.damage_text_shape(name) {
                    renderer.batch_renderer.draw_passthrough_range_bound(
                        &mut pass,
                        shape.texture(),
                        buffer,
                        renderer.batch_renderer.surface_camera_bind_group(),
                        0,
                        count,
                    );
                }
            }
        }
        draw_pooled_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            renderer.batch_renderer.surface_camera_bind_group(),
            pool,
            Some(renderer.bit_font.atlas()),
            "damage_text",
        );
    }

    // --- Screen-fixed UI: sidebar, messages, tooltips, cursor — UI camera (zoom=1.0) ---
    // Chrome owns the whole window: the sidebar column, the message list that
    // starts at the tactical origin, tooltips, and the cursor, which the native
    // engine draws over both regions. Release the tactical scissor before any of
    // it goes down.
    //
    // SidebarClass::BlitToScreen @ 0x006A70E0: the sidebar's surface, drawn
    // before this pass (`draw_sidebar_surface`), goes to the right-hand
    // column and the bar's to the strip left of it, scaled by the Sidebar
    // size. The copies scissor themselves.
    // A whole-map picture is battlefield only: a subscribed viewer draws the
    // battlefield alone (`telemetry_map_view`). The sidebar is anchored to
    // window coordinates, which land in the middle of the spectator's
    // dedicated whole-map target instead of outside it; skip both its blit
    // and its frame-pixel text. Normal matches never set this flag, so their
    // sidebar is unchanged.
    #[cfg(feature = "telemetry-dashboard")]
    let map_picture = renderer.spectator_view_size().is_some();
    #[cfg(not(feature = "telemetry-dashboard"))]
    let map_picture = false;
    if !map_picture && !platform.capture.world_only_preview() {
        if let Some(surface) = renderer.sidebar_surface.as_ref() {
            // The touch HUD's floating column shows only its radar.
            #[cfg(any(
                target_os = "android",
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            let hud_area = crate::app::mobile_hud::column_copy_area(
                &match_state.match_presentation,
                surface.frame(),
            );
            #[cfg(not(any(
                target_os = "android",
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            )))]
            let hud_area: Option<crate::ui::sidebar::Rect> = None;
            match hud_area {
                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
                Some(area) => surface.composite_area(
                    renderer.gpu.queue(),
                    &mut pass,
                    renderer.frame_scale(screen),
                    (target_width, target_height),
                    area,
                    crate::app::presentation::sidebar_render::touch_hud_side(
                        match_state.sim_runtime,
                        crate::app::shell_rules::active_rules(
                            rules_source,
                            shell_rules,
                            match_state.sim_runtime.rules(),
                        ),
                    ),
                ),
                _ => surface.composite(
                    &mut pass,
                    renderer.frame_scale(screen),
                    (target_width, target_height),
                ),
            }
        }
        // The column's text, where its copy would resample it, over the copy
        // within the column (`sidebar_surface::column_text`).
        if let crate::app::presentation::sidebar_surface::ColumnText::Frame(_) =
            crate::app::presentation::window_ui::sidebar_column_text(
                platform,
                renderer,
                screen,
                match_state.as_view(),
                settings,
            )
        {
            let [x, y, width, height] = renderer.frame_to_composition(
                screen,
                crate::app::presentation::sidebar_surface::sidebar_frame(
                    platform,
                    settings,
                    renderer,
                    screen,
                    match_state.match_presentation.sidebar_layout_spec(),
                )
                .column(),
            );
            pass.set_scissor_rect(x, y, width, height);
            for key in crate::app::presentation::sidebar_surface::TEXT_LAYERS {
                draw_pooled_ui_passthrough(
                    &mut pass,
                    &renderer.batch_renderer,
                    pool,
                    Some(renderer.bit_font.atlas()),
                    key,
                );
            }
        }
    }
    pass.set_scissor_rect(0, 0, target_width, target_height);
    // Phobos SuperWeaponSidebar: left-edge screen-fixed layers. Drawn via
    // `draw_pooled_ui_passthrough` (UI camera, no depth test or depth writes)
    // in exact painter's order so translucent darken and progress-clock passes
    // blend cleanly over cameos and labels without occluding later UI layers.
    {
        let presentation = &match_state.match_presentation;
        let chrome = crate::app::presentation::sidebar_render::current_sidebar_chrome(
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            presentation.atlases().sw_sidebar_art().map(|art| &art.texture),
            "sw_sidebar_chrome",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            presentation
                .atlases()
                .sidebar_cameo_atlas()
                .map(|atlas| &atlas.texture),
            "sw_sidebar_cameo",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            chrome
                .and_then(|atlas| atlas.darken.as_ref())
                .map(|mask| &mask.texture),
            "sw_sidebar_darken",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            renderer.bit_font.darken_texture(),
            "sw_sidebar_overlay",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "sw_sidebar_text",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            chrome.and_then(|atlas| atlas.gclock_texture.as_ref()),
            "sw_sidebar_gclock",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            presentation
                .atlases()
                .selection_overlay()
                .map(|overlay| overlay.white_texture()),
            "sw_sidebar_hover",
        );
    }
    // Experimental C&C 3-style Left Support Powers & Superweapons Sidebar.
    // Drawn via `draw_pooled_ui_passthrough` (UI camera, no depth test) so it
    // stays screen-fixed in exact painter's order above the battlefield and
    // below messages/tooltips.
    {
        let presentation = &match_state.match_presentation;
        let chrome = crate::app::presentation::sidebar_render::current_sidebar_chrome(
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
        );
        let panel_solid = presentation
            .atlases()
            .selection_overlay()
            .map(|o| o.white_texture());
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            panel_solid,
            "left_sw_chrome_fill",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            presentation
                .atlases()
                .sidebar_cameo_atlas()
                .map(|atlas| atlas.sidebar_texture()),
            "left_sw_cameo",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            chrome.and_then(|atlas| atlas.gclock_texture.as_ref()),
            "left_sw_gclock",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            renderer.bit_font.darken_texture(),
            "left_sw_overlay",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "left_sw_text",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            panel_solid,
            "left_sw_badge_fill",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "left_sw_badge_text",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "left_sw_chrome_text",
        );
    }
    // VERA `PerFactoryQueues=yes`: the bottom production bar over the
    // command bar, in painter's order: fills, the plate's tab art, cameos,
    // overlays and text, then the hover card. Only the number tags over
    // factories share the battlefield projection.
    {
        let presentation = &match_state.match_presentation;
        let chrome = crate::app::presentation::sidebar_render::current_sidebar_chrome(
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
        );
        let solid = presentation
            .atlases()
            .selection_overlay()
            .map(|overlay| overlay.white_texture());
        let cameos = presentation
            .atlases()
            .sidebar_cameo_atlas()
            .map(|atlas| &atlas.texture);
        let font = Some(renderer.bit_font.atlas());
        let batch = &renderer.batch_renderer;
        if pool.get("per_factory_tag_fill").is_some() {
            // A close-up of a factory near the edge must not cover controls.
            pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
            let world = batch.surface_camera_bind_group();
            draw_pooled_passthrough(&mut pass, batch, world, pool, solid, "per_factory_tag_fill");
            draw_pooled_passthrough(&mut pass, batch, world, pool, font, "per_factory_tag_text");
            pass.set_scissor_rect(0, 0, target_width, target_height);
        }
        for (lane, texture) in [
            ("per_factory_fill", solid),
            ("per_factory_art", chrome.map(|atlas| &atlas.texture)),
            ("per_factory_cameo", cameos),
            ("per_factory_over", solid),
            ("per_factory_text", font),
            ("per_factory_card_fill", solid),
            ("per_factory_card_cameo", cameos),
            ("per_factory_card_text", font),
            ("unit_panel", solid),
            ("unit_cameos", cameos),
            ("unit_badges", solid),
            ("unit_labels", font),
        ] {
            draw_pooled_ui_passthrough(&mut pass, batch, pool, texture, lane);
        }
    }
    // The message rows' black boxes: native rows render through the shared
    // text engine with the row's opaque-background style, which fills a black
    // box one pixel out on every side (0x4A5EB0 @ 0x4A5F61) behind each line
    // before its glyphs. Fill first, then the text, in the same screen-fixed
    // pass group; then the tooltip.
    //
    // The boxes and both solid tooltip quads come from one tintable texel —
    // the tooltip's fill is tinted pure black and its 1 px frame takes the
    // tip's text colour, which is what the retail pop-up shows. The darken
    // strip would have blended the tip into whatever it covers, so it is not
    // used here.
    let solid = match_state
        .match_presentation
        .atlases()
        .selection_overlay()
        .map(|o| o.white_texture());
    // VERA: the client modules' panels (`ui.wasm`, RFC 0001 section 10)
    // over the battlefield and the sidebar, where the pointer reaches them
    // before the chrome (`ui_modules::tree`), under the message rows. Each
    // stretch of picture-file runs goes down in a pass of its own on the
    // composition's encoded view, where the files' partly covered pixels
    // blend as their editor showed them; the rest stays in this pass
    // (`ui_modules::paint::stretches`).
    let exact = renderer.batch_renderer.draws_ui_encoded();
    let encoded_ui = exact.then(|| renderer.combat_light_renderer.encoded_composition_view());
    let panels = crate::app::ui_modules::paint::ModuleLayer::Panels;
    for (encoded, runs) in crate::app::ui_modules::paint::stretches(
        match_state.ui_modules.as_ref(),
        panels,
        exact,
    ) {
        match encoded_ui.as_ref().filter(|_| encoded) {
            Some(encoded) => {
                drop(pass);
                draw_module_runs_encoded(
                    encoder,
                    encoded,
                    renderer,
                    match_state.ui_modules.as_ref(),
                    &match_state.match_presentation,
                    pool,
                    panels,
                    runs,
                );
                pass = begin_main_load_pass(encoder, view, frame_depth);
                pass.set_scissor_rect(0, 0, target_width, target_height);
            }
            None => crate::app::ui_modules::paint::draw(
                &mut pass,
                renderer,
                match_state.ui_modules.as_ref(),
                &match_state.match_presentation,
                pool,
                panels,
                runs,
                false,
            ),
        }
    }
    let font = Some(renderer.bit_font.atlas());
    if text_in_frame {
        for (texture, key) in [(solid, "message_fill"), (font, "message_text")] {
            draw_pooled_ui(&mut pass, &renderer.batch_renderer, pool, texture, key);
        }
    }
    // VERA: the map's overlay (its module's nodes under `MapUI=overlay` and
    // its `[VeraUI]` parts), above the whole match interface; the tooltip
    // and the in-match dialogs go over it. Its picture files as the panels'.
    let overlay = crate::app::ui_modules::paint::ModuleLayer::Overlay;
    for (encoded, runs) in crate::app::ui_modules::paint::stretches(
        match_state.ui_modules.as_ref(),
        overlay,
        exact,
    ) {
        match encoded_ui.as_ref().filter(|_| encoded) {
            Some(encoded) => {
                drop(pass);
                draw_module_runs_encoded(
                    encoder,
                    encoded,
                    renderer,
                    match_state.ui_modules.as_ref(),
                    &match_state.match_presentation,
                    pool,
                    overlay,
                    runs,
                );
                pass = begin_main_load_pass(encoder, view, frame_depth);
                pass.set_scissor_rect(0, 0, target_width, target_height);
            }
            None => crate::app::ui_modules::paint::draw(
                &mut pass,
                renderer,
                match_state.ui_modules.as_ref(),
                &match_state.match_presentation,
                pool,
                overlay,
                runs,
                false,
            ),
        }
    }
    if text_in_frame {
        for (texture, key) in [
            (solid, "tooltip_fill"),
            (solid, "tooltip_border"),
            (font, "tooltip_text"),
        ] {
            draw_pooled_ui(&mut pass, &renderer.batch_renderer, pool, texture, key);
        }
    }
    // Tournament surrender confirmation over the live battlefield.
    draw_surrender(&surrender_overlay, &mut pass, renderer, shell_art, screen);
    // Active YR ScreenCaptureCommandClass::Execute (0x00537BC0) hides
    // WWMouse while copying the already-presented client. This frame keeps
    // every completed UI/sidebar surface and no cursor: the cursor goes over
    // its copies (`draw_software_cursor`, `window_ui::draw_battlefield`).
    drop(pass);
    renderer
        .retail_screenshot_frame_cache
        .stage_in_place_composition(
            renderer.game_frame_texture(),
            renderer.gpu.surface_format(),
            target_width,
            target_height,
            renderer.gpu.config().width,
            renderer.gpu.config().height,
        );
}

/// An unzoomed match's software cursor, over the window's copy of the frame.
pub fn draw_software_cursor(
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    cursor: Option<crate::app::presentation::ui_overlays::SoftwareCursorDraw>,
) {
    let Some(texture) = cursor.and_then(|draw| software_cursor_texture(presentation, draw)) else {
        return;
    };
    let mut pass = begin_main_load_pass(encoder, view, renderer.depth_target.surface_view());
    pass.set_scissor_rect(
        0,
        0,
        renderer.render_width(screen),
        renderer.render_height(screen),
    );
    draw_pooled_ui(
        &mut pass,
        &renderer.batch_renderer,
        &renderer.instance_pool,
        Some(texture),
        "software_cursor",
    );
}

// ---------------------------------------------------------------------------
// Draw helpers — thin wrappers around BatchRenderer methods with atlas lookup
// ---------------------------------------------------------------------------

/// The walk-ordered terrain tiles with each smudge after the tiles `cuts`
/// counts for it. `CellOverlay_TileDraw @ 0x00480350` blits a cell's tile,
/// then its smudge (`0x004804F5`, flags 0xE00: no Z read or write), inside
/// the tile walk: the tiles walked later still cover it where their Z
/// passes, and it lies under the cell-content layer that draws overlays.
/// What the remembered buildings' pixels are drawn through besides their
/// instances and runs: the building z-shape and each run's atlas page.
fn fogged_sources(
    presentation: &crate::app::presentation::state::MatchPresentationState,
    batch: &BatchRenderer,
    runs: &[super::draw_plan_lowering::ObjectDrawRun],
) -> Vec<wgpu::BindGroup> {
    use super::draw_plan_lowering::ObjectTexture;
    let zshape = presentation
        .atlases()
        .building_zshape()
        .map_or(batch.default_zshape_bind_group(), |z| &z.bind_group);
    let pages = runs.iter().filter_map(|run| match run.target {
        ObjectTexture::UnitAtlasPage(page) => {
            presentation.atlases().unit_atlas()?.pages().get(page)
        }
        ObjectTexture::ShpPage(page) | ObjectTexture::SpriteAtlasEdit(page, _) => {
            presentation.atlases().sprite_atlas()?.pages().get(page)
        }
        _ => None,
    });
    std::iter::once(zshape)
        .chain(pages.map(|page| &page.bind_group))
        .cloned()
        .collect()
}

/// Draw the remembered buildings on the ground.
fn draw_fogged_objects(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut crate::render::terrain_draw::TerrainDrawRenderer,
    tactical: [u32; 4],
    batch: &BatchRenderer,
    buffer: Option<(&wgpu::Buffer, u32)>,
    fogged: &super::draw_plan_lowering::ObjectLayerPass,
    atlases: &crate::app::presentation::state_owners::MatchAtlases,
    pose_cache: &crate::render::unit_pose_cache::VxlPoseFrameCache,
) {
    let zshape = atlases
        .building_zshape()
        .map_or(batch.default_zshape_bind_group(), |z| &z.bind_group);
    merge_passes::draw_native_object_pass(
        encoder,
        super::merge_passes::ObjectDrawPhase::Display,
        view,
        depth,
        terrain,
        tactical,
        batch,
        buffer,
        fogged,
        atlases.overlay_atlas(),
        atlases.unit_atlas(),
        Some(pose_cache),
        atlases.sprite_atlas(),
        atlases.palette_set(),
        zshape,
        None,
        None,
    );
}

fn draw_tiles_and_smudges<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    presentation: &'a crate::app::presentation::state::MatchPresentationState,
    cuts: &[u32],
    pages: &[u8],
) {
    let tiles = presentation.atlases().tile_atlas().zip(pool.get("terrain"));
    let smudges = presentation.atlases().overlay_atlas().zip(pool.get("smudge"));
    let draw_tiles = |pass: &mut wgpu::RenderPass<'a>, range: std::ops::Range<u32>| {
        if let Some((atlas, (buffer, count))) = tiles {
            let range = range.start.min(count)..range.end.min(count);
            match atlas.ground().and_then(|ground| ground.draw()) {
                Some(ground) => {
                    batch.draw_ground_range(pass, ground, &atlas.zdepth_bind_group, buffer, range);
                }
                None => batch.draw_zdepth_range(pass, &atlas.zdepth_bind_group, buffer, range),
            }
        }
    };
    let mut drawn = 0;
    let mut smudge = 0;
    if let Some((atlas, (buffer, count))) = smudges {
        let count = count.min(cuts.len() as u32);
        while smudge < count {
            let cut = cuts[smudge as usize];
            let page = pages.get(smudge as usize).copied().unwrap_or(0);
            let run = cuts[smudge as usize..count as usize]
                .iter()
                .enumerate()
                .take_while(|&(offset, &next)| {
                    next == cut && pages.get(smudge as usize + offset).copied().unwrap_or(0) == page
                })
                .count() as u32;
            draw_tiles(pass, drawn..cut.max(drawn));
            drawn = cut.max(drawn);
            let tex = atlas.page(page).unwrap_or(&atlas.texture);
            batch.draw_passthrough_range(pass, tex, buffer, smudge, run);
            smudge += run;
        }
    }
    draw_tiles(pass, drawn..u32::MAX);
}

/// Draw a pooled buffer with LessEqual depth test, depth write ON.
/// Used for the base terrain pass and UI/debug passes that write depth.
fn draw_pooled_no_depth<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    if let (Some(t), Some((buf, count))) = (tex, pool.get(key)) {
        batch.draw_with_buffer_no_depth(pass, t, buf, count);
    }
}

/// Draw with the UI camera (zoom=1.0) for screen-fixed elements.
/// Uses the overlay pipeline (LessEqual, writes depth) with bind group 0 set to
/// the UI camera, so messages, tooltips, and cursor stay at fixed screen
/// positions regardless of zoom.
fn draw_pooled_ui<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    draw_pooled_with_camera(pass, batch, batch.ui_camera_bind_group(), pool, tex, key);
}

/// The overlay pipeline with `camera` as bind group 0: the UI camera, or the
/// sidebar camera for the sidebar's surface.
fn draw_pooled_with_camera(
    pass: &mut wgpu::RenderPass<'_>,
    batch: &BatchRenderer,
    camera: &wgpu::BindGroup,
    pool: &InstanceBufferPool,
    tex: Option<&BatchTexture>,
    key: &'static str,
) {
    if let (Some(t), Some((buf, count))) = (tex, pool.get(key)) {
        if count == 0 {
            return;
        }
        pass.set_pipeline(batch.overlay_pipeline());
        pass.set_bind_group(0, camera, &[]);
        pass.set_bind_group(1, &t.bind_group, &[]);
        pass.set_vertex_buffer(0, buf.slice(..));
        pass.draw(0..6, 0..count);
    }
}

/// VERA's ground marks: world-surface stores at neutral A, before wheel zoom.
pub(super) fn draw_pooled_surface_lines<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    if let (Some(t), Some((buf, count))) = (tex, pool.get(key)) {
        batch.draw_surface_stores(pass, t, buf, count);
    }
}

/// Native path, rally and planning strokes belong to the world surface,
/// before wheel zoom. Their dashed stores keep or skip each pixel by the
/// live A on the GPU.
pub(super) fn draw_pooled_surface_strokes<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    key: &'static str,
) {
    if let Some((buf, count)) = pool.get(key) {
        batch.draw_surface_strokes(pass, buf, count);
    }
}

/// Client module layer `layer`'s runs `runs` (its picture files) in a pass
/// of their own on the composition's encoded view `view`, with no depth:
/// their pixels blend on the stored bytes (`ui_modules::paint::stretches`).
/// The frame's pass is ended before and begun again after it.
fn draw_module_runs_encoded(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    renderer: &crate::app::renderer_state::RendererState,
    ui_modules: Option<&crate::app::ui_modules::UiModules>,
    presentation: &crate::app::presentation::state::MatchPresentationState,
    pool: &InstanceBufferPool,
    layer: crate::app::ui_modules::paint::ModuleLayer,
    runs: std::ops::Range<usize>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Client module layer (encoded)"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    crate::app::ui_modules::paint::draw(
        &mut pass,
        renderer,
        ui_modules,
        presentation,
        pool,
        layer,
        runs,
        true,
    );
}

/// The client modules' picture files over the battlefield
/// (`ui_modules::field`): each run of the `module_field_sheets` stream from
/// its sheet, `sheets` naming each run's.
fn draw_module_field_sheets<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    renderer: &'a crate::app::renderer_state::RendererState,
    ui_modules: Option<&'a crate::app::ui_modules::UiModules>,
    pool: &'a InstanceBufferPool,
    sheets: &[(u16, std::ops::Range<u32>)],
) {
    let (Some(ui), Some((buffer, _))) = (ui_modules, pool.get("module_field_sheets")) else {
        return;
    };
    let batch = &renderer.batch_renderer;
    for (sheet, run) in sheets {
        if let Some(texture) = ui.picture_sheet(*sheet) {
            batch.draw_passthrough_range_bound(
                pass,
                texture,
                buffer,
                batch.surface_camera_bind_group(),
                run.start,
                run.len() as u32,
            );
        }
    }
}

fn draw_pooled_passthrough<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    camera: &'a wgpu::BindGroup,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    if let (Some(t), Some((buf, count))) = (tex, pool.get(key)) {
        batch.draw_passthrough_range_bound(pass, t, buf, camera, 0, count);
    }
}

fn draw_pooled_ui_passthrough<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    draw_pooled_passthrough(pass, batch, batch.ui_camera_bind_group(), pool, tex, key);
}

/// Adjacent runs of equal draws preserve the sweep exactly; grouping every
/// wall or every bridge together would change color/depth ties against
/// nearby bodies.
fn cell_body_runs(draws: &[CellBodyDraw]) -> Vec<(u32, u32, CellBodyDraw)> {
    let mut runs = Vec::new();
    let mut start = 0;
    while start < draws.len() {
        let draw = draws[start];
        let mut end = start + 1;
        while end < draws.len() && draws[end] == draw {
            end += 1;
        }
        runs.push((start as u32, (end - start) as u32, draw));
        start = end;
    }
    runs
}

/// Draw the cell body sweep in its uploaded order. The bodies share one
/// pipeline and differ only in atlas: Cell47F80B flags4E00 selects the opaque
/// SHP leaf4990E0, strict signed candidate<oldZ unlike TMP547CF0's <= policy,
/// through the native SHP row/gradient owner and its read/write pipeline.
pub(crate) fn draw_pooled_cell_bodies<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    overlay_atlas: Option<&'a OverlayAtlas>,
    bridge_atlas: Option<&'a BridgeAtlas>,
    key: &'static str,
    draws: &[CellBodyDraw],
) {
    let Some((buf, count)) = pool.get(key) else {
        return;
    };
    assert_eq!(
        count as usize,
        draws.len(),
        "cell body draws must describe the uploaded buffer"
    );
    for (start, count, draw) in cell_body_runs(draws) {
        let texture = match draw.atlas {
            CellBodyAtlas::Overlay => overlay_atlas.map(|atlas| {
                (
                    &atlas.texture,
                    atlas
                        .zshape_bind_group()
                        .unwrap_or_else(|| batch.default_zshape_bind_group()),
                )
            }),
            CellBodyAtlas::Overlay4x => overlay_atlas.and_then(|atlas| {
                Some((
                    atlas.page(1)?,
                    atlas
                        .zshape_bind_group()
                        .unwrap_or_else(|| batch.default_zshape_bind_group()),
                ))
            }),
            CellBodyAtlas::Bridge => {
                bridge_atlas.map(|atlas| (atlas.texture.for_draw(), batch.default_zshape_bind_group()))
            }
            CellBodyAtlas::Bridge4x => bridge_atlas.and_then(|atlas| {
                Some((atlas.page(1)?, batch.default_zshape_bind_group()))
            }),
        };
        let Some((texture, zshape)) = texture else {
            continue;
        };
        if draw.render_z == RenderZPolicy::None {
            batch.draw_passthrough_range(pass, texture, buf, start, count);
        } else {
            batch.draw_zsprite_range(
                pass,
                texture,
                zshape,
                buf,
                start,
                count,
                matches!(
                    draw.render_z,
                    RenderZPolicy::ReadWrite | RenderZPolicy::AlphaReadWrite
                ),
            );
        }
    }
}

/// Submit the bridge shadow cell sweep between overlay bodies and objects.
pub(crate) fn draw_bridge_shadows(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut crate::render::terrain_draw::TerrainDrawRenderer,
    tactical: [u32; 4],
    batch: &BatchRenderer,
    buffer: Option<(&wgpu::Buffer, u32)>,
    instances: &[SpriteInstance],
    projected_count: u32,
    texture: Option<&BatchTexture>,
) -> crate::render::terrain_draw::TerrainBatchStats {
    let (Some((buffer, count)), Some(texture)) = (buffer, texture) else {
        return Default::default();
    };
    assert_eq!(count as usize, instances.len());
    let native_count = count - projected_count;
    let mut stats = terrain.draw_span(
        encoder,
        color,
        depth,
        batch,
        |_| Some(texture),
        buffer,
        instances,
        (0..native_count).map(
            |index| crate::render::terrain_draw::DestinationEditCommand {
                index,
                piece: crate::render::terrain_draw::TerrainPiece::Shadow,
                render_z: RenderZPolicy::ReadWrite,
                atlas_slot: 0,
            },
        ),
        tactical,
    );
    if projected_count != 0 {
        stats.accumulate(terrain.draw_projected_bridge_shadows(
            encoder,
            color,
            depth,
            batch,
            texture,
            buffer,
            instances,
            native_count..count,
            tactical,
        ));
    }
    stats
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::{CellBodyAtlas, CellBodyDraw, RenderZPolicy, cell_body_runs};
    // Keep byte offsets and slices in the same source on LF and CRLF checkouts.
    static PRODUCTION: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        include_str!("draw_passes.rs")
            .split_once("\nmod tests {")
            .expect("production source before tests")
            .0
            .replace("\r\n", "\n")
    });

    #[test]
    fn cell_body_runs_keep_the_sweep_across_atlases_and_policies() {
        use RenderZPolicy::{None, ReadWrite};
        let draw = |atlas, render_z| CellBodyDraw { atlas, render_z };
        let wall = draw(CellBodyAtlas::Overlay, ReadWrite);
        let ore = draw(CellBodyAtlas::Overlay, None);
        let bridge = draw(CellBodyAtlas::Bridge, ReadWrite);
        assert_eq!(
            cell_body_runs(&[ore, wall, wall, bridge, wall]),
            [(0, 1, ore), (1, 2, wall), (3, 1, bridge), (4, 1, wall)]
        );
        assert!(cell_body_runs(&[]).is_empty());
    }

    fn source_offset(needle: &str) -> usize {
        PRODUCTION
            .find(needle)
            .unwrap_or_else(|| panic!("missing production draw anchor {needle:?}"))
    }

    #[test]
    fn ground_marks_follow_the_kept_ground_and_precede_buildings_and_objects() {
        let kept = source_offset(".keep(renderer.gpu.device(), encoder)");
        let coverage = source_offset("renderer.radar_coverage.draw_sheet(");
        let marks = source_offset("\"ground_marks\"");
        let rings = source_offset("\"ground_strokes\"");
        let building_bases = source_offset("ObjectDrawPhase::BuildingBase");
        let objects = source_offset("for layer in 0..=3 {");
        assert!(kept < coverage, "coverage stays out of the terrain cache");
        assert!(coverage < marks, "formation marks stay above radar coverage");
        assert!(
            marks < rings,
            "the ferry's circles follow the formation dots"
        );
        assert!(rings < building_bases && rings < objects);
    }

    /// Base terrain 0x006D3470 draws the remembered buildings between the
    /// tiles and smudges and the cell content (0x006D3290).
    #[test]
    fn fogged_snapshots_draw_between_the_ground_and_the_cell_bodies() {
        let ground = source_offset(".keep_ground(renderer.gpu.device(), encoder, ground)");
        let fogged = source_offset("pool.get(\"fogged_objects\")");
        let cell_bodies = source_offset("\"cell_body\",");
        let bridge_shadows = source_offset("pool.get(\"overlay_bridge_body_shadow\")");
        assert!(ground < fogged && fogged < cell_bodies && cell_bodies < bridge_shadows);
    }

    #[test]
    fn gsi_13_01_pixel_fx_and_timers_precede_native_outcome_and_chrono_capture() {
        let first_rally = source_offset("\"factory_rally_first\"");
        let ion_blasts = source_offset(".draw_ion_blasts(encoder, view)");
        let building_bases = source_offset("ObjectDrawPhase::BuildingBase");
        let objects = source_offset("for layer in 0..=3 {");
        let combat_lights = source_offset("data.persistent_lights.clone().collect()");
        let second_rally = source_offset("\"factory_rally_second\"");
        let target_lines = source_offset("\"target_lines\"");
        let tactical_lines = source_offset("&[data.tactical_lines]");
        let status = source_offset("super::object_extras::draw_object_extras(");
        let placement = source_offset("pool.get(\"placement\")");
        let sparkle = source_offset("pool.get(\"cell_sparkles\")");
        let health = source_offset("super::object_extras::draw_frame_health(");
        let border = source_offset("pool.get(\"map_border\")");
        let timer_fill = source_offset("\"super_timer_fill\"");
        let timer_text = source_offset("\"super_timer_text\"");
        let outcome_start = source_offset("// TacticalDraw6D4B25->6D4E20");
        let outcome_shape = source_offset("\"outcome_shape\"");
        let outcome_text = source_offset("\"outcome_text\"");
        let chrono_capture = source_offset(".draw_tactical(");
        let rolling_damage = source_offset("\"damage_text\"");
        let screen_fixed = source_offset("// --- Screen-fixed UI:");
        let sidebar_blit = source_offset("surface.composite(");
        let full_window_scissor =
            source_offset("pass.set_scissor_rect(0, 0, target_width, target_height);");
        let first_screen_submission = source_offset("\"message_text\"");
        let tooltip_text = source_offset("\"tooltip_text\"");
        let pre_cursor_capture = source_offset(".stage_in_place_composition(");
        let cursor = source_offset("\"software_cursor\"");

        // Original6D4648,6D4656,6D465F: IonBlast DrawAll between the first
        // rally pass and the object loop.
        assert!(building_bases < first_rally);
        assert!(first_rally < ion_blasts);
        assert!(ion_blasts < objects);
        // Original6D4648,6D4664,6D46CF,6D4750. A is now consumed by
        // each world blitter, so there is no final framebuffer multiply.
        assert!(first_rally < combat_lights);
        assert!(combat_lights < second_rally);
        // 0x006D46D8 draws the PLACE cells before the lines at 0x006D4750.
        assert!(second_rally < placement);
        assert!(placement < target_lines);
        assert!(target_lines < tactical_lines);
        // Unit vt110 DrawExtras completes inside6D8DB0, before6D4664.
        assert!(status < combat_lights);
        assert!(status < placement);
        assert!(placement < sparkle);
        // 6D492B, then timer lines6D4941..6D4B25 and tactical text6D4E20.
        // The result owner supplies either GRFXTXT or its CSF fallback.
        let beams = source_offset("renderer.radar_coverage.draw_air_beams(");
        let contacts = source_offset("renderer.radar_coverage.draw_contacts(");
        assert!(sparkle < beams && beams < contacts);
        assert!(contacts < health && health < border);
        assert!(border < timer_fill);
        assert!(timer_fill < timer_text);
        assert!(timer_text < outcome_start);
        assert!(outcome_start < outcome_shape);
        assert!(outcome_shape < outcome_text);
        assert!(outcome_text < chrono_capture);
        assert!(chrono_capture < rolling_damage && rolling_damage < screen_fixed);
        // The sidebar blits scissor to the column and strip; the rest of the
        // chrome owns the whole frame.
        assert!(screen_fixed < sidebar_blit);
        assert!(sidebar_blit < full_window_scissor);
        assert!(full_window_scissor < first_screen_submission);
        assert!(tooltip_text < pre_cursor_capture);
        // The software cursor draws after the retained composition.
        assert!(pre_cursor_capture < cursor);

        let timer_tail = &PRODUCTION[sparkle..outcome_start];
        assert_eq!(
            timer_tail.matches(".draw").count() + timer_tail.matches("draw_pooled").count(),
            8,
            "PixelFX, air beams, radar contacts, the map border, the two timer submissions and VERA's module battlefield layer \
             (its fills and named pictures, then its text after its picture files) \
             precede the native result draw"
        );
    }

    #[test]
    fn gsi_04_01_retained_sidebar_radar_subpass_ends_with_content_boundary() {
        let chrome = source_offset("\"sidebar_chrome\"");
        let cameo = source_offset("\"sidebar_cameo\"");
        let cameo_hover = source_offset("\"sidebar_cameo_hover\"");
        let gclock = source_offset("\"sidebar_gclock\"");
        let unavailable = source_offset("\"sidebar_unavailable\"");
        let flash = source_offset("\"sidebar_flash\"");
        let queue_fill = source_offset("\"sidebar_queue_overlay\"");
        let queue_text = source_offset("\"sidebar_queue_text\"");
        let label_overlay = source_offset("\"sidebar_label_overlay\"");
        let label_text = source_offset("\"sidebar_label_text\"");
        let cameo_overlay = source_offset("\"sidebar_cameo_overlay\"");
        let sidebar_text = source_offset("\"sidebar_text\"");
        let radar_anim = source_offset("\"radar_anim\"");
        let minimap = source_offset("\"minimap\"");
        let viewport = source_offset("\"viewport_rect\"");
        let boundary = source_offset("\"radar_content_boundary\"");
        let message = source_offset("\"message_text\"");

        assert!(chrome < cameo);
        assert!(cameo < cameo_hover);
        assert!(cameo_hover < unavailable);
        assert!(unavailable < flash);
        assert!(flash < queue_fill);
        assert!(queue_fill < queue_text);
        assert!(queue_text < label_overlay);
        assert!(label_overlay < label_text);
        assert!(label_text < gclock);
        assert!(gclock < cameo_overlay);
        assert!(cameo_overlay < sidebar_text);
        assert!(sidebar_text < radar_anim);
        assert!(radar_anim < minimap);
        let contacts = source_offset("renderer.radar_coverage.draw_minimap(");
        assert!(minimap < contacts && contacts < viewport);
        assert!(viewport < boundary);
        assert!(boundary < message);

        // An oversize native viewport edge may leave the 140x108 aperture but
        // still remain inside g_SidebarSurface. No later retained-sidebar or
        // radar batch may repaint that accepted line before the screen-overlay
        // strata begin.
        let retained_tail = &PRODUCTION[boundary..message];
        for later_retained_batch in [
            "\"sidebar_chrome\"",
            "\"sidebar_cameo\"",
            "\"sidebar_gclock\"",
            "\"sidebar_unavailable\"",
            "\"sidebar_flash\"",
            "\"sidebar_queue_overlay\"",
            "\"sidebar_queue_text\"",
            "\"sidebar_label_overlay\"",
            "\"sidebar_label_text\"",
            "\"sidebar_cameo_overlay\"",
            "\"sidebar_text\"",
            "\"radar_anim\"",
            "\"minimap\"",
            "\"viewport_rect\"",
        ] {
            assert!(
                !retained_tail.contains(later_retained_batch),
                "{later_retained_batch} must not overwrite the final radar outline"
            );
        }
    }

    /// SidebarClass::BlitToScreen (`6A70E0`) copies a finished
    /// g_SidebarSurface: VERA draws the whole surface before the frame pass
    /// begins, and copies it in after the tactical writes, before messages.
    #[test]
    fn gsi_04_01_sidebar_surface_is_finished_before_its_blit() {
        let surface_pass = source_offset("draw_sidebar_surface(\n        platform,");
        let frame_pass = source_offset("begin_main_pass(encoder, view, &world_depth)");
        let timer_text = source_offset("\"super_timer_text\"");
        let blit = source_offset("surface.composite(");
        let message = source_offset("\"message_text\"");

        assert!(surface_pass < frame_pass);
        assert!(timer_text < blit);
        assert!(blit < message);

        // No sidebar or bar layer draws in the frame pass, so the frame keeps
        // no sidebar depth: the tooltips and the cursor show over the radar.
        // The column's text may go over the copy there, without depth
        // (`sidebar_surface::column_text`).
        for layer in [
            "\"sidebar_chrome\"",
            "\"sidebar_cameo\"",
            "\"sidebar_gclock\"",
            "\"sidebar_cameo_overlay\"",
            "\"sidebar_text\"",
            "\"radar_anim\"",
            "\"minimap\"",
            "\"viewport_rect\"",
            "\"radar_content_boundary\"",
            "\"command_bar\"",
        ] {
            assert!(source_offset(layer) < frame_pass, "{layer}");
            assert!(!PRODUCTION[frame_pass..].contains(layer), "{layer}");
        }
    }

    /// gamemd's pop-up hides what it lands on, so its fill is a solid texel
    /// tinted black. Binding the sidebar darken strip instead (175/255 alpha)
    /// reads as a translucent box, which is what this pins out.
    #[test]
    fn tooltip_fill_binds_the_solid_texel_not_the_darken_strip() {
        let binding = source_offset("let solid = match_state");
        let fill = source_offset("\"tooltip_fill\"");
        let border = source_offset("\"tooltip_border\"");
        assert!(binding < fill);
        let slice = &PRODUCTION[binding..border];
        assert!(
            !slice.contains("darken_texture"),
            "tooltip lanes must not draw with the translucent darken strip"
        );
        assert!(fill < border);
    }

    /// Phobos' superweapon sidebar must draw in passthrough painter's order so
    /// translucent darken and gclock layers blend without writing frame depth
    /// and never depth-reject labels, hover outlines, messages or tooltips.
    #[test]
    fn sw_sidebar_draws_in_passthrough_painters_order() {
        let start = source_offset("// Phobos SuperWeaponSidebar:");
        let end = source_offset("// Experimental C&C 3-style Left Support Powers");
        let block = &PRODUCTION[start..end];
        assert!(
            !block.contains("draw_pooled_ui("),
            "sw_sidebar_* must use draw_pooled_ui_passthrough, not depth-writing draw_pooled_ui"
        );
        let order = [
            "\"sw_sidebar_chrome\"",
            "\"sw_sidebar_cameo\"",
            "\"sw_sidebar_darken\"",
            "\"sw_sidebar_overlay\"",
            "\"sw_sidebar_text\"",
            "\"sw_sidebar_gclock\"",
            "\"sw_sidebar_hover\"",
        ];
        let offsets: Vec<usize> = order
            .iter()
            .map(|key| block.find(key).unwrap_or_else(|| panic!("missing {key}")))
            .collect();
        for pair in offsets.windows(2) {
            assert!(pair[0] < pair[1], "unexpected sw_sidebar draw order: {offsets:?}");
        }
    }
}

#[cfg(all(test, tests_app_presentation_render))]
#[path = "tmp_clear_gpu_tests.rs"]
mod tmp_clear_gpu_tests;
