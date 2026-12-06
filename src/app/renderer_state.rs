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
use crate::ui::game_screen::GameScreen;

pub(crate) struct RendererState {
    pub(crate) gpu: GpuContext,
    pub(crate) batch_renderer: BatchRenderer,
    pub(crate) performance_overlay:
        crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    pub(crate) terrain_draw_renderer: crate::render::terrain_draw::TerrainDrawRenderer,
    /// Logs each frame's render pass and submission counts while they are
    /// new or growing, for a player's log of a GPU that cannot keep up.
    pub(crate) pass_log: crate::app::presentation::render::FramePassLog,
    pub(crate) combat_light_renderer: crate::render::combat_light::CombatLightRenderer,
    /// Process GPU resources for the native final client-pixel shake copy.
    pub(crate) screen_presentation: crate::render::screen_presentation::ScreenPresentationPass,
    /// Reusable GPU instance buffers — avoids per-frame GPU buffer allocation.
    pub(crate) instance_pool: crate::render::batch::InstanceBufferPool,
    /// GPU depth texture for back-to-front depth ordering.
    pub(crate) depth_target: DepthTarget,
    /// Encoded-byte RGB565 presentation boundary for stock shell/loading surfaces.
    pub(crate) shell_surface_presenter: crate::render::shell_surface_present::ShellSurfacePresenter,
    /// The match zoom pass, present only while the match frame is not the
    /// whole window at its own pixels: the Options zoom above 100% or the 4:3
    /// shape's bars (`App::sync_zoom_pass`). Captures zoom only when their
    /// profile asks (`CapturePresentation`).
    pub(crate) upscale_pass: Option<crate::render::upscale_pass::UpscalePass>,
    /// The sidebar's own surface, made by the first match frame and following
    /// the frame and the Sidebar size (`render_game`).
    pub(crate) sidebar_surface: Option<crate::app::presentation::sidebar_surface::SidebarSurface>,
    /// The active-game shells' own surface, made by the first one painted and
    /// following the frame (`in_game_shell::render_shell_frame`).
    pub(crate) in_game_shell_surface: Option<crate::render::scaled_copy::ScaledSurface>,
    /// Immutable one-pixel fill shared by the asset-independent status cards.
    status_screen_fill: BatchTexture,
    /// The status cards' button glow: #CE0000 core fading to black.
    status_card_glow: BatchTexture,
    /// Every interface text's font: GAME.FNT, with the letters it lacks drawn
    /// in its style and the bundled fonts behind them, drawn in whole pixels.
    pub(crate) bit_font: BitFont,
    /// A zoomed match's text and cursor at the window's own pixels.
    pub(crate) window_ui: crate::app::presentation::window_ui::WindowUi,
    /// InitGame52C1EF..52C302's immutable GRFXTXT.SHP/PAL result surface.
    pub(crate) outcome_banner_art:
        Option<crate::app::presentation::outcome_banner::OutcomeBannerArt>,
    /// This frame's posed bodies and declared models.
    pub(crate) unit_frame: UnitFrameCaches,
    /// Previous presented pre-cursor composition, retained for input-time
    /// screenshot parity.
    pub(crate) retail_screenshot_frame_cache: crate::render::screenshot::PresentedFrameCache,
    /// The finished terrain layer, kept while its inputs hold still.
    pub(crate) terrain_picture: crate::app::presentation::render::terrain_picture::TerrainPicture,
    /// gamemd's Z-buffer row seed, which lives as long as its Z buffer: one
    /// per process, until the view's size changes.
    pub(crate) native_z_seed: crate::render::native_z::ZSeed,
    /// What the camera's zoom has done for HD art this run.
    pub(crate) hd_art_zoom: HdArtZoom,
    /// Replay-video-only presentation gates and clock.
    #[cfg(feature = "video")]
    pub(crate) video: VideoCapture,
    /// The whole-map spectator's own render resolution
    /// (`telemetry_map_view::start`): one picture of the entire map instead of
    /// a window-sized battlefield. Only a match frame reads it; frontend layout
    /// keeps the window.
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) spectator_view_size: Option<(u32, u32)>,
}

