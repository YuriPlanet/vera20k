//! Process-wide renderer owner (F12 `RendererState`): the GPU context,
//! batch renderer, per-frame GPU pools/targets, presentation passes, and the
//! process-lifetime rendering caches.
//!
//! Match-scoped visuals (atlases, shroud buffer, minimap) stay outside this
//! owner — they are rebuilt per map and belong to match presentation.

use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::model_draw::ModelFrame;
use crate::render::unit_pose_cache::VxlPoseFrameCache;
use crate::render::voxel_groups::VoxelTables;
use crate::render::voxel_image_cache::VoxelImageCache;
use crate::render::zshape_skips::ZShapeSkips;
use crate::ui::game_screen::GameScreen;

/// How far down the battlefield an overlay reached on its last frame, in
/// frame pixels, so the message list starts below it.
#[derive(Default)]
pub struct OverlayReach(i32);

impl OverlayReach {
    pub fn set(&mut self, rows: i32) {
        self.0 = rows;
    }

    pub fn rows(&self) -> i32 {
        self.0
    }
}

pub struct RendererState {
    pub gpu: GpuContext,
    pub batch_renderer: BatchRenderer,
    pub performance_overlay:
        crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    /// How far down the battlefield, in frame pixels, the watchers' loadout
    /// overlay reached on its last frame; 0 while it is hidden.
    pub loadout_overlay_reach: OverlayReach,
    pub terrain_draw_renderer: crate::render::terrain_draw::TerrainDrawRenderer,
    /// GPU sub-cell lepton lightmap shared by world shaders when smooth
    /// lighting is enabled at runtime.
    pub smooth_lightmap: crate::render::smooth_lightmap::SmoothLightmap,
    /// Logs each frame's render pass and submission counts while they are
    /// new or growing, for a player's log of a GPU that cannot keep up.
    pub pass_log: FramePassLog,
    pub combat_light_renderer: crate::render::combat_light::CombatLightRenderer,
    /// VERA's radar coverage sheet and contacts.
    pub radar_coverage: crate::render::radar_coverage::RadarCoverageRenderer,
    /// Process GPU resources for the native final client-pixel shake copy.
    pub screen_presentation: crate::render::screen_presentation::ScreenPresentationPass,
    /// Reusable GPU instance buffers — avoids per-frame GPU buffer allocation.
    pub instance_pool: crate::render::batch::InstanceBufferPool,
    /// GPU depth texture for back-to-front depth ordering.
    pub depth_target: DepthTarget,
    /// Encoded-byte RGB565 presentation boundary for stock shell/loading surfaces.
    pub shell_surface_presenter: crate::render::shell_surface_present::ShellSurfacePresenter,
    /// The match zoom pass, present only while the match frame is not the
    /// whole window at its own pixels: the Options zoom above 100% or the 4:3
    /// shape's bars (`App::sync_zoom_pass`). Captures zoom only when their
    /// profile asks (`CapturePresentation`).
    pub upscale_pass: Option<crate::render::upscale_pass::UpscalePass>,
    /// The sidebar's own surface, made by the first match frame and following
    /// the frame and the Sidebar size (`render_game`).
    pub sidebar_surface: Option<crate::app::presentation::sidebar_surface::SidebarSurface>,
    /// The active-game shells' own surface, made by the first one painted and
    /// following the frame (`in_game_shell::render_shell_frame`).
    pub in_game_shell_surface: Option<crate::render::scaled_copy::ScaledSurface>,
    /// Immutable one-pixel fill shared by the asset-independent status cards.
    status_screen_fill: BatchTexture,
    /// The status cards' button glow: #CE0000 core fading to black.
    status_card_glow: BatchTexture,
    /// Every interface text's font: GAME.FNT, with the letters it lacks drawn
    /// in its style and the bundled fonts behind them, drawn in whole pixels.
    pub bit_font: BitFont,
    /// A zoomed match's text and cursor at the window's own pixels.
    pub window_ui: crate::app::window_ui_surface::WindowUi,
    /// InitGame52C1EF..52C302's immutable GRFXTXT.SHP/PAL result surface.
    pub outcome_banner_art: Option<crate::app::outcome_banner_art::OutcomeBannerArt>,
    /// This frame's posed bodies and declared models.
    pub unit_frame: UnitFrameCaches,
    /// Previous presented pre-cursor composition, retained for input-time
    /// screenshot parity.
    pub retail_screenshot_frame_cache: crate::render::screenshot::PresentedFrameCache,
    /// The finished terrain layer, kept while its inputs hold still.
    pub terrain_picture: crate::app::terrain_picture::TerrainPicture,
    /// gamemd's Z-buffer row seed, which lives as long as its Z buffer: one
    /// per process, until the view's size changes.
    pub native_z_seed: crate::render::native_z::ZSeed,
    /// Replay-video-only presentation gates and clock.
    #[cfg(feature = "video")]
    pub video: VideoCapture,
    /// The whole-map spectator's own render resolution
    /// (`telemetry_map_view::start`): one picture of the entire map instead of
    /// a window-sized battlefield. Only a match frame reads it; frontend layout
    /// keeps the window.
    #[cfg(feature = "telemetry-dashboard")]
    spectator_view_size: Option<(u32, u32)>,
}

