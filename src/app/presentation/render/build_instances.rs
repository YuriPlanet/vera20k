//! Per-frame sprite instance builders — grouped by rendering phase.
//!
//! Each function builds one phase of the rendering pipeline and returns a struct
//! holding the instance vectors. This makes the pipeline flow in `render_game()`
//! scannable: build world → build debug → build UI → build sidebar → build fog.
//!
//! ## Dependency rules
//! - Internal to `presentation::render` — only called from mod.rs.

use crate::app::PlatformState;
use crate::app::diagnostics::debug_overlays;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::diagnostics::state::{DebugOverlay, DebugOverlays};
use crate::app::input::commands::preferred_local_owner;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::instances;
use crate::app::presentation::sidebar_render::{
    active_minimap_screen_rect, build_command_bar_instances, build_sidebar_cameo_instances,
    build_sidebar_chrome_instances, current_sidebar_view,
};
use crate::app::presentation::ui_overlays::{
    build_building_status_instances, build_control_group_status_instances,
    build_software_cursor_instances,
};
use crate::app::presentation::world::{PresentationMatch, PresentationMatchMut};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::map::terrain::TilePlacement;
use crate::map::theater::TileKey;
use crate::render::batch::SpriteInstance;
use crate::render::surface_line::SurfaceStroke;
use crate::ui::game_screen::GameScreen;
use crate::util::time::{Duration, Instant};
#[path = "bridge_picker.rs"]
mod bridge_picker;
#[path = "build_area_lines.rs"]
mod build_area_lines;
#[path = "ferry_lines.rs"]
mod ferry_lines;
#[path = "guard_zone_lines.rs"]
mod guard_zone_lines;
#[path = "kratos_building_range.rs"]
mod kratos_building_range;
#[path = "planning_lines.rs"]
mod planning_lines;
use crate::app::strings::Strings;

// ---------------------------------------------------------------------------
// Phase structs — group related instance vectors for clean data flow
// ---------------------------------------------------------------------------

/// Game-world sprite instances: terrain tiles, overlays, entities, bridges.
pub(super) struct WorldInstances {
    pub terrain: crate::render::terrain_instances::TerrainInstances,
    /// Every overlay body, high bridge or ordinary, in the cell body sweep's
    /// order, with each instance's draw beside it.
    pub cell_bodies: Vec<SpriteInstance>,
    pub cell_body_draws: Vec<instances::CellBodyDraw>,
    /// Represented Display parents in their five retained native layer orders.
    pub object_layers: [super::draw_plan_lowering::ObjectLayerPass; 5],
    /// Native separate FoggedObject drawing pass before live building bases.
    pub fogged_objects: super::draw_plan_lowering::ObjectLayerPass,
    /// One BuildingClass::Array-ordered text sweep after Ground2 bodies.
    pub building_status_text: crate::app::presentation::ui_overlays::BuildingStatusTextInstances,
    /// Static smudge decals (craters, scorches) in the tile walk's order.
    pub smudge: Vec<SpriteInstance>,
    /// For each smudge, how many walk-ordered terrain tiles draw before it
    /// (`render::smudge::VisibleSmudges::cuts`).
    pub smudge_cuts: Vec<u32>,
    /// Per smudge, the overlay atlas page (`0` = primary 1x/2x, `1` = compact 4x).
    pub smudge_pages: Vec<u8>,
    pub bridge_body_shadow: Vec<SpriteInstance>,
    pub projected_bridge_shadow_count: u32,
    /// Actual particle pieces observed by the existing map diagnostic policy.
    pub particle_draws: Option<Vec<instances::ParticleDrawObservation>>,
    /// PixelFX water/ore sparkles — 1-pixel cell dots emitted per frame.
    /// Empty when the live `[Options] DetailLevel` projection is zero.
    pub cell_sparkles: Vec<SpriteInstance>,
    /// The mod's and the map's status templates over the battlefield
    /// (`ui_modules::field`).
    pub module_field: crate::app::ui_modules::field::FieldInstances,
    /// What the terrain tile walk and the Display object walk took, for the
    /// performance panel's Most CPU row (`RenderPhases::terrain`,
    /// `RenderPhases::objects`).
    pub spans: WorldSpans,
    /// Number of parents added by the visible object pass.
    #[cfg(feature = "perf")]
    pub object_plans: usize,
    #[cfg(feature = "perf")]
    pub display_effects: Duration,
    /// Particle preparation is included in display_effects.
    #[cfg(feature = "perf")]
    pub particle_build: instances::ParticleBuildStats,
}

/// Two parts of phase 1's time, measured inside `build_world_instances`.
#[derive(Clone, Copy, Default)]
pub(super) struct WorldSpans {
    /// The visible terrain tiles.
    pub terrain: Duration,
    /// The Display members: units, infantry, buildings, debris and bullets,
    /// voxel image renders included.
    pub objects: Duration,
}

/// Debug visualization overlays (toggled by hotkeys at runtime).
pub(super) struct DebugInstances {
    pub pathgrid: Vec<SpriteInstance>,
    pub cell_grid: Vec<SpriteInstance>,
    pub path: Vec<SpriteInstance>,
    /// Numbered foot route: three vectors because one batch binds one texture.
    pub foot_stroke: Vec<SpriteInstance>,
    pub foot_nodes: Vec<SpriteInstance>,
    pub foot_text: Vec<SpriteInstance>,
    pub heightmap: Vec<SpriteInstance>,
}

/// In-game UI overlays: health bars, placement preview, cursor.
#[derive(Default)]
pub(super) struct UiInstances {
    pub software_cursor: Vec<SpriteInstance>,
    /// The frame `software_cursor` was built from, whose texture draws it.
    pub software_cursor_draw: Option<crate::app::presentation::ui_overlays::SoftwareCursorDraw>,
    pub drag: Option<[SpriteInstance; 4]>,
    /// World-surface stores that lie on the ground: drawn before the
    /// buildings and objects, which cover them. The VERA formation line's
    /// dots, then the ferry's circles.
    pub ground_marks: Vec<SpriteInstance>,
    pub ground_strokes: Vec<SurfaceStroke>,
    pub placement: Vec<SpriteInstance>,
    /// Kratos `BuildingRange.Mode=LINE|CELL` strokes, drawn after the PLACE
    /// cells and before the Phobos placement ghost.
    pub building_range_lines: Vec<SurfaceStroke>,
    /// Kratos `BuildingRange.Mode=SHP` centered sprites.
    pub building_range_shapes: Vec<SpriteInstance>,
    /// SHP file name for `building_range_shapes`, used to bind its atlas.
    pub building_range_shape: Option<String>,
    /// Phobos placement preview artwork, drawn after the PLACE cells when
    /// Phobos plays.
    pub placement_ghost: Vec<SpriteInstance>,
    pub target_line: Vec<SurfaceStroke>,
    /// The static perimeter shares the late line pass but needs no redraw clock.
    pub target_line_animated: bool,
    pub tactical_line_calls: Vec<crate::app::presentation::airstrike_lines::TacticalLineCall>,
    pub factory_rally_first: Vec<SurfaceStroke>,
    pub factory_rally_second: Vec<SurfaceStroke>,
    /// One stream per beacon row: each row has its own House Convert strip.
    pub beacons: Vec<Vec<SpriteInstance>>,
    pub ice_charge_clocks: Vec<SpriteInstance>,
}

/// Sidebar chrome, cameos, text, minimap, and radar animation.
#[derive(Default)]
pub(super) struct SidebarInstances {
    /// The sidebar surface's layers, in layout space (`ui::sidebar::frame`).
    pub chrome: Vec<SpriteInstance>,
    /// The bottom command bar's surface layer, in layout space too.
    pub command_bar: Vec<SpriteInstance>,
    /// Whether `chrome` and `command_bar` draw from the smooth sidebar's copy
    /// of the chrome (`render::sidebar_smoothing`) rather than the atlas.
    pub smooth_chrome: bool,
    pub smooth_command_bar: bool,
    pub cameo: Vec<SpriteInstance>,
    pub cameo_hover: Vec<SpriteInstance>,
    pub unavailable: Vec<SpriteInstance>,
    pub flash: Vec<SpriteInstance>,
    pub gclock: Vec<SpriteInstance>,
    pub cameo_overlay: Vec<SpriteInstance>,
    pub queue_overlay: Vec<SpriteInstance>,
    pub queue_text: Vec<SpriteInstance>,
    pub label_overlay: Vec<SpriteInstance>,
    pub label_text: Vec<SpriteInstance>,
    pub text: Vec<SpriteInstance>,
    pub sw_sidebar_chrome: Vec<SpriteInstance>,
    pub sw_sidebar_cameo: Vec<SpriteInstance>,
    pub sw_sidebar_darken: Vec<SpriteInstance>,
    pub sw_sidebar_gclock: Vec<SpriteInstance>,
    pub sw_sidebar_hover: Vec<SpriteInstance>,
    pub sw_sidebar_overlay: Vec<SpriteInstance>,
    pub sw_sidebar_text: Vec<SpriteInstance>,
    /// VERA experimental `PerFactoryQueues=yes`: the bottom production bar's
    /// screen-fixed lanes (`presentation::per_factory_bar`).
    pub per_factory: crate::app::presentation::per_factory_bar::PerFactoryBarInstances,
    pub left_sw_bar: crate::app::presentation::left_sw_bar::LeftSwBarInstances,
    pub minimap: Vec<SpriteInstance>,
    pub viewport_rect: Vec<SpriteInstance>,
    pub content_boundary: Vec<SpriteInstance>,
    pub radar_anim: Vec<SpriteInstance>,
    /// The revision of the retained sidebar view these instances drew,
    /// `None` when none drew.
    pub view_revision: Option<u64>,
}

impl SidebarInstances {
    /// Observe the exact vectors that the upload and draw phases consume.
    pub(super) fn emitted_instance_counts(&self) -> super::GameRenderInstanceCounts {
        super::GameRenderInstanceCounts::from_lengths(
            self.minimap.len(),
            self.viewport_rect.len(),
            self.radar_anim.len(),
            self.text.len() + self.queue_text.len() + self.label_text.len(),
        )
    }
}

// ---------------------------------------------------------------------------
// Phase 1: Game world (terrain, overlays, entities)
// ---------------------------------------------------------------------------

fn lookup_exact_terrain_variant<T>(
    tile_id: u16,
    sub_tile: u8,
    variant: u8,
    lookup: impl FnOnce(TileKey) -> Option<T>,
) -> Option<T> {
    lookup(TileKey {
        tile_id,
        sub_tile,
        variant,
    })
}

/// Whether the TechnoExtras path draws an entity's frozen convenience rows.
/// Buildings are excluded: their rows are drawn by
/// `build_building_status_instances` at the building status anchor. Drawing
/// them here too showed two repair countdowns over a captured-and-repairing
/// neutral building. Foot and air units keep their rows here.
fn convenience_info_lines_admitted(
    convenience_help: bool,
    viewer_allied: bool,
    category: crate::map::entities::EntityCategory,
) -> bool {
    convenience_help && viewer_allied && !category.is_structure()
}

