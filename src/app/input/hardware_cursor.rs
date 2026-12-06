//! The game's cursor on the window system's cursor plane.
//!
//! gamemd's mouse does not wait for a frame. `WinMain` (`0x006BD849`) starts
//! `WWMouseClass::StartThread` (`0x007B84F0`), whose time-critical `ThreadProc`
//! (`0x007B8610`) runs `ProcessMouse` (`0x007BA090`) every 16 ms: it reads
//! `GetCursorPos` and repaints mouse.shp on the primary surface, while the main
//! thread only picks the shape (`SetCursorShape` `0x007B8A00`, from
//! `MouseClass::SetCursor` `0x005BDC80` and `MouseClass::Action` `0x005BDDC0`).
//! VERA's match service and draw share one thread, so a sprite painted into
//! the frame moves only as often as frames finish and stalls with a long one.
//!
//! The window system's cursor plane keeps gamemd's split: it moves the image
//! at the pointer's own rate, however long a frame takes, and each draw only
//! says which shape it shows. A draw that would paint the cursor offers its
//! shape here instead ([`takes_cursor`]), and [`show`] puts it on the window
//! after the draw. The sprite stays where the OS pointer cannot stand in for
//! the cursor: frames that are read back, touch input, and a pointer in a
//! zoomed match's border, where the cursor clamps to the frame.
//!
//! Presentation-only: never serialized or read by the deterministic simulation.

use std::cell::Cell;
use std::collections::HashMap;

use winit::event_loop::ActiveEventLoop;

use crate::app::PlatformState;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::types::CursorId;
use crate::render::cursor_atlas::OsCursorImage;
use crate::ui::game_screen::GameScreen;

/// Horizon's winit backend accepts cursor images but leaves them undrawn.
/// Android and the browser also draw game cursors in the frame.
const WINDOW_SYSTEM_DRAWS_CURSORS: bool = cfg!(not(any(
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
type Image = super::mac_pointer::MacCursor;
#[cfg(not(target_os = "macos"))]
type Image = winit::window::CustomCursor;

/// One cursor frame at one size, as the window system holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Shape {
    id: CursorId,
    frame: usize,
    /// The mouse.sha load it came from (`SoftwareCursor::art_id`).
    art: u64,
    /// Bits of the window pixels per mouse.sha pixel.
    scale: u32,
    /// Bits of the screen's physical pixels per logical one.
    backing: u64,
}

impl Shape {
    fn same_art_and_size(self, other: Self) -> bool {
        (self.art, self.scale, self.backing) == (other.art, other.scale, other.backing)
    }
}

/// What the window system shows at the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Shown {
    #[default]
    Hidden,
    /// The system arrow, where VERA draws no cursor of its own.
    Arrow,
    Game(Shape),
}

/// The draw supplies the source of the frame. Both a shell and the battlefield
/// can show the default arrow during a match.
#[derive(Clone, Copy)]
pub(crate) enum CursorFrame {
    Shell,
    Battlefield(CursorId, usize),
}

#[derive(Clone, Copy)]
struct CursorOffer {
    frame: CursorFrame,
    on_plane: bool,
}

/// The owner of what the window system shows at the pointer.
#[derive(Default)]
pub(crate) struct HardwareCursor {
    /// This run reads its frames back, and they must hold the cursor.
    frames_read_back: bool,
    /// The shape this draw offered, until [`show`] takes it. A `Cell`: the
    /// match draw (`ui_overlays::build_software_cursor_instances`) offers it
    /// ([`takes_cursor`]) through `&PlatformState`.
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
    pub(crate) fn set_frames_read_back(&mut self, read_back: bool) {
        self.frames_read_back = read_back;
        self.offered.set(None);
    }

    fn offer(&self, frame: CursorFrame, on_plane: bool) -> bool {
        self.offered.set(Some(CursorOffer { frame, on_plane }));
        on_plane
    }

    /// A shell dialog can draw over a match with no battlefield cursor art.
    /// Its own draw settles the pointer for that frame on either cursor plane.
    pub(crate) fn wants_system_arrow(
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
    pub(crate) fn on_cursor_plane(&self) -> bool {
        self.shown != Shown::Hidden
    }
}

pub(crate) fn takes_shell_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> bool {
    takes_cursor(platform, renderer, screen, input, CursorFrame::Shell)
}

/// Whether the window system shows the cursor frame this draw offers, so
/// the draw paints no sprite for it. The offer is kept for [`show`].
pub(crate) fn takes_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    frame: CursorFrame,
) -> bool {
    let cursor = &platform.hardware_cursor;
    let takes = WINDOW_SYSTEM_DRAWS_CURSORS
        && !cursor.frames_read_back
        && !cursor.failed
        && !input.cursor_from_touch
        && input.pointer_in_window().is_none_or(|pointer| {
            pointer_is_on_cursor(
                pointer,
                input.window_cursor_position(renderer.tactical_zoom(screen)),
                zoom_scale(renderer, screen),
            )
        });
    cursor.offer(frame, takes)
}

/// Whether the OS pointer, in window pixels, stands on the game's cursor.
/// `window_to_source` clamps a window point to the frame's last source pixel,
/// which is `scale` window pixels across, so a pointer on it is still on the
/// cursor; a pointer in the zoom's border, or one the cursor lock's relative
/// motion left behind (`InputState::set_cursor_from_window`), is not.
fn pointer_is_on_cursor(pointer: (f32, f32), cursor: (f32, f32), scale: f32) -> bool {
    let slack = scale + 0.5;
    (pointer.0 - cursor.0).abs() <= slack && (pointer.1 - cursor.1).abs() <= slack
}

fn zoom_scale(renderer: &RendererState, screen: &GameScreen) -> f32 {
    renderer
        .tactical_zoom(screen)
        .map_or(1.0, |zoom| zoom.scale())
}

/// After a draw, put what it settled on at the pointer: the shape it offered,
/// else the `arrow`, else nothing.
pub(crate) fn show<R>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    run: &dyn crate::app::RunHost,
    arrow: bool,
) {
    let offered = platform.hardware_cursor.offered.take();
    let next = match offered
        .filter(|offer| offer.on_plane && !arrow)
        .and_then(|offer| {
            prepare_image(
                platform,
                renderer,
                shell_art,
                frontend,
                movie_player,
                movies,
                shell_layout,
                match_state,
                rules,
                settings,
                saved_games,
                run,
                offer.frame,
            )
        }) {
        Some(shape) => Shown::Game(shape),
        None if arrow => Shown::Arrow,
        None => Shown::Hidden,
    };
    apply(platform, next);
}