/// The depth target the frame's draws test against: the composition's, or while
/// a zoomed match frame draws, the zoom pass's own.
///
/// The composition is the window's except for the telemetry spectator's
/// whole-map picture, which draws at the map's own resolution; the window keeps
/// its own target for the passes that draw at window pixels (the shells, the
/// loading screens, the window UI), which then cannot share the composition's.
pub(crate) struct DepthTarget {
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
    pub(crate) fn view(&self) -> &wgpu::TextureView {
        self.zoomed.as_ref().unwrap_or(&self.window)
    }

    /// The window-sized target, for a pass whose color attachment is the window
    /// (or another window-sized target): the shells, the loading screens, the
    /// window UI. The whole-map spectator draws its composition larger than the
    /// window, so those passes cannot use [`Self::view`].
    pub(crate) fn surface_view(&self) -> &wgpu::TextureView {
        &self.surface
    }

    /// Draw against the zoom pass's `depth` until [`Self::end_zoomed_frame`]:
    /// the game draws its composition at the window's pixels with the depth
    /// of the frame's rect in the window (`docs/en/zoom-one-pass.md`).
    pub(crate) fn begin_zoomed_frame(&mut self, depth: wgpu::TextureView) {
        self.zoomed = Some(depth);
    }

    /// Draw against the window's target again.
    pub(crate) fn end_zoomed_frame(&mut self) {
        self.zoomed = None;
    }
}

/// This frame's unit pictures, made while the unit and building visitors
/// draw. Both are `RefCell`s: the visitors, alive at once over the shared
/// renderer, pose bodies and request models through them.
#[derive(Default)]
pub(crate) struct UnitFrameCaches {
    /// This frame's posed bodies: crash tilts and pitched rockets
    /// (`render::unit_pose_cache`).
    poses: std::cell::RefCell<VxlPoseFrameCache>,
    /// VERA-only, experimental: this frame's declared models
    /// (`render::model_draw`), untouched while no type declares one.
    models: std::cell::RefCell<ModelFrame>,
}

impl UnitFrameCaches {
    /// This frame's posed bodies, which the visitors pose through.
    pub(crate) fn poses(&self) -> &std::cell::RefCell<VxlPoseFrameCache> {
        &self.poses
    }

    /// This frame's declared models, which the visitors request.
    pub(crate) fn models(&self) -> &std::cell::RefCell<ModelFrame> {
        &self.models
    }

    /// This frame's HD voxel switches for its posed bodies:
    /// [`VxlPoseFrameCache::set_hd_switches`].
    pub(crate) fn set_hd_switches(&mut self, hd: crate::render::unit_pose_cache::HdSwitches) {
        self.poses.get_mut().set_hd_switches(hd);
    }

    /// Start the frame's models: [`ModelFrame::begin_frame`].
    pub(crate) fn begin_models(
        &mut self,
        device: &wgpu::Device,
        batch: &BatchRenderer,
        atlas: &mut crate::render::sprite_atlas::SpriteAtlas,
        camera_zoom: f32,
    ) {
        self.models
            .get_mut()
            .begin_frame(device, batch, atlas, camera_zoom);
    }

    /// Draw the images this frame posed, then the models it drew, before
    /// the world's draws sample them.
    pub(crate) fn encode(
        &mut self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        self.poses
            .get_mut()
            .encode(gpu.device(), gpu.queue(), batch, encoder);
        // VERA-only, experimental: the declared models this frame drew
        // (`render::model_draw`); nothing when it drew none.
        self.models
            .get_mut()
            .encode(gpu.device(), gpu.queue(), assets, encoder);
    }

    /// How this frame's posed bodies were drawn.
    pub(crate) fn buffered_draws(&self) -> crate::render::unit_pose_cache::BufferedDraws {
        self.poses.borrow().buffered_draws
    }