/// The depth target the frame's draws test against: the composition's, or while
/// a zoomed match frame draws, the zoom pass's own.
///
/// The composition is the window's except for the telemetry spectator's
/// whole-map picture, which draws at the map's own resolution; the window keeps
/// its own target for the passes that draw at window pixels (the shells, the
/// loading screens, the window UI), which then cannot share the composition's.
pub struct DepthTarget {
    /// The frame-sized target. Recreated on window resize
    /// ([`RendererState::resize_surface`]) and when a match draws at another
    /// resolution than the window's ([`RendererState::ensure_depth_target`]).
    window: wgpu::TextureView,
    window_size: (u32, u32),
    /// The window's own target, for passes over a window-sized color target.
    /// Only a resize touches it, so it stays the window's while a spectator
    /// frame draws larger.
    surface: wgpu::TextureView,
    /// The zoom pass's target, while a zoomed match frame draws.
    zoomed: Option<wgpu::TextureView>,
}

impl DepthTarget {
    /// The target draws test against now.
    pub fn view(&self) -> &wgpu::TextureView {
        self.zoomed.as_ref().unwrap_or(&self.window)
    }

    /// The window-sized target, for a pass whose color attachment is the window
    /// (or another window-sized target): the shells, the loading screens, the
    /// window UI. The whole-map spectator draws its composition larger than the
    /// window, so those passes cannot use [`Self::view`].
    pub fn surface_view(&self) -> &wgpu::TextureView {
        &self.surface
    }

    /// Draw against the zoom pass's `depth` until [`Self::end_zoomed_frame`]:
    /// the game draws its composition at the window's pixels with the depth
    /// of the frame's rect in the window (`docs/en/zoom-one-pass.md`).
    pub fn begin_zoomed_frame(&mut self, depth: wgpu::TextureView) {
        self.zoomed = Some(depth);
    }

    /// Draw against the window's target again.
    pub fn end_zoomed_frame(&mut self) {
        self.zoomed = None;
    }
}

/// The display walk lends these caches to one visitor at a time, in
/// object order. Submission reads the pages after the walk finishes.
#[derive(Default)]
pub struct UnitFrameCaches {
    /// This frame's posed bodies: crash tilts and pitched rockets
    /// (`render::unit_pose_cache`).
    poses: VxlPoseFrameCache,
    /// All voxel draws, including bullets and shadows, use the same depth map,
    /// image records, pool cursor and UseBuffer flag in display order.
    images: VoxelImageCache,
    /// Temporary data addressed by this picture's voxel instances.
    voxel_tables: VoxelTables,
    /// Building bodies and fog snapshots share the picture's skip table.
    zshape_skips: ZShapeSkips,
    /// VERA-only, experimental: this frame's declared models
    /// (`render::model_draw`), untouched while no type declares one.
    models: ModelFrame,
}

impl UnitFrameCaches {
    /// The display walk needs the tables and the other caches independently.
    pub fn take_voxel_tables(&mut self) -> VoxelTables {
        std::mem::take(&mut self.voxel_tables)
    }

    pub fn finish_voxel_tables(&mut self, mut tables: VoxelTables, visible_units: usize) {
        tables.visible_units = visible_units;
        self.voxel_tables = tables;
    }

    pub fn voxel_tables(&self) -> &VoxelTables {
        &self.voxel_tables
    }

    pub fn poses(&self) -> &VxlPoseFrameCache {
        &self.poses
    }

    pub fn voxels(&mut self) -> (&mut VxlPoseFrameCache, &mut VoxelImageCache) {
        (&mut self.poses, &mut self.images)
    }

    pub fn begin_poses(&mut self) {
        let images = &self.images;
        self.poses
            .release_dropped(images.generation(), || images.stale_pages().collect());
        self.poses.begin_frame();
    }

    pub fn zshape_skips(&mut self) -> &mut ZShapeSkips {
        &mut self.zshape_skips
    }

    pub fn models_mut(&mut self) -> &mut ModelFrame {
        &mut self.models
    }

    /// Whether posed bodies need HD coverage in this view.
    pub fn set_hd_voxels(&mut self, hd: bool) {
        self.poses.set_hd_voxels(hd);
    }