/// Build all game-world sprite instances: terrain tiles, map overlays, bridges,
/// VXL units, SHP buildings/infantry, AnimClass objects, damage fires.
/// Ground parents retain Display order; residual effect buckets still sort depth.
/// The SHP visitor, as the unit visitor draws a Carryall's SHP cargo with it.
fn shp_cargo<'a, V>(shp: &'a mut Option<V>) -> Option<&'a mut instances::ShpVisit<'a>>
where
    V: FnMut(
            &mut crate::app::renderer_state::UnitFrameCaches,
            instances::ShpDraw<'_>,
            &crate::app::presentation::frame::ObjectRecord,
        ) + 'a,
{
    shp.as_mut()
        .map(|visit| visit as &mut instances::ShpVisit<'a>)
}

pub(super) fn build_world_instances(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    sw: f32,
    sh: f32,
    bracket_palette: Option<[u16; 2]>,
    cursor: &crate::app::input::cursor::CursorTargets,
) -> WorldInstances {
    let hover = cursor.hover;
    let smooth_lighting = renderer.smooth_lightmap.is_enabled();
    let terrain_started = Instant::now();
    // The draw before hands its tile list back (`render_game`).
    let terrain_buffer = match_state
        .match_presentation
        .huds_mut()
        .take_terrain_scratch();
    // Terrain tiles use the selected TMP owner exactly. A sparse/null cell in
    // a positive suffix remains absent instead of borrowing pristine UVs.
    let uv_fn_closure;
    let z_data_fn_closure;
    let (uv_fn, has_z_data_fn): (
        Option<&dyn Fn(u16, u8, u8) -> Option<TilePlacement>>,
        Option<&dyn Fn(u16, u8, u8) -> bool>,
    ) = if let Some(atlas) = match_state.match_presentation.atlases().tile_atlas() {
        uv_fn_closure = |tile_id: u16, sub_tile: u8, variant: u8| -> Option<TilePlacement> {
            let uv =
                lookup_exact_terrain_variant(tile_id, sub_tile, variant, |key| atlas.get_uv(key))?;
            Some(TilePlacement {
                uv_origin: uv.uv_origin,
                uv_size: uv.uv_size,
                pixel_size: uv.pixel_size,
                draw_offset: uv.draw_offset,
            })
        };
        z_data_fn_closure = |tile_id: u16, sub_tile: u8, variant: u8| -> bool {
            lookup_exact_terrain_variant(tile_id, sub_tile, variant, |key| atlas.get_uv(key))
                .is_some_and(|uv| uv.has_z_data)
        };
        (Some(&uv_fn_closure), Some(&z_data_fn_closure))
    } else {
        (None, None)
    };
    let terrain = if let Some(grid) = match_state.match_presentation.map_view().terrain_draw_grid() {
        // Terrain draws regardless of shroud — the native tile walk has no
        // explored gate (`CellOverlay_TileDraw @ 0x00480350`); the flat shroud
        // curtain blacks out unexplored ground in the multiply pass.
        crate::render::terrain_instances::build_visible_instances_with_smooth(
            grid,
            Some(match_state.match_presentation.effects().lighting().grid()),
            match_state.input.camera_x(),
            match_state.input.camera_y(),
            sw,
            sh,
            uv_fn,
            match_state
                .sim_runtime
                .presentation()
                .and_then(|rt| rt.view().resolved_terrain()),
            terrain_buffer,
            smooth_lighting,
            has_z_data_fn,
            match_state.sim_runtime.presentation().and_then(|rt| {
                rt.resources
                    .rules
                    .general
                    .ice
                    .strength_pattern(rt.view().simulation().session().ice_layout_seed())
            }),
        )
    } else {
        Default::default()
    };
    let terrain_span = terrain_started.elapsed();

    // Map overlays and walls remain in the fixed per-cell draw plan. Terrain
    // objects join live Ground registrations below; low bridges (LOBRDG*) ride
    // in `overlay`, while high bridge bodies use instances::bridges.
    // The frame keeps the order for all its draws; without a frame it is
    // built for this one.
    let own_order;
    let cached_frame = match_state
        .match_presentation
        .frame(&match_state.sim_runtime);
    if let (Some(runtime), Some(frame)) = (
        match_state.sim_runtime.presentation(),
        cached_frame.as_deref(),
    ) {
        let sim = &runtime.simulation;
        let enabled = !match_state.sandbox_full_visibility()
            && sim.session().uses_match_fog()
            && config.fog_conceals_objects(sim.session());
        match_state.match_presentation.fog_memory_mut().observe(
            sim,
            &runtime.resources.rules,
            frame,
            enabled,
            match_state.sim_runtime.world_generation(),
        );
    }
    let display_order = match match_state.sim_runtime.presentation() {
        Some(rt) => {
            let world = rt.view().simulation();
            match cached_frame.as_deref() {
                Some(frame) => frame.display_order(),
                None => {
                    own_order = super::draw_plan_lowering::NativeDisplayOrder::from_world(
                        world,
                        Some(&rt.resources.rules),
                    );
                    &own_order
                }
            }
        }
        None => {
            own_order = super::draw_plan_lowering::NativeDisplayOrder::default();
            &own_order
        }
    };
    let mut planned_objects = match_state
        .match_presentation
        .huds_mut()
        .take_object_scratch();
    let mut bodies = Vec::new();
    instances::build_overlay_instances(
        config,
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        crate::app::shell_rules::active_overlays(shell_rules, match_state.sim_runtime.rules()),
        sw,
        sh,
        smooth_lighting,
        &mut bodies,
        &mut planned_objects,
        display_order,
    );
    // High-bridge bodies read live CellClass bridge fields post-tick (NOT
    // OverlayGrid), then join the ordinary bodies in one native sweep.
    instances::bridges::build_bridge_body_instances(
        match_state.as_view(),
        sw,
        sh,
        smooth_lighting,
        &mut bodies,
    );
    let mut cell_bodies: Vec<SpriteInstance> = match_state
        .match_presentation
        .huds_mut()
        .take_cell_body_scratch();
    cell_bodies.clear();
    let mut cell_body_draws = Vec::new();
    instances::submit_cell_body_sweep(bodies, &mut cell_bodies, &mut cell_body_draws);
    // Explicit bridge shadows occupy the tail of the same instance buffer.
    let mut bridge_body_shadow: Vec<SpriteInstance> = Vec::new();
    let projected_bridge_shadow_count = instances::bridges::build_bridge_shadow_instances(
        platform,
        config,
        renderer,
        screen,
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        crate::app::shell_rules::active_overlays(shell_rules, match_state.sim_runtime.rules()),
        settings,
        &mut bridge_body_shadow,
    );

    // Smudges: static crater/scorch decals on top of terrain, under entities.
    // Registered SmudgeType SHPs share the live OverlayAtlas and Cell light
    // grid with the ordinary ground drawing consumers.
    let (smudges, smudge_pages) = build_smudge_instances(
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        sw,
        sh,
        smooth_lighting,
    );
    let smudge_cuts = smudges.cuts(&terrain.walk);
    let smudge = smudges.instances;

    #[cfg(feature = "perf")]
    let before_objects = planned_objects.iter().len();
    let objects_started = Instant::now();
    let view_height = crate::app::input::camera::tactical_view_height(
        platform,
        renderer,
        screen,
        match_state.input,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let mut tables = renderer.unit_frame.take_voxel_tables();
    let mut visible_voxels = 0;
    let use_tables = tables.begin(
        view_height,
        renderer.batch_renderer.camera_uniform().native_z_pan,
    );
    renderer.unit_frame.begin_poses();
    // Every voxel render shares the renderer's buffers and the UseBuffer
    // latch (`crate::render::voxel_image_cache`), so the objects draw in
    // the order Tactical draws them: the Display members, layer by layer
    // (`0x006D8F19..0x006D95A9`). Each member is one unit, piece of debris,
    // building or infantry, or Bullet. A building's voxel turret remains
    // owned by the building display call, in the same contiguous Ground
    // parent instead of an atlas-level tie.
    if let (Some(runtime), Some(frame)) = (
        match_state.sim_runtime.presentation(),
        cached_frame.as_deref(),
    ) {
        let local_owner = crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime);
        let shp_inputs = instances::shp_inputs(
            platform,
            renderer,
            screen,
            match_state.as_view(),
            frame,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            settings,
            local_owner.as_deref(),
        );
        let mut units = instances::unit_visitor(
            frame,
            platform,
            renderer,
            screen,
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            settings,
            display_order,
            use_tables,
        );
        let mut debris = instances::voxel_anim_visitor(
            platform,
            renderer,
            screen,
            match_state.as_view(),
            process_assets,
            settings,
            display_order,
        );
        let mut shp = shp_inputs.as_ref().map(|input| {
            instances::shp_visitor_with_smooth(input, display_order, smooth_lighting)
        });
        let mut bullets = instances::projectile_visitor(
            platform,
            config,
            renderer,
            screen,
            match_state.as_view(),
            process_assets,
            settings,
            display_order,
        );
        // A record far off the view is passed by on its span, before its
        // large record is read: neither visitor would plan it.
        let window = instances::PassByWindow::of(
            platform,
            renderer,
            screen,
            match_state.as_view(),
            settings,
            shp_inputs.as_ref().map(|input| input.building_viewport),
        );
        use crate::app::presentation::display_members::ObjectKind;
        let caches = &mut renderer.unit_frame;
        for member in frame
            .display_members(&runtime.simulation)
            .objects(Some(window))
        {
            let objects = &mut planned_objects;
            let slot = match member.kind {
                ObjectKind::Record { slot, span } if window.reaches(span) => slot as usize,
                ObjectKind::Record { slot, .. } => {
                    // The cross-check runs the visitors on the passed-by
                    // object into a scratch list: debug builds only.
                    if cfg!(debug_assertions) {
                        let draws_nothing = frame
                            .record_at(slot as usize)
                            .zip(instances::layer_draw_band(member.layer))
                            .is_none_or(|(entity, band)| {
                                let mut scratch =
                                    super::draw_plan_lowering::PlannedObjects::default();
                                if let Some(visit) = units.as_mut() {
                                    visit(caches, &mut scratch, entity, band, shp_cargo(&mut shp));
                                }
                                if let Some(visit) = shp.as_mut() {
                                    visit(caches, instances::ShpDraw::Member(&mut scratch), entity);
                                }
                                scratch.is_empty()
                            });
                        assert!(
                            draws_nothing,
                            "object {} was passed by but draws",
                            member.id
                        );
                    }
                    continue;
                }
                ObjectKind::Debris => {
                    if let Some(visit) = debris.as_mut() {
                        visit(caches, objects, member.id);
                    }
                    continue;
                }
                ObjectKind::Bullet => {
                    if let Some(visit) = bullets.as_mut() {
                        visit(caches, objects, member.id);
                    }
                    continue;
                }
            };
            let (Some(entity), Some(band)) = (
                frame.record_at(slot),
                instances::layer_draw_band(member.layer),
            ) else {
                continue;
            };
            // A Carryall's SHP cargo draws inside the Carryall's draw.
            if let Some(visit) = units.as_mut()
                && visit(caches, objects, entity, band, shp_cargo(&mut shp))
            {
                visible_voxels += 1;
                continue;
            }
            if let Some(visit) = shp.as_mut() {
                visit(caches, instances::ShpDraw::Member(objects), entity);
            }
        }
    }
    renderer.unit_frame.finish_voxel_tables(tables, visible_voxels);
    #[cfg(feature = "perf")]
    let object_plans = planned_objects.iter().len().saturating_sub(before_objects);
    let objects_span = objects_started.elapsed();
    let diagnostic_ms = crate::app::diagnostics::state::diagnostic_presentation_ms(
        diag,
        match_state.sim_runtime.committed_tick(),
    );
    let mut particle_draws = diagnostic_ms.map(|_| Vec::new());
    let display_inputs = match_state
        .sim_runtime
        .presentation()
        .zip(cached_frame.as_deref())
        .map(|(runtime, frame)| {
            let presentation = &match_state.match_presentation;
            let (x, y, width, height) = crate::app::input::camera::tactical_viewport_px(
                platform,
                renderer,
                screen,
                match_state.match_presentation.sidebar_layout_spec(),
                settings,
            );
            let local_owner = (!runtime.simulation.session().is_observer_view())
                .then(|| {
                    crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime)
                })
                .flatten()
                .and_then(|name| runtime.simulation.interner().get(&name));
            instances::DisplayEffectInputs {
                unit_motion: Some(presentation.effects().unit_motion()),
                sim: &runtime.simulation,
                frame,
                rules: &runtime.resources.rules,
                camera: [match_state.input.camera_x(), match_state.input.camera_y()],
                render_size: [
                    renderer.render_width(screen),
                    renderer.render_height(screen),
                ],
                tactical: [x, y, width, height],
                zoom: match_state.input.zoom_level(),
                axis: instances::depth_axis(&match_state.match_presentation),
                z_seed: renderer.native_z_seed.seed(),
                atlas: presentation.atlases().sprite_atlas(),
                detail: presentation.detail_cell(),
                detail_level: presentation.in_game_options().detail_level,
                lighting: presentation.effects().lighting().grid(),
                retained_anim_intensities: Some(presentation.effects().lighting().anim_intensities()),
                house_colors: presentation.effective_house_color_map(),
                hidden_super_anims: presentation.super_timers().hidden_super_anims(),
                show_hidden: presentation.in_game_options().show_hidden,
                local_owner,
                observe_particles: diagnostic_ms.is_some(),
            }
        });
    #[cfg(feature = "perf")]
    let display_started = Instant::now();
    #[cfg(feature = "perf")]
    let mut particle_build = instances::ParticleBuildStats::default();
    if let Some(input) = display_inputs.as_ref() {
        // Prepare slot binding/light pieces without querying the shared FPS
        // latch. Each Anim's retained Display encounter admits and appends its
        // pieces; preparation shares that encounter's view.
        let mut prepared_building_anims = super::draw_plan_lowering::PlannedObjects::default();
        instances::build_building_anim_instances(
            renderer,
            screen,
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            input.tactical_admission(),
            smooth_lighting,
            &mut prepared_building_anims,
            display_order,
        );
        #[cfg(feature = "perf")]
        let stats = Some(&mut particle_build);
        #[cfg(not(feature = "perf"))]
        let stats = None;
        super::building_anim_depth::constrain_tesla_body_anims(
            input.sim,
            input.frame,
            &planned_objects,
            &mut prepared_building_anims,
        );
        particle_draws = instances::build_display_effect_instances_with_smooth(
            input,
            &mut planned_objects,
            display_order,
            prepared_building_anims,
            stats,
            smooth_lighting,
            instances::MatchEffectSight::new(input.sim, match_state.sandbox_full_visibility()),
        );
    }

    #[cfg(feature = "perf")]
    let display_effects = display_started.elapsed();

    // Every dynamic pose consumer, including Bullet46B0C0, has now populated
    // the shared pages; the draw passes encode them before the main pass.

    // Selection is read by its existing presentation producer; only parents
    // admitted by the Display/body plan receive commands. Native6D913C and
    //6D9153 run in that parent's slot, before its body at6D916C.
    let teammates = crate::app::presentation::teammate_cursor_marks::teammate_selection(
        match_state.as_view(),
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        settings,
        crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    );
    if let Some(palette) = bracket_palette {
        let camera = super::tactical_surface_line_viewport(
            platform,
            renderer,
            screen,
            match_state.as_view(),
            settings,
        )
        .camera;
        let mut brackets =
            crate::app::presentation::selection_brackets::build_selection_bracket_lines(
                match_state.as_view(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                camera,
                palette,
                planned_objects.iter().map(|parent| parent.parent.id),
                &teammates,
            );
        for parent in planned_objects.iter_mut() {
            parent.brackets = brackets.remove(&parent.parent.id);
        }
    }
    // The same admitted Display parents feed native6D9789's later sweep.
    // Shared health admission/selection/hover owners derive frame-local strips;
    // storage order and atlas identity never determine their submission order.
    // The frame's cursor pick serves the group labels and every health bar:
    // both read the hover flag the cursor's action target sets.
    let local_owner = crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime);
    let hovered = crate::app::presentation::ui_overlays::health_hover_target(hover);
    let mut group_labels = build_control_group_status_instances(
        platform,
        renderer,
        screen,
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        settings,
        local_owner.as_deref(),
        hovered,
        sw,
        sh,
    );
    // The upgrade symbols' pop-ups: the gains since the last simulation
    // frame, for the units whose symbols show (a gain out of sight never
    // pops). Before the draw borrows the presentation's atlases.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    if settings.upgrade_symbols()
        && let (Some(sim), Some(frame)) = (
            match_state
                .sim_runtime
                .presentation()
                .map(|rt| &rt.simulation),
            cached_frame.as_deref(),
        )
    {
        let full_visibility = match_state.sandbox_full_visibility();
        let shows = |object: &crate::app::presentation::frame::ObjectRecord| {
            !object.category().is_structure()
                && crate::app::presentation::ui_overlays::upgrade_symbols_admitted(
                    sim,
                    object,
                    local_owner.as_deref(),
                    full_visibility,
                )
        };
        match_state.match_presentation.upgrade_gains_mut().note(
            sim.session().binary_frame(),
            frame
                .upgraded()
                .map(|object| (object.stable_id(), object.details().upgrades, shows(object))),
            crate::app::match_runtime::frame_pacer::wall_clock_ms(),
        );
    }
    let speech_wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    instances::build_weapon_wave_instances(
        match_state.as_view(),
        &mut planned_objects,
        display_order,
    );
    if let Some(frame) = cached_frame.as_deref() {
        instances::assign_tether_redraws(frame, &mut planned_objects);
    }
    // VERA's translucent fog lifts the A buffer's near-black concealment, so
    // live enemy objects the local viewer cannot see leave the draw plan fully
    // (body, shadow, attached anim parts and extras) instead of showing through
    // the fog. Terrain, overlays and revealed map art stay visible.
    if let (Some(rt), Some(frame)) = (
        match_state.sim_runtime.presentation(),
        cached_frame.as_deref(),
    ) {
        let sim = &rt.simulation;
        if let Some(viewer) = instances::translucent_fog_viewer(config, match_state.as_view(), sim)
        {
            debug_assert_eq!(Some(viewer), sim.session().current_house());
            let rules = &rt.resources.rules;
            let fog_of_war = sim.effective_fog_of_war(Some(viewer));
            let effects = instances::MatchEffectSight::new(sim, false);
            let concealed = |entity: &crate::app::presentation::frame::ObjectRecord| {
                entity.seen.translucent_fog_concealed
            };
            let members = frame.display_members(sim);
            let trace = match_state
                .match_diagnostics
                .traces_actor_draws()
                .then_some(&match_state.match_diagnostics);
            planned_objects.retain(|parent| {
                let id = parent.parent.id;
                if let Some(entity) = frame.object(id) {
                    if concealed(entity) {
                        match_state
                            .match_presentation
                            .effects_mut()
                            .unit_motion_mut()
                            .conceal(id);
                        if let Some(trace) = trace {
                            trace.discard_actor_draw(id);
                        }
                        return false;
                    }
                    return true;
                }
                // A system and its drifting particles have separate draw
                // positions. Check each one, including detached particles.
                if let Some(place) = members.particle_place(id) {
                    let Some((system, particle)) =
                        sim.particle_systems().display_particle_at(id, place)
                    else {
                        return effects.is_none();
                    };
                    let owner = system.and_then(|system| system.owner_entity());
                    if let Some(sight) = effects {
                        let at = particle.coords();
                        return sight.shows_particle(frame, owner, at.x, at.y);
                    }
                    return owner.is_none_or(|owner_id| {
                        frame.object(owner_id).is_none_or(|e| !concealed(e))
                    });
                }
                let Some(anim) = sim.anim(id) else {
                    if let Some(sight) = effects {
                        if let Some(system) = sim.particle_systems().get(id) {
                            let at = system.coords();
                            return sight.shows_particle(frame, system.owner_entity(), at.x, at.y);
                        }
                        if let Some(light) = frame.scene.spotlights.get(&id) {
                            return sight.shows(light.beam_origin[0], light.beam_origin[1])
                                && sight.shows(light.coord[0], light.coord[1]);
                        }
                    }
                    return true;
                };
                // Building-attached AnimClass parts (idle components, damage
                // fire) follow their owner object out of the fog, whether the
                // attachment is the Anim object pointer or a Building slot.
                let owner = anim
                    .owner_entity()
                    .or_else(|| anim.building_slot().map(|(owner, _)| owner));
                if let Some(owner_id) = owner {
                    let entity = frame.object(owner_id);
                    let Some(sight) = effects else {
                        return entity.is_none_or(|entity| !concealed(entity));
                    };
                    return sight.shows_attachment(entity, frame.anim_coord(id));
                }
                // Standalone effect (explosion, fire, smoke): hidden over an
                // unseen cell unless rules declare it as a superweapon effect.
                let name = sim.interner().resolve(anim.type_id());
                if instances::is_superweapon_effect_anim(name, &rules.general) {
                    return true;
                }
                let Some(coord) = frame.anim_coord(id) else {
                    return effects.is_none();
                };
                if let Some(sight) = effects {
                    return sight.shows(coord.x, coord.y);
                }
                let cell = instances::lepton_cell(coord.x, coord.y);
                !instances::translucent_fog_conceals_cell(
                    Some(viewer),
                    Some(sim.fog()),
                    cell.0,
                    cell.1,
                    fog_of_war,
                    sim.resolved_terrain(),
                )
            });
        }
    }
    // Native +99 is set before a Building's body opportunity, independently
    // of successful pixels. Empty body frames still have a retained parent.
    let building_body_opportunities = planned_objects
        .iter()
        .filter(|parent| parent.is_building())
        .map(|parent| parent.parent.id)
        .collect();
    let building_status_text = build_building_status_instances(
        platform,
        renderer,
        screen,
        match_state.as_view(),
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        strings,
        settings,
        &building_body_opportunities,
    );
    if let Some(rt) = match_state.sim_runtime.presentation() {
        display_order.apply_unit_motion(
            &mut planned_objects,
            match_state.match_presentation.effects().unit_motion(),
            &rt.simulation,
        );
    }
    let mut object_layers = if let (Some(sim), Some(frame), Some(overlay)) = (
        match_state
            .sim_runtime
            .presentation()
            .map(|rt| &rt.simulation),
        cached_frame.as_deref(),
        match_state.match_presentation.atlases().selection_overlay(),
    ) {
        // The tactical view in world pixels, for the upgrade symbols' clip.
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        let upgrade_clip = {
            let (x, y, w, h) = crate::app::input::camera::tactical_viewport_px(
                platform,
                renderer,
                screen,
                match_state.match_presentation.sidebar_layout_spec(),
                settings,
            );
            let zoom = match_state.input.zoom_level();
            [
                (x as f32 / zoom).round() as i32,
                (y as f32 / zoom).round() as i32,
                (w as f32 / zoom).round() as i32,
                (h as f32 / zoom).round() as i32,
            ]
        };
        // The original's families the mod's or map's status templates hide
        // (`ui_modules::status`).
        let hidden_native = match_state
            .ui_modules
            .as_ref()
            .map_or(0, |ui| ui.status_hidden());
        // The text families' built-in templates (`health_templates`) may hide
        // or move them; asked once for the frame.
        let info_shift = crate::app::presentation::health_templates::family(
            crate::app::presentation::health_templates::Mark::InfoLabel,
        );
        let digital_shift = crate::app::presentation::health_templates::family(
            crate::app::presentation::health_templates::Mark::DigitalDisplay,
        );
        let viewport = crate::app::presentation::ui_overlays::StatusViewport {
            camera: [match_state.input.camera_x(), match_state.input.camera_y()],
            size: [sw, sh],
            ignore_visibility: match_state.sandbox_full_visibility(),
            teammate_tint: None,
        };
        let status_rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        let kratos_rules = status_rules.filter(|rules| rules.kratos());
        let digital_rules = status_rules.filter(|rules| {
            rules.phobos()
                && match_state
                    .match_presentation
                    .toggles()
                    .digital_display_enabled()
        });
        let mut status = |id| {
            frame.object(id).and_then(|entity| {
                let mut status = crate::app::presentation::ui_overlays::techno_extras_for_parent(
                    sim,
                    entity,
                    status_rules,
                    overlay,
                    hovered,
                    local_owner.as_deref(),
                    crate::app::presentation::ui_overlays::StatusViewport {
                        teammate_tint: teammates.tint_of(id),
                        ..viewport
                    },
                    settings.health_bars(),
                );
                status.group = group_labels.remove(&id).unwrap_or_default();
                // Upgrade symbols under the unit and the pop-up of a fresh
                // gain over it (`[VERA] UpgradeSymbols=`).
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                if settings.upgrade_symbols()
                    && !entity.category().is_structure()
                    && entity.details().upgrades != [0; crate::sim::crates::UPGRADE_KINDS]
                    && crate::app::presentation::ui_overlays::upgrade_symbols_admitted(
                        sim,
                        entity,
                        local_owner.as_deref(),
                        viewport.ignore_visibility,
                    )
                {
                    let coord = entity.hud.center();
                    let (x, y) =
                        crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
                    let camera = [match_state.input.camera_x(), match_state.input.camera_y()];
                    status.group.rectangles.extend(
                        crate::app::presentation::upgrade_icons::object_instances(
                            entity.details().upgrades,
                            match_state
                                .match_presentation
                                .upgrade_gains()
                                .popup(entity.stable_id(), speech_wall_ms),
                            [x, y],
                            [
                                upgrade_clip[0] as f32 + camera[0],
                                upgrade_clip[1] as f32 + camera[1],
                                upgrade_clip[2] as f32,
                                upgrade_clip[3] as f32,
                            ],
                            speech_wall_ms,
                        ),
                    );
                }
                // VERA convenience status rows (reload / unit repair): built
                // here because the GAME.FNT atlas lives on the renderer. The
                // texts are formatted here from facts captured with the frame,
                // with the glyph geometry. Uses the same
                // health-bar visibility admission the pips already passed.
                // Only the local house and its allies: an enemy's row is
                // never drawn, even when its body is in view.
                let viewer_allied = entity.hud.has_info()
                    && (sim.session().is_observer_view()
                        || local_owner.as_deref().is_some_and(|viewer| {
                            crate::map::houses::is_allied_with(
                                sim.house_alliances().as_map(),
                                viewer,
                                sim.interner().resolve(entity.owner()),
                            )
                        }));
                // Buildings' convenience rows (repair/reload) are drawn once
                // by build_building_status_instances, which owns the building
                // status anchor. Drawing them here as well produced two repair
                // countdowns over a captured-and-repairing neutral building.
                // This TechnoExtras path is for foot/air units only.
                if let Some(shift) = info_shift
                    && convenience_info_lines_admitted(
                        match_state.match_presentation.toggles().convenience_help(),
                        viewer_allied,
                        entity.category(),
                    )
                {
                    let font = &renderer.bit_font;
                    let camera = [match_state.input.camera_x(), match_state.input.camera_y()];
                    let coord = entity.hud.center();
                    let (base_x, base_y) =
                        crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
                    let tint = [1.0_f32, 1.0, 1.0];
                    let line_height = font.cell_height() as f32 + 2.0;
                    for (row, text) in entity.hud.info_lines().enumerate() {
                        let (x, y) = crate::app::presentation::health_templates::shifted(
                            (base_x - 4.0, base_y + 10.0 + row as f32 * line_height),
                            shift,
                        );
                        let origin = [x, y];
                        let measure = font.compute_text_rect(
                            &text,
                            [
                                (origin[0] - camera[0]).round() as i32,
                                (origin[1] - camera[1]).round() as i32,
                            ],
                            0x149,
                            [4, 2],
                        );
                        status.info_text.push(
                            crate::app::presentation::ui_overlays::status_text_instances(
                                font, &text, origin, measure, camera, tint,
                            ),
                        );
                    }
                }
                // Phobos DigitalDisplay: built here because the GAME.FNT atlas
                // lives on the renderer; the value/position owner is
                // presentation::digital_display.
                if let Some(rules) = digital_rules
                    && let Some(offset) = digital_shift
                {
                    let digital =
                        crate::app::presentation::digital_display::digital_display_instances(
                            sim,
                            entity,
                            rules,
                            overlay,
                            &renderer.bit_font,
                            hovered,
                            local_owner.as_deref(),
                            viewport,
                            true,
                        );
                    let mut digital = digital;
                    crate::app::presentation::health_templates::shift_instances(
                        digital
                            .texts
                            .iter_mut()
                            .flat_map(|(_, text)| {
                                text.rectangles.iter_mut().chain(text.text.iter_mut())
                            })
                            .chain(digital.shapes.iter_mut().map(|(_, shape)| shape)),
                        offset,
                    );
                    status.digital_text = digital.texts;
                    status.digital_shapes = digital.shapes;
                }
                // Kratos HealthText: anchored on the stock health bar and
                // drawn with the status strip; built here because the GAME.FNT
                // atlas lives on the renderer.
                if let Some(rules) = kratos_rules
                    && let Some(health_text) =
                        crate::app::presentation::kratos_health_text::health_text_instances(
                            sim,
                            entity,
                            rules,
                            overlay,
                            &renderer.bit_font,
                            hovered,
                            local_owner.as_deref(),
                            viewport,
                        )
                {
                    status.health_text = health_text.text;
                    status.health_text_shapes = health_text.shapes;
                }
                if !entity.sinking && !entity.inside_transport {
                    if let (Some(frame), Some(shape)) = (
                        match_state
                            .match_presentation
                            .effects()
                            .talk_bubble()
                            .frame_for(entity.stable_id(), speech_wall_ms),
                        overlay.talk_bubble(),
                    ) {
                        let coord = entity.hud.center();
                        let point = crate::util::lepton::absolute_leptons_to_screen(
                            coord.x, coord.y, coord.z,
                        );
                        use crate::app::presentation::health_templates::{Mark, mark, shifted};
                        status.talk_bubble = mark(Mark::TalkBubble, None, frame)
                            .and_then(|(frame, offset)| {
                                shape.instance(frame, shifted(point, offset), 0.0)
                            })
                            .map(|mut instance| {
                                instance.palette_light =
                                    crate::render::palette_light::PaletteLight::plain(53, 1000);
                                instance
                            });
                    }
                }
                status.hide_families(hidden_native);
                // Sparse crowds often have no marks. Avoid projecting an
                // owner's sampled pose again and moving an empty strip.
                if status.is_empty() {
                    return None;
                }
                let unit_motion = match_state.match_presentation.effects().unit_motion();
                status.shift_owner(
                    unit_motion.offset(entity.stable_id()),
                    unit_motion.has_subpixel(entity.stable_id()),
                );
                Some(status)
            })
        };
        super::draw_plan_lowering::lower_object_instances_with_status(
            &mut planned_objects,
            &mut status,
        )
    } else {
        super::draw_plan_lowering::lower_object_instances_with_status(
            &mut planned_objects,
            &mut |_| None,
        )
    };
    match_state
        .match_presentation
        .huds_mut()
        .return_object_scratch(planned_objects);
    let mut fogged_objects = instances::build_fogged_instances(
        platform,
        renderer,
        screen,
        match_state.as_view(),
        cached_frame.as_deref(),
        settings,
        config.high_terrain_building_lift(),
    );
    // Bit_Blit seeds a raw frame, and a Unit composite, from its rect clipped
    // to the view (`native_z::Z_GRADIENT_RAW_FRAME_FLAG`,
    // `native_z::unit_composite`), which ends this far down.
    for instance in object_layers
        .iter_mut()
        .flat_map(|layer| &mut layer.instances)
        .chain(&mut fogged_objects.instances)
        .chain(&mut cell_bodies)
    {
        if instance.z_gradient & crate::render::native_z::Z_GRADIENT_RAW_FRAME_FLAG != 0
            || crate::render::native_z::unit_composite(instance.z_gradient)
        {
            instance.draw_state.fx_params[3] = view_height;
        }
    }

    let cell_sparkles = build_pixel_fx_sparkle_instances(match_state, diagnostic_ms, [sw, sh]);

    // One-time first-frame statistics.
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| {
        let total_grid: usize = match_state
            .match_presentation
            .map_view()
            .terrain_grid()
            .map_or(0, |g| g.cells.len());
        log::info!(
            "First frame: {} terrain tiles (of {} cells) + {} fixed overlays + {} retained object sprites",
            terrain.normal.len(),
            total_grid,
            cell_bodies.len(),
            object_layers
                .iter()
                .map(|layer| layer.instances.len())
                .sum::<usize>(),
        );
    });

    // The status templates' layer reads the frame the strips read.
    let module_field = match (
        match_state.ui_modules.as_ref(),
        match_state.sim_runtime.presentation(),
        cached_frame.as_deref(),
    ) {
        (Some(ui), Some(runtime), Some(frame)) => {
            let sim = &runtime.simulation;
            let local_owner = crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime);
            let view = crate::app::ui_modules::field::FieldView {
                unit_motion: match_state.match_presentation.effects().unit_motion(),
                sim,
                frame,
                rules: crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                player: local_owner
                    .as_deref()
                    .and_then(|name| sim.interner().get(name)),
                hovered: crate::app::presentation::ui_overlays::health_hover_target(hover),
                viewport: crate::app::presentation::ui_overlays::StatusViewport {
                    camera: [match_state.input.camera_x(), match_state.input.camera_y()],
                    size: [sw, sh],
                    ignore_visibility: match_state.sandbox_full_visibility(),
                    teammate_tint: None,
                },
            };
            crate::app::ui_modules::field::build(ui, &view, &renderer.bit_font)
        }
        _ => Default::default(),
    };

    WorldInstances {
        module_field,
        terrain,
        cell_bodies,
        cell_body_draws,
        object_layers,
        fogged_objects,
        building_status_text,
        smudge,
        smudge_cuts,
        smudge_pages,
        bridge_body_shadow,
        projected_bridge_shadow_count,
        particle_draws,
        cell_sparkles,
        spans: WorldSpans {
            terrain: terrain_span,
            objects: objects_span,
        },
        #[cfg(feature = "perf")]
        object_plans,
        #[cfg(feature = "perf")]
        display_effects,
        #[cfg(feature = "perf")]
        particle_build,
    }
}