    /// Forget both: their images resolve through the RuleSet a new world
    /// replaces.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// What the camera's zoom has done for HD art (`render::hd_switch`) this run.
pub(crate) struct HdArtZoom {
    /// Whether the camera has zoomed in during this run: voxels then keep
    /// making their 2x pictures (`UnitAtlas::set_hd_voxels`,
    /// `VxlPoseFrameCache::set_hd_switches`), so zooming in again shows them
    /// at once.
    voxels_seen: bool,
    /// Set when a match is still to show its first frame: with HD art on, that
    /// frame eases the wheel zoom to `render::hd_switch::DEFAULT_ZOOM`. A loaded
    /// game keeps its saved zoom.
    first_frame_ease: bool,
}

impl HdArtZoom {
    /// Note whether the camera zooms in this frame; whether voxels make
    /// their 2x pictures: once it has zoomed in during this run.
    pub(crate) fn note_camera_zoom(&mut self, zooms_in: bool) -> bool {
        self.voxels_seen |= zooms_in;
        self.voxels_seen
    }

    /// Whether this is a match's first frame, still to ease the wheel zoom
    /// for HD art; asking takes the ease.
    pub(crate) fn take_first_frame_ease(&mut self) -> bool {
        std::mem::take(&mut self.first_frame_ease)
    }

    /// The next match's first frame eases the zoom again.
    pub(crate) fn ease_next_match(&mut self) {
        self.first_frame_ease = true;
    }

    /// This match keeps the zoom it has.
    pub(crate) fn keep_match_zoom(&mut self) {
        self.first_frame_ease = false;
    }
}

/// Replay-video-only presentation gates. They stay off for every game
/// launch: a hidden video run may ask for a picture without the HUD or the
/// software cursor while leaving the production renderer unchanged.
#[cfg(feature = "video")]
#[derive(Default)]
pub(crate) struct VideoCapture {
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
    pub(crate) fn hide(&mut self, ui: bool, cursor: bool) {
        (self.hide_ui, self.hide_cursor) = (ui, cursor);
    }

    pub(crate) fn hides_ui(&self) -> bool {
        self.hide_ui
    }

    pub(crate) fn hides_cursor(&self) -> bool {
        self.hide_cursor
    }

    /// Run the audio service on the replay's tick clock, now at `clock_ms`.
    pub(crate) fn run_audio_at(&mut self, clock_ms: u64) {
        self.audio_clock_ms = Some(clock_ms);
    }

