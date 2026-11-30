//! The browser build's render resolution, chosen once per start from the art.
//!
//! A canvas is as many device pixels as its CSS size times the page's
//! `devicePixelRatio` (winit's window size and pointer positions), and every
//! target the frame draws through at the surface's size costs GPU memory, which
//! on an iPhone counts towards the tab's limit. With picture art (an art
//! section declares `Picture=`: the HD picture/model path) the game renders one
//! pixel per CSS pixel and the browser scales the canvas up to the screen; with
//! retail art only it keeps the device's full scale, as before.
//!
//! The engine never sees the device pixels in the first mode: the window's
//! size (`window_render_size`) and the positions of its events
//! (`RenderScale::to_render_pixels`) arrive in render pixels, so the surface,
//! the menus, the zoom and the sidebar lay out at the render size and a pointer
//! or touch lands on what it is over. The canvas's CSS size is the page's, so it
//! still fills the same area; `web::ime` places its edit from the canvas's
//! backing size, which is the surface's.
//!
//! Browser-only presentation: nothing reaches the simulation or the network.
#![cfg_attr(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    allow(dead_code, reason = "the host compiles this module only for its tests")
)]

use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;

/// Render pixels per CSS pixel while picture art is in use, at 100% zoom.
pub(crate) const PICTURE_ART_PIXELS_PER_CSS_PIXEL: f64 = 1.0;

/// The lowest Options zoom the browser offers with picture art. The engine's
/// zoom never goes below 100%: a zoom under it renders more pixels per CSS
/// pixel instead ([`zoom_stretch`]), so the engine draws at 100% over a
/// larger surface and the browser scales the canvas down to the page.
pub(crate) const LOWEST_PICTURE_ZOOM_PERCENT: u32 = 50;

/// How many times [`PICTURE_ART_PIXELS_PER_CSS_PIXEL`] an Options zoom of
/// `percent` renders: 100 over the zoom below 100%, otherwise 1 (the engine
/// zooms from 100% up on its own). Auto is 0 here and stays at 1.
pub(crate) fn zoom_stretch(percent: u32) -> f64 {
    if (1..100).contains(&percent) {
        100.0 / f64::from(percent)
    } else {
        1.0
    }
}

/// GPU bytes per surface pixel the browser build holds at the surface's size
/// from startup on, all four bytes a texel: the canvas's own texture, the
/// composed frame `web_present` draws into, the depth texture
/// (`Depth32Float`), the shell's composition and quantized surfaces
/// (`shell_surface_present`) and the two cursor-free composition slots
/// (`screenshot`). A match adds about 42 more per composition pixel (combat
/// light, terrain scratch and packed stencil, kept terrain, shroud), and screen
/// shake, chrono and colour vision 4 each; all of them follow the same size.
pub(crate) const SURFACE_BYTES_PER_PIXEL: u64 = 28;

/// How many render pixels the game draws per device pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RenderScale {
    /// One render pixel per device pixel: retail art, as before.
    #[default]
    Device,
    /// [`PICTURE_ART_PIXELS_PER_CSS_PIXEL`] render pixels per CSS pixel.
    PictureArt,
}

impl RenderScale {
    /// The scale for the art the start loaded.
    pub(crate) fn for_art(declares_any_picture: bool) -> Self {
        if declares_any_picture {
            Self::PictureArt
        } else {
            Self::Device
        }
    }