fn build_pixel_fx_sparkle_instances(
    state: &mut PresentationMatchMut<'_>,
    diagnostic_ms: Option<u64>,
    viewport: [f32; 2],
) -> Vec<SpriteInstance> {
    let Some(runtime) = state.sim_runtime.runtime() else {
        return Vec::new();
    };
    let sim = &runtime.simulation;
    // The load-time template still shows a frozen sheet after a blast.
    // Follow the same live terrain that draws the opening and its regrowth.
    let (Some(resolved_terrain), Some(overlays), Some(map_size)) = (
        sim.resolved_terrain()
            .filter(|terrain| terrain.uses_bundled_ice())
            .or_else(|| runtime.presentation_terrain()),
        sim.overlay_grid(),
        sim.map_size_diamond(),
    ) else {
        return Vec::new();
    };

    // Query the shared threshold before the detail option. A skipped pass
    // leaves the sparkle clock and random stream unchanged.
    let rate_holds = {
        let mut detail = state.match_presentation.detail_mut();
        detail.minimum_frame_rate() <= detail.frame_rate()
    };
    if !rate_holds || state.match_presentation.in_game_options().detail_level == 0 {
        return Vec::new();
    }

    let sandbox_full_visibility = state.sandbox_full_visibility();
    let local_owner_id = if sandbox_full_visibility {
        None
    } else {
        crate::app::input::commands::preferred_local_owner_name(state.sim_runtime)
            .and_then(|owner| sim.interner().get(&owner))
    };
    let input = crate::render::pixel_fx_sparkles::SparkleInput {
        now_ms: diagnostic_ms.unwrap_or_else(crate::app::match_runtime::frame_pacer::wall_clock_ms)
            as u32,
        local_owner_id,
        sandbox_full_visibility,
        resolved_terrain,
        overlays,
        overlay_registry: runtime.resources.rules.overlay_registry(),
        occupancy: sim.occupancy(),
        fog: sim.fog(),
        camera: [state.input.camera_x(), state.input.camera_y()],
        viewport,
        map_size,
    };
    state
        .match_presentation
        .effects_mut()
        .pixel_fx_mut()
        .draw(&input)
}