    /// Start the frame's models: [`ModelFrame::begin_frame`].
    pub fn begin_models(
        &mut self,
        device: &wgpu::Device,
        batch: &BatchRenderer,
        atlas: &mut crate::render::sprite_atlas::SpriteAtlas,
        camera_zoom: f32,
    ) {
        self.models.begin_frame(device, batch, atlas, camera_zoom);
    }

    /// Draw the images this frame posed, then the models it drew, before
    /// the world's draws sample them.
    pub fn encode(
        &mut self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        self.poses.encode(gpu.device(), gpu.queue(), batch, encoder);
        // VERA-only, experimental: the declared models this frame drew
        // (`render::model_draw`); nothing when it drew none.
        self.models
            .encode(gpu.device(), gpu.queue(), assets, encoder);
    }

    /// How this frame's posed bodies were drawn.
    pub fn buffered_draws(&self) -> crate::render::unit_pose_cache::BufferedDraws {
        self.poses.buffered_draws
    }

    /// Poses and declared models use the outgoing rules. The CPU image
    /// pool has its own lifetime across scenarios, saves and device loss.
    pub fn reset_world_art(&mut self) {
        self.poses = Default::default();
        self.models = Default::default();
        self.voxel_tables = Default::default();
        self.zshape_skips.forget_frames();
    }

    pub fn start_scenario(&mut self, rules: &crate::rules::ruleset::RuleSet) {
        self.images.start_scenario(|type_id| {
            rules
                .object(type_id)
                .is_some_and(|object| object.voxel_image_load().is_some())
        });
    }

    pub fn load_game(&mut self) {
        self.images.load_game();
    }

    /// The new device owns fresh GPU pages, but the same CPU drawing state.
    pub fn recover_images(&mut self, previous: &mut Self) {
        std::mem::swap(&mut self.images, &mut previous.images);
    }
}

/// Replay-video-only presentation gates. They stay off for every game
/// launch: a hidden video run may ask for a picture without the HUD or the
/// software cursor while leaving the production renderer unchanged.
#[cfg(feature = "video")]
#[derive(Default)]
pub struct VideoCapture {
    hide_ui: bool,
    hide_cursor: bool,
    /// Replay video's virtual tick clock, in milliseconds. When present the
    /// audio service uses it instead of the wall clock so sound events land
    /// on the same timeline as the pictures being encoded.
    audio_clock_ms: Option<u64>,
}

#[cfg(feature = "video")]
impl VideoCapture {
    /// Leave the HUD (`ui`) and the software cursor (`cursor`) out of the
    /// pictures, or put them back.
    pub fn hide(&mut self, ui: bool, cursor: bool) {
        (self.hide_ui, self.hide_cursor) = (ui, cursor);
    }

    pub fn hides_ui(&self) -> bool {
        self.hide_ui
    }

    pub fn hides_cursor(&self) -> bool {
        self.hide_cursor
    }

    /// Run the audio service on the replay's tick clock, now at `clock_ms`.
    pub fn run_audio_at(&mut self, clock_ms: u64) {
        self.audio_clock_ms = Some(clock_ms);
    }

    /// The replay's tick clock, once [`Self::run_audio_at`] set it.
    pub fn audio_clock_ms(&self) -> Option<u64> {
        self.audio_clock_ms
    }
}

/// The renderers a graphics device starts with, before any art is read: built
/// at startup (`App::initialize_with_gpu`) and, in the browser, again on the
/// device that replaces a lost WebGL context (`App::recover_graphics`).
pub struct RendererParts {
    pub batch_renderer: BatchRenderer,
    pub status_screen_fill: BatchTexture,
    pub status_card_glow: BatchTexture,
    pub terrain_draw_renderer: crate::render::terrain_draw::TerrainDrawRenderer,
    pub smooth_lightmap: crate::render::smooth_lightmap::SmoothLightmap,
    pub combat_light_renderer: crate::render::combat_light::CombatLightRenderer,
    pub performance_overlay:
        crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    pub window_ui: crate::app::window_ui_surface::WindowUi,
    pub depth_view: wgpu::TextureView,
    pub shell_surface_presenter: crate::render::shell_surface_present::ShellSurfacePresenter,
}

/// Renderer parts whose terrain pipelines are still building on a worker
/// thread. Interactive startup builds the shell while those pipelines compile
/// and finishes the terrain renderer just before assembling the state.
pub struct PendingRendererParts {
    pub batch_renderer: BatchRenderer,
    pub status_screen_fill: BatchTexture,
    pub status_card_glow: BatchTexture,
    pub terrain_build: crate::render::terrain_draw::TerrainRendererBuild,
    pub smooth_lightmap: crate::render::smooth_lightmap::SmoothLightmap,
    pub combat_light_renderer: crate::render::combat_light::CombatLightRenderer,
    pub performance_overlay:
        crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    pub window_ui: crate::app::window_ui_surface::WindowUi,
    pub depth_view: wgpu::TextureView,
    pub shell_surface_presenter: crate::render::shell_surface_present::ShellSurfacePresenter,
}

