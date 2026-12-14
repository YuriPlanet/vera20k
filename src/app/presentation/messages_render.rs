//! In-game chat/system message HUD rendering (`Layer::Presentation`).
//!
//! Draws the rows produced by `crate::app::input::messages::message_rows`
//! through [`TextHud`], keeping `Layer::Messages` free of presentation/GPU
//! dependencies.

use crate::app::input::messages::{MessageRow, message_rows};
use crate::app::presentation::text_hud::{self, TextHud};
use crate::render::batch::SpriteInstance;
use crate::ui::game_screen::GameScreen;

/// The experimental chat box to draw with the message lines: the box, the
/// battlefield it sits in, and the time now.
pub(crate) struct ChatBoxScene<'a> {
    pub chat_box: &'a crate::ui::chat_box::ChatBox,
    pub tactical: crate::ui::chat_box::BoxRect,
    pub now_ms: u64,
    /// The open edit line is the box's input, not a native line.
    pub owns_edit: bool,
}

/// The message lines as they stand after this frame's
/// [`crate::app::input::messages::advance_messages`], drawn through `hud`,
/// with the chat box when it is on. With the box on, the line being typed
/// shows in the box's input bar, not in the top-left list.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_message_instances(
    ime: &crate::app::types::ImeState,
    bit_font: &crate::render::bit_font::BitFont,
    screen: &GameScreen,
    list: &crate::ui::messages::MessageList,
    show_messages: bool,
    camera_offset: [f32; 2],
    chat_box: Option<ChatBoxScene<'_>>,
    hud: &mut TextHud,
) -> (
    Vec<SpriteInstance>,
    Vec<SpriteInstance>,
    Option<crate::app::presentation::chat_box_render::ChatBoxDrawn>,
) {
    if *screen != GameScreen::InGame || !show_messages {
        return (Vec::new(), Vec::new(), None);
    }
    let composition = ime
        .composition(crate::app::types::ImeTarget::InGameChat)
        .map(|(units, _)| units);
    let Some(scene) = chat_box else {
        let rows = message_rows(bit_font, list, composition);
        let (boxes, glyphs) = draw_message_rows(bit_font, &rows, camera_offset, hud);
        return (boxes, glyphs, None);
    };
    if !scene.owns_edit {
        // A native line (skirmish, a beacon's label) stays where it was.
        let rows = message_rows(bit_font, list, composition);
        hud.begin();
        push_message_rows(bit_font, &rows, camera_offset, hud);
        let drawn = crate::app::presentation::chat_box_render::draw_chat_box(
            bit_font,
            scene.chat_box,
            scene.tactical,
            None,
            scene.now_ms,
            camera_offset,
            hud,
        );
        hud.finish(bit_font);
        return (
            hud.boxes().copied().collect(),
            hud.glyphs().copied().collect(),
            Some(drawn),
        );
    }
    let edit = list.edit_line().filter(|edit| !edit.hidden);
    let mut rows = message_rows(bit_font, list, None);
    if edit.is_some() {
        rows.remove(0);
    }
    let composition = composition.map(String::from_utf16_lossy);
    let typed = edit.map(|edit| (edit.text.clone(), composition));
    hud.begin();
    push_message_rows(bit_font, &rows, camera_offset, hud);
    let drawn = crate::app::presentation::chat_box_render::draw_chat_box(
        bit_font,
        scene.chat_box,
        scene.tactical,
        typed
            .as_ref()
            .map(|(text, composition)| (text.as_str(), composition.as_deref())),
        scene.now_ms,
        camera_offset,
        hud,
    );
    hud.finish(bit_font);
    (
        hud.boxes().copied().collect(),
        hud.glyphs().copied().collect(),
        Some(drawn),
    )
}

/// The rows as a box node and a label node of `hud` each: the box one pixel
/// out around the text, behind its own glyphs (box depth 0.00023, text
/// 0.00022, the tooltip lane's ordering). Returns the boxes and the glyphs.
pub(crate) fn draw_message_rows(
    font: &crate::render::bit_font::BitFont,
    rows: &[MessageRow],
    camera_offset: [f32; 2],
    hud: &mut TextHud,
) -> (Vec<SpriteInstance>, Vec<SpriteInstance>) {
    hud.begin();
    push_message_rows(font, rows, camera_offset, hud);
    hud.finish(font);
    (
        hud.boxes().copied().collect(),
        hud.glyphs().copied().collect(),
    )
}

fn push_message_rows(
    font: &crate::render::bit_font::BitFont,
    rows: &[MessageRow],
    camera_offset: [f32; 2],
    hud: &mut TextHud,
) {
    for row in rows {
        // Message rows are screen-space, but `draw_pooled_ui` binds the
        // live world camera and the shader subtracts it. Add that camera
        // back here so scrolling cannot displace the HUD text.
        let width = font.text_width(&row.text) as f32;
        let height = font.cell_height() as f32;
        let corner = [row.x as i32 - 1, row.y - 1];
        hud.fill(
            vera20k_gui::Rect::new(corner[0], corner[1], width as i32 + 2, height as i32 + 2),
            [
                row.x - 1.0 + camera_offset[0],
                row.y as f32 - 1.0 + camera_offset[1],
            ],
            [width + 2.0, height + 2.0],
            text_hud::rgb([0; 3]),
            0.00023,
        );
        hud.text(
            vera20k_gui::Rect::new(row.x as i32, row.y, width as i32, height as i32),
            &row.text,
            [row.x + camera_offset[0], row.y as f32 + camera_offset[1]],
            text_hud::rgb(row.rgb),
            Some((0.00022, row.reveal)),
        );
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    #[test]
    fn draw_message_rows_emits_revealed_glyph_count() {
        let font =
            crate::render::bit_font::tests::make_test_font(&[(b'L' as u16, 6), (b'o' as u16, 6)], 4);
        let mut list = crate::ui::messages::MessageList::new(3, 0, 6, 1_000);
        let post = crate::ui::messages::MessagePost {
            prefix: None,
            text: "Lo",
            rgb: [1.0, 1.0, 1.0],
            timeout_ms: Some(1_000),
            silent: false,
        };
        list.add_message(&post, 1_200, &|text| text.chars().count() as i32 * 8);
        assert_eq!(list.advance_reveal(1_200), 1);
        let rows = message_rows(&font, &list, None);
        assert_eq!(
            draw_message_rows(&font, &rows, [0.0; 2], &mut TextHud::default())
                .1
                .len(),
            1
        );
        assert_eq!(list.advance_reveal(1_216), 1);
        let rows = message_rows(&font, &list, None);
        assert_eq!(
            draw_message_rows(&font, &rows, [0.0; 2], &mut TextHud::default())
                .1
                .len(),
            2
        );
    }
}