/// Build static smudge decal instances for the current frame.
///
/// Pulls the SmudgeGrid + SmudgeTypeRegistry from the active simulation and
/// hands them to `render::smudge::build_visible_instances` along with a
/// closure that resolves SmudgeType id + frame index to atlas UVs.
///
/// The atlas stores each smudge SHP as one composite frame. The render helper
/// uses the resolved terrain level at the footprint origin and emits that
/// frame once on the coherent flat uniform-material route. Native recenters
/// a separate draw from every occupied cell; unequal material remains open.
fn build_smudge_instances(
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    sw: f32,
    sh: f32,
    smooth_lighting: bool,
) -> (crate::render::smudge::VisibleSmudges, Vec<u8>) {
    let (sim, rules) = match (
        match_state
            .sim_runtime
            .presentation()
            .map(|rt| &rt.simulation),
        rules,
    ) {
        (Some(s), Some(r)) => (s, r),
        _ => return (Default::default(), Vec::new()),
    };
    let Some(grid) = sim.smudge_grid() else {
        return (Default::default(), Vec::new());
    };
    let Some(resolved_terrain) = sim.resolved_terrain() else {
        return (Default::default(), Vec::new());
    };
    let Some(atlas) = match_state.match_presentation.atlases().overlay_atlas() else {
        return (Default::default(), Vec::new());
    };
    // Resolve (smudge_type_id, frame_offset) → atlas placement.
    // Smudge SHPs are registered into the OverlayAtlas under
    // `crate::render::overlay_atlas::SMUDGE_KEY_PREFIX` at map-load time
    // (see render/overlay_atlas.rs render_smudge_sprite). Frame is always 0
    // because gamemd draws every footprint cell with frame 0 and shifts
    // screen position back to footprint origin — render-side handles the
    // shift cancellation by skipping non-origin cells inside
    // build_visible_instances.
    // Each visible smudge cell asks for its type's art: build and hash a
    // type's name key once a frame.
    let placements = std::cell::RefCell::new(vec![None; rules.smudge_types.len()]);
    let lookup = |type_id: u16, _frame: u8| -> Option<TilePlacement> {
        let mut cache = placements.borrow_mut();
        let entry = cache.get_mut(usize::from(type_id))?.get_or_insert_with(|| {
            let def = rules.smudge_types.get(type_id)?;
            let entry = atlas.get(&crate::render::overlay_atlas::smudge_key(&def.name))?;
            Some((
                TilePlacement {
                    uv_origin: entry.uv_origin,
                    uv_size: entry.uv_size,
                    pixel_size: entry.pixel_size,
                    draw_offset: [entry.offset_x, entry.offset_y],
                },
                entry.page,
            ))
        });
        entry.map(|(placement, _)| placement)
    };
    let visible = crate::render::smudge::build_visible_instances_with_smooth(
        grid,
        &rules.smudge_types,
        resolved_terrain,
        match_state.match_presentation.effects().lighting().grid(),
        &lookup,
        atlas.art_extent(),
        match_state.input.camera_x(),
        match_state.input.camera_y(),
        sw,
        sh,
        smooth_lighting,
    );
    let cache = placements.borrow();
    let pages = visible
        .type_ids
        .iter()
        .map(|&tid| {
            cache
                .get(usize::from(tid))
                .and_then(|slot| slot.flatten())
                .map_or(0, |(_, page)| page)
        })
        .collect();
    (visible, pages)
}

// ---------------------------------------------------------------------------
// Phase 2: Debug overlays
// ---------------------------------------------------------------------------

/// Build debug visualization instances (only when toggled on via hotkeys).
pub(super) fn build_debug_instances(
    overlays: &DebugOverlays,
    match_state: PresentationMatch<'_>,
    bit_font: &crate::render::bit_font::BitFont,
    sw: f32,
    sh: f32,
) -> DebugInstances {
    let foot_path = if overlays.shows(DebugOverlay::FootPath) {
        debug_overlays::build_foot_path_overlay_instances(match_state, bit_font, sw, sh)
    } else {
        debug_overlays::FootPathInstances {
            stroke: Vec::new(),
            nodes: Vec::new(),
            text: Vec::new(),
        }
    };
    DebugInstances {
        pathgrid: if overlays.shows(DebugOverlay::TerrainCosts) {
            debug_overlays::build_terrain_cost_overlay_instances(overlays, match_state, sw, sh)
        } else {
            Vec::new()
        },
        cell_grid: if overlays.shows(DebugOverlay::CellGrid) {
            debug_overlays::build_cell_grid_overlay_instances(match_state, sw, sh)
        } else {
            Vec::new()
        },
        path: if overlays.shows(DebugOverlay::TerrainCosts) {
            debug_overlays::build_path_overlay_instances(match_state, sw, sh)
        } else {
            Vec::new()
        },
        foot_stroke: foot_path.stroke,
        foot_nodes: foot_path.nodes,
        foot_text: foot_path.text,
        heightmap: if overlays.shows(DebugOverlay::Heightmap) {
            debug_overlays::build_heightmap_overlay_instances(match_state, sw, sh)
        } else {
            Vec::new()
        },
    }
}

// ---------------------------------------------------------------------------
// Phase 3: Minimap + UI overlays
// ---------------------------------------------------------------------------

/// Prepare the surfaces and geometry for the sidebar's minimap instances.
pub(super) fn prepare_minimap(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) {
    let (playfield_bounds, playfield_revision) =
        crate::app::input::camera::playfield_presentation_authority(match_state.sim_runtime);
    let needs_playfield_reconcile = match_state
        .match_presentation
        .radar()
        .minimap()
        .is_some_and(|minimap| {
            minimap.needs_playfield_reconcile(playfield_bounds, playfield_revision)
        });
    if needs_playfield_reconcile {
        let map_view = match_state.match_presentation.map_view();
        let overlay_data = crate::app::presentation::overlay_index::build_minimap_overlay_data(
            map_view.overlays().as_slice(),
            map_view.terrain_objects(),
            crate::app::shell_rules::active_overlays(shell_rules, match_state.sim_runtime.rules()),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
        );
        let runtime = match_state.sim_runtime.presentation();
        match_state.match_presentation.reconcile_minimap_playfield(
            &renderer.gpu,
            runtime,
            &overlay_data,
            playfield_bounds,
            playfield_revision,
        );
    }

    use crate::app::presentation::sidebar_surface;

    let capture = platform.capture.choices();
    let hd_scale = settings
        .draws_hd_radar(capture)
        .then(|| {
            sidebar_surface::sidebar_frame(
                platform,
                settings,
                renderer,
                screen,
                match_state.match_presentation.sidebar_layout_spec(),
            )
        })
        .and_then(|frame| sidebar_surface::hd_radar_scale(frame, capture));
    if let Some(minimap) = match_state.match_presentation.radar_mut().minimap_mut() {
        minimap.set_hd_scale(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            &renderer.batch_renderer,
            hd_scale,
        );
    }
}

/// Compose the minimap after the sidebar has marked its old viewport border.
pub(super) fn update_minimap(
    config: &crate::app::config::Config,
    renderer: &RendererState,
    match_state: &mut PresentationMatchMut<'_>,
    local_owner: Option<&str>,
) {
    let full_visibility = match_state.sandbox_full_visibility();
    let beacon_draws = crate::app::match_runtime::beacons::draws(
        match_state.match_presentation.beacons(),
        match_state.sim_runtime,
    );
    let cached_frame = match_state
        .match_presentation
        .frame(match_state.sim_runtime);
    let (minimap_slot, colors, map_view, beacon_art) =
        match_state.match_presentation.minimap_update_parts_mut();
    if let (Some(minimap), Some(runtime), Some(frame)) = (
        minimap_slot.as_mut(),
        match_state.sim_runtime.presentation(),
        cached_frame.as_deref(),
    ) {
        let transaction = super::minimap_transaction::present_minimap_frame(minimap, |minimap| {
            // F10 cone: render-feed reads go through SimView getters. The
            // production transaction includes composition, queue upload, and
            // only then the acknowledgement of the minimap's own backlog.
            let view = runtime.view();
            let viewer = local_owner
                .filter(|_| !view.session().is_observer_view())
                .and_then(|owner| view.interner().get(owner));
            let effective_fog_of_war = view
                .effective_fog_of_war(viewer.or_else(|| view.session().active_player_view_house()));
            Ok::<_, std::convert::Infallible>(minimap.update_unit_dots(
                renderer.gpu.device(),
                renderer.gpu.queue(),
                frame,
                view.houses(),
                colors.effective_house_color_map(),
                view.session().tick(),
                view.session().binary_frame(),
                viewer,
                view.fog(),
                view.house_alliances(),
                full_visibility,
                view.control_projection(),
                Some(&runtime.resources.rules),
                Some(view.interner()),
                view.overlay_grid(),
                map_view.overlay_radar_colors(),
                view.resolved_terrain(),
                beacon_art.map(|art| (art, beacon_draws.as_slice())),
                colors.relation_color_generation(),
                effective_fog_of_war && config.fog_conceals_objects(view.session()),
            ))
        });
        match transaction {
            Ok(_) => {}
            Err(never) => match never {},
        }
    }
}