impl PendingRendererParts {
    /// Wait for the terrain pipeline worker and finish the terrain renderer.
    pub fn finish_terrain(
        terrain_build: crate::render::terrain_draw::TerrainRendererBuild,
        gpu: &GpuContext,
    ) -> crate::render::terrain_draw::TerrainDrawRenderer {
        let mut terrain_draw_renderer = terrain_build.finish();
        terrain_draw_renderer.set_gpu_timer(gpu.timer().clone());
        // Windows Intel iGPUs lose their device to the 2-second TDR timeout if
        // too many passes share one submission. Horizon has no Windows TDR, so
        // keeping larger batches avoids redundant NVK queue submits per frame.
        if gpu.shared_memory_graphics() && !cfg!(target_os = "horizon") {
            terrain_draw_renderer.set_passes_per_submission(
                crate::render::terrain_draw::SHARED_MEMORY_PASSES_PER_SUBMISSION,
            );
        }
        terrain_draw_renderer
    }
}

impl RendererParts {
    #[cfg(target_os = "horizon")]
    pub fn finish_from_batch_and_terrain(
        gpu: &GpuContext,
        batch_renderer: BatchRenderer,
        terrain_build: crate::render::terrain_draw::TerrainRendererBuild,
    ) -> anyhow::Result<PendingRendererParts> {
        let status_screen_fill = batch_renderer.create_texture(gpu, &[255; 4], 1, 1);
        let status_card_glow = build_button_glow(gpu, &batch_renderer);
        let combat_light_renderer = crate::render::combat_light::CombatLightRenderer::new(gpu);
        crate::app::startup_timing::mark("combat light renderer ready");
        let smooth_lightmap =
            crate::render::smooth_lightmap::SmoothLightmap::new(gpu.device(), gpu.queue());
        let performance_overlay =
            crate::app::diagnostics::performance_overlay::PerformanceOverlay::new(
                gpu,
                &batch_renderer,
            );
        let window_ui =
            crate::app::window_ui_surface::WindowUi::new(gpu.device(), &batch_renderer);
        let depth_view: wgpu::TextureView = gpu.create_depth_texture();
        let shell_surface_presenter =
            crate::render::shell_surface_present::ShellSurfacePresenter::new(gpu)?;
        crate::app::startup_timing::mark("renderers ready");
        Ok(PendingRendererParts {
            batch_renderer,
            status_screen_fill,
            status_card_glow,
            terrain_build,
            smooth_lightmap,
            combat_light_renderer,
            performance_overlay,
            window_ui,
            depth_view,
            shell_surface_presenter,
        })
    }

    pub fn begin(gpu: &GpuContext) -> anyhow::Result<PendingRendererParts> {
        let batch_renderer: BatchRenderer = BatchRenderer::new(gpu);
        let status_screen_fill = batch_renderer.create_texture(gpu, &[255; 4], 1, 1);
        let status_card_glow = build_button_glow(gpu, &batch_renderer);
        crate::app::startup_timing::mark("batch renderer ready");
        let terrain_build = crate::render::terrain_draw::TerrainRendererBuild::spawn(
            crate::render::terrain_draw::TerrainRenderDependencies::new(
                gpu.device(),
                gpu.queue(),
                gpu.surface_format(),
                &batch_renderer,
            )
            .with_pipeline_cache(gpu.pipeline_cache().cloned()),
        );
        let combat_light_renderer = crate::render::combat_light::CombatLightRenderer::new(gpu);
        crate::app::startup_timing::mark("combat light renderer ready");
        let smooth_lightmap =
            crate::render::smooth_lightmap::SmoothLightmap::new(gpu.device(), gpu.queue());
        let performance_overlay =
            crate::app::diagnostics::performance_overlay::PerformanceOverlay::new(
                gpu,
                &batch_renderer,
            );
        let window_ui =
            crate::app::window_ui_surface::WindowUi::new(gpu.device(), &batch_renderer);
        let depth_view: wgpu::TextureView = gpu.create_depth_texture();
        let shell_surface_presenter =
            crate::render::shell_surface_present::ShellSurfacePresenter::new(gpu)?;
        crate::app::startup_timing::mark("renderers ready");
        Ok(PendingRendererParts {
            batch_renderer,
            status_screen_fill,
            status_card_glow,
            terrain_build,
            smooth_lightmap,
            combat_light_renderer,
            performance_overlay,
            window_ui,
            depth_view,
            shell_surface_presenter,
        })
    }

