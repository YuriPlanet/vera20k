//! Process-local window-system cursor plane state owned by [`super::PlatformState`].
//!
//! Presentation-only: never serialized or read by the deterministic simulation.

use std::cell::Cell;
use std::collections::HashMap;

use winit::event_loop::ActiveEventLoop;

use crate::app::types::CursorId;
use crate::render::cursor_atlas::OsCursorImage;

/// Horizon's winit backend accepts cursor images but leaves them undrawn.
/// Android and the browser also draw game cursors in the frame.
pub const WINDOW_SYSTEM_DRAWS_CURSORS: bool = cfg!(not(any(
    target_os = "android",
    target_os = "horizon",
    target_arch = "wasm32"
)));

#[cfg(target_os = "horizon")]
const _: () = assert!(
    !WINDOW_SYSTEM_DRAWS_CURSORS,
    "Horizon winit does not draw window-system cursors"
);

#[cfg(target_os = "macos")]
type Image = crate::app::input::mac_pointer::MacCursor;
#[cfg(not(target_os = "macos"))]
type Image = winit::window::CustomCursor;

/// One cursor frame at one size, as the window system holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shape {
    pub id: CursorId,
    pub frame: usize,
    /// The mouse.sha load it came from (`SoftwareCursor::art_id`).
    pub art: u64,
    /// Bits of the window pixels per mouse.sha pixel.
    pub scale: u32,
    /// Bits of the screen's physical pixels per logical one.
    pub backing: u64,
}

impl Shape {
    fn same_art_and_size(self, other: Self) -> bool {
        (self.art, self.scale, self.backing) == (other.art, other.scale, other.backing)
    }
}

/// What the window system shows at the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shown {
    #[default]
    Hidden,
    /// The system arrow, where VERA draws no cursor of its own.
    Arrow,
    Game(Shape),
}

/// The draw supplies the source of the frame. Both a shell and the battlefield
/// can show the default arrow during a match.
#[derive(Clone, Copy)]
pub enum CursorFrame {
    Shell,
    Battlefield(CursorId, usize),
}

#[derive(Clone, Copy)]
pub struct CursorOffer {
    pub frame: CursorFrame,
    pub on_plane: bool,
}

/// The owner of what the window system shows at the pointer.
#[derive(Default)]
pub struct HardwareCursor {
    /// This run reads its frames back, and they must hold the cursor.
    frames_read_back: bool,
    /// The shape this draw offered, until `show` takes it. A `Cell`: the
    /// match draw (`ui_overlays::build_software_cursor_instances`) offers it
    /// (`takes_cursor`) through `&PlatformState`.
    offered: Cell<Option<CursorOffer>>,
    shown: Shown,
    /// Images made so far: one mouse.sha load at one size. A new image of
    /// another load or size drops the rest.
    images: HashMap<Shape, Image>,
    /// A shape could not be made, so the sprite draws the cursor from now on.
    failed: bool,
}

impl HardwareCursor {
    /// Set before each pass: a capture, a hidden run or a replay capture
    /// keeps the cursor in the frames it reads back.
    pub fn set_frames_read_back(&mut self, read_back: bool) {
        self.frames_read_back = read_back;
        self.offered.set(None);
    }

    pub fn can_use_plane(&self) -> bool {
        WINDOW_SYSTEM_DRAWS_CURSORS && !self.frames_read_back && !self.failed
    }

    pub fn offer(&self, frame: CursorFrame, on_plane: bool) -> bool {
        self.offered.set(Some(CursorOffer { frame, on_plane }));
        on_plane
    }

    pub fn take_offer(&mut self) -> Option<CursorOffer> {
        self.offered.take()
    }

    pub fn has_image(&self, shape: Shape) -> bool {
        self.images.contains_key(&shape)
    }

    pub fn register_image(
        &mut self,
        event_loop: Option<&ActiveEventLoop>,
        shape: Shape,
        os_image: Option<OsCursorImage>,
        backing: f64,
    ) -> Option<Shape> {
        let Some(image) = os_image.and_then(|image| make_image(event_loop, &image, backing)) else {
            log::warn!(
                "No window-system cursor image for {:?}; drawing the cursor in the frame",
                shape.id
            );
            self.failed = true;
            return None;
        };
        self.images.retain(|made, _| made.same_art_and_size(shape));
        self.images.insert(shape, image);
        Some(shape)
    }