/// Build in-game UI overlay instances: health bars,
/// drag rectangle, building placement preview, and software cursor.
/// `wall_ms` is the last tactical composite's timeGetTime: planning dashes
/// (63D8B8), mind-control links (704E40), psychic detection lines (4DC340)
/// and the airstrike wobble move with it once per composite.
pub(super) fn build_ui_instances(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    software_cursor_active: bool,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    wall_ms: u32,
    cursor: &crate::app::input::cursor::CursorTargets,
) -> UiInstances {
    let (software_cursor, software_cursor_draw) = build_software_cursor_instances(
        platform,
        config,
        renderer,
        software_cursor_active,
        screen,
        match_state,
        rules_source,
        shell_rules,
        settings,
        cursor,
    );
    let drag = match_state
        .match_presentation
        .atlases()
        .selection_overlay()
        .and(match_state.input.selection_state().drag_rect())
        .map(|rect| {
            crate::render::selection_overlay::SelectionOverlay::drag_edges(
                rect,
                match_state.input.camera_x(),
                match_state.input.camera_y(),
            )
        });
    // VERA formation line: its dots, in world pixels, in the Move action
    // line's colour from the palette those lines read. They lie on the
    // ground, with the ferry's circles.
    let mut ground_marks = Vec::new();
    if let (Some(path), Some(palette)) = (
        match_state.input.formation_line().path(),
        match_state
            .match_presentation
            .ensure_surface_palette(process_assets.manager()),
    ) {
        ground_marks.extend(
            crate::render::selection_overlay::SelectionOverlay::build_formation_dots(
                &path.dots(),
                crate::app::presentation::target_lines::move_action_line_color(palette),
            ),
        );
    }
    let active_rules = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let view = tactical_world_view(platform, renderer, screen, match_state.as_view(), settings);
    let placement_preview = build_placement_preview(
        platform,
        renderer,
        screen,
        match_state.sim_runtime,
        match_state.input,
        match_state.match_presentation,
        active_rules,
        process_assets,
        settings,
        config.high_terrain_building_lift(),
        view,
    );

    let input = &*match_state.input;
    // The drained action stores go onto the same logical surface as the
    // interleaved designation beams (`prepare_surface_lines`). At zoom <= 1
    // the surface uses zero subpixel shift and drained action stores keep the
    // world camera's rounded origin; when zoomed in (`zoom > 1`), surface lines
    // carry `aligned_subpixel_offset` for `viewport.camera - viewport.clip`, so
    // draining relative to that same origin keeps opaque action/psychic stores
    // locked to the world camera, designation beams, and A plane.
    let world_camera = renderer.batch_renderer.camera_uniform();
    let camera = if world_camera.zoom > 1.0 {
        let surface_view = super::tactical_surface_line_viewport(
            platform,
            renderer,
            screen,
            match_state.as_view(),
            settings,
        );
        [
            surface_view.camera[0] - surface_view.clip[0],
            surface_view.camera[1] - surface_view.clip[1],
        ]
    } else {
        [input.camera_x(), input.camera_y()].map(|v| v.round() as i32)
    };
    // All path, planning and rally pixels go onto the world surface in world
    // pixels. Its camera owns the scale (each world pixel a block of the
    // camera's zoom, `docs/en/zoom-one-pass.md`). Pre-scaling individual spans
    // here would quantize them twice, distorting dash spacing and node
    // borders at fractional zoom.
    let cached_frame = match_state
        .match_presentation
        .frame(match_state.sim_runtime);
    let mut designations = std::collections::HashMap::new();
    if !match_state.input.planning().active()
        && let (Some(runtime), Some(frame)) = (
            match_state.sim_runtime.presentation(),
            cached_frame.as_deref(),
        )
    {
        // Health 0 skips only the CaptureManager links (`0x006D47A4` jumps
        // to the airstrike check at `0x006D47FB`).
        for entity in frame.line_sources() {
            if let Some(designation) = entity.airstrike_designation() {
                let rules = &runtime.resources.rules;
                let style = crate::app::presentation::airstrike_lines::FlareStyle {
                    color: designation.color,
                    z_adjust: rules.general.airstrike_line_z_adjust,
                    phobos: rules.phobos(),
                };
                designations.insert(entity.stable_id(), (designation.coords, style));
            }
        }
    }
    let interleave_enabled = !designations.is_empty();
    // DSurface4C0750's dashed stores read the A plane on the GPU, whose
    // pixels (like the surface lines') start at the floored camera.
    let a_offset = [
        camera[0] - input.camera_x().floor() as i32,
        camera[1] - input.camera_y().floor() as i32,
    ];
    let mut tactical_line_calls = Vec::new();
    let mut after_entity = |id, strokes: &mut Vec<SurfaceStroke>| {
        use crate::app::presentation::airstrike_lines::{TacticalLineCall, drain_opaque};
        drain_opaque(&mut tactical_line_calls, strokes, camera, a_offset);
        if let Some((coords, style)) = designations.remove(&id) {
            tactical_line_calls.push(TacticalLineCall::Designation { id, coords, style });
        }
    };
    let build_area_line = build_area_lines::build(
        match_state.input,
        match_state.sim_runtime,
        match_state.match_presentation,
        active_rules,
        settings.effective_build_perimeter(),
        view,
    );
    let mut ground_strokes = ferry_lines::build_rings(match_state.as_view(), view);
    ground_strokes.extend(guard_zone_lines::build_rings(match_state.as_view(), view));
    let (mut target_line, planning_highlights) = planning_lines::build(
        platform,
        renderer,
        screen,
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        settings,
        view,
        wall_ms,
    );
    target_line.extend(ferry_lines::build_paths(match_state.as_view(), view, wall_ms));
    let line_sim = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation);
    let action_lines = crate::app::presentation::target_lines::build_target_line_strokes(
        Some(match_state.match_presentation.effects().unit_motion()),
        match_state.match_presentation.effects().target_lines(),
        match_state.input.planning().active(),
        line_sim,
        cached_frame.as_deref(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        match_state.match_presentation.surface_palette(),
        match_state.match_presentation.house_color_map(),
        wall_ms,
        view,
        line_sim.and_then(|sim| {
            instances::MatchEffectSight::new(sim, match_state.sandbox_full_visibility())
        }),
        if interleave_enabled {
            Some(&mut after_entity)
        } else {
            None
        },
    );
    target_line.extend(action_lines);
    target_line.extend(planning_highlights);
    let target_line_animated = !target_line.is_empty();
    // Unlike ground markings, the build-area perimeter must stay readable on
    // the near/lower side of buildings: those objects draw after ground
    // strokes and would otherwise cover it. The late tactical line pass draws
    // after objects, alongside the action lines.
    target_line.extend(build_area_line);
    // A deck under an occupied bridge must still be legible after units draw.
    if !match_state.paused()
        && let Some(rt) = match_state.sim_runtime.runtime()
        && let Some((target, available)) = input.bridge_preview(
            &rt.simulation,
            &rt.resources.rules,
            match_state.sandbox_full_visibility(),
            cursor,
        )
    {
        let pointer = crate::app::input::camera::screen_point_to_world(
            input,
            input.cursor_x(),
            input.cursor_y(),
        );
        bridge_picker::draw(&mut target_line, view, pointer, target, available);
    }
    let [factory_rally_first, factory_rally_second] =
        crate::app::presentation::target_lines::build_factory_rally_line_strokes(
            match_state
                .sim_runtime
                .presentation()
                .map(|rt| &rt.simulation),
            cached_frame.as_deref(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            &cursor.selected,
            match_state.match_presentation.house_color_map(),
            preferred_local_owner(match_state.sim_runtime).as_deref(),
            view,
        );

    UiInstances {
        software_cursor,
        software_cursor_draw,
        drag,
        ground_marks,
        ground_strokes,
        placement: placement_preview.cells,
        building_range_lines: placement_preview.range_lines,
        building_range_shapes: placement_preview.range_shapes,
        building_range_shape: placement_preview.range_shape,
        placement_ghost: placement_preview.ghost,
        target_line,
        target_line_animated,
        tactical_line_calls,
        factory_rally_first,
        factory_rally_second,
        beacons: build_beacon_instances(match_state.as_view()),
        ice_charge_clocks: build_ice_charge_clocks(match_state.as_view()),
    }
}

/// The one world-surface viewport for object admission, planning, action and rally producers.
/// Wheel zoom changes its clip, while the native raster keeps one-pixel spans.
pub(crate) fn tactical_world_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
) -> crate::app::presentation::target_lines::TacticalViewport {
    let input = match_state.input;
    let (x, y, width, height) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    // The world camera carries the wheel zoom (`docs/en/zoom-one-pass.md`), so
    // the view is in world pixels: the frame's battlefield divided by the
    // zoom. At zoom 1 it is the frame's.
    let view = tactical_world_viewport(
        [input.camera_x(), input.camera_y()],
        world_pixels([x, y, width, height], input.zoom_level()),
    );
    expand_tactical_view_for_subpixel(view, renderer.batch_renderer.camera_uniform().subpixel_offset)
}

/// Expand `view` by one world pixel on each side shifted inward by
/// `subpixel_offset` so `map_border` and world-space lines cover the target
/// scissor's outer pixels without leaving unmasked slivers.
pub(super) fn expand_tactical_view_for_subpixel(
    mut view: crate::app::presentation::target_lines::TacticalViewport,
    subpixel_offset: [f32; 2],
) -> crate::app::presentation::target_lines::TacticalViewport {
    if subpixel_offset[0] > 0.0 {
        view.camera[0] -= 1;
        view.clip[2] += 1;
    } else if subpixel_offset[0] < 0.0 {
        view.clip[2] += 1;
    }
    if subpixel_offset[1] > 0.0 {
        view.camera[1] -= 1;
        view.clip[3] += 1;
    } else if subpixel_offset[1] < 0.0 {
        view.clip[3] += 1;
    }
    view
}

/// The frame rect `[x, y, width, height]` in the world pixels a world camera
/// at `zoom` shows there: its edges floored and ceiled outwards, so it covers
/// every world pixel part of it shows.
fn world_pixels([x, y, width, height]: [u32; 4], zoom: f32) -> [u32; 4] {
    let left = (x as f32 / zoom).floor() as u32;
    let top = (y as f32 / zoom).floor() as u32;
    let right = ((x + width) as f32 / zoom).ceil() as u32;
    let bottom = ((y + height) as f32 / zoom).ceil() as u32;
    [left, top, right - left, bottom - top]
}

/// [`tactical_world_view`] of a stored `camera` and `tactical` rect in world
/// pixels.
pub(crate) fn tactical_world_viewport(
    camera: [f32; 2],
    tactical: [u32; 4],
) -> crate::app::presentation::target_lines::TacticalViewport {
    let clip = tactical.map(|v| v as i32);
    // The view is in the battlefield's own pixels: its camera is the world
    // point at the battlefield's corner, the stored camera (the frame
    // corner's) in by the clip's corner, and its clip starts at 0, 0.
    crate::app::presentation::target_lines::TacticalViewport {
        camera: [
            camera[0].round() as i32 + clip[0],
            camera[1].round() as i32 + clip[1],
        ],
        clip: [0, 0, clip[2], clip[3]],
    }
}

/// `BeaconManagerClass` Draw `0x00430AC0`, called by TacticalClass::Draw at
/// `0x006D46B6` just before BandBox.
fn build_beacon_instances(match_state: PresentationMatch<'_>) -> Vec<Vec<SpriteInstance>> {
    let (Some(art), Some(runtime)) = (
        match_state.match_presentation.atlases().beacon_art(),
        match_state.sim_runtime.presentation(),
    ) else {
        return Vec::new();
    };
    let mut rows = vec![Vec::new(); art.house_count()];
    let frame = runtime.simulation.session().binary_frame();
    for beacon in crate::app::match_runtime::beacons::draws(
        match_state.match_presentation.beacons(),
        match_state.sim_runtime,
    ) {
        if let (Some(row), Some(instance)) = (
            rows.get_mut(beacon.house),
            art.tactical_instance(&beacon, frame),
        ) {
            row.push(instance);
        }
    }
    rows
}

fn build_ice_charge_clocks(match_state: PresentationMatch<'_>) -> Vec<SpriteInstance> {
    let (Some(runtime), Some(rules), Some(strip)) = (
        match_state.sim_runtime.presentation(),
        match_state.sim_runtime.rules(),
        match_state
            .match_presentation
            .atlases()
            .selection_overlay()
            .and_then(|overlay| overlay.bomb_clock()),
    ) else {
        return Vec::new();
    };
    runtime
        .simulation
        .ice_charge_clocks(rules)
        .filter_map(|(coord, frame)| {
            let point = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
            strip.instance(frame, point, 0.0)
        })
        .collect()
}

/// The PLACE cells and, when Phobos plays, the preview artwork drawn after them.
struct PlacementPreviewInstances {
    cells: Vec<SpriteInstance>,
    ghost: Vec<SpriteInstance>,
    range_lines: Vec<SurfaceStroke>,
    range_shapes: Vec<SpriteInstance>,
    range_shape: Option<String>,
}