    pub fn new(gpu: &GpuContext) -> anyhow::Result<Self> {
        let PendingRendererParts {
            batch_renderer,
            status_screen_fill,
            status_card_glow,
            terrain_build,
            smooth_lightmap,
            combat_light_renderer,
            performance_overlay,
            window_ui,
            depth_view,
            shell_surface_presenter,
        } = Self::begin(gpu)?;
        let terrain_draw_renderer = PendingRendererParts::finish_terrain(terrain_build, gpu);
        Ok(Self {
            batch_renderer,
            status_screen_fill,
            status_card_glow,
            terrain_draw_renderer,
            smooth_lightmap,
            combat_light_renderer,
            performance_overlay,
            window_ui,
            depth_view,
            shell_surface_presenter,
        })
    }
}

impl RendererState {
    /// The renderer owner over `gpu`, with its per-device caches empty.
    pub fn assemble(
        gpu: GpuContext,
        parts: RendererParts,
        bit_font: BitFont,
        outcome_banner_art: Option<crate::app::outcome_banner_art::OutcomeBannerArt>,
    ) -> Self {
        let RendererParts {
            batch_renderer,
            status_screen_fill,
            status_card_glow,
            terrain_draw_renderer,
            smooth_lightmap,
            combat_light_renderer,
            performance_overlay,
            window_ui,
            depth_view,
            shell_surface_presenter,
        } = parts;
        let window_size = (gpu.config().width, gpu.config().height);
        let radar_coverage =
            crate::render::radar_coverage::RadarCoverageRenderer::new(gpu.surface_format());
        Self {
            gpu,
            radar_coverage,
            batch_renderer,
            performance_overlay,
            loadout_overlay_reach: OverlayReach::default(),
            combat_light_renderer,
            screen_presentation: crate::render::screen_presentation::ScreenPresentationPass::new(),
            terrain_draw_renderer,
            smooth_lightmap,
            pass_log: Default::default(),
            instance_pool: crate::render::batch::InstanceBufferPool::new(),
            depth_target: DepthTarget {
                window: depth_view.clone(),
                window_size,
                surface: depth_view,
                zoomed: None,
            },
            shell_surface_presenter,
            upscale_pass: None,
            sidebar_surface: None,
            in_game_shell_surface: None,
            status_screen_fill,
            status_card_glow,
            bit_font,
            window_ui,
            outcome_banner_art,
            unit_frame: Default::default(),
            retail_screenshot_frame_cache: Default::default(),
            terrain_picture: Default::default(),
            native_z_seed: Default::default(),
            #[cfg(feature = "video")]
            video: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            spectator_view_size: None,
        }
    }

    /// Give the surface the window's new size, with the targets that follow
    /// it: the depth target and the shell presenter's.
    pub fn resize_surface(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
        self.depth_target.window = self.gpu.create_depth_texture();
        self.depth_target.window_size = (width.max(1), height.max(1));
        self.depth_target.surface = self.depth_target.window.clone();
        self.shell_surface_presenter.resize(&self.gpu);
    }

    /// Give the depth target `size`, the resolution this frame draws at. The
    /// tactical frame's color comes from the render size, which is the window's
    /// except for the telemetry spectator's whole-map picture; its depth must
    /// match it or the terrain pass's attachment check refuses the frame.
    pub fn ensure_depth_target(&mut self, size: (u32, u32)) {
        let size = (size.0.max(1), size.1.max(1));
        if self.depth_target.window_size != size {
            let surface = &self.depth_target.surface;
            let extent = surface.texture().size();
            self.depth_target.window = if size == (extent.width, extent.height) {
                surface.clone()
            } else {
                self.gpu.create_depth_texture_of(size)
            };
            self.depth_target.window_size = size;
        }
    }

    /// Draw every interface text in `fnt` from now on, unless this font was
    /// built from `fnt`'s exact bytes: then it keeps the text it has laid
    /// out and drawn, where a new one would build GAME.FNT's outline faces
    /// again (`FntFont::build`) and draw every glyph into an empty atlas.
    pub fn use_game_font(&mut self, fnt: &crate::assets::fnt_file::FntFile) {
        if !self.bit_font.is_built_from(fnt) {
            let noto = self.bit_font.uses_noto();
            self.bit_font = BitFont::from_fnt(
                self.gpu.device(),
                self.gpu.queue(),
                &self.batch_renderer,
                fnt,
            );
            self.bit_font.set_noto(noto);
        }
    }

    /// The status cards' one-pixel fill.
    pub fn status_screen_fill(&self) -> &BatchTexture {
        &self.status_screen_fill
    }

