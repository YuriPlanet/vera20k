//! The sidebar's own surfaces: gamemd's `g_SidebarSurface`, and the command
//! bar along the frame's bottom.
//!
//! Both use their native coordinates for layout and hit testing. The
//! original column is 168 pixels wide and the bottom strip 32 pixels tall.
//! Stock art follows the combined sidebar size and interface zoom. At 150%
//! the bars draw directly at the display size using the original artwork.
//!
//! Drawing into the surfaces also keeps the sidebar's depth there: the frame's
//! column keeps the cleared depth, so the tooltips and the software cursor
//! drawn after the copy always show over the radar, as gamemd draws the mouse
//! last.
//!
//! The column's text always draws at the window's pixels: in the surface
//! where its pixels are the window's, over the copy where they are not
//! ([`column_text`]).

use crate::app::state::CapturePresentation;
use crate::render::batch::{BatchRenderer, CameraUniform};
use crate::render::bit_font::TextRaster;
use crate::render::scaled_copy::ScaledSurface;
use crate::render::terrain_draw::{
    PackedCompositePiece, PackedSpriteKind, PackedSurface, TerrainDrawRenderer,
};
use crate::ui::sidebar::SidebarFrame;

/// Touch HUD stage constants shared with `mobile_hud` so `sidebar_frame_for`
/// computes radar sizing from `PlatformState` without reaching up into
/// `Presentation`.
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub const TOUCH_HUD_DESIGN_W: f64 = 1280.0;
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub const TOUCH_HUD_DESIGN_H: f64 = 590.0;
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub const TOUCH_HUD_DESIGN_SCALE: (f64, f64) = (0.5, 1.25);
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
const TOUCH_HUD_RADAR_DESIGN_W: f64 = 190.0;
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
const TOUCH_HUD_RADAR_SIDEBAR_W: f64 = 168.0;

#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub fn touch_hud_active() -> bool {
    crate::touch_hud::active()
}

#[cfg(not(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
)))]
pub fn touch_hud_active() -> bool {
    false
}

/// The sidebar's size (frame pixels per 100 sidebar pixels) that draws the
/// radar as large as the touch overlay around it, on a frame `frame_width`
/// wide. `None` while the touch HUD is off.
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub fn touch_hud_sidebar_percent(
    platform: &crate::app::PlatformState,
    frame_width: u32,
) -> Option<u32> {
    if !touch_hud_active() {
        return None;
    }
    let window = platform.window.inner_size();
    let dpr = platform.window.scale_factor().max(0.5);
    let (css_w, css_h) = (
        f64::from(window.width.max(1)) / dpr,
        f64::from(window.height.max(1)) / dpr,
    );
    let scale = (css_w / TOUCH_HUD_DESIGN_W)
        .min(css_h / TOUCH_HUD_DESIGN_H)
        .clamp(TOUCH_HUD_DESIGN_SCALE.0, TOUCH_HUD_DESIGN_SCALE.1);
    let window_px = TOUCH_HUD_RADAR_DESIGN_W * scale * dpr;
    let frame_px = window_px * f64::from(frame_width.max(1)) / f64::from(window.width.max(1));
    Some(((frame_px / TOUCH_HUD_RADAR_SIDEBAR_W * 100.0).round() as u32).max(50))
}