/// The current and pending PLACE cells. Tactical6D5030 suppresses the
/// building ghost outside the map editor; Cell47EC90 supplies frame0, slope+2
/// or the pending frame1. Keep one ordered stream rather than regrouping
/// overlapping cells by admitted color. `process_assets` serves the ghost
/// only, and `high_terrain` places it.
fn build_placement_preview(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    input: &crate::app::input::state::MatchInputState,
    match_presentation: &mut crate::app::presentation::state::MatchPresentationState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
    view: crate::app::presentation::target_lines::TacticalViewport,
) -> PlacementPreviewInstances {
    let mut out = PlacementPreviewInstances {
        cells: Vec::new(),
        ghost: Vec::new(),
        range_lines: Vec::new(),
        range_shapes: Vec::new(),
        range_shape: None,
    };
    let current = input.building_placement_preview();
    let cursor_in = crate::app::input::camera::cursor_over_battlefield(
        platform,
        renderer,
        screen,
        input,
        match_presentation.sidebar_layout_spec(),
        settings,
    );
    let draws = crate::render::selection_overlay::placement_cell_draws(
        current,
        input.pending_building_placement_preview(),
        cursor_in,
    );
    let shape = match_presentation
        .atlases()
        .selection_overlay()
        .and_then(|overlay| overlay.placement_shape());
    // Phobos `0x47EFAE` selects the grid translucency from the rules global
    // plus the client switch, independently of the per-type preview gate.
    let alpha = placement_grid_alpha(
        rules,
        match_presentation.toggles().show_placement_preview(),
    );
    if let Some(shape) = shape {
        out.cells = shape.build_building_preview(&draws, alpha);
    }
    // The ghost (`0x6D528A`) follows the current grid, inside the same
    // tactical-rect gate.
    if let Some(preview) = current.filter(|_| cursor_in) {
        // Kratos `0x6D5116`: between the stock PLACE cells and Phobos' ghost.
        if let Some(rules) = rules.filter(|rules| rules.kratos())
            && let Some(type_id) = input.armed_building_type()
            && let Some(object) = rules.object(type_id)
        {
            let data = object.kratos_building_range();
            if data.mode != crate::rules::kratos_building_range::BuildingRangeMode::None {
                let terrain = sim_runtime
                    .presentation()
                    .map(|rt| &rt.simulation)
                    .and_then(|sim| sim.resolved_terrain());
                match data.mode {
                    crate::rules::kratos_building_range::BuildingRangeMode::Line
                    | crate::rules::kratos_building_range::BuildingRangeMode::Cell => {
                        out.range_lines = kratos_building_range::build_strokes(
                            preview,
                            object.adjacent,
                            data,
                            terrain,
                            view,
                        );
                    }
                    crate::rules::kratos_building_range::BuildingRangeMode::Shp => {
                        if let Some(name) = data.effective_shp_file() {
                            let draws = kratos_building_range::shp_draws(
                                preview,
                                object.adjacent,
                                data,
                                terrain,
                                view,
                            );
                            if !draws.is_empty()
                                && let Some(strip) = match_presentation
                                    .atlases()
                                    .selection_overlay()
                                    .and_then(|overlay| overlay.building_range_shape(name))
                            {
                                let shapes: Vec<_> = draws
                                    .into_iter()
                                    .filter_map(|draw| {
                                        let frame = usize::try_from(draw.frame).ok()?;
                                        let mut instance =
                                            strip.instance(frame, draw.point, 0.0)?;
                                        instance.palette_light =
                                            crate::render::palette_light::PaletteLight::plain(
                                                53, 1000,
                                            );
                                        Some(instance)
                                    })
                                    .collect();
                                if !shapes.is_empty() {
                                    out.range_shapes = shapes;
                                    out.range_shape = Some(name.to_owned());
                                }
                            }
                        }
                    }
                    crate::rules::kratos_building_range::BuildingRangeMode::None => {}
                }
            }
        }
        out.ghost = build_placement_ghost(
            renderer,
            sim_runtime,
            input,
            match_presentation,
            rules,
            process_assets,
            preview,
            high_terrain,
            settings.effective_placement_preview(),
        );
    }
    out
}

/// Phobos `0x47EFAE` grid alpha. A stock game, or one whose master switch
/// keeps Phobos off, keeps the stock opaque grid.
fn placement_grid_alpha(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    client_switch: bool,
) -> f32 {
    match rules {
        Some(rules) if rules.phobos() => rules
            .placement_preview_globals()
            .effective_grid_translucency(client_switch)
            .opacity(),
        _ => 1.0,
    }
}

/// The live armed building type that owns the placement ghost.
/// Product pointer expiry leaves an orphan type in the input state (matching
/// `build_area_lines::active_building_target`), so only a placement with a
/// live issuer may draw a ghost.
fn active_placement_ghost_type(input: &crate::app::input::state::MatchInputState) -> Option<&str> {
    input.cheat_building_owner().or_else(|| input.building_placement_issuer())?;
    input.armed_building_type()
}

const NEUTRAL_PLACEMENT_GHOST_TINT: [f32; 3] = [1.0, 1.0, 1.0];
const INVALID_PLACEMENT_GHOST_TINT: [f32; 3] = [1.0, 0.45, 0.45];

#[derive(Debug, Clone, Copy, PartialEq)]
struct PlacementGhostStyle {
    alpha: f32,
    tint: [f32; 3],
}

/// Whether and how the building ghost draws. Phobos draws it where the rules
/// global, the client switch and the per-game Phobos switch admit it, and the
/// player's `[VERA] PlacementPreview=` option draws it in every game. A type's
/// own `PlacementPreview=no` and `PlacementPreview.Translucency=` hold for
/// both. Only the option tints the ghost, red where the building can't be
/// placed, so Phobos' own preview keeps its look.
fn resolve_placement_ghost_style(
    rules: &crate::rules::ruleset::RuleSet,
    object: &crate::rules::object_type::ObjectType,
    phobos_client_switch: bool,
    vera_enabled: bool,
    valid: bool,
) -> Option<PlacementGhostStyle> {
    let globals = rules.placement_preview_globals();
    let phobos_active = rules.phobos() && globals.enabled && phobos_client_switch;
    if !phobos_active && !vera_enabled {
        return None;
    }
    if !object.placement_preview() {
        return None;
    }
    let alpha = object
        .placement_preview_translucency()
        .map(crate::rules::phobos_placement_preview::Translucency::opacity)
        .unwrap_or_else(|| {
            if phobos_active {
                globals.translucency.opacity()
            } else {
                crate::rules::phobos_placement_preview::Translucency::T50.opacity()
            }
        });
    let tint = if vera_enabled && !valid {
        INVALID_PLACEMENT_GHOST_TINT
    } else {
        NEUTRAL_PLACEMENT_GHOST_TINT
    };
    Some(PlacementGhostStyle { alpha, tint })
}

/// Phobos `TacticalClass_DrawPlacement_PlacementPreview 0x6D528A`: the
/// per-type preview image at the current placement cell, where
/// [`resolve_placement_ghost_style`] admits it.
fn build_placement_ghost(
    renderer: &RendererState,
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    input: &crate::app::input::state::MatchInputState,
    match_presentation: &mut crate::app::presentation::state::MatchPresentationState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    preview: &crate::sim::production::BuildingPlacementPreview,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
    vera_enabled: bool,
) -> Vec<SpriteInstance> {
    let Some(rules) = rules else {
        return Vec::new();
    };
    let Some(type_id) = active_placement_ghost_type(input) else {
        return Vec::new();
    };
    let Some(object) = rules.object(type_id) else {
        return Vec::new();
    };
    let Some(style) = resolve_placement_ghost_style(
        rules,
        object,
        match_presentation.toggles().show_placement_preview(),
        vera_enabled,
        preview.valid,
    ) else {
        return Vec::new();
    };
    let Some(point) = crate::app::presentation::placement_preview::preview_screen_point(
        preview,
        object.placement_preview_offset(),
        high_terrain,
    ) else {
        return Vec::new();
    };
    let Some(assets) = process_assets.manager() else {
        return Vec::new();
    };
    // The trainer can place for another house. Match the finished building's colours.
    let owner = match input.cheat_building_owner() {
        Some(id) => sim_runtime.runtime().and_then(|rt| rt.simulation.interner().try_resolve(id)),
        None => sim_runtime.local_player_owner(),
    };
    let remap_house = owner
        .and_then(|owner| {
            match_presentation
                .effective_house_color_map()
                .get(owner)
        })
        .copied();
    let (art, map_view) = match_presentation.placement_preview_build_parts_mut();
    art.build_instance(
        renderer.gpu.device(),
        renderer.gpu.queue(),
        &renderer.batch_renderer,
        assets,
        rules,
        type_id,
        object,
        map_view.theater_name(),
        map_view.theater_ext(),
        remap_house,
        point,
        style.alpha,
        style.tint,
        vera_enabled,
    )
    .into_iter()
    .collect()
}

// ---------------------------------------------------------------------------
// Phase 4: Sidebar
// ---------------------------------------------------------------------------

/// Build sidebar UI instances: chrome, cameos, text, minimap, viewport rect, radar animation.
/// The minimap's name in the sidebar's tree.
const MINIMAP_AREA: &str = "minimap";