    /// The replay's tick clock, once [`Self::run_audio_at`] set it.
    pub(crate) fn audio_clock_ms(&self) -> Option<u64> {
        self.audio_clock_ms
    }
}

/// The renderers a graphics device starts with, before any art is read: built
/// at startup (`App::initialize_with_gpu`) and, in the browser, again on the
/// device that replaces a lost WebGL context (`App::recover_graphics`).
pub(crate) struct RendererParts {
    pub(crate) batch_renderer: BatchRenderer,
    pub(crate) status_screen_fill: BatchTexture,
    pub(crate) status_card_glow: BatchTexture,
    pub(crate) terrain_draw_renderer: crate::render::terrain_draw::TerrainDrawRenderer,
    pub(crate) combat_light_renderer: crate::render::combat_light::CombatLightRenderer,
    pub(crate) performance_overlay:
        crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    pub(crate) window_ui: crate::app::presentation::window_ui::WindowUi,
    pub(crate) depth_view: wgpu::TextureView,
    pub(crate) shell_surface_presenter: crate::render::shell_surface_present::ShellSurfacePresenter,
}

impl RendererParts {
    pub(crate) fn new(gpu: &GpuContext) -> anyhow::Result<Self> {
        let batch_renderer: BatchRenderer = BatchRenderer::new(gpu);
        let status_screen_fill = batch_renderer.create_texture(gpu, &[255; 4], 1, 1);
        let status_card_glow =
            crate::app::frontend::status_screen::build_button_glow(gpu, &batch_renderer);
        let mut terrain_draw_renderer = crate::render::terrain_draw::TerrainDrawRenderer::new(
            gpu.device(),
            gpu.queue(),
            gpu.surface_format(),
            &batch_renderer,
        );
        terrain_draw_renderer.generate_ion_blast_frames(gpu.device(), gpu.queue());
        terrain_draw_renderer.set_gpu_timer(gpu.timer().clone());
        if gpu.shared_memory_graphics() {
            terrain_draw_renderer.set_passes_per_submission(
                crate::render::terrain_draw::SHARED_MEMORY_PASSES_PER_SUBMISSION,
            );
        }
        let combat_light_renderer = crate::render::combat_light::CombatLightRenderer::new(gpu);
        let performance_overlay =
            crate::app::diagnostics::performance_overlay::PerformanceOverlay::new(
                gpu,
                &batch_renderer,
            );
        let window_ui =
            crate::app::presentation::window_ui::WindowUi::new(gpu.device(), &batch_renderer);
        let depth_view: wgpu::TextureView = gpu.create_depth_texture();
        let shell_surface_presenter =
            crate::render::shell_surface_present::ShellSurfacePresenter::new(gpu)?;
        Ok(Self {
            batch_renderer,
            status_screen_fill,
            status_card_glow,
            terrain_draw_renderer,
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
    pub(crate) fn assemble(
        gpu: GpuContext,
        parts: RendererParts,
        bit_font: BitFont,
        outcome_banner_art: Option<crate::app::presentation::outcome_banner::OutcomeBannerArt>,
    ) -> Self {
        let RendererParts {
            batch_renderer,
            status_screen_fill,
            status_card_glow,
            terrain_draw_renderer,
            combat_light_renderer,
            performance_overlay,
            window_ui,
            depth_view,
            shell_surface_presenter,
        } = parts;
        let window_size = (gpu.config().width, gpu.config().height);
        Self {
            gpu,
            batch_renderer,
            performance_overlay,
            combat_light_renderer,
            screen_presentation: crate::render::screen_presentation::ScreenPresentationPass::new(),
            terrain_draw_renderer,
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
            hd_art_zoom: HdArtZoom {
                voxels_seen: false,
                first_frame_ease: true,
            },
            #[cfg(feature = "video")]
            video: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            spectator_view_size: None,
        }
    }

    /// Give the surface the window's new size, with the targets that follow
    /// it: the depth target and the shell presenter's.
    pub(crate) fn resize_surface(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
        self.depth_target.window = self.gpu.create_depth_texture();
        self.depth_target.window_size = (width.max(1), height.max(1));
        self.depth_target.surface = self.gpu.create_depth_texture();
        self.shell_surface_presenter.resize(&self.gpu);
    }

    /// Give the depth target `size`, the resolution this frame draws at. The
    /// tactical frame's color comes from the render size, which is the window's
    /// except for the telemetry spectator's whole-map picture; its depth must
    /// match it or the terrain pass's attachment check refuses the frame.
    pub(crate) fn ensure_depth_target(&mut self, size: (u32, u32)) {
        let size = (size.0.max(1), size.1.max(1));
        if self.depth_target.window_size != size {
            self.depth_target.window = self.gpu.create_depth_texture_of(size);
            self.depth_target.window_size = size;
        }
    }

    /// Draw every interface text in `fnt` from now on, unless this font was
    /// built from `fnt`'s exact bytes: then it keeps the text it has laid
    /// out and drawn, where a new one would build GAME.FNT's outline faces
    /// again (`FntFont::build`) and draw every glyph into an empty atlas.
    pub(crate) fn use_game_font(&mut self, fnt: &crate::assets::fnt_file::FntFile) {
        if !self.bit_font.is_built_from(fnt) {
            self.bit_font = BitFont::from_fnt(
                self.gpu.device(),
                self.gpu.queue(),
                &self.batch_renderer,
                fnt,
            );
        }
    }

    /// The status cards' one-pixel fill.
    pub(crate) fn status_screen_fill(&self) -> &BatchTexture {
        &self.status_screen_fill
    }

    /// The status cards' button glow.
    pub(crate) fn status_card_glow(&self) -> &BatchTexture {
        &self.status_card_glow
    }

    /// Current projection on `screen`: frontend/result use physical window
    /// pixels; tactical rendering and pending tactical installation use the
    /// optional zoom pass. Loading artwork explicitly uses GPU/window
    /// dimensions in loading::pump.
    pub(crate) fn render_size(&self, screen: &GameScreen) -> (u32, u32) {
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

    pub(crate) fn render_width(&self, screen: &GameScreen) -> u32 {
        self.render_size(screen).0
    }

    pub(crate) fn render_height(&self, screen: &GameScreen) -> u32 {
        self.render_size(screen).1
    }

    /// The pixels the shells and the window UI draw at: the window's own, or
    /// the zoom pass's frame while it shows the match in the window
    /// (`render_dimensions`). A whole-map spectator frame is larger than the
    /// window and carries no window chrome — the shells, the loading screens
    /// and the window UI draw into window-sized targets — so
    /// `spectator_view_size` never applies to them.
    pub(crate) fn window_chrome_size(&self, screen: &GameScreen) -> (u32, u32) {
        render_dimensions(
            screen,
            (self.gpu.config().width, self.gpu.config().height),
            self.upscale_pass
                .as_ref()
                .map(|up| (up.src_width(), up.src_height())),
        )
    }

    pub(crate) fn window_chrome_width(&self, screen: &GameScreen) -> u32 {
        self.window_chrome_size(screen).0
    }

    pub(crate) fn window_chrome_height(&self, screen: &GameScreen) -> u32 {
        self.window_chrome_size(screen).1
    }

    /// The zoom pass a match frame goes through: the battlefield and the
    /// active-game shells draw into it at the source size. Loading and the
    /// menus never zoom.
    pub(crate) fn match_zoom_pass(
        &self,
        screen: &GameScreen,
    ) -> Option<&crate::render::upscale_pass::UpscalePass> {
        (*screen == GameScreen::InGame)
            .then_some(self.upscale_pass.as_ref())
            .flatten()
    }

    /// The zoom between the window and the match frame, whose cursor, layout
    /// and drawing all use source pixels.
    pub(crate) fn tactical_zoom(
        &self,
        screen: &GameScreen,
    ) -> Option<crate::ui::main_menu_dialogs::options::ZoomGeometry> {
        self.match_zoom_pass(screen).map(|pass| pass.geometry())
    }

    /// Window pixels per frame pixel of a match frame: the Options zoom, 1
    /// outside a match or without one.
    pub(crate) fn frame_scale(&self, screen: &GameScreen) -> f32 {
        self.tactical_zoom(screen).map_or(1.0, |zoom| zoom.scale())
    }

    /// The match composition's size: the frame's rect in the window, which
    /// the battlefield and the frame's interface are drawn at
    /// (`docs/en/zoom-one-pass.md`); the frame itself without a zoom.
    pub(crate) fn composition_size(&self, screen: &GameScreen) -> (u32, u32) {
        self.tactical_zoom(screen)
            .map_or_else(|| self.render_size(screen), |zoom| zoom.frame_size())
    }

    /// A rect of the match frame, `(x, y, width, height)` in frame pixels, in
    /// the composition's pixels: each edge scaled and rounded, so rects that
    /// meet in the frame (the battlefield and the sidebar column) meet in the
    /// composition, and cut to it.
    pub(crate) fn frame_to_composition(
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
    pub(crate) fn game_frame_texture(&self) -> &wgpu::Texture {
        self.combat_light_renderer.composition_texture()
    }

    /// Copy the completed match frame into `destination`, a window-sized
    /// target with no zoom pass: then the frame is the window.
    pub(crate) fn copy_game_frame_to(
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

/// [`RendererState::frame_to_composition`] at `scale` composition pixels per
/// frame pixel, cut to `target`.
pub(crate) fn scale_frame_rect(
    scale: f32,
    (target_width, target_height): (u32, u32),
    (x, y, width, height): (u32, u32, u32, u32),
) -> [u32; 4] {
    let edge = |v: u32, limit: u32| ((v as f32 * scale).round() as u32).min(limit);
    let left = edge(x, target_width);
    let top = edge(y, target_height);
    let right = edge(x.saturating_add(width), target_width);
    let bottom = edge(y.saturating_add(height), target_height);
    [left, top, right - left, bottom - top]
}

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