/// Whether HD art is on (`render::hd_switch`), and whether its debug tint is: the
/// `VERA20K_HD_ART` capture override, else `[VERA] HdArtWithPack=`, which the
/// Options list and the HD art key (Page Up) set. Either way only with an HD
/// art pack (`render::hd_art::pack_available`): without one the setting is
/// kept but draws nothing.
pub fn hd_art_on(
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> (bool, bool) {
    if !crate::render::hd_art::pack_available() {
        return (false, false);
    }
    crate::render::hd_switch::env_override().unwrap_or((settings.hd_art_on(), false))
}

/// The sidebar's place and size in the match frame (`ui::sidebar::frame`),
/// drawn at the window's pixels when the match zooms. `spec` is the side's
/// layout (`MatchPresentationState::sidebar_layout_spec`).
pub fn sidebar_frame(
    platform: &crate::app::PlatformState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
) -> SidebarFrame {
    sidebar_frame_in(
        platform,
        settings,
        renderer,
        screen,
        spec,
        renderer.render_size(screen),
    )
}

/// [`sidebar_frame`] laid out in `size` pixels instead of the screen's: the
/// in-game shell paints at window chrome pixels, which a whole-map spectator
/// frame is larger than (`RendererState::window_chrome_size`).
pub fn sidebar_frame_in(
    platform: &crate::app::PlatformState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
    (width, height): (u32, u32),
) -> SidebarFrame {
    let zoom = renderer
        .match_zoom_pass(screen)
        .map_or(100, |pass| pass.geometry().percent);
    frame_at_zoom(
        sidebar_frame_for(platform, settings, spec, width, height),
        zoom,
        settings,
        platform.capture.choices(),
        hd_art_on(settings).0,
        renderer.gpu.device().limits().max_texture_dimension_2d,
    )
}

/// Touch controls display the radar alone and request their own button art.
/// Reference captures keep the original pixels unless they opt in.
pub fn filter_stock_sidebar(capture: Option<&CapturePresentation>, touch_hud: bool) -> bool {
    !touch_hud && capture.is_none_or(|capture| capture.smooth_sidebar)
}

/// The optional HD radar needs an integer terrain grid. Keep its 3x grid
/// at 150% even though the stock bars now draw directly at 1.5x. Native
/// reference captures still use their unfiltered fractional surface.
pub fn hd_radar_scale(frame: SidebarFrame, capture: Option<&CapturePresentation>) -> Option<u32> {
    let scale = frame.draw_scale();
    if scale == 1.5 && filter_stock_sidebar(capture, touch_hud_active()) {
        return Some(3);
    }
    (scale > 1.0 && scale.fract() == 0.0).then_some(scale as u32)
}

fn frame_at_zoom(
    frame: SidebarFrame,
    zoom: u32,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    capture: Option<&CapturePresentation>,
    hd_art: bool,
    texture_limit: u32,
) -> SidebarFrame {
    let touch_hud = touch_hud_active();
    // The automatic stock filter must not change the pack's base scale.
    // Only an explicit capture request or HD radar sharpens that path.
    let frame = frame.in_window(
        zoom,
        touch_hud || settings.draws_hd_radar(capture) || capture.is_some_and(|c| c.smooth_sidebar),
    );
    // VERA's HD sidebar draws Normal at 2 and Large at 3 and halves them: its
    // pictures need a whole scale of 2 or more (`render::sidebar_smoothing`).
    // Touch HUD also keeps a whole draw scale on unzoomed non-integer screens.
    if touch_hud || hd_art {
        frame.with_whole_draw_scale()
    } else if filter_stock_sidebar(capture, touch_hud) {
        frame.with_balanced_draw_scale(texture_limit)
    } else {
        frame
    }
}

/// [`sidebar_frame`] for a frame of `width` x `height`. Captures take their
/// own size (`CapturePresentation`), Normal unless the profile says.
pub fn sidebar_frame_for(
    platform: &crate::app::PlatformState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
    width: u32,
    height: u32,
) -> SidebarFrame {
    // The browser touch HUD sizes its radar to the page's overlay.
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    if let Some(percent) = touch_hud_sidebar_percent(platform, width) {
        return SidebarFrame::for_layout(width, height, percent, spec);
    }
    let size = settings.sidebar_size(platform.capture.choices());
    // The side's layout decides how wide the column is and where it and
    // the bar sit.
    SidebarFrame::for_layout(width, height, size.percent(width, height), spec)
}

/// Tactical viewport rectangle `(x, y, width, height)` in frame pixels for a
/// given sidebar layout specification.
pub fn tactical_viewport_px_for_spec(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> (u32, u32, u32, u32) {
    #[cfg(feature = "telemetry-dashboard")]
    if *screen == crate::ui::game_screen::GameScreen::InGame
        && let Some((width, height)) = renderer.spectator_view_size()
    {
        return (0, 0, width, height);
    }
    sidebar_frame(platform, settings, renderer, screen, spec).tactical_rect()
}

/// One battlefield overlay piece's box `[x, y, width, height]` in frame pixels.
pub fn field_part_rect_for_spec(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    part: crate::ui::field_layout::FieldPart,
) -> [i32; 4] {
    let (x, y, width, height) =
        tactical_viewport_px_for_spec(platform, renderer, screen, spec, settings);
    spec.field
        .part_rect(part, [x as i32, y as i32, width as i32, height as i32])
}

/// Plain-data view anchor for the in-match message list, computed from Leaf
/// viewport/layout state so `Layer::Messages` never reaches up into `Input` or
/// `Presentation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageLaneView {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub typing: bool,
}

/// Compute the message list's frame-space anchor and typing animation switch.
pub fn message_lane_view(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    typing: bool,
) -> MessageLaneView {
    let [x, y, width, _] = field_part_rect_for_spec(
        platform,
        renderer,
        screen,
        spec,
        settings,
        crate::ui::field_layout::FieldPart::Messages,
    );
    let (_, tactical_y, _, tactical_h) =
        tactical_viewport_px_for_spec(platform, renderer, screen, spec, settings);
    let top = renderer
        .performance_overlay
        .message_top()
        .max(renderer.loadout_overlay_reach.rows());
    #[cfg(target_os = "android")]
    let (x, mut y) = {
        let window = platform.window.inner_size();
        let (dx, dy) = crate::util::display_insets::frame_offset(
            (renderer.render_width(screen), renderer.render_height(screen)),
            (window.width, window.height),
        );
        (x + dx, y.max(tactical_y as i32 + top + dy))
    };
    #[cfg(not(target_os = "android"))]
    let mut y = y.max(tactical_y as i32 + top);
    // Keep at least the chat input and recent rows inside the tactical area on
    // small windows even when the performance overlay is tall.
    if top > 0 && tactical_h > 0 {
        let max_y = (tactical_y + tactical_h).saturating_sub(48).max(tactical_y) as i32;
        y = y.min(max_y);
    }
    MessageLaneView {
        x,
        y,
        width,
        typing,
    }
}

/// Loads `CAMEO.PAL` first for sidebar cameo rendering, falling back to the
/// later palette names on installs without it.
pub fn load_sidebar_cameo_palette(
    asset_manager: &crate::assets::asset_manager::AssetManager,
) -> Option<crate::assets::pal_file::Palette> {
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

/// A part of the sidebar with a surface of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarPart {
    /// The sidebar itself: a column, or a band on the top or the bottom
    /// edge.
    Column,
    /// The command bar on its strip.
    Bar,
}

pub struct SidebarSurface {
    column: PartSurface,
    bar: PartSurface,
    frame: SidebarFrame,
    packed: Option<PackedSurface>,
    column_camera: CameraUniform,
    /// The column's camera at its surface's own pixels, for its text
    /// ([`column_text`]).
    text_camera_buffer: wgpu::Buffer,
    text_camera: wgpu::BindGroup,
    /// The UI camera [`Self::write_cameras`] last wrote.
    written_ui: Option<CameraUniform>,
    /// What the surfaces were last drawn from ([`Self::redraw_for`]).
    drawn: Option<(SidebarPicture, SidebarFrame, CameraUniform)>,
}

/// Every instance stream the sidebar's surfaces draw (`draw_passes`).
pub const SIDEBAR_STREAMS: [&str; 16] = [
    "sidebar_chrome",
    "sidebar_cameo",
    "sidebar_cameo_hover",
    "sidebar_unavailable",
    "sidebar_flash",
    "sidebar_queue_overlay",
    "sidebar_queue_text",
    "sidebar_label_overlay",
    "sidebar_label_text",
    "sidebar_gclock",
    "sidebar_cameo_overlay",
    "sidebar_text",
    "radar_anim",
    "minimap",
    "radar_content_boundary",
    "command_bar",
];

/// The stream of the radar's viewport outline, the one that moves with the
/// camera on the sidebar.
pub const VIEWPORT_OUTLINE: &str = "viewport_rect";

/// Every input of the sidebar's draw besides its frame and camera. Equal
/// inputs draw equal pixels, so the surfaces already hold them.
#[derive(PartialEq)]
pub struct SidebarPicture {
    /// The generation of each instance stream it draws.
    pub streams: Vec<u64>,
    /// The texture of each layer that has one.
    pub textures: Vec<Option<wgpu::BindGroup>>,
    /// The generations of the minimap's and the housing's pictures.
    pub radar: [u64; 2],
    /// Generation of the locally drawn coverage and contact layer.
    pub coverage: u64,
    /// The generation of the [`VIEWPORT_OUTLINE`], and whether it lies
    /// wholly on the minimap's quad.
    pub outline: u64,
    pub outline_on_minimap: bool,
    pub text_in_surface: bool,
}

/// How much of the surfaces a frame draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarRedraw {
    /// They already hold the picture.
    Nothing,
    /// Only the minimap's composition, or an outline that stays on it,
    /// changed. The quad is opaque, so only its pixels change, whatever the
    /// surface held there.
    Minimap,
    Whole,
}

/// One part's surface, and the camera the batch pipelines draw into it with.
struct PartSurface {
    surface: ScaledSurface,
    camera_buffer: wgpu::Buffer,
    camera: wgpu::BindGroup,
}