    /// The status cards' button glow.
    pub fn status_card_glow(&self) -> &BatchTexture {
        &self.status_card_glow
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub fn spectator_view_size(&self) -> Option<(u32, u32)> {
        self.spectator_view_size
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub fn set_spectator_view_size(&mut self, size: Option<(u32, u32)>) {
        self.spectator_view_size = size;
    }

    /// Current projection on `screen`: frontend/result use physical window
    /// pixels; tactical rendering and pending tactical installation use the
    /// optional zoom pass. Loading artwork explicitly uses GPU/window
    /// dimensions in loading::pump.
    pub fn render_size(&self, screen: &GameScreen) -> (u32, u32) {
        // The whole-map spectator gives the match its own render resolution:
        // one picture of the entire map instead of a window-sized battlefield.
        // Only InGame reads this; frontend layout keeps the window below.
        #[cfg(feature = "telemetry-dashboard")]
        if *screen == GameScreen::InGame
            && let Some(size) = self.spectator_view_size
        {
            return size;
        }
        render_dimensions(
            screen,
            (self.gpu.config().width, self.gpu.config().height),
            self.upscale_pass
                .as_ref()
                .map(|up| (up.src_width(), up.src_height())),
        )
    }

    pub fn render_width(&self, screen: &GameScreen) -> u32 {
        self.render_size(screen).0
    }

    pub fn render_height(&self, screen: &GameScreen) -> u32 {
        self.render_size(screen).1
    }

    /// The pixels the shells and the window UI draw at: the window's own, or
    /// the zoom pass's frame while it shows the match in the window
    /// (`render_dimensions`). A whole-map spectator frame is larger than the
    /// window and carries no window chrome — the shells, the loading screens
    /// and the window UI draw into window-sized targets — so
    /// `spectator_view_size` never applies to them.
    pub fn window_chrome_size(&self, screen: &GameScreen) -> (u32, u32) {
        render_dimensions(
            screen,
            (self.gpu.config().width, self.gpu.config().height),
            self.upscale_pass
                .as_ref()
                .map(|up| (up.src_width(), up.src_height())),
        )
    }

    pub fn window_chrome_width(&self, screen: &GameScreen) -> u32 {
        self.window_chrome_size(screen).0
    }

    pub fn window_chrome_height(&self, screen: &GameScreen) -> u32 {
        self.window_chrome_size(screen).1
    }

    /// The zoom pass a match frame goes through: the battlefield and the
    /// active-game shells draw into it at the source size. Loading and the
    /// menus never zoom.
    pub fn match_zoom_pass(
        &self,
        screen: &GameScreen,
    ) -> Option<&crate::render::upscale_pass::UpscalePass> {
        (*screen == GameScreen::InGame)
            .then_some(self.upscale_pass.as_ref())
            .flatten()
    }

    /// The zoom between the window and the match frame, whose cursor, layout
    /// and drawing all use source pixels.
    pub fn tactical_zoom(
        &self,
        screen: &GameScreen,
    ) -> Option<crate::ui::main_menu_dialogs::options::ZoomGeometry> {
        self.match_zoom_pass(screen).map(|pass| pass.geometry())
    }

    /// Window pixels per frame pixel of a match frame: the Options zoom, 1
    /// outside a match or without one.
    pub fn frame_scale(&self, screen: &GameScreen) -> f32 {
        self.tactical_zoom(screen).map_or(1.0, |zoom| zoom.scale())
    }

    /// The match composition's size: the frame's rect in the window, which
    /// the battlefield and the frame's interface are drawn at
    /// (`docs/en/zoom-one-pass.md`); the frame itself without a zoom.
    pub fn composition_size(&self, screen: &GameScreen) -> (u32, u32) {
        self.tactical_zoom(screen)
            .map_or_else(|| self.render_size(screen), |zoom| zoom.frame_size())
    }

    /// A rect of the match frame, `(x, y, width, height)` in frame pixels, in
    /// the composition's pixels: each edge scaled and rounded, so rects that
    /// meet in the frame (the battlefield and the sidebar column) meet in the
    /// composition, and cut to it.
    pub fn frame_to_composition(
        &self,
        screen: &GameScreen,
        rect: (u32, u32, u32, u32),
    ) -> [u32; 4] {
        scale_frame_rect(
            self.frame_scale(screen),
            self.composition_size(screen),
            rect,
        )
    }

    /// Completed match frame with its chrome, at the composition's pixels
    /// (`composition_size`). The software cursor goes over this frame's
    /// copies, so it stays cursor-free.
    pub fn game_frame_texture(&self) -> &wgpu::Texture {
        self.combat_light_renderer.composition_texture()
    }

    /// Copy the completed match frame into `destination`, a window-sized
    /// target with no zoom pass: then the frame is the window.
    pub fn copy_game_frame_to(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
    ) {
        let source = self.game_frame_texture();
        debug_assert_eq!(destination.size(), source.size());
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: source,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: destination,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            source.size(),
        );
    }
}

/// The frame's render pass and bounded submission counts, in the log while
/// they are news: the first frames of the process, every frame that sets a
/// new maximum, and one line a minute. A render pass is what an integrated
/// GPU pays for most, loading and storing its attachments through shared
/// memory each time; a frame of hundreds is slow there and invisible on a
/// desktop card, and an Intel HD 620 whose frames took a second each lost
/// its device to Windows' timeout seconds into every match.
#[derive(Default)]
pub struct FramePassLog {
    frames: u64,
    max_passes: usize,
    /// The slowest GPU frame the startup probe has seen, in milliseconds.
    slowest_gpu_ms: f32,
    last_logged: Option<crate::util::time::Instant>,
}

impl FramePassLog {
    const FIRST_FRAMES: u64 = 3;
    /// On a GPU that draws from the system's memory, the GPU timer runs for
    /// this many frames of the process (half a minute at the native rate) and
    /// the log carries each frame's GPU time, so a slow start says whether
    /// the GPU or the processor is the slow one.
    const PROBE_FRAMES: u64 = 450;
    const SUMMARY_EVERY: crate::util::time::Duration = crate::util::time::Duration::from_secs(60);

