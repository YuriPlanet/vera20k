//! VERA teammate cursors on the battlefield (`docs/en/teammate-cursors.md`):
//! the game's own arrow, tinted in the House colour, and beside it the
//! player's name in the in-game tooltip's box, in that colour too, at the
//! point each player sharing the local House last sent
//! (`app::match_runtime::teammate_cursors`). Also what those players have
//! selected ([`TeammateSelection`]).

use std::collections::BTreeSet;

use crate::app::input::tooltips::{TIP_BORDER_PX, TIP_DRAW_PAD, TIP_TEXT_INSET};
use crate::app::match_runtime::network_match;
use crate::app::match_runtime::teammate_cursors::shared_house;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::beacon_labels::quad;
use crate::app::presentation::world::PresentationMatch;
use crate::app::types::CursorId;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::cursor_atlas::{SoftwareCursor, SoftwareCursorFrame};

/// What the teammate cursors draw, in world pixels and in drawing order.
#[derive(Default)]
pub(crate) struct Marks {
    pub arrows: Vec<SpriteInstance>,
    pub fills: Vec<SpriteInstance>,
    pub borders: Vec<SpriteInstance>,
    pub names: Vec<SpriteInstance>,
}

/// The still arrow every teammate cursor draws, and its hotspot.
pub(crate) fn arrow(cursor: &SoftwareCursor) -> Option<(&SoftwareCursorFrame, [f32; 2])> {
    let sequence = cursor.get(CursorId::Default)?;
    Some((sequence.frames.first()?, sequence.hotspot))
}

/// `rgb` at full brightness, its hue kept, so a dark House stays readable
/// over the terrain; black turns white.
fn bright(rgb: [f32; 3]) -> [f32; 3] {
    let peak = rgb.into_iter().fold(0.0, f32::max);
    if peak <= 0.0 {
        return [1.0; 3];
    }
    rgb.map(|channel| channel / peak)
}

/// The name's box `offset` from the pointed-at pixel `point`, as
/// `[x, y, width, height]`, sized as the tooltip's draw pass sizes its own.
fn name_box(point: [i32; 2], offset: [i32; 2], text: [i32; 2]) -> [i32; 4] {
    let [pad_x, pad_y] = TIP_DRAW_PAD.map(|pad| pad as i32);
    [
        point[0] + offset[0],
        point[1] + offset[1],
        text[0] + pad_x,
        text[1] + pad_y,
    ]
}

/// What the players sharing the local House have selected of it and the local
/// player has not. In the House colour it draws the building's bracket lines
/// (`selection_brackets`), around units too, and over a unit the framed health
/// bar (`ui_overlays::techno_extras_for_parent`).
#[derive(Default)]
pub(crate) struct TeammateSelection {
    ids: BTreeSet<u64>,
    tint: [f32; 3],
}

impl TeammateSelection {
    pub(crate) fn tint_of(&self, id: u64) -> Option<[f32; 3]> {
        self.ids.contains(&id).then_some(self.tint)
    }
}

pub(crate) fn teammate_selection(
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    now_ms: u64,
) -> TeammateSelection {
    let mut selection = TeammateSelection::default();
    if !settings.teammate_cursors() {
        return selection;
    }
    let presentation = match_state.match_presentation;
    for (source, ids) in presentation.teammate_cursors().selections(now_ms) {
        if shared_house(match_state.session, match_state.sim_runtime, source).is_some() {
            selection.ids.extend(ids);
        }
    }
    if selection.ids.is_empty() {
        return selection;
    }
    let house = match_state
        .sim_runtime
        .presentation()
        .and_then(|runtime| runtime.simulation.session().current_house());
    let (Some(house), Some(frame)) = (house, presentation.frame(match_state.sim_runtime)) else {
        return TeammateSelection::default();
    };
    selection.ids.retain(|&id| {
        frame
            .object(id)
            .is_some_and(|entity| entity.owner() == house && !entity.selected)
    });
    selection.tint = bright(crate::app::input::messages::player_line_rgb(
        match_state.sim_runtime,
        presentation.house_color_map(),
        rules,
        house,
    ));
    selection
}

/// The marks of every teammate whose cursor was heard of lately.
pub(crate) fn instances(
    font: &BitFont,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    now_ms: u64,
) -> Marks {
    let mut marks = Marks::default();
    let presentation = match_state.match_presentation;
    if !settings.teammate_cursors()
        || presentation
            .effects()
            .chrono_screen()
            .overrides_tactical_draw()
    {
        return marks;
    }
    let Some((frame, hotspot)) = presentation.atlases().software_cursor().and_then(arrow) else {
        return marks;
    };
    for (source, [x, y]) in presentation.teammate_cursors().positions(now_ms) {
        // Asked again here: the House may have been defeated since.
        let Some(house) = shared_house(match_state.session, match_state.sim_runtime, source) else {
            continue;
        };
        let tint = bright(crate::app::input::messages::player_line_rgb(
            match_state.sim_runtime,
            presentation.house_color_map(),
            rules,
            house,
        ));
        let point = [x.round(), y.round()];
        marks.arrows.push(SpriteInstance {
            position: [point[0] - hotspot[0], point[1] - hotspot[1]],
            size: [frame.width, frame.height],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            tint,
            alpha: 1.0,
            ..Default::default()
        });
        let name = network_match::participant_name(match_state.session, source);
        if name.is_empty() {
            continue;
        }
        let layout = font.wrap_layout(&name, 0);
        let rect = name_box(
            point.map(|value| value as i32),
            settings.teammate_cursor_name(),
            [layout.width as i32, layout.height as i32],
        );
        let [bx, by, bw, bh] = rect;
        marks.fills.push(quad(rect, [0.0; 3], [0.0; 2]));
        let line = TIP_BORDER_PX as i32;
        marks.borders.extend(
            [
                [bx, by, bw, line],
                [bx, by + bh - line, bw, line],
                [bx, by, line, bh],
                [bx + bw - line, by, line, bh],
            ]
            .map(|edge| quad(edge, tint, [0.0; 2])),
        );
        marks.names.extend(font.build_text(
            &name,
            bx as f32 + TIP_TEXT_INSET[0],
            by as f32 + TIP_TEXT_INSET[1],
            1.0,
            0.0,
            tint,
            [0.0; 2],
        ));
    }
    marks
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::{bright, name_box};

    #[test]
    fn a_dark_house_colour_is_brightened_with_its_hue_kept() {
        assert_eq!(bright([0.5, 0.25, 0.0]), [1.0, 0.5, 0.0]);
        assert_eq!(bright([1.0, 0.5, 0.0]), [1.0, 0.5, 0.0]);
        assert_eq!(bright([0.0; 3]), [1.0; 3]);
    }

    #[test]
    fn the_name_box_sits_at_its_offset_with_the_tooltips_padding() {
        assert_eq!(name_box([100, 50], [23, -2], [40, 12]), [123, 48, 48, 16]);
    }
}