impl SidebarSurface {
    /// Surfaces for `frame` that the batch pipelines draw in `format`, copied
    /// into a frame pass with a Depth32Float attachment.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        batch: &BatchRenderer,
        frame: SidebarFrame,
    ) -> Self {
        let part = |label, size, framed: bool| {
            let (camera_buffer, camera) = batch.create_ui_camera(device);
            let surface = ScaledSurface::new(
                device,
                label,
                format,
                size,
                Some(wgpu::TextureFormat::Depth32Float),
            );
            #[cfg(any(
                test,
                target_os = "android",
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            let surface = if framed {
                surface.with_framed(device, Some(wgpu::TextureFormat::Depth32Float))
            } else {
                surface
            };
            #[cfg(not(any(
                test,
                target_os = "android",
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            )))]
            let _ = framed;
            PartSurface {
                surface,
                camera_buffer,
                camera,
            }
        };
        let (text_camera_buffer, text_camera) = batch.create_ui_camera(device);
        let surface = Self {
            column: part("Sidebar Surface", frame.surface_draw_size(), true),
            bar: part("Command Bar Surface", frame.bar_draw_size(), false),
            frame,
            packed: None,
            column_camera: sidebar_ui(batch.ui_camera_uniform()),
            text_camera_buffer,
            text_camera,
            written_ui: None,
            drawn: None,
        };
        surface.place(queue);
        surface
    }

    /// Follow a new frame size or Sidebar size.
    pub fn set_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: SidebarFrame,
    ) {
        if frame == self.frame {
            return;
        }
        if frame.surface_draw_size() != self.frame.surface_draw_size() {
            self.packed = None;
        }
        self.column
            .surface
            .resize(device, frame.surface_draw_size());
        self.bar.surface.resize(device, frame.bar_draw_size());
        self.frame = frame;
        self.written_ui = None;
        self.place(queue);
    }

    /// What this frame must draw for `picture`, recording it as the one the
    /// surfaces will hold.
    pub fn redraw_for(&mut self, picture: SidebarPicture) -> SidebarRedraw {
        // Scrolling moves the streams and their camera together.
        let camera = CameraUniform {
            camera_pos: [0.0; 2],
            ..self.column_camera
        };
        let inputs = (picture, self.frame, camera);
        let redraw = match self.drawn.as_mut() {
            Some(drawn) if *drawn == inputs => SidebarRedraw::Nothing,
            Some(drawn) => {
                drawn.0.radar[0] = inputs.0.radar[0];
                drawn.0.coverage = inputs.0.coverage;
                // The quad repaints an outline that was and stays on it.
                if drawn.0.outline_on_minimap && inputs.0.outline_on_minimap {
                    drawn.0.outline = inputs.0.outline;
                }
                if *drawn == inputs {
                    SidebarRedraw::Minimap
                } else {
                    SidebarRedraw::Whole
                }
            }
            None => SidebarRedraw::Whole,
        };
        self.drawn = Some(inputs);
        redraw
    }

    /// Where `quad` lies on the column, in its pixels: its corner and size.
    pub fn column_rect(&self, quad: &crate::render::batch::SpriteInstance) -> [f32; 4] {
        let origin = self.column_camera.camera_pos;
        let scale = self.frame.draw_scale();
        [
            (quad.position[0] - origin[0]) * scale,
            (quad.position[1] - origin[1]) * scale,
            quad.size[0] * scale,
            quad.size[1] * scale,
        ]
    }

    /// The column's size in its pixels, and how many of them a sidebar pixel
    /// spans.
    pub fn column_size(&self) -> ((u32, u32), f32) {
        (self.frame.surface_draw_size(), self.frame.draw_scale())
    }

    /// The column's pixels under `quad`, as a scissor rect; None if it is off
    /// the surface.
    pub fn column_area(
        &self,
        quad: &crate::render::batch::SpriteInstance,
    ) -> Option<[u32; 4]> {
        let [left, top, across, down] = self.column_rect(quad);
        let (width, height) = self.frame.surface_draw_size();
        // Float casts saturate, so a quad past the corner clamps to it.
        let right = ((left + across).ceil() as u32).min(width);
        let bottom = ((top + down).ceil() as u32).min(height);
        let (left, top) = (
            (left.floor() as u32).min(width),
            (top.floor() as u32).min(height),
        );
        (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
    }

    /// Whether all of `quads` lie within the column pixels `area`.
    pub fn quads_within(
        &self,
        area: [u32; 4],
        quads: &[crate::render::batch::SpriteInstance],
    ) -> bool {
        quads.iter().all(|quad| {
            self.column_area(quad).is_some_and(|[x, y, width, height]| {
                x >= area[0]
                    && y >= area[1]
                    && x + width <= area[0] + area[2]
                    && y + height <= area[1] + area[3]
            })
        })
    }

    /// Place both copies in the match composition, at the window's pixels:
    /// each surface pixel covers [`SidebarFrame::window_copy_scale`]
    /// composition pixels. Without a match zoom that is the frame's copy.
    fn place(&self, queue: &wgpu::Queue) {
        let frame = self.frame;
        let (scale, sharp) = (frame.window_copy_scale(), frame.window_copy_is_sharp());
        let window = window_scale(frame);
        let at = |(x, y): (f32, f32)| (x * window, y * window);
        self.column
            .surface
            .place(queue, at(frame.side_origin()), scale, sharp);
        self.bar
            .surface
            .place(queue, at(frame.bar_origin()), scale, sharp);
    }

    /// Point each part's camera at its surface: the UI camera `ui`, sized to
    /// the surface in sidebar pixels, with its pixel (0, 0) at the part's
    /// corner in layout space. Write them after this frame's camera and Z
    /// origin. The bar's corner also shifts the camera row `vs_depth` reads;
    /// that moves all of the bar's layers alike, so their order stands.
    pub fn write_cameras(&mut self, queue: &wgpu::Queue, ui: CameraUniform) {
        let ui = sidebar_ui(ui);
        if self.written_ui == Some(ui) {
            return;
        }
        self.written_ui = Some(ui);
        let frame = self.frame;
        for (part, size, corner) in [
            (
                &self.column,
                frame.surface_size(),
                [frame.layout_left(), 0.0],
            ),
            (
                &self.bar,
                frame.bar_surface_size(),
                [frame.bar_layout_left(), frame.strip_layout_top()],
            ),
        ] {
            let uniform = CameraUniform {
                screen_size: [size.0 as f32, size.1 as f32],
                camera_pos: [ui.camera_pos[0] + corner[0], ui.camera_pos[1] + corner[1]],
                ..ui
            };
            queue.write_buffer(&part.camera_buffer, 0, bytemuck::bytes_of(&uniform));
        }
        let (width, height) = frame.surface_size();
        self.column_camera = CameraUniform {
            screen_size: [width as f32, height as f32],
            camera_pos: [ui.camera_pos[0] + frame.layout_left(), ui.camera_pos[1]],
            ..ui
        };
        // Text laid out for the surface's pixels lands there from the
        // origin; the Z row the depth reads stays the column's.
        let (width, height) = frame.surface_draw_size();
        let text = CameraUniform {
            screen_size: [width as f32, height as f32],
            camera_pos: [0.0; 2],
            native_z_origin_y: self.column_camera.camera_pos[1]
                + self.column_camera.native_z_origin_y,
            ..self.column_camera
        };
        queue.write_buffer(&self.text_camera_buffer, 0, bytemuck::bytes_of(&text));
    }

    /// The camera the column's text draws with in the surface:
    /// [`Self::camera`], or one at the surface's own pixels while they are
    /// finer than the sidebar's ([`column_text`]).
    pub fn text_camera(&self) -> &wgpu::BindGroup {
        if self.frame.draw_scale() > 1.0 {
            &self.text_camera
        } else {
            &self.column.camera
        }
    }

    pub fn prepare_packed(&mut self, device: &wgpu::Device, renderer: &TerrainDrawRenderer) {
        self.packed.get_or_insert_with(|| {
            renderer.create_packed_surface(
                device,
                self.column.surface.color_texture(),
                self.column.surface.depth_view(),
                self.frame.draw_scale(),
            )
        });
    }

    /// StripDraw6A9B46 follows the base cameo and precedes flash/clock/text.
    /// The destination operation has no Z admission or writes; the surface
    /// keeps its earlier layer depth for the resumed ordinary Load pass.
    pub fn draw_packed_layer(
        &self,
        renderer: &mut TerrainDrawRenderer,
        encoder: &mut wgpu::CommandEncoder,
        batch: &BatchRenderer,
        buffer: &wgpu::Buffer,
        instances: &[crate::render::batch::SpriteInstance],
        mask: &crate::render::batch::BatchTexture,
        kind: PackedSpriteKind,
    ) {
        let pieces: Vec<_> = instances
            .iter()
            .enumerate()
            .map(|(index, instance)| PackedCompositePiece {
                index: index as u32,
                instance,
                source: &mask.bind_group,
                material: batch.default_zshape_bind_group(),
                kind,
            })
            .collect();
        renderer.draw_packed_surface(
            encoder,
            self.column.surface.color_view(),
            self.column.surface.depth_view(),
            self.packed
                .as_ref()
                .expect("sidebar packed scratch prepared"),
            self.column_camera,
            &self.column.camera,
            buffer,
            &pieces,
        );
    }

    fn part(&self, part: SidebarPart) -> &PartSurface {
        match part {
            SidebarPart::Column => &self.column,
            SidebarPart::Bar => &self.bar,
        }
    }

    /// The camera bind group that draws into `part`'s surface.
    pub fn camera(&self, part: SidebarPart) -> &wgpu::BindGroup {
        &self.part(part).camera
    }

    /// Begin the pass that draws `part`: its whole surface cleared to `clear`,
    /// depth to empty.
    pub fn begin_pass<'e>(
        &self,
        part: SidebarPart,
        encoder: &'e mut wgpu::CommandEncoder,
        clear: wgpu::Color,
    ) -> wgpu::RenderPass<'e> {
        self.begin_surface_pass(
            part,
            encoder,
            wgpu::LoadOp::Clear(clear),
            wgpu::LoadOp::Clear(crate::render::native_z::STORED_DEPTH_CLEAR),
        )
    }

    pub fn begin_load_pass<'e>(
        &self,
        part: SidebarPart,
        encoder: &'e mut wgpu::CommandEncoder,
    ) -> wgpu::RenderPass<'e> {
        self.begin_surface_pass(part, encoder, wgpu::LoadOp::Load, wgpu::LoadOp::Load)
    }

    /// Begin the pass that redraws `area` of the column in place: the rest of
    /// its colour stays, and depth restarts for the layers drawn there.
    pub fn begin_area_pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        [x, y, width, height]: [u32; 4],
    ) -> wgpu::RenderPass<'e> {
        let mut pass = self.begin_surface_pass(
            SidebarPart::Column,
            encoder,
            wgpu::LoadOp::Load,
            wgpu::LoadOp::Clear(crate::render::native_z::STORED_DEPTH_CLEAR),
        );
        pass.set_scissor_rect(x, y, width, height);
        pass
    }

    fn begin_surface_pass<'e>(
        &self,
        part: SidebarPart,
        encoder: &'e mut wgpu::CommandEncoder,
        color: wgpu::LoadOp<wgpu::Color>,
        depth: wgpu::LoadOp<f32>,
    ) -> wgpu::RenderPass<'e> {
        let surface = &self.part(part).surface;
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Sidebar Surface Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: surface.color_view(),
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: color,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: surface.depth_view(),
                depth_ops: Some(wgpu::Operations {
                    load: depth,
                    // Depth orders the part's own layers only.
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    /// Copy both surfaces into a match composition `pass`: the sidebar into
    /// its column, the bar into the strip left of it, each at the
    /// composition's pixels, `scale` per frame pixel, cut to `target`, the
    /// composition's size (`RendererState::frame_to_composition`). The
    /// scissor is left on the strip.
    pub fn composite(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        scale: f32,
        target: (u32, u32),
    ) {
        let rect = |rect| crate::app::renderer_state::scale_frame_rect(scale, target, rect);
        self.column
            .surface
            .draw(pass, None, rect(self.frame.column()));
        // A layout without a bar has no strip to copy into.
        if self.frame.has_bar() {
            self.bar.surface.draw(pass, None, rect(self.frame.strip()));
        }
    }

    /// The touch HUD's copy: only `area` of the column (frame pixels),
    /// where its radar aperture sits, clipped to a rounded rectangle with a
    /// border matching Android's `TouchHud.kt` controls (`cornerRadius = 9f`,
    /// `setStroke(1, hudPalette.border)`).
    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub fn composite_area(
        &self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        scale: f32,
        target: (u32, u32),
        area: crate::ui::sidebar::Rect,
        side: &str,
    ) {
        let rect = area_to_target_rect(scale, target, area);
        self.column
            .surface
            .draw_framed(queue, pass, rect, touch_hud_frame(side));
    }

    /// The frame the surfaces are laid out for.
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub fn frame(&self) -> SidebarFrame {
        self.frame
    }
}

/// The radar frame in the local side's touch-HUD border colour. The allied
/// frame is the original cold steel; custom/unknown sides use it too.
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub fn touch_hud_frame(side: &str) -> crate::render::scaled_copy::RoundedFrame {
    let border_rgba = match side {
        "soviet" => [198, 124, 118, 150],
        "yuri" => [174, 134, 198, 150],
        _ => TOUCH_HUD_RADAR_FRAME.border_rgba,
    };
    crate::render::scaled_copy::RoundedFrame {
        border_rgba,
        ..TOUCH_HUD_RADAR_FRAME
    }
}

/// Default (allied) rounded frame matching `TouchHud.kt`'s `hudBackground`:
/// 9 px corner radius, 1 px inner stroke in `HudPalette.Allied.border`.
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub const TOUCH_HUD_RADAR_FRAME: crate::render::scaled_copy::RoundedFrame =
    crate::render::scaled_copy::RoundedFrame {
        corner_radius: 9.0,
        border_width: 1.0,
        border_rgba: [112, 165, 170, 150],
    };

/// Scale a frame-space rect into target composition pixels, rounding inward
/// (with a small epsilon so exact integers remain exact) so fractional scales
/// never pull in pixels outside the radar aperture.
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub fn area_to_target_rect(
    scale: f32,
    target: (u32, u32),
    area: crate::ui::sidebar::Rect,
) -> [u32; 4] {
    const EPS: f32 = 1e-3;
    let max_w = target.0 as f32;
    let max_h = target.1 as f32;
    let left = (area.x * scale - EPS).ceil().clamp(0.0, max_w) as u32;
    let top = (area.y * scale - EPS).ceil().clamp(0.0, max_h) as u32;
    let right = ((area.x + area.w) * scale + EPS).floor().clamp(0.0, max_w) as u32;
    let bottom = ((area.y + area.h) * scale + EPS).floor().clamp(0.0, max_h) as u32;
    [
        left,
        top,
        right.saturating_sub(left),
        bottom.saturating_sub(top),
    ]
}

/// The UI camera `ui` for the sidebar's surfaces: they draw in sidebar
/// pixels at their own size, whatever the match zoom scales the frame's by.
fn sidebar_ui(ui: CameraUniform) -> CameraUniform {
    CameraUniform { zoom: 1.0, ..ui }
}

/// Window pixels per frame pixel: the match zoom `frame` was made for
/// (`SidebarFrame::in_window`), as its window copy scale over its frame copy
/// scale.
fn window_scale(frame: SidebarFrame) -> f32 {
    frame.window_copy_scale() / frame.copy_scale()
}

/// The column's text layers in their draw order: the queue counts
/// (`0x006A9D7B`), the Ready and Super labels (`0x006A9D94`), then the HOLD
/// label (`0x006AA014`) and the credits.
pub const TEXT_LAYERS: [&str; 3] =
    ["sidebar_queue_text", "sidebar_label_text", "sidebar_text"];

/// Where the sidebar column's text (its queue counts, labels and credits)
/// is drawn this frame, with the raster it is emitted for there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColumnText {
    /// In the column's surface, between its other layers: at the surface's
    /// pixels, through the raster while they are finer than the sidebar's
    /// ([`SidebarSurface::text_camera`]).
    Surface(Option<TextRaster>),
    /// Over the column's copy in the composition (`dispatch_draw_passes`),
    /// in the frame's pixels with its UI camera.
    Frame(TextRaster),
    /// Over the column's copy in the window, after the composition went
    /// there (`window_ui::draw_battlefield`), in the window's pixels.
    Window(TextRaster),
}