pub(super) fn build_sidebar_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) -> SidebarInstances {
    let per_factory = {
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        let six_tabs = match_state.match_presentation.sidebar_layout_spec().six_tabs;
        let chrome = crate::app::presentation::sidebar_render::current_sidebar_chrome(
            match_state.as_view(),
            rules,
        );
        let tab_arts = crate::ui::sidebar::SidebarTab::all_six()
            .map(|tab| crate::app::presentation::per_factory_bar::tab_art(chrome, tab, six_tabs));
        // An Ares extra side draws a stock side's geometry and theme.
        let extra_side_accent = chrome
            .filter(|_| {
                crate::app::presentation::sidebar_render::current_sidebar_side(
                    match_state.sim_runtime,
                    rules,
                ) > 2
            })
            .and_then(|chrome| chrome.accent());
        let frame = crate::app::presentation::sidebar_surface::sidebar_frame(
            platform,
            settings,
            renderer,
            screen,
            match_state.match_presentation.sidebar_layout_spec(),
        );
        let command_bar = crate::app::presentation::sidebar_build::command_bar::layout_and_slots(
            platform,
            renderer,
            screen,
            match_state.as_view(),
            rules,
            settings,
        );
        match_state
            .match_presentation
            .unit_panel_mut()
            .reserve_strip(frame, command_bar.as_ref());
        let render_size = renderer.render_size(screen);
        crate::app::presentation::per_factory_bar::build_instances(
            renderer,
            crate::app::presentation::per_factory_bar::BarParts {
                presentation: match_state.match_presentation,
                sim: match_state.sim_runtime,
                input: match_state.input,
                frame,
                command_bar,
                screen: (render_size.0 as f32, render_size.1 as f32),
                six_tabs,
                tab_arts,
                extra_side_accent,
            },
            strings.table(),
        )
    };
    // Nothing below changes the retained view; the minimap build and the
    // font raster switches write other fields, so the view is read again
    // after each instead of being copied.
    let view_revision = current_sidebar_view(&match_state.match_presentation).map(|_| {
        match_state
            .match_presentation
            .sidebar()
            .projection()
            .view_revision()
    });
    let minimap_rect = active_minimap_screen_rect(
        platform,
        renderer,
        screen,
        match_state.sim_runtime,
        match_state.match_presentation,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        settings,
    );
    let (tactical_w, tactical_h) = crate::app::input::camera::tactical_viewport_size(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let tactical_center_cell = crate::app::input::camera::tactical_centre_cell(
        platform,
        renderer,
        screen,
        match_state.input,
        match_state.camera_world(),
        settings,
    );
    // The side text colour the layout gives (`[Money] Color=`).
    let sidebar_color = crate::render::sidebar_text::native_outline_from(
        match_state.match_presentation.sidebar_layout_spec().side_text,
    );
    // Native g_SidebarSurface is 168 x screen_height in surface-local space;
    // SidebarClass::BlitToScreen @ 0x006A70E0 translates that retained surface
    // to the right-sidebar destination without changing the copied extent.
    // The live view panel is the corresponding outer UI-scaled screen frame.
    let sidebar_surface = current_sidebar_view(match_state.match_presentation).map(|view| {
        [
            view.panel_rect.x,
            view.panel_rect.y,
            view.panel_rect.w,
            view.panel_rect.h,
        ]
    });

    // Only show minimap when radar is online (or no radar_anim = legacy fallback).
    let minimap_visible =
        crate::app::presentation::sidebar_render::minimap_shown(match_state.match_presentation);

    let (minimap, viewport_rect, content_boundary) = if minimap_visible {
        let markers = match_state.ui_modules.as_ref().map(|ui| {
            let sim = match_state
                .sim_runtime
                .presentation()
                .map(|rt| &rt.simulation);
            let cached_frame = match_state
                .match_presentation
                .frame(match_state.sim_runtime);
            let frame = cached_frame.as_deref();
            let player = crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime);
            let player =
                sim.and_then(|sim| player.as_deref().and_then(|name| sim.interner().get(name)));
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            );
            crate::app::ui_modules::field::radar_markers(ui, |id| {
                let entity = frame?.object(id)?;
                crate::app::presentation::ui_overlays::module_status_anchor(
                    sim?,
                    entity,
                    rules,
                    player,
                    match_state.sandbox_full_visibility(),
                )?;
                Some((entity.position.rx(), entity.position.ry()))
            })
        });
        let (minimap_slot, minimap_hud) = match_state.match_presentation.minimap_and_hud_mut();
        match minimap_slot {
            Some(mm) => {
                let quad = mm.build_minimap_instance_in_rect(
                    match_state.input.camera_x(),
                    match_state.input.camera_y(),
                    minimap_rect.x,
                    minimap_rect.y,
                    minimap_rect.w,
                    minimap_rect.h,
                );
                // The radar's picture is a host area of the sidebar's tree,
                // its node over the whole pixels the picture covers.
                let area = crate::app::presentation::picture_hud::covering(
                    minimap_rect.x,
                    minimap_rect.y,
                    minimap_rect.w,
                    minimap_rect.h,
                );
                let minimap = minimap_hud
                    .draw(MINIMAP_AREA, Some((area, quad)))
                    .to_vec();
                let mut viewport_rect = sidebar_surface.map_or_else(Vec::new, |sidebar_surface| {
                    mm.build_viewport_rect_in_rect(
                        match_state.input.camera_x(),
                        match_state.input.camera_y(),
                        tactical_center_cell,
                        tactical_w as i32,
                        tactical_h as i32,
                        match_state.input.zoom_level(),
                        minimap_rect.x,
                        minimap_rect.y,
                        minimap_rect.w,
                        minimap_rect.h,
                        sidebar_surface,
                        sidebar_color,
                    )
                });
                let content_boundary = sidebar_surface.map_or_else(Vec::new, |sidebar_surface| {
                    mm.build_content_boundary_in_rect(
                        match_state.input.camera_x(),
                        match_state.input.camera_y(),
                        minimap_rect.x,
                        minimap_rect.y,
                        minimap_rect.w,
                        minimap_rect.h,
                        sidebar_surface,
                        sidebar_color,
                    )
                });
                // VERA: the client modules' map markers on the radar.
                if let Some(markers) = markers {
                    viewport_rect.extend(mm.build_marker_dots_in_rect(
                        match_state.input.camera_x(),
                        match_state.input.camera_y(),
                        minimap_rect.x,
                        minimap_rect.y,
                        minimap_rect.w,
                        minimap_rect.h,
                        markers,
                    ));
                }
                (minimap, viewport_rect, content_boundary)
            }
            None => {
                minimap_hud.draw(MINIMAP_AREA, None);
                (Vec::new(), Vec::new(), Vec::new())
            }
        }
    } else {
        match_state
            .match_presentation
            .huds_mut()
            .minimap_hud_mut()
            .draw(MINIMAP_AREA, None);
        (Vec::new(), Vec::new(), Vec::new())
    };

    // The bottom bar draws into a surface of its own.
    let mut command_bar = if current_sidebar_view(match_state.match_presentation).is_some() {
        build_command_bar_instances(
            platform,
            renderer,
            screen,
            match_state,
            rules_source,
            shell_rules,
            settings,
        )
    } else {
        Vec::new()
    };
    // The column's chrome, drawn by its nodes on the chrome layer.
    let mut chrome = build_sidebar_chrome_instances(match_state, rules_source, shell_rules);
    // Taken before the frame's view, which borrows the state.
    let mut huds = match_state
        .match_presentation
        .huds_mut()
        .take_sidebar_huds();
    let view = current_sidebar_view(match_state.match_presentation);
    // The smooth sidebar's chrome copy packs the pieces apart from the atlas.
    let chrome_atlas = crate::app::presentation::sidebar_render::current_sidebar_chrome(
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
    );
    let smooth_command_bar =
        chrome_atlas.is_some_and(|atlas| atlas.retarget_to_smooth(&mut command_bar));

    // The status strip's labels and Ares hook 6CC2B0's, resolved once per
    // match (`resolve_status_texts`); Ares's only when it plays in the game.
    let status_labels = match_state.match_presentation.sidebar().status_labels();
    // StripClass::Draw packs the B0FA1C side colour into the 16-bit surface
    // format before drawing its labels (6A9BF3..6A9C46).
    // The layout's `[Cameos] LabelColor=`, by default the side text colour.
    let ready_tint = crate::render::sidebar_text::native_outline_from(
        match_state
            .match_presentation
            .sidebar_layout_spec()
            .label_text,
    );
    let cameo_layers = view
        .map(|v| {
            build_sidebar_cameo_instances(
                renderer,
                match_state.as_view(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                v,
                status_labels,
            )
        })
        .unwrap_or_default();
    // Phobos' column is screen-fixed: its pieces add back the camera the UI
    // shader subtracts, the uniform's own value.
    let sw_sidebar = crate::app::presentation::sw_sidebar_build::build(
        renderer,
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        &mut huds.sw,
        view.is_some(),
        status_labels,
        ready_tint,
        renderer.batch_renderer.ui_camera_uniform().camera_pos,
    );
    // The column's text, at the window's pixels wherever it is drawn.
    let frame_raster = renderer.bit_font.set_raster(
        crate::app::presentation::window_ui::sidebar_column_text(
            platform,
            renderer,
            screen,
            match_state.as_view(),
            settings,
        )
        .raster()
        .unwrap_or(crate::render::bit_font::TextRaster::NATIVE),
    );
    let view = current_sidebar_view(match_state.match_presentation);
    for hud in [&mut huds.status, &mut huds.queue, &mut huds.label] {
        hud.begin();
    }
    // Without the retail FNT the native sidebar text path is unavailable.
    if let Some(v) = view.filter(|_| renderer.bit_font.darken_texture().is_some()) {
        crate::app::presentation::sidebar_build::draw_cameo_labels(
            &renderer.bit_font,
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            v,
            status_labels,
            ready_tint,
            &mut huds,
        );
        if let Some(houses) = v.observer.as_deref() {
            crate::app::presentation::sidebar_build::draw_observer_strip_text(
                &mut huds.status,
                &renderer.bit_font,
                houses,
                [match_state.input.camera_x(), match_state.input.camera_y()],
            );
        }
    }
    // Credits counter shares the GAME.FNT sidebar-text layer: gamemd draws it
    // with the same BitFont on the sidebar surface, in the same packed side
    // text colour as the cameo labels.
    let layout_spec = *match_state.match_presentation.sidebar_layout_spec();
    if let Some(v) = view.filter(|_| layout_spec.shows(crate::ui::sidebar::SidebarPart::Money)) {
        // The layout's `[Money] Value=` and `Align=`, read when it was loaded.
        let money = match_state.match_presentation.sidebar().stock_parts().money;
        let shown = crate::app::presentation::layout_parts::money_value_text(match_state.as_view());
        let credits_color = match_state.sim_runtime.campaign_text_color(
            settings.campaign_faction_colors() && shown.is_none() && v.observer.is_none(),
        );
        crate::app::presentation::sidebar_text::draw_credits(
            &mut huds.status,
            &renderer.bit_font,
            v,
            layout_spec,
            // The plate is as wide as its picture.
            crate::app::presentation::sidebar_render::current_sidebar_chrome(
                match_state.as_view(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
            )
            .and_then(|atlas| {
                atlas.art(
                    crate::ui::sidebar::SidebarPart::Credits,
                    crate::ui::sidebar::ArtKey::Art,
                    0,
                )
            })
            .map_or(layout_spec.sidebar_width, |plate| plate.pixel_size[0]),
            &strings.text("TXT_TIME_FORMAT_HOURS"),
            shown.as_deref(),
            settings.group_credits_digits(),
            money.align,
            credits_color.unwrap_or_else(|| {
                crate::render::sidebar_text::native_outline_from(layout_spec.side_text)
            }),
            [match_state.input.camera_x(), match_state.input.camera_y()],
        );
    }
    // Phobos weeds counter: the third branch of the same credits hook. It
    // draws on the sidebar surface at midpoint+50, row 2, with no label and no
    // building gate; the House weed store owns the number.
    if let Some(v) = view
        && let Some(owner) = crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime)
        && let Some(sim) = match_state
            .sim_runtime
            .presentation()
            .map(|runtime| &runtime.simulation)
        && let Some(house) =
            crate::sim::house_state::house_state_for_owner(sim.houses(), &owner, sim.interner())
    {
        let side = house.side_index();
        let settings = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        )
        .map_or_else(Default::default, |rules| rules.side_weeds_counter(side));
        crate::app::presentation::sidebar_text::draw_weeds_counter(
            &mut huds.status,
            &renderer.bit_font,
            v,
            match_state.match_presentation.weeds_counter_ui().show,
            match_state.match_presentation.show_weeds_counter(),
            house.economy().weed_storage_total(),
            settings,
            crate::render::sidebar_text::native_outline_from(layout_spec.side_text),
        );
    }
    for hud in [&mut huds.status, &mut huds.queue, &mut huds.label] {
        hud.finish(&renderer.bit_font);
    }
    let mut status_text: Vec<SpriteInstance> = huds.status.glyphs().copied().collect();
    let queue_text: Vec<SpriteInstance> = huds.queue.glyphs().copied().collect();
    let label_text: Vec<SpriteInstance> = huds.label.glyphs().copied().collect();
    // The buttons and texts the side's layout adds to the sidebar. A
    // button's box rides the white lane of the cameo's hover outline: over
    // the chrome and the cameos, under the text.
    let placed = crate::app::presentation::layout_parts::placed(
        platform,
        renderer,
        screen,
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        strings,
        settings,
    );
    let layout_parts = &mut match_state
        .match_presentation
        .huds_mut()
        .added_part_huds_mut()
        .side;
    layout_parts.draw(
        &placed,
        ready_tint,
        [match_state.input.camera_x(), match_state.input.camera_y()],
        &renderer.bit_font,
    );
    status_text.extend_from_slice(layout_parts.texts());
    // Their pictures draw over the sidebar's own, from the same atlas.
    chrome.extend_from_slice(layout_parts.pictures());
    renderer.bit_font.set_raster(frame_raster);
    // The observer's strip draws over the strip's tiles from the same atlas.
    chrome.extend_from_slice(
        crate::app::presentation::sidebar_build::draw_observer_strip(
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            current_sidebar_view(match_state.match_presentation),
            &mut huds.observer,
        ),
    );
    match_state
        .match_presentation
        .huds_mut()
        .return_sidebar_huds(huds);
    let left_sw_bar = {
        let active = current_sidebar_view(match_state.match_presentation).is_some()
            && !platform.capture.map_picture()
            && !platform.capture.running()
            && settings.effective_left_sw_bar();
        let theme = match_state.match_presentation.sidebar_layout_spec().theme;
        let cursor = (match_state.input.cursor_x(), match_state.input.cursor_y());
        let camera = [
            match_state.input.camera_x().round(),
            match_state.input.camera_y().round(),
        ];
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        let side_index = crate::app::presentation::sidebar_render::current_sidebar_side(
            match_state.sim_runtime,
            rules,
        );
        let custom_side_tint = (side_index >= 3)
            .then(|| rules.and_then(|rules| rules.side_tooltip_color(side_index)))
            .flatten()
            .map(|rgb| rgb.map(|c| f32::from(c) / 255.0));
        let (sidebar, atlases) = match_state.match_presentation.left_sw_bar_build_parts_mut();
        let gclock_frames: &[crate::render::sidebar_chrome::SidebarChromeEntry] = atlases
            .sidebar_chrome()
            .and_then(|set| set.resolve_side(side_index))
            .map(|resolved| resolved.atlas.gclock_frames.as_slice())
            .unwrap_or(&[]);
        let (left_sw_bar, labels) = sidebar.left_sw_bar_and_labels_mut();
        crate::app::presentation::left_sw_bar::build_instances(
            left_sw_bar,
            crate::app::presentation::left_sw_bar::LeftSwBuildParams {
                active,
                theme,
                custom_side_tint,
                cursor,
                camera,
                font: &renderer.bit_font,
                cameo_atlas: atlases.sidebar_cameo_atlas(),
                gclock_frames,
                labels,
                ready_tint,
                has_darken: renderer.bit_font.darken_texture().is_some(),
            },
        )
    };
    let smooth_chrome = crate::app::presentation::sidebar_render::current_sidebar_chrome(
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
    )
    .is_some_and(|atlas| atlas.retarget_to_smooth(&mut chrome));

    // Preserve the pixels actually drawn online for a possible pre-due loss.
    // This is display history, separate from ongoing internal minimap updates.
    // The radar housing's corner, where `build_radar_anim_instance` draws it.
    let [radar_x, radar_y] = crate::app::presentation::sidebar_render::current_sidebar_layout(
        platform,
        renderer,
        screen,
        match_state.match_presentation,
        settings,
    )
    .origin(
        match_state.match_presentation.sidebar_layout_spec(),
        crate::ui::sidebar::SidebarPart::Radar,
    );
    let origin = [
        match_state.input.camera_x() + radar_x,
        match_state.input.camera_y() + radar_y,
    ];
    match_state
        .match_presentation
        .radar_mut()
        .retain_online_content(
            &minimap,
            viewport_rect.iter().chain(&content_boundary).copied(),
            origin,
        );
    let radar_anim = build_radar_anim_instance(
        platform,
        renderer,
        screen,
        match_state.as_view(),
        settings,
    );

    SidebarInstances {
        chrome,
        command_bar,
        smooth_chrome,
        smooth_command_bar,
        cameo: cameo_layers.cameo,
        cameo_hover: {
            let mut hover = cameo_layers.hover;
            hover.extend_from_slice(
                match_state
                    .match_presentation
                    .huds()
                    .added_part_huds()
                    .side
                    .boxes(),
            );
            hover
        },
        unavailable: cameo_layers.unavailable,
        flash: cameo_layers.flash,
        gclock: cameo_layers.gclock,
        cameo_overlay: cameo_layers.overlay,
        queue_overlay: cameo_layers.queue_overlay,
        queue_text,
        label_overlay: cameo_layers.label_overlay,
        label_text,
        text: status_text,
        sw_sidebar_chrome: sw_sidebar.chrome,
        sw_sidebar_cameo: sw_sidebar.cameo,
        sw_sidebar_darken: sw_sidebar.darken,
        sw_sidebar_gclock: sw_sidebar.gclock,
        sw_sidebar_hover: sw_sidebar.hover,
        sw_sidebar_overlay: sw_sidebar.overlay,
        sw_sidebar_text: sw_sidebar.text,
        per_factory,
        left_sw_bar,
        minimap,
        viewport_rect,
        content_boundary,
        radar_anim,
        view_revision,
    }
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------
// Specialized instance builders
// ---------------------------------------------------------------------------

/// Left edge (`x_h`) of the clean 140 px inner radar cavity shared by all
/// three stock housings (`sidec01.mix/radar.shp`: `[12, 154)`,
/// `sidec02.mix/radar.shp`: `[14, 155)`, `sidec02md.mix/radary.shp`: `[14, 155)`).
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
const TOUCH_HUD_HOUSING_CAVITY_LEFT_X: f32 = 14.0;

/// Stock 140x110 EVA Bink movies (`movmd03.mix`, `movies01.mix`, `movies02.mix`)
/// carry a baked-in 2 px dark/black fade on the left (`col 0..1`, hidden under
/// the desktop housing's recessed left lip) and a 1 px fade on the right
/// (`col 139`). Trimming those 3 outer columns removes the visible dark strip
/// inside the touch HUD's frameless rounded border.
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
const TOUCH_HUD_MOVIE_CROP_LEFT_PX: f32 = 2.0;
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
const TOUCH_HUD_MOVIE_CROP_RIGHT_PX: f32 = 1.0;