    pub fn showing_game(&self) -> bool {
        matches!(self.shown, Shown::Game(_))
    }

    /// A shell dialog can draw over a match with no battlefield cursor art.
    /// Its own draw settles the pointer for that frame on either cursor plane.
    pub fn wants_system_arrow(
        &self,
        owns_pointer: bool,
        status_screen: bool,
        fallback: impl FnOnce() -> bool,
    ) -> bool {
        let shell = self
            .offered
            .get()
            .is_some_and(|offer| matches!(offer.frame, CursorFrame::Shell));
        !owns_pointer || status_screen || (!shell && fallback())
    }

    /// Whether the window system draws what stands at the pointer, so moving
    /// it changes no pixel of the frame.
    pub fn on_cursor_plane(&self) -> bool {
        self.shown != Shown::Hidden
    }

    /// Apply `next` to the window and OS pointer state.
    pub fn apply(platform: &mut super::PlatformState, next: Shown) {
        if cfg!(target_os = "horizon") {
            // The backend cannot display even the system arrow. Keep the cursor
            // off the OS plane so pointer motion can request a regular redraw.
            return;
        }
        let cursor = &mut platform.hardware_cursor;
        let previous = std::mem::replace(&mut cursor.shown, next);
        #[cfg(target_os = "macos")]
        {
            let game = matches!(next, Shown::Game(_));
            if game != matches!(previous, Shown::Game(_)) {
                crate::app::input::mac_pointer::set_cursor_rects_enabled(&platform.window, !game);
            }
            match next {
                // Set on every draw: winit gives a window's cursor rectangle only
                // its own images, and AppKit applies a rectangle only after the
                // pointer moves, so this is what runs an animation under a still
                // pointer and takes back the pointer from whatever else put its
                // cursor up.
                Shown::Game(shape) => cursor.images[&shape].set(),
                Shown::Arrow if previous != next => {
                    crate::app::input::mac_pointer::set_system_arrow()
                }
                _ => {}
            }
        }
        #[cfg(not(target_os = "macos"))]
        match next {
            Shown::Game(shape) if previous != next => {
                platform.window.set_cursor(cursor.images[&shape].clone());
            }
            Shown::Arrow | Shown::Hidden if matches!(previous, Shown::Game(_)) => {
                platform
                    .window
                    .set_cursor(winit::window::CursorIcon::Default);
            }
            _ => {}
        }
        // On macOS the window's cursor rectangle stays blank under the game's
        // image and AppKit does not apply it (above); releasing the app-wide hide
        // below is what lets the image show.
        let window_visible = if cfg!(target_os = "macos") {
            next == Shown::Arrow
        } else {
            next != Shown::Hidden
        };
        // Asking winit is not free on Windows: `set_cursor_visible` runs
        // `refresh_os_cursor`, which clears any OS cursor clip winit does not own
        // itself, so repeating the same answer every frame would tear the cursor
        // lock's clip down once per frame and let the pointer slip out of the
        // window between two re-asserts. Hand over only a transition, then put
        // the clip straight back.
        if platform.pointer.os_cursor_visible() != Some(window_visible) {
            platform.set_os_cursor_visible(window_visible);
            platform.reassert_cursor_confinement();
        }
        #[cfg(target_os = "macos")]
        platform.pointer.set_arrow_hidden(next == Shown::Hidden);
    }
}

#[cfg(target_os = "macos")]
fn make_image(
    _event_loop: Option<&ActiveEventLoop>,
    image: &OsCursorImage,
    backing: f64,
) -> Option<Image> {
    Image::new(image, backing)
}

#[cfg(not(target_os = "macos"))]
fn make_image(
    event_loop: Option<&ActiveEventLoop>,
    image: &OsCursorImage,
    _backing: f64,
) -> Option<Image> {
    let source = Image::from_rgba(
        image.rgba.clone(),
        image.width,
        image.height,
        image.hotspot.0,
        image.hotspot.1,
    )
    .ok()?;
    Some(event_loop?.create_custom_cursor(source))
}