impl ColumnText {
    /// The raster the text is emitted for; `None` is the surface's own.
    pub fn raster(self) -> Option<TextRaster> {
        match self {
            Self::Surface(raster) => raster,
            Self::Frame(raster) | Self::Window(raster) => Some(raster),
        }
    }
}

/// Where the column's text goes for `frame`, the UI camera at `camera`, and
/// `window`, the battlefield's window raster this frame.
pub fn place_column_text(
    frame: SidebarFrame,
    [camera_x, camera_y]: [f32; 2],
    window: Option<TextRaster>,
) -> ColumnText {
    let camera = [camera_x + frame.layout_left(), camera_y];
    if frame.draws_window_pixels() {
        let scale = frame.draw_scale();
        return ColumnText::Surface((scale > 1.0).then_some(TextRaster {
            scale,
            origin: [0.0; 2],
            camera,
        }));
    }
    match window {
        Some(window) => ColumnText::Window(TextRaster {
            scale: frame.scale() * window.scale,
            origin: [
                window.origin[0] + frame.frame_left() * window.scale,
                window.origin[1] + frame.frame_top() * window.scale,
            ],
            camera,
        }),
        None => ColumnText::Frame(TextRaster {
            scale: frame.scale(),
            origin: [camera_x + frame.frame_left(), camera_y + frame.frame_top()],
            camera,
        }),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_gpu {
    use super::*;
    use crate::render::gpu::block_on;
    use std::time::Duration;

    pub struct Gpu {
        pub device: wgpu::Device,
        pub queue: wgpu::Queue,
    }

    pub fn gpu() -> Gpu {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("explicit sidebar surface GPU test requires adapter");
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        Gpu { device, queue }
    }

    pub fn extent((width, height): (u32, u32)) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        }
    }

    pub fn window_scale_of(frame: SidebarFrame) -> f32 {
        super::window_scale(frame)
    }

    pub fn has_packed_scratch(surface: &SidebarSurface) -> bool {
        surface.packed.is_some()
    }

    /// Run `draw`, then composite the surfaces into a match composition pass
    /// with a depth attachment, as the match does, and read it back as BGRA:
    /// the `frame_size` frame at the window's pixels its zoom gives.
    pub fn composite(
        gpu: &Gpu,
        surface: &SidebarSurface,
        format: wgpu::TextureFormat,
        frame_size: (u32, u32),
        draw: impl FnOnce(&mut wgpu::CommandEncoder),
    ) -> Vec<u8> {
        let scale = window_scale(surface.frame);
        let frame_size = (
            (frame_size.0 as f32 * scale).round() as u32,
            (frame_size.1 as f32 * scale).round() as u32,
        );
        let target = |format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: None,
                size: extent(frame_size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        let color = target(format, wgpu::TextureUsages::COPY_SRC);
        let depth = target(
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::empty(),
        );
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        draw(&mut encoder);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 9.0 / 255.0,
                            g: 9.0 / 255.0,
                            b: 9.0 / 255.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            surface.composite(&mut pass, scale, frame_size);
        }
        let readback = crate::render::frame_readback::PendingTextureReadback::encode(
            &gpu.device,
            &mut encoder,
            &color,
            format,
            frame_size.0,
            frame_size.1,
        )
        .unwrap();
        let submission = gpu.queue.submit([encoder.finish()]);
        readback
            .finish(&gpu.device, submission, Duration::from_secs(20))
            .unwrap()
    }

    pub fn pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * width + x) * 4) as usize;
        pixels[at..at + 4].try_into().unwrap()
    }

    /// The top-left composition pixel of frame pixel `(x, y)` in a
    /// [`composite`] of a `width`-wide frame at `scale`, a whole zoom.
    pub fn frame_pixel(pixels: &[u8], width: u32, scale: f32, x: u32, y: u32) -> [u8; 4] {
        let scale = scale as u32;
        pixel(pixels, width * scale, x * scale, y * scale)
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::test_gpu::{Gpu, composite, extent, gpu, pixel};
    use super::*;
    use std::time::Duration;

    /// Write `texel(x, y)` into every pixel of `part`'s surface.
    fn fill(
        gpu: &Gpu,
        surface: &SidebarSurface,
        part: SidebarPart,
        texel: impl Fn(u32, u32) -> [u8; 4],
    ) {
        let (width, height) = match part {
            SidebarPart::Column => surface.frame.surface_draw_size(),
            SidebarPart::Bar => surface.frame.bar_draw_size(),
        };
        let texels: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| texel(x, y))
            .collect();
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: surface.part(part).surface.color_texture(),
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            extent((width, height)),
        );
    }

    #[test]
    fn stock_filter_follows_the_visible_bars_and_capture_choice() {
        let mut capture = CapturePresentation::default();
        assert!(filter_stock_sidebar(None, false));
        assert!(!filter_stock_sidebar(None, true));
        assert!(!filter_stock_sidebar(Some(&capture), false));
        capture.smooth_sidebar = true;
        assert!(filter_stock_sidebar(Some(&capture), false));
        assert!(!filter_stock_sidebar(Some(&capture), true));
        assert!(!capture.hd_radar);
    }

    #[test]
    fn hd_radar_keeps_its_grid_with_direct_large_bars() {
        let settings = crate::app::persistence::options_profile::RetailOptionsProfile::default();
        let mut capture = CapturePresentation {
            hd_radar: true,
            smooth_sidebar: true,
            ..Default::default()
        };
        for (size, zoom) in [(150, 100), (100, 150)] {
            let frame = SidebarFrame::new(1920, 1080, size);
            let bars = frame_at_zoom(frame, zoom, &settings, Some(&capture), false, 8192);
            assert_eq!(bars.draw_scale(), 1.5);
            assert_eq!(hd_radar_scale(bars, Some(&capture)), Some(3));
            assert_eq!(hd_radar_scale(bars, None), Some(3));
        }
        capture.smooth_sidebar = false;
        let reference = SidebarFrame::new(1920, 1080, 150).in_window(100, true);
        assert_eq!(hd_radar_scale(reference, Some(&capture)), None);
        assert_eq!(hd_radar_scale(SidebarFrame::native(1920, 1080), None), None);
        let xl = SidebarFrame::new(1920, 1080, 200).in_window(100, false);
        assert_eq!(hd_radar_scale(xl, None), Some(2));
    }

    #[test]
    fn automatic_filtering_keeps_the_pack_at_its_original_large_scale() {
        let settings = crate::app::persistence::options_profile::RetailOptionsProfile::default();
        for (zoom, stock) in [(100, 1.5), (150, 3.0), (350, 4.0)] {
            let large = SidebarFrame::new(5120 * 100 / zoom, 2880 * 100 / zoom, 150);
            let pack = frame_at_zoom(large, zoom, &settings, None, true, 8192);
            let balanced = frame_at_zoom(large, zoom, &settings, None, false, 8192);
            assert_eq!(pack.draw_scale(), 3.0);
            assert_eq!(balanced.draw_scale(), stock);
            assert_eq!(balanced.column(), pack.column());
            assert_eq!(balanced.strip(), pack.strip());
        }
    }

    /// Draw live text over the copy when the surface would resample it.
    #[test]
    fn column_text_goes_where_its_pixels_are_shown() {
        let camera = [64.0, 32.0];
        // Stock 150% draws live text directly on its 1:1 surface.
        let large = SidebarFrame::new(1920, 1080, 150)
            .in_window(100, true)
            .with_balanced_draw_scale(8192);
        let ColumnText::Surface(Some(raster)) = place_column_text(large, camera, None) else {
            panic!("Large's 1:1 copy keeps its text in the surface");
        };
        assert_eq!(raster.scale, 1.5);
        let corner = [camera[0] + large.layout_left(), camera[1]];
        assert_eq!(raster.point(corner), [0.0, 0.0]);
        assert_eq!(raster.point([corner[0] + 10.0, 36.0]), [15.0, 6.0]);
        // With the HD pack, only the artwork is supersampled.
        let hd = large.with_whole_draw_scale();
        let ColumnText::Frame(raster) = place_column_text(hd, camera, None) else {
            panic!("text must stay out of the half-size copy");
        };
        assert_eq!(raster.scale, 1.5);
        assert_eq!(
            raster.point(corner),
            [camera[0] + large.frame_left(), camera[1]]
        );
        // Normal zoomed 150%: over the window copy, where the zoom puts it.
        let window = TextRaster {
            scale: 1.5,
            origin: [10.0, 0.0],
            camera,
        };
        let normal = SidebarFrame::new(1280, 720, 100).in_window(150, false);
        let ColumnText::Window(raster) = place_column_text(normal, camera, Some(window)) else {
            panic!("a 150% zoom keeps the text in the surface");
        };
        let corner = [camera[0] + normal.layout_left(), camera[1] + 2.0];
        assert_eq!(raster.point(corner), [10.0 + 1112.0 * 1.5, 3.0]);
        // Whole steps: XL unzoomed draws at the surface's 2x pixels, Normal
        // at its own.
        let xl = SidebarFrame::new(1920, 1080, 200).in_window(100, false);
        let surface = TextRaster {
            scale: 2.0,
            origin: [0.0; 2],
            camera: [64.0 + 792.0, 32.0],
        };
        assert_eq!(
            place_column_text(xl, camera, None),
            ColumnText::Surface(Some(surface))
        );
        let native = SidebarFrame::native(800, 600);
        assert_eq!(
            place_column_text(native, camera, Some(window)),
            ColumnText::Surface(None)
        );
    }

    /// At Normal the copy is 1:1 in the production sRGB format: every byte
    /// comes through unchanged, so Normal frames are the ones drawn before
    /// the surfaces existed.
    #[test]
    #[ignore = "requires a wgpu adapter; executes the production scaled copy"]
    fn normal_copies_every_byte_unchanged() {
        const SRGB: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = gpu();
        let frame = SidebarFrame::native(400, 300);
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, SRGB);
        let surface = SidebarSurface::new(&gpu.device, &gpu.queue, SRGB, &batch, frame);
        // Each channel runs through all 256 values across the column.
        let texel = |x: u32, y: u32| {
            let i = x + y * 168;
            [i as u8, (i * 7 + 3) as u8, (255 - i % 256) as u8, 255]
        };
        fill(&gpu, &surface, SidebarPart::Column, texel);
        fill(&gpu, &surface, SidebarPart::Bar, |x, y| texel(x % 168, y));
        let pixels = composite(&gpu, &surface, SRGB, (400, 300), |_| {});
        for y in 0..300 {
            for x in 0..168 {
                assert_eq!(pixel(&pixels, 400, 232 + x, y), texel(x, y), "({x}, {y})");
            }
        }
        for y in 0..32 {
            for x in 0..232 {
                assert_eq!(pixel(&pixels, 400, x, 268 + y), texel(x % 168, y));
            }
        }
    }

    /// At 150% both stock paths copy each surface pixel directly through
    /// the seam. The HD pack still averages each 2x2 block.
    #[test]
    #[ignore = "requires a wgpu adapter; executes both production sidebar copies"]
    fn large_stock_bars_copy_directly_while_hd_downsamples() {
        const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
        let gpu = gpu();
        let make = |width, height, size, zoom| {
            SidebarFrame::new(width, height, size)
                .in_window(zoom, true)
                .with_balanced_draw_scale(gpu.device.limits().max_texture_dimension_2d)
        };
        let large = make(1200, 900, 150, 100);
        let normal = make(800, 600, 100, 150);
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
        let mut surface = SidebarSurface::new(&gpu.device, &gpu.queue, FORMAT, &batch, large);
        let mut render = |frame: SidebarFrame| {
            surface.set_frame(&gpu.device, &gpu.queue, frame);
            let sample = |x: u32, y: u32| ((x % 2) * 40 + (y % 2) * 80) as u8;
            fill(&gpu, &surface, SidebarPart::Column, |x, y| {
                [sample(x, y), 0, 0, 255]
            });
            fill(&gpu, &surface, SidebarPart::Bar, |x, y| {
                [0, sample(x, y), 0, 255]
            });
            composite(&gpu, &surface, FORMAT, frame.frame_size(), |_| {})
        };
        let pixels = render(large);
        assert_eq!(pixel(&pixels, 1200, 947, 851), [9, 9, 9, 255]);
        assert_eq!(pixel(&pixels, 1200, 947, 852), [0, 40, 0, 255]);
        assert_eq!(pixel(&pixels, 1200, 948, 852), [0, 0, 0, 255]);
        assert_eq!(pixel(&pixels, 1200, 1199, 899), [120, 0, 0, 255]);
        assert!(render(normal) == pixels);

        let hd = render(large.with_whole_draw_scale());
        assert_eq!(pixel(&hd, 1200, 947, 852), [0, 60, 0, 255]);
        assert_eq!(pixel(&hd, 1200, 948, 852), [60, 0, 0, 255]);
        assert_eq!(pixel(&hd, 1200, 1199, 899), [60, 0, 0, 255]);
    }

    /// Zoomed to 300%, the surfaces draw 3x3 window pixels per sidebar
    /// pixel, and the copy puts every one of them in the match composition,
    /// which is at the window's pixels.
    #[test]
    #[ignore = "requires a wgpu adapter; executes the production sidebar copies"]
    fn zoomed_copy_shows_every_surface_pixel() {
        const SRGB: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = gpu();
        let frame = SidebarFrame::native(400, 300).in_window(300, false);
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, SRGB);
        let surface = SidebarSurface::new(&gpu.device, &gpu.queue, SRGB, &batch, frame);
        // The column and the bar differ at every surface pixel.
        let column = |x: u32, y: u32| [x as u8, (y * 7) as u8, (x + y) as u8 | 1, 255];
        let bar = |x: u32, y: u32| [(x / 3) as u8, (y * 5) as u8, (x + 2 * y) as u8 | 1, 255];
        fill(&gpu, &surface, SidebarPart::Column, column);
        fill(&gpu, &surface, SidebarPart::Bar, bar);
        let pixels = composite(&gpu, &surface, SRGB, (400, 300), |_| {});
        for y in 0..900 {
            for x in 0..504 {
                assert_eq!(pixel(&pixels, 1200, 696 + x, y), column(x, y), "({x}, {y})");
            }
        }
        for y in 0..96 {
            for x in 0..696 {
                assert_eq!(
                    pixel(&pixels, 1200, x, 804 + y),
                    bar(x, y),
                    "bar ({x}, {y})"
                );
            }
        }
    }

    /// Only the minimap's composition changing redraws only its quad, in the
    /// surface's own pixels.
    #[test]
    #[ignore = "requires a wgpu adapter; makes the production sidebar surface"]
    fn a_minimap_composition_change_redraws_only_its_quad() {
        const SRGB: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = gpu();
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, SRGB);
        let frame = SidebarFrame::native(400, 300);
        let mut surface = SidebarSurface::new(&gpu.device, &gpu.queue, SRGB, &batch, frame);
        let picture = |stream, minimap, housing, outline, outline_on_minimap| SidebarPicture {
            streams: vec![stream],
            textures: Vec::new(),
            radar: [minimap, housing],
            coverage: 0,
            outline,
            outline_on_minimap,
            text_in_surface: true,
        };
        surface.write_cameras(&gpu.queue, batch.ui_camera_uniform());
        for (stream, minimap, housing, outline, on_minimap, redraw) in [
            (1, 1, 1, 1, true, SidebarRedraw::Whole),
            (1, 1, 1, 1, true, SidebarRedraw::Nothing),
            (1, 2, 1, 1, true, SidebarRedraw::Minimap),
            (1, 2, 1, 2, true, SidebarRedraw::Minimap),
            (1, 2, 1, 3, false, SidebarRedraw::Whole),
            (1, 2, 1, 4, false, SidebarRedraw::Whole),
            (1, 2, 2, 4, false, SidebarRedraw::Whole),
            (2, 3, 2, 4, false, SidebarRedraw::Whole),
        ] {
            assert_eq!(
                surface.redraw_for(picture(stream, minimap, housing, outline, on_minimap)),
                redraw
            );
        }
        // The camera's own scroll moves nothing on the surface.
        let scrolled = CameraUniform {
            camera_pos: [50.0, 25.0],
            ..batch.ui_camera_uniform()
        };
        surface.write_cameras(&gpu.queue, scrolled);
        assert_eq!(
            surface.redraw_for(picture(2, 3, 2, 4, false)),
            SidebarRedraw::Nothing
        );

        // A moving radar contact invalidates only the minimap. The rest of
        // the sidebar stays cached even if the camera outline is unchanged.
        for (coverage, expected) in [
            (1, SidebarRedraw::Minimap),
            (1, SidebarRedraw::Nothing),
            (2, SidebarRedraw::Minimap),
        ] {
            let mut changed = picture(2, 3, 2, 4, false);
            changed.coverage = coverage;
            assert_eq!(surface.redraw_for(changed), expected);
        }

        let origin = surface.column_camera.camera_pos;
        let quad = |x, y| crate::render::batch::SpriteInstance {
            position: [origin[0] + x, origin[1] + y],
            size: [140.0, 108.0],
            ..Default::default()
        };
        assert_eq!(
            surface.column_area(&quad(16.0, 49.0)),
            Some([16, 49, 140, 108])
        );
        assert_eq!(
            surface.column_area(&quad(16.0, 250.0)),
            Some([16, 250, 140, 50])
        );
        assert_eq!(surface.column_area(&quad(16.0, 300.0)), None);
        surface.set_frame(&gpu.device, &gpu.queue, frame.in_window(300, false));
        assert_eq!(
            surface.column_area(&quad(16.0, 49.0)),
            Some([48, 147, 420, 324])
        );
    }

    #[test]
    fn area_to_target_rect_keeps_exact_aperture_without_bezel_bleed() {
        use crate::ui::sidebar::Rect;
        // OPD2413 touch HUD: sidebar_percent = 150 (scale 1.5), frame_scale = 2.0.
        // minimap_rect (22, 7, 140, 108) -> frame (33.0, 10.5, 210.0, 162.0) -> window (66, 21, 420, 324).
        let opd = Rect {
            x: 33.0,
            y: 10.5,
            w: 210.0,
            h: 162.0,
        };
        assert_eq!(
            area_to_target_rect(2.0, (3392, 2400), opd),
            [66, 21, 420, 324]
        );

        // Fractional window scale rounds inward so outer housing pixels never leak in.
        let frac = Rect {
            x: 22.0,
            y: 7.0,
            w: 140.0,
            h: 108.0,
        };
        assert_eq!(
            area_to_target_rect(1.25, (1280, 720), frac),
            [28, 9, 174, 134]
        );

        // Touch HUD sharpen + whole_draw_scale keeps OPD2413 (150% @ 200% zoom)
        // at exact 3x surface pixels (1:1 sharp copy, uniform 3 px borders) and
        // upgrades unzoomed fractional phones (e.g. 137% @ 100%) to whole 3x.
        let opd_frame = SidebarFrame::new(1696, 1200, 150)
            .in_window(200, true)
            .with_whole_draw_scale();
        assert_eq!(opd_frame.draw_scale(), 3.0);
        assert_eq!(opd_frame.window_copy_scale(), 1.0);
        assert!(opd_frame.window_copy_is_sharp());
        let phone_frame = SidebarFrame::new(1280, 720, 137)
            .in_window(100, true)
            .with_whole_draw_scale();
        assert_eq!(phone_frame.draw_scale(), 3.0);
    }

    #[test]
    fn touch_hud_frame_border_follows_the_side() {
        assert_eq!(
            touch_hud_frame("allied").border_rgba,
            TOUCH_HUD_RADAR_FRAME.border_rgba
        );
        assert_eq!(touch_hud_frame("soviet").border_rgba, [198, 124, 118, 150]);
        assert_eq!(touch_hud_frame("yuri").border_rgba, [174, 134, 198, 150]);
        assert_eq!(
            touch_hud_frame("custom").border_rgba,
            TOUCH_HUD_RADAR_FRAME.border_rgba
        );
    }

    /// Touch HUD `composite_area` clips square corners so the battlefield shows
    /// through, and draws the 1 px TouchHud-coloured rounded border inside.
    #[test]
    #[ignore = "requires a wgpu adapter; renders framed radar copy"]
    fn composite_area_clips_rounded_corners_and_draws_hud_border() {
        use crate::ui::sidebar::Rect;

        const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = gpu();
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
        let frame = SidebarFrame::native(400, 300);
        let surface = SidebarSurface::new(&gpu.device, &gpu.queue, FORMAT, &batch, frame);
        let area = Rect {
            x: 240.0,
            y: 20.0,
            w: 140.0,
            h: 108.0,
        };
        let target_size = (400u32, 300u32);
        let make_target = |format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: None,
                size: extent(target_size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        let color = make_target(FORMAT, wgpu::TextureUsages::COPY_SRC);
        let depth = make_target(
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::empty(),
        );
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        // Fill column surface with solid dark blue (radar interior).
        {
            let _pass = surface.begin_pass(
                SidebarPart::Column,
                &mut encoder,
                wgpu::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.05,
                    a: 1.0,
                },
            );
        }
        // Clear target with bright green (battlefield), then composite framed area.
        let battlefield_clear = wgpu::Color {
            r: 0.01,
            g: 0.5,
            b: 0.01,
            a: 1.0,
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(battlefield_clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            surface.composite_area(&gpu.queue, &mut pass, 1.0, target_size, area, "allied");
        }
        let readback = crate::render::frame_readback::PendingTextureReadback::encode(
            &gpu.device,
            &mut encoder,
            &color,
            FORMAT,
            target_size.0,
            target_size.1,
        )
        .unwrap();
        let submission = gpu.queue.submit([encoder.finish()]);
        let pixels = readback
            .finish(&gpu.device, submission, Duration::from_secs(20))
            .unwrap();

        let battlefield = pixel(&pixels, 400, 10, 10);
        let interior = pixel(&pixels, 400, 310, 74);
        let top_left_corner = pixel(&pixels, 400, 240, 20);
        let bottom_right_corner = pixel(&pixels, 400, 379, 127);
        let top_border = pixel(&pixels, 400, 310, 20);
        let below_top_border = pixel(&pixels, 400, 310, 21);
        let right_border = pixel(&pixels, 400, 379, 74);
        let inside_right_border = pixel(&pixels, 400, 378, 74);

        // Square corners outside the 9 px rounded arc keep the battlefield untouched.
        assert_eq!(
            top_left_corner, battlefield,
            "top-left corner must show battlefield"
        );
        assert_eq!(
            bottom_right_corner, battlefield,
            "bottom-right corner must show battlefield"
        );
        // Interior stays pure radar colour (not battlefield).
        assert_ne!(interior, battlefield);
        assert_eq!(
            below_top_border, interior,
            "1 px inside top edge must be radar interior"
        );
        assert_eq!(
            inside_right_border, interior,
            "1 px inside right edge must be radar interior"
        );
        // 1 px border pixels on straight edges are blended with the teal TouchHud stroke.
        // Readback is BGRA: [B, G, R, A].
        assert!(
            top_border[1] > interior[1] + 50 && top_border[2] > interior[2] + 30,
            "top border {top_border:?} should show teal HUD stroke over interior {interior:?}"
        );
        assert_eq!(
            right_border, top_border,
            "right border should match top border"
        );
    }
}