/// Touch HUD placement for `radar_anim` within the fixed `minimap_rect`
/// aperture:
/// - Online (`minimap_visible`): `None` — omit the housing so both wide and
///   narrow minimaps render cleanly over the pure-black column without
///   exposing the right-edge bezel (`x_h = 154..155`).
/// - EVA movie (`movie_ready`): fill `minimap_rect` directly with the clean
///   movie interior (`[movie_origin_x + 2, movie_origin_x + minimap.w - 1)`),
///   eliminating both the right bezel/gap and the stock BIK left dark edge.
/// - Offline / door transition: shift right so the 140 px stock cavity
///   `[14, 154)` fills `minimap_rect` (`+16` → `+2`) with no bezel on either
///   side for Allied, Soviet, or Yuri.
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct TouchHudRadarAnimPlacement {
    position: [f32; 2],
    size: [f32; 2],
    uv_origin: [f32; 2],
    uv_size: [f32; 2],
}

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
fn touch_hud_radar_anim_placement(
    minimap_visible: bool,
    movie_ready: bool,
    radar_origin: [f32; 2],
    radar_size: [f32; 2],
    minimap: crate::ui::sidebar::Rect,
    movie_origin_x: f32,
) -> Option<TouchHudRadarAnimPlacement> {
    if minimap_visible {
        return None;
    }
    if movie_ready {
        let ra_w = radar_size[0].max(1.0);
        let ra_h = radar_size[1].max(1.0);
        let left = (movie_origin_x + TOUCH_HUD_MOVIE_CROP_LEFT_PX).clamp(0.0, ra_w - 1.0);
        let right =
            (movie_origin_x + minimap.w - TOUCH_HUD_MOVIE_CROP_RIGHT_PX).clamp(left + 1.0, ra_w);
        let top = (minimap.y - radar_origin[1]).clamp(0.0, ra_h - 1.0);
        let bottom = (top + minimap.h).clamp(top + 1.0, ra_h);
        return Some(TouchHudRadarAnimPlacement {
            position: [minimap.x, minimap.y],
            size: [minimap.w, minimap.h],
            uv_origin: [left / ra_w, top / ra_h],
            uv_size: [(right - left) / ra_w, (bottom - top) / ra_h],
        });
    }
    let shift_x = (minimap.x - radar_origin[0]) - TOUCH_HUD_HOUSING_CAVITY_LEFT_X;
    Some(TouchHudRadarAnimPlacement {
        position: [radar_origin[0] + shift_x, radar_origin[1]],
        size: radar_size,
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
    })
}

/// Build a SpriteInstance for the animated radar chrome overlay.
/// Positioned at the same location as the static radar.shp in the sidebar chrome.
fn build_radar_anim_instance(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
) -> Vec<SpriteInstance> {
    let ra = match match_state.match_presentation.radar().radar_anim() {
        Some(ra) => ra,
        None => return Vec::new(),
    };

    let spec = *match_state.match_presentation.sidebar_layout_spec();
    if !spec.shows(crate::ui::sidebar::SidebarPart::Radar) {
        return Vec::new();
    }
    let layout = crate::app::presentation::sidebar_render::current_sidebar_layout(
        platform,
        renderer,
        screen,
        match_state.match_presentation,
        settings,
    );
    let radar_origin = layout.origin(&spec, crate::ui::sidebar::SidebarPart::Radar);
    let radar_size = [ra.width as f32, ra.height as f32];

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    let (position, size, uv_origin, uv_size) = if crate::app::mobile_hud::active() {
        let minimap_visible = crate::app::presentation::sidebar_render::minimap_shown(
            match_state.match_presentation,
        );
        let Some(placement) = touch_hud_radar_anim_placement(
            minimap_visible,
            ra.movie_ready_to_draw(),
            radar_origin,
            radar_size,
            layout.minimap_rect(&spec),
            spec.radar_movie_origin()[0] as f32,
        ) else {
            return Vec::new();
        };
        (
            placement.position,
            placement.size,
            placement.uv_origin,
            placement.uv_size,
        )
    } else {
        (radar_origin, radar_size, [0.0, 0.0], [1.0, 1.0])
    };
    #[cfg(not(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    )))]
    let (position, size, uv_origin, uv_size) = (radar_origin, radar_size, [0.0, 0.0], [1.0, 1.0]);

    vec![SpriteInstance {
        position: [
            match_state.input.camera_x() + position[0],
            match_state.input.camera_y() + position[1],
        ],
        size,
        uv_origin,
        uv_size,
        depth: 0.00048,
        tint: [1.0, 1.0, 1.0],
        alpha: 1.0,
        ..Default::default()
    }]
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    #[test]
    fn positive_terrain_variant_never_falls_back_to_pristine_owner() {
        let pristine = TileKey {
            tile_id: 9,
            sub_tile: 3,
            variant: 0,
        };
        let selected = TileKey {
            variant: 2,
            ..pristine
        };
        let mut looked_up = Vec::new();

        let result = lookup_exact_terrain_variant(9, 3, 2, |key| {
            looked_up.push(key);
            (key == pristine).then_some(())
        });

        assert_eq!(result, None);
        assert_eq!(looked_up, vec![selected]);
    }

    #[test]
    fn techno_extras_drops_building_rows_so_repair_countdown_draws_once() {
        use crate::map::entities::EntityCategory;
        // A captured-and-repairing neutral building is now friendly and has
        // info lines; the building-status path owns its row, so this path must
        // not draw a second one.
        assert!(!convenience_info_lines_admitted(
            true,
            true,
            EntityCategory::Structure,
        ));
        // Units and aircraft still get their reload row here.
        assert!(convenience_info_lines_admitted(
            true,
            true,
            EntityCategory::Unit,
        ));
        assert!(convenience_info_lines_admitted(
            true,
            true,
            EntityCategory::Infantry,
        ));
        assert!(convenience_info_lines_admitted(
            true,
            true,
            EntityCategory::Aircraft,
        ));
        // Existing gates still hold for the other cases.
        assert!(!convenience_info_lines_admitted(
            false,
            true,
            EntityCategory::Unit,
        ));
        assert!(!convenience_info_lines_admitted(
            true,
            false,
            EntityCategory::Unit,
        ));
    }

    #[test]
    fn touch_hud_radar_anim_placement_aligns_online_movie_and_offline() {
        let radar_origin = [6.0, 6.0];
        let radar_size = [168.0, 110.0];
        let minimap = crate::ui::sidebar::Rect {
            x: 22.0,
            y: 7.0,
            w: 140.0,
            h: 108.0,
        };
        // Online radar omits the housing so wide and narrow maps sit on pure black.
        assert_eq!(
            touch_hud_radar_anim_placement(true, false, radar_origin, radar_size, minimap, 13.0),
            None
        );
        // EVA movie fills minimap_rect directly while cropping stock BIK edge fade
        // (left 2 px: col 0..1 at x_h=13..14, right 1 px: col 139 at x_h=152).
        let movie =
            touch_hud_radar_anim_placement(false, true, radar_origin, radar_size, minimap, 13.0)
                .expect("movie placement");
        assert_eq!(movie.position, [22.0, 7.0]);
        assert_eq!(movie.size, [140.0, 108.0]);
        assert!((movie.uv_origin[0] - 15.0 / 168.0).abs() < 1e-6);
        assert!((movie.uv_origin[1] - 1.0 / 110.0).abs() < 1e-6);
        assert!((movie.uv_size[0] - 137.0 / 168.0).abs() < 1e-6);
        assert!((movie.uv_size[1] - 108.0 / 110.0).abs() < 1e-6);
        // Offline emblem & door transition shift +2 px so stock cavity [14, 154)
        // shared by Allied/Soviet/Yuri aligns with minimap_rect without right bezel.
        assert_eq!(
            touch_hud_radar_anim_placement(false, false, radar_origin, radar_size, minimap, 13.0),
            Some(TouchHudRadarAnimPlacement {
                position: [8.0, 6.0],
                size: [168.0, 110.0],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
            })
        );
    }

    #[test]
    fn placement_grid_alpha_keeps_stock_opaque_and_follows_phobos_switches() {
        let stock = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(""),
        )
        .expect("empty rules");
        assert_eq!(placement_grid_alpha(Some(&stock), true), 1.0);

        let disabled =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\nPhobos=no\n[AudioVisual]\nPlacementGrid.Translucency=75\n\
                 PlacementGrid.TranslucencyWithPreview=25\n",
            ))
            .expect("disabled rules");
        assert_eq!(placement_grid_alpha(Some(&disabled), true), 1.0);

        let enabled =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[AudioVisual]\nPlacementPreview=yes\nPlacementGrid.Translucency=75\n\
                 PlacementGrid.TranslucencyWithPreview=25\n",
            ))
            .expect("enabled rules");
        assert_eq!(placement_grid_alpha(Some(&enabled), false), 0.25);
        assert_eq!(placement_grid_alpha(Some(&enabled), true), 0.75);
    }

    #[test]
    fn placement_ghost_type_drops_on_cancel_and_pointer_expiry() {
        let mut interner = crate::sim::intern::StringInterner::new();
        let owner = interner.intern("Americans");
        let mut input = crate::app::input::state::MatchInputState::new(Default::default());
        assert_eq!(active_placement_ghost_type(&input), None);
        assert!(input.begin_building_placement("GAPOWR", 7, owner));
        assert_eq!(active_placement_ghost_type(&input), Some("GAPOWR"));

        // ObjectPointerExpired clears product_id while leaving the orphan type
        // in targeting_mode; the placement ghost must drop immediately.
        input.building_placement_pointer_expired(7);
        assert_eq!(active_placement_ghost_type(&input), None);

        // Normal cancellation also drops the ghost immediately.
        assert!(input.clear_building_placement());
        assert!(input.begin_building_placement("GAPOWR", 8, owner));
        assert_eq!(active_placement_ghost_type(&input), Some("GAPOWR"));
        assert!(input.cancel_building_placement());
        assert_eq!(active_placement_ghost_type(&input), None);

        input.arm_cheat_building_placement("GAPOWR".into(), owner);
        assert_eq!(active_placement_ghost_type(&input), Some("GAPOWR"));
        assert_eq!(input.building_placement_issuer(), None);
        input.clear_targeting_mode();
        assert_eq!(active_placement_ghost_type(&input), None);
    }

    #[test]
    fn placement_ghost_style_keeps_stock_off_and_pure_phobos_unchanged() {
        let stock =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[BuildingTypes]\n0=GAPOWR\n1=GAWALL\n\
                 [GAPOWR]\nStrength=750\n\
                 [GAWALL]\nWall=yes\n",
            ))
            .expect("stock rules");
        let gapowr = stock.object("GAPOWR").expect("GAPOWR");
        let gawall = stock.object("GAWALL").expect("GAWALL");

        // Switch off: stock produces no preview, matching baseline.
        assert_eq!(
            resolve_placement_ghost_style(&stock, gapowr, true, false, true),
            None
        );
        assert_eq!(
            resolve_placement_ghost_style(&stock, gawall, true, false, false),
            None
        );

        // Switch on in stock YR: ~50% translucent; invalid cells tinted red.
        assert_eq!(
            resolve_placement_ghost_style(&stock, gapowr, true, true, true),
            Some(PlacementGhostStyle {
                alpha: 0.5,
                tint: NEUTRAL_PLACEMENT_GHOST_TINT,
            })
        );
        assert_eq!(
            resolve_placement_ghost_style(&stock, gapowr, true, true, false),
            Some(PlacementGhostStyle {
                alpha: 0.5,
                tint: INVALID_PLACEMENT_GHOST_TINT,
            })
        );
        assert_eq!(
            resolve_placement_ghost_style(&stock, gawall, false, true, true),
            Some(PlacementGhostStyle {
                alpha: 0.5,
                tint: NEUTRAL_PLACEMENT_GHOST_TINT,
            })
        );
        assert_eq!(
            resolve_placement_ghost_style(&stock, gawall, false, true, false),
            Some(PlacementGhostStyle {
                alpha: 0.5,
                tint: INVALID_PLACEMENT_GHOST_TINT,
            })
        );

        // Pure Phobos path (VERA switch off) keeps exact Phobos alpha & neutral tint.
        let phobos =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[AudioVisual]\nPlacementPreview=yes\nPlacementPreview.Translucency=75\n\
                 [BuildingTypes]\n0=GAPOWR\n1=CUSTOM\n2=HIDDEN\n\
                 [GAPOWR]\nStrength=750\n\
                 [CUSTOM]\nPlacementPreview.Translucency=25\n\
                 [HIDDEN]\nPlacementPreview=no\n",
            ))
            .expect("phobos rules");
        let p_gapowr = phobos.object("GAPOWR").expect("GAPOWR");
        let p_custom = phobos.object("CUSTOM").expect("CUSTOM");
        let p_hidden = phobos.object("HIDDEN").expect("HIDDEN");

        assert_eq!(
            resolve_placement_ghost_style(&phobos, p_gapowr, false, false, true),
            None
        );
        assert_eq!(
            resolve_placement_ghost_style(&phobos, p_gapowr, true, false, false),
            Some(PlacementGhostStyle {
                alpha: 0.25,
                tint: NEUTRAL_PLACEMENT_GHOST_TINT,
            })
        );
        assert_eq!(
            resolve_placement_ghost_style(&phobos, p_custom, true, false, false),
            Some(PlacementGhostStyle {
                alpha: 0.75,
                tint: NEUTRAL_PLACEMENT_GHOST_TINT,
            })
        );
        assert_eq!(
            resolve_placement_ghost_style(&phobos, p_hidden, true, false, true),
            None
        );

        // VERA switch on still respects per-building PlacementPreview=no and Translucency=.
        assert_eq!(
            resolve_placement_ghost_style(&phobos, p_hidden, true, true, true),
            None
        );
        assert_eq!(
            resolve_placement_ghost_style(&phobos, p_custom, false, true, false),
            Some(PlacementGhostStyle {
                alpha: 0.75,
                tint: INVALID_PLACEMENT_GHOST_TINT,
            })
        );
    }
}
