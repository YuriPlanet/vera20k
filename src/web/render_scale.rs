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

/// Render pixels per CSS pixel while picture art is in use.
pub(crate) const PICTURE_ART_PIXELS_PER_CSS_PIXEL: f64 = 1.0;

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

    /// Render pixels per CSS pixel at `device_pixel_ratio`.
    pub(crate) fn pixels_per_css_pixel(self, device_pixel_ratio: f64) -> f64 {
        match self {
            Self::Device => device_pixel_ratio,
            Self::PictureArt => PICTURE_ART_PIXELS_PER_CSS_PIXEL,
        }
    }

    /// Render pixels per device pixel; a ratio the page cannot have keeps
    /// the device's pixels.
    fn per_device_pixel(self, device_pixel_ratio: f64) -> f64 {
        match self {
            Self::Device => 1.0,
            Self::PictureArt if device_pixel_ratio.is_finite() && device_pixel_ratio > 0.0 => {
                PICTURE_ART_PIXELS_PER_CSS_PIXEL / device_pixel_ratio
            }
            Self::PictureArt => 1.0,
        }
    }

    /// The render size of a window `size` device pixels large. A zero side
    /// stays zero: it is how a hidden canvas reports itself.
    pub(crate) fn render_size(
        self,
        size: PhysicalSize<u32>,
        device_pixel_ratio: f64,
    ) -> PhysicalSize<u32> {
        if self == Self::Device {
            return size;
        }
        let ratio = self.per_device_pixel(device_pixel_ratio);
        let side = |pixels: u32| {
            if pixels == 0 {
                0
            } else {
                ((f64::from(pixels) * ratio).round() as u32).max(1)
            }
        };
        PhysicalSize::new(side(size.width), side(size.height))
    }

    fn render_position(
        self,
        position: PhysicalPosition<f64>,
        device_pixel_ratio: f64,
    ) -> PhysicalPosition<f64> {
        let ratio = self.per_device_pixel(device_pixel_ratio);
        PhysicalPosition::new(position.x * ratio, position.y * ratio)
    }

    /// `event` with its window size and pointer positions in render pixels.
    /// Scroll deltas keep the device's pixels, so a wheel scrolls as before.
    pub(crate) fn to_render_pixels(
        self,
        event: WindowEvent,
        device_pixel_ratio: f64,
    ) -> WindowEvent {
        if self == Self::Device {
            return event;
        }
        match event {
            WindowEvent::Resized(size) => {
                WindowEvent::Resized(self.render_size(size, device_pixel_ratio))
            }
            WindowEvent::CursorMoved {
                device_id,
                position,
            } => WindowEvent::CursorMoved {
                device_id,
                position: self.render_position(position, device_pixel_ratio),
            },
            WindowEvent::Touch(mut touch) => {
                touch.location = self.render_position(touch.location, device_pixel_ratio);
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
    use std::cell::Cell;
    use winit::dpi::PhysicalSize;
    use winit::event::WindowEvent;
    use winit::window::Window;

    thread_local! {
        static CHOSEN: Cell<RenderScale> = const { Cell::new(RenderScale::Device) };
    }

    fn device_pixel_ratio() -> f64 {
        web_sys::window().map_or(1.0, |window| window.device_pixel_ratio())
    }

    /// Settle the scale from the art this start loaded. Until then, and with
    /// retail art, the game renders at the device's scale.
    pub(crate) fn choose(declares_any_picture: bool) {
        let scale = RenderScale::for_art(declares_any_picture);
        CHOSEN.with(|chosen| chosen.set(scale));
        let ratio = device_pixel_ratio();
        log::info!(
            "Browser render scale: {} render pixels per CSS pixel at device pixel ratio {ratio} ({})",
            scale.pixels_per_css_pixel(ratio),
            scale.reason()
        );
    }

    /// The window's size in render pixels.
    pub(crate) fn window_render_size(window: &Window) -> PhysicalSize<u32> {
        CHOSEN
            .with(Cell::get)
            .render_size(window.inner_size(), window.scale_factor())
    }

    /// Render pixels per CSS pixel: the scale factor the engine reads where it
    /// turns logical distances into window pixels.
    pub(crate) fn scale_factor(window: &Window) -> f64 {
        CHOSEN
            .with(Cell::get)
            .pixels_per_css_pixel(window.scale_factor())
    }

    /// A window event in render pixels.
    pub(crate) fn event(event: WindowEvent) -> WindowEvent {
        CHOSEN
            .with(Cell::get)
            .to_render_pixels(event, device_pixel_ratio())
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
pub(crate) use browser::{choose, event, log_surface, scale_factor, window_render_size};

#[cfg(all(test, tests_root))]
mod tests {
    use super::*;

    #[test]
    fn retail_art_keeps_the_device_pixels() {
        let scale = RenderScale::for_art(false);
        assert_eq!(scale, RenderScale::Device);
        assert_eq!(
            scale.render_size(PhysicalSize::new(1206, 2142), 3.0),
            PhysicalSize::new(1206, 2142)
        );
        assert_eq!(scale.pixels_per_css_pixel(3.0), 3.0);
    }

    #[test]
    fn picture_art_renders_one_pixel_per_css_pixel() {
        let scale = RenderScale::for_art(true);
        assert_eq!(
            scale.render_size(PhysicalSize::new(1206, 2142), 3.0),
            PhysicalSize::new(402, 714)
        );
        assert_eq!(scale.render_size(PhysicalSize::new(0, 2142), 3.0).width, 0);
        assert_eq!(scale.pixels_per_css_pixel(3.0), 1.0);
        assert_eq!(surface_bytes(1206, 2142) / surface_bytes(402, 714), 9);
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
            RenderScale::PictureArt.to_render_pixels(WindowEvent::Touch(touch), 3.0)
        else {
            panic!("a touch stays a touch");
        };
        assert!((touch.location.x - 1205.0 / 3.0).abs() < 1e-9);
        assert!((touch.location.y - 100.0).abs() < 1e-9);
        assert!(touch.location.x < 402.0);
    }
}
