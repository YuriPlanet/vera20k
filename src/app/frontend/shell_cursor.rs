//! Software-cursor sprite helper for front-end and in-game shell pages.

use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::{BatchTexture, SpriteInstance};

/// Precomputed shell cursor scale and message-box suppression flag.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShellCursorContext {
    pub(crate) scale: f32,
    pub(crate) suppressed_by_message_box: bool,
}

/// Software cursor sprite using a precomputed [`ShellCursorContext`], without
/// requiring `FrontendState` or `MatchState`.
pub(crate) fn shell_cursor_sprite<'a>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input: &mut crate::app::input::state::MatchInputState,
    presentation: &'a crate::app::presentation::state::MatchPresentationState,
    cursor_ctx: ShellCursorContext,
    ignore_message_box_suppression: bool,
    depth: f32,
) -> Option<(&'a BatchTexture, SpriteInstance)> {
    if !ignore_message_box_suppression && cursor_ctx.suppressed_by_message_box {
        return None;
    }
    // Outside the client area, or over an inactive window, the system arrow
    // owns the pointer; mouse.shp would otherwise stay painted next to it.
    if !platform.owns_pointer() {
        return None;
    }
    let cursor = presentation.shell_cursor()?;
    // Shell screens (menu, skirmish setup, score) only ever show the default
    // arrow, which is a single static frame.
    let sequence = cursor.get(crate::app::types::CursorId::Default)?;
    let frame = sequence
        .frames
        .get(input.software_cursor_frame_index(crate::app::types::CursorId::Default, sequence)?)?;
    if crate::app::input::hardware_cursor::takes_shell_cursor(platform, renderer, screen, input) {
        return None;
    }
    let texture = &sequence.frames.first()?.texture;
    let scale = cursor_ctx.scale;
    Some((
        texture,
        SpriteInstance {
            position: [
                input.cursor_x() - sequence.hotspot[0] * scale,
                input.cursor_y() - sequence.hotspot[1] * scale,
            ],
            size: [frame.width * scale, frame.height * scale],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            depth,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        },
    ))
}
