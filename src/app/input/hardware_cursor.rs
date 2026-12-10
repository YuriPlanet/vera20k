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

use crate::app::PlatformState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::renderer_state::RendererState;
use crate::app::state::platform::hardware_cursor::{Shape, Shown};
pub(crate) use crate::app::state::platform::hardware_cursor::{CursorFrame, HardwareCursor};
use crate::app::types::CursorId;
use crate::ui::game_screen::GameScreen;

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
    let takes = cursor.can_use_plane()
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
pub(crate) fn show(
    platform: &mut PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    menu_cursor_scale: f32,
    run: &dyn crate::app::RunHost,
    arrow: bool,
) {
    let offered = platform.hardware_cursor.take_offer();
    let next = match offered
        .filter(|offer| offer.on_plane && !arrow)
        .and_then(|offer| {
            prepare_image(
                platform,
                renderer,
                screen,
                match_state,
                menu_cursor_scale,
                run,
                offer.frame,
            )
        }) {
        Some(shape) => Shown::Game(shape),
        None if arrow => Shown::Arrow,
        None => Shown::Hidden,
    };
    HardwareCursor::apply(platform, next);
}

/// The window went to the background and may draw no frame that would give
/// the arrow back.
pub(crate) fn give_back_arrow(platform: &mut PlatformState) {
    HardwareCursor::apply(platform, Shown::Arrow);
}

/// A frame presented outside the ordinary draw, which paints no cursor (the
/// saved-game load's progress dialog): take the game's image off the screen.
pub(crate) fn hide_game_cursor(platform: &mut PlatformState) {
    if platform.hardware_cursor.showing_game() {
        HardwareCursor::apply(platform, Shown::Hidden);
    }
}

/// The offered frame at the window's current size, made on its
/// first use. `None` leaves this draw without a cursor and the next ones with
/// the sprite.
fn prepare_image(
    platform: &mut PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    menu_cursor_scale: f32,
    run: &dyn crate::app::RunHost,
    offered: CursorFrame,
) -> Option<Shape> {
    let scale = menu_cursor_scale * zoom_scale(renderer, screen);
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
    if cursor.has_image(shape) {
        return Some(shape);
    }
    cursor.register_image(run.event_loop(), shape, art.os_image(id, frame, scale), backing)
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