    pub fn note(
        &mut self,
        gpu: &GpuContext,
        overlay: &mut crate::app::diagnostics::performance_overlay::PerformanceOverlay,
        passes: usize,
        submissions: usize,
        recording: Option<crate::util::time::Duration>,
    ) {
        use crate::util::time::{Duration, Instant};
        self.frames += 1;
        let probing = gpu.shared_memory_graphics() && self.frames <= Self::PROBE_FRAMES;
        overlay.set_startup_probe(probing);
        // The panel takes its own sample while it shows.
        let gpu_ms = (probing && !overlay.is_visible())
            .then(|| gpu.timer().take_frame_ms())
            .flatten();
        let slower = gpu_ms.is_some_and(|ms| ms > self.slowest_gpu_ms);
        let now = Instant::now();
        let since = self.last_logged.map(|last| now.duration_since(last));
        let rested = since.is_none_or(|since| since >= Duration::from_secs(1));
        let first = self.frames <= Self::FIRST_FRAMES;
        let grew = (passes > self.max_passes || slower) && rested;
        let every = if crate::util::diagnostics::is_active() {
            Duration::from_secs(5)
        } else {
            Self::SUMMARY_EVERY
        };
        let due = since.is_some_and(|since| since >= every);
        if let Some(ms) = gpu_ms {
            self.slowest_gpu_ms = self.slowest_gpu_ms.max(ms);
        }
        if !(first || grew || due) {
            return;
        }
        self.max_passes = self.max_passes.max(passes);
        self.last_logged = Some(now);
        let recorded = recording.map_or(String::new(), |recording| {
            format!(", recorded in {:.1} ms", recording.as_secs_f64() * 1e3)
        });
        let timed = gpu_ms.map_or(String::new(), |ms| {
            format!(", GPU {ms:.0} ms (slowest {:.0})", self.slowest_gpu_ms)
        });
        log::info!(
            "Frame {}: {passes} render passes in {} submissions (most so far {}){recorded}{timed}",
            self.frames,
            submissions + 1,
            self.max_passes
        );
    }
}

/// Build the button face: a radial ramp from #CE0000 at the centre to black at
/// the rim, which is what gives the Red Alert 2 button its inward glow.
pub fn build_button_glow(gpu: &GpuContext, batch: &BatchRenderer) -> BatchTexture {
    const FIELD_RED: [u8; 3] = [0xCE, 0x00, 0x00];
    const GRADIENT_TEXELS: u32 = 256;
    let size = GRADIENT_TEXELS;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let half = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - half) / half;
            let dy = (y as f32 + 0.5 - half) / half;
            let radius = (dx * dx + dy * dy).sqrt().min(1.0);
            // Bright core, black rim: smooth falloff, so no banding shows.
            let glow = (1.0 - radius).powf(1.6);
            let index = ((y * size + x) * 4) as usize;
            rgba[index] = (FIELD_RED[0] as f32 * glow).round() as u8;
            rgba[index + 1] = (FIELD_RED[1] as f32 * glow).round() as u8;
            rgba[index + 2] = (FIELD_RED[2] as f32 * glow).round() as u8;
            rgba[index + 3] = 255;
        }
    }
    batch.create_texture(gpu, &rgba, size, size)
}