    /// Why this scale, for the log.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Device => "retail art",
            Self::PictureArt => "picture art in use",
        }
    }

    /// Render pixels per CSS pixel at `device_pixel_ratio`, with picture
    /// art at a [`zoom_stretch`] of `stretch`.
    pub(crate) fn pixels_per_css_pixel(self, device_pixel_ratio: f64, stretch: f64) -> f64 {
        match self {
            Self::Device => device_pixel_ratio,
            Self::PictureArt => PICTURE_ART_PIXELS_PER_CSS_PIXEL * stretch,
        }
    }

    /// Render pixels per window pixel for a window `window_width` pixels wide
    /// whose canvas the page lays out `css_width` CSS pixels wide. winit's
    /// window pixels are the device's on most pages but the page's own where a
    /// browser reports no device-pixel size, so the ratio comes from the
    /// canvas's layout, never from `devicePixelRatio`. A size the page cannot
    /// have keeps the window's pixels.
    pub(crate) fn per_window_pixel(self, window_width: u32, css_width: f64, stretch: f64) -> f64 {
        match self {
            Self::Device => 1.0,
            Self::PictureArt if window_width > 0 && css_width.is_finite() && css_width > 0.0 => {
                self.pixels_per_css_pixel(1.0, stretch) * css_width / f64::from(window_width)
            }
            Self::PictureArt => 1.0,
        }
    }

    /// The render size of a window `size` pixels large at `ratio` render
    /// pixels per window pixel. A zero side stays zero: it is how a hidden
    /// canvas reports itself.
    pub(crate) fn render_size(self, size: PhysicalSize<u32>, ratio: f64) -> PhysicalSize<u32> {
        if self == Self::Device {
            return size;
        }
        let side = |pixels: u32| {
            if pixels == 0 {
                0
            } else {
                ((f64::from(pixels) * ratio).round() as u32).max(1)
            }
        };
        PhysicalSize::new(side(size.width), side(size.height))
    }

    /// Render pixels per pointer pixel. winit reports a pointer at its CSS
    /// position times the window's scale factor, whatever pixels it measures
    /// the window's size in, so a pointer scales by that factor alone.
    pub(crate) fn per_pointer_pixel(self, window_scale_factor: f64, stretch: f64) -> f64 {
        match self {
            Self::Device => 1.0,
            Self::PictureArt if window_scale_factor.is_finite() && window_scale_factor > 0.0 => {
                self.pixels_per_css_pixel(1.0, stretch) / window_scale_factor
            }
            Self::PictureArt => 1.0,
        }
    }

    /// `event` with its window size and pointer positions in render pixels:
    /// a resize by the canvas's `css_width` CSS pixels, a pointer by the
    /// window's scale factor. Scroll deltas keep the window's pixels, so a
    /// wheel scrolls as before.
    pub(crate) fn to_render_pixels(
        self,
        event: WindowEvent,
        css_width: f64,
        window_scale_factor: f64,
        stretch: f64,
    ) -> WindowEvent {
        if self == Self::Device {
            return event;
        }
        let ratio = self.per_pointer_pixel(window_scale_factor, stretch);
        let position = |position: PhysicalPosition<f64>| {
            PhysicalPosition::new(position.x * ratio, position.y * ratio)
        };
        match event {
            WindowEvent::Resized(size) => WindowEvent::Resized(
                self.render_size(size, self.per_window_pixel(size.width, css_width, stretch)),
            ),
            WindowEvent::CursorMoved {
                device_id,
                position: at,
            } => WindowEvent::CursorMoved {
                device_id,
                position: position(at),
            },
            WindowEvent::Touch(mut touch) => {
                touch.location = position(touch.location);
                WindowEvent::Touch(touch)
            }
            other => other,
        }
    }
}