/// The window went to the background and may draw no frame that would give
/// the arrow back.
pub(crate) fn give_back_arrow(platform: &mut PlatformState) {
    apply(platform, Shown::Arrow);
}

/// A frame presented outside the ordinary draw, which paints no cursor (the
/// saved-game load's progress dialog): take the game's image off the screen.
pub(crate) fn hide_game_cursor(platform: &mut PlatformState) {
    if matches!(platform.hardware_cursor.shown, Shown::Game(_)) {
        apply(platform, Shown::Hidden);
    }
}

/// The offered frame at the window's current size, made on its
/// first use. `None` leaves this draw without a cursor and the next ones with
/// the sprite.
fn prepare_image<R>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    run: &dyn crate::app::RunHost,
    offered: CursorFrame,
) -> Option<Shape> {
    let scale = crate::app::frontend::shell_layout::menu_cursor_scale(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        shell_layout,
        match_state,
        rules,
        settings,
        saved_games,
    ) * zoom_scale(renderer, &frontend.screen);
    let backing = platform.window.scale_factor();
    let presentation = &match_state.match_presentation;
    let (art, id, frame) = match offered {
        CursorFrame::Shell => (presentation.shell_cursor()?, CursorId::Default, 0),
        CursorFrame::Battlefield(id, frame) => (presentation.software_cursor.as_ref()?, id, frame),
    };
    let shape = Shape {
        id,
        frame,
        art: art.art_id(),
        scale: scale.to_bits(),
        backing: backing.to_bits(),
    };
    let cursor = &mut platform.hardware_cursor;
    if cursor.images.contains_key(&shape) {
        return Some(shape);
    }
    let Some(image) = art
        .os_image(id, frame, scale)
        .and_then(|image| make_image(run.event_loop(), &image, backing))
    else {
        log::warn!("No window-system cursor image for {id:?}; drawing the cursor in the frame");
        cursor.failed = true;
        return None;
    };
    cursor
        .images
        .retain(|made, _| made.same_art_and_size(shape));
    cursor.images.insert(shape, image);
    Some(shape)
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

fn apply(platform: &mut PlatformState, next: Shown) {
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
            super::mac_pointer::set_cursor_rects_enabled(&platform.window, !game);
        }
        match next {
            // Set on every draw: winit gives a window's cursor rectangle only
            // its own images, and AppKit applies a rectangle only after the
            // pointer moves, so this is what runs an animation under a still
            // pointer and takes back the pointer from whatever else put its
            // cursor up.
            Shown::Game(shape) => cursor.images[&shape].set(),
            Shown::Arrow if previous != next => super::mac_pointer::set_system_arrow(),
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

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use crate::ui::main_menu_dialogs::options::{FrameShape, ZoomGeometry};

    #[test]
    fn shell_draw_supplies_the_cursor_when_a_confined_match_has_no_action_sheet() {
        let mut cursor = HardwareCursor::default();
        for on_plane in [true, false] {
            cursor.offer(CursorFrame::Shell, on_plane);
            assert!(!cursor.wants_system_arrow(true, false, || true));
            assert!(cursor.wants_system_arrow(false, false, || false));
            assert!(cursor.wants_system_arrow(true, true, || false));

            cursor.set_frames_read_back(false);
            assert!(cursor.wants_system_arrow(true, false, || true));
        }
    }

    /// A 200% 4:3 frame in a 1600x900 window has side bars. The frame's last
    /// column, which the zoom clamps a pixel short of the pointer, keeps the
    /// OS image; a pointer out in the bar leaves the cursor on the frame's
    /// edge, so the sprite must draw it.
    #[test]
    fn a_pointer_in_the_zoom_border_is_off_the_cursor() {
        let zoom = ZoomGeometry::new(1600, 900, 200, FrameShape::Original);
        let on = |x: f32| {
            let source = zoom.window_to_source(x, 450.0);
            pointer_is_on_cursor((x, 450.0), zoom.source_to_window(source.0, source.1), 2.0)
        };
        let (frame_width, _) = zoom.frame_size();
        let last_column = (zoom.origin.0 + frame_width - 1) as f32;
        assert!(on(800.0));
        assert!(
            on(last_column),
            "the frame's last column keeps the OS image"
        );
        assert!(!on(last_column + 20.0), "the side bar is off the cursor");
    }
}