/// Where a match frame sits in the window at the Options choices: the
/// geometry the zoom pass takes, and the battle frame the Options page
/// offers sidebar sizes for.
pub fn match_zoom_geometry(
    platform: &crate::app::state::PlatformState,
    gpu: &GpuContext,
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> crate::ui::main_menu_dialogs::options::ZoomGeometry {
    use crate::ui::main_menu_dialogs::options::{FrameShape, Zoom, ZoomGeometry};
    let (width, height) = (gpu.config().width, gpu.config().height);
    let density = Zoom::screen_density_percent(platform.window.scale_factor());
    // The touch HUD lays its overlay over the whole window, so
    // its battlefield fills the window too: never the 4:3 frame's bars.
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    let original_shape = profile.original_shape() && !crate::touch_hud::active();
    #[cfg(not(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    )))]
    let original_shape = profile.original_shape();
    let (percent, shape) = if let Some(capture) = platform.capture.choices() {
        let zoom = capture.zoom;
        (zoom.percent(width, height), FrameShape::Window)
    } else if original_shape {
        (
            profile.zoom().percent_at_density(width, height, density),
            FrameShape::Original,
        )
    } else {
        (
            profile.zoom().percent_at_density(width, height, density),
            FrameShape::Window,
        )
    };
    ZoomGeometry::new(width, height, percent, shape)
}

/// Keep the zoom pass matching the window and the Options choices: a
/// source target of the window size over the zoom, in the window's
/// shape or the original 4:3, or none when that is the whole window.
pub fn sync_zoom_pass(
    platform: &crate::app::state::PlatformState,
    renderer: &mut RendererState,
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    #[cfg(feature = "telemetry-dashboard")]
    if renderer.spectator_view_size().is_some() {
        renderer.upscale_pass = None;
        return;
    }
    let (width, height) = (renderer.gpu.config().width, renderer.gpu.config().height);
    let geometry = match_zoom_geometry(platform, &renderer.gpu, profile);
    if geometry.is_whole_window(width, height) {
        renderer.upscale_pass = None;
    } else if let Some(pass) = renderer.upscale_pass.as_mut() {
        pass.set_geometry(&renderer.gpu, geometry);
    } else {
        renderer.upscale_pass = Some(crate::render::upscale_pass::UpscalePass::new(
            &renderer.gpu,
            geometry,
        ));
    }
}

/// Present by the Options page's VSync box (`[VERA] VSync=`). A sealed capture
/// keeps presenting in step with the display, as its profile records.
pub fn sync_present_mode(
    platform: &crate::app::state::PlatformState,
    gpu: &mut GpuContext,
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) {
    let vsync = profile.vsync() || platform.capture.running();
    gpu.set_vsync(vsync);
}

pub use crate::render::upscale_pass::scale_frame_rect;

/// Loading uses tactical dimensions only for pending match-resource setup;
/// its own artwork uses the window directly. Frontend layout and hit testing
/// must never inherit the match zoom's source size.
fn render_dimensions(
    screen: &GameScreen,
    window: (u32, u32),
    tactical_source: Option<(u32, u32)>,
) -> (u32, u32) {
    match screen {
        GameScreen::MainMenu | GameScreen::MissionResult { .. } => window,
        GameScreen::Loading | GameScreen::InGame => tactical_source.unwrap_or(window),
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::UnitFrameCaches;
    use crate::render::unit_atlas::{UnitSpriteKey, VxlLayer};
    use crate::render::voxel_image_cache::{VoxelCache, VoxelImageKey};

    #[test]
    fn world_and_device_replacement_keep_depth_and_only_loading_frees_every_image() {
        let mut frame = UnitFrameCaches::default();
        let image = VoxelImageKey::new(
            VoxelCache::Shadow,
            UnitSpriteKey {
                type_id: "GUN".into(),
                turret_index: 0,
                facing: 0,
                layer: VxlLayer::Shadow,
                frame: 0,
                slope_type: 0,
                barrel_pitch: 0,
            },
        );
        frame
            .images
            .render_shadow(Some(image.clone()), true, 12, [12, 12]);
        frame.images.depth_map()[245] = 9;
        frame.reset_world_art();
        assert!(frame.images.shadow_hit(&image));
        let mut recovered = UnitFrameCaches::default();
        recovered.recover_images(&mut frame);
        recovered.begin_poses();
        assert!(recovered.images.shadow_hit(&image));
        assert!(recovered.images.part_style(false));
        recovered.load_game();
        assert!(!recovered.images.shadow_hit(&image));
        assert!(recovered.images.part_style(false));
        assert_eq!(recovered.images.depth_map()[245], 9);
    }
}