/// GPU bytes the surface-size targets of a `width` x `height` surface take.
pub(crate) fn surface_bytes(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * SURFACE_BYTES_PER_PIXEL
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod browser {
    use super::RenderScale;
    use std::cell::{Cell, RefCell};
    use winit::dpi::PhysicalSize;
    use winit::event::WindowEvent;
    use winit::platform::web::WindowExtWebSys;
    use winit::window::Window;

    thread_local! {
        static CHOSEN: Cell<RenderScale> = const { Cell::new(RenderScale::Device) };
        static CHANGED: Cell<bool> = const { Cell::new(false) };
        /// The window's scale factor, as the last fit read it.
        static SCALE_FACTOR: Cell<f64> = const { Cell::new(1.0) };
        /// The Options zoom's [`super::zoom_stretch`].
        static STRETCH: Cell<f64> = const { Cell::new(1.0) };
        static CANVAS: RefCell<Option<web_sys::HtmlCanvasElement>> = const { RefCell::new(None) };
    }

    /// The canvas's laid-out width in CSS pixels; zero before the window
    /// handed its canvas over.
    fn css_width() -> f64 {
        CANVAS.with(|canvas| {
            canvas
                .borrow()
                .as_ref()
                .map_or(0.0, |canvas| canvas.get_bounding_client_rect().width())
        })
    }

    /// Settle the scale from the art this start loaded. Until then, and with
    /// retail art, the game renders at the device's scale. A new scale waits
    /// for the next frame to fit the surface (`take_changed`): events already
    /// arrive in its pixels, so the surface must follow before it draws again.
    pub(crate) fn choose(declares_any_picture: bool) {
        let scale = RenderScale::for_art(declares_any_picture);
        if CHOSEN.with(|chosen| chosen.replace(scale)) != scale {
            CHANGED.with(|changed| changed.set(true));
        }
        let ratio = web_sys::window().map_or(1.0, |window| window.device_pixel_ratio());
        log::info!(
            "Browser render scale: {} render pixels per CSS pixel at device pixel ratio {ratio} ({})",
            scale.pixels_per_css_pixel(ratio, STRETCH.with(Cell::get)),
            scale.reason()
        );
    }

    /// Follow the Options zoom: one under 100% with picture art renders more
    /// pixels per CSS pixel, and the next frame fits the surface to it.
    pub(crate) fn set_zoom(zoom: crate::ui::main_menu_dialogs::options::Zoom) {
        let stretch = super::zoom_stretch(zoom.ini_value().max(0) as u32);
        if STRETCH.with(|current| current.replace(stretch)) != stretch
            && CHOSEN.with(Cell::get) == RenderScale::PictureArt
        {
            CHANGED.with(|changed| changed.set(true));
        }
    }

    /// Whether the Options zoom offers steps under 100%: with picture art.
    pub(crate) fn offers_zoom_below_hundred() -> bool {
        CHOSEN.with(Cell::get) == RenderScale::PictureArt
    }

    /// A surface of `width` x `height` as the surface at 100% zoom: what the
    /// Options zoom lists its choices and battle sizes against.
    pub(crate) fn at_hundred_percent(width: u32, height: u32) -> (u32, u32) {
        if CHOSEN.with(Cell::get) == RenderScale::Device {
            return (width, height);
        }
        let stretch = STRETCH.with(Cell::get);
        let side = |pixels: u32| ((f64::from(pixels) / stretch).round() as u32).max(1);
        (side(width), side(height))
    }

    /// Whether the scale changed since the last call: the frame then fits the
    /// surface to the window's new render size.
    pub(crate) fn take_changed() -> bool {
        CHANGED.with(|changed| changed.replace(false))
    }

    /// The window's size in render pixels.
    pub(crate) fn window_render_size(window: &Window) -> PhysicalSize<u32> {
        CANVAS.with(|canvas| {
            if canvas.borrow().is_none() {
                *canvas.borrow_mut() = window.canvas();
            }
        });
        let size = window.inner_size();
        SCALE_FACTOR.with(|factor| factor.set(window.scale_factor()));
        let scale = CHOSEN.with(Cell::get);
        scale.render_size(
            size,
            scale.per_window_pixel(size.width, css_width(), STRETCH.with(Cell::get)),
        )
    }

    /// Render pixels per CSS pixel: the scale factor the engine reads where it
    /// turns logical distances into window pixels.
    pub(crate) fn scale_factor(window: &Window) -> f64 {
        CHOSEN
            .with(Cell::get)
            .pixels_per_css_pixel(window.scale_factor(), STRETCH.with(Cell::get))
    }

    /// A window event in render pixels.
    pub(crate) fn event(event: WindowEvent) -> WindowEvent {
        if let WindowEvent::ScaleFactorChanged { scale_factor, .. } = event {
            SCALE_FACTOR.with(|factor| factor.set(scale_factor));
        }
        CHOSEN.with(Cell::get).to_render_pixels(
            event,
            css_width(),
            SCALE_FACTOR.with(Cell::get),
            STRETCH.with(Cell::get),
        )
    }

    /// Log the surface's size and what its surface-size targets take.
    pub(crate) fn log_surface(width: u32, height: u32) {
        let bytes = super::surface_bytes(width, height);
        log::info!(
            "Browser render size {width}x{height}: {:.1} MiB in surface-size targets ({} bytes per pixel)",
            bytes as f64 / (1024.0 * 1024.0),
            super::SURFACE_BYTES_PER_PIXEL
        );
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use browser::{
    at_hundred_percent, choose, event, log_surface, offers_zoom_below_hundred, scale_factor,
    set_zoom, take_changed, window_render_size,
};

#[cfg(all(test, tests_root))]
mod tests {
    use super::*;

    #[test]
    fn retail_art_keeps_the_device_pixels() {
        let scale = RenderScale::for_art(false);
        assert_eq!(scale, RenderScale::Device);
        let ratio = scale.per_window_pixel(1206, 402.0, 1.0);
        assert_eq!(
            scale.render_size(PhysicalSize::new(1206, 2142), ratio),
            PhysicalSize::new(1206, 2142)
        );
        assert_eq!(scale.pixels_per_css_pixel(3.0, 1.0), 3.0);
    }

    #[test]
    fn picture_art_renders_one_pixel_per_css_pixel() {
        let scale = RenderScale::for_art(true);
        // A window in device pixels: three a CSS pixel.
        let ratio = scale.per_window_pixel(1206, 402.0, 1.0);
        assert_eq!(
            scale.render_size(PhysicalSize::new(1206, 2142), ratio),
            PhysicalSize::new(402, 714)
        );
        assert_eq!(scale.render_size(PhysicalSize::new(0, 2142), ratio).width, 0);
        assert_eq!(scale.pixels_per_css_pixel(3.0, 1.0), 1.0);
        assert_eq!(surface_bytes(1206, 2142) / surface_bytes(402, 714), 9);
    }

    #[test]
    fn a_window_already_in_css_pixels_keeps_its_size() {
        let scale = RenderScale::for_art(true);
        let ratio = scale.per_window_pixel(1280, 1280.0, 1.0);
        assert_eq!(
            scale.render_size(PhysicalSize::new(1280, 720), ratio),
            PhysicalSize::new(1280, 720)
        );
        assert_eq!(scale.per_window_pixel(1280, 0.0, 1.0), 1.0);
    }

    #[test]
    fn a_tap_lands_on_the_same_render_pixel_the_size_scales_to() {
        let touch = winit::event::Touch {
            device_id: winit::event::DeviceId::dummy(),
            phase: winit::event::TouchPhase::Started,
            location: PhysicalPosition::new(1205.0, 300.0),
            force: None,
            id: 1,
        };
        let WindowEvent::Touch(touch) =
            RenderScale::PictureArt.to_render_pixels(WindowEvent::Touch(touch), 402.0, 3.0, 1.0)
        else {
            panic!("a touch stays a touch");
        };
        assert!((touch.location.x - 1205.0 / 3.0).abs() < 1e-9);
        assert!((touch.location.y - 100.0).abs() < 1e-9);
        assert!(touch.location.x < 402.0);
        let WindowEvent::Resized(size) = RenderScale::PictureArt
            .to_render_pixels(WindowEvent::Resized(PhysicalSize::new(2142, 1206)), 714.0, 3.0, 1.0)
        else {
            panic!("a resize stays a resize");
        };
        assert_eq!(size, PhysicalSize::new(714, 402));
    }

    #[test]
    fn a_pointer_scales_by_the_window_scale_factor_alone() {
        // A window measured in device pixels while the page reports a scale
        // of 1: the pointer arrives in CSS pixels and stays there.
        let scale = RenderScale::PictureArt;
        assert_eq!(scale.per_window_pixel(2560, 1280.0, 1.0), 0.5);
        assert_eq!(scale.per_pointer_pixel(1.0, 1.0), 1.0);
        let WindowEvent::CursorMoved { position, .. } = scale.to_render_pixels(
            WindowEvent::CursorMoved {
                device_id: winit::event::DeviceId::dummy(),
                position: PhysicalPosition::new(1100.0, 650.0),
            },
            1280.0,
            1.0,
            1.0,
        ) else {
            panic!("a move stays a move");
        };
        assert_eq!((position.x, position.y), (1100.0, 650.0));
    }

    #[test]
    fn half_zoom_renders_twice_the_pixels_a_css_pixel() {
        let scale = RenderScale::PictureArt;
        let stretch = zoom_stretch(LOWEST_PICTURE_ZOOM_PERCENT);
        assert_eq!(stretch, 2.0);
        assert_eq!(zoom_stretch(0), 1.0);
        assert_eq!(zoom_stretch(200), 1.0);
        let ratio = scale.per_window_pixel(2532, 844.0, stretch);
        assert_eq!(
            scale.render_size(PhysicalSize::new(2532, 1170), ratio),
            PhysicalSize::new(1688, 780)
        );
        assert_eq!(scale.per_pointer_pixel(3.0, stretch), 2.0 / 3.0);
        assert_eq!(scale.pixels_per_css_pixel(3.0, stretch), 2.0);
        assert_eq!(RenderScale::Device.pixels_per_css_pixel(3.0, stretch), 3.0);
    }
}
