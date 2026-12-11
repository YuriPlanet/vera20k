//! The boxes of the pieces drawn over the battlefield, in the frame.
//!
//! `ui::field_layout` owns the boxes' rules; this places them on the live
//! battlefield for the message list, the timers, the banner and Phobos'
//! superweapon column.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::PlatformState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::PresentationMatch;
use crate::app::renderer_state::RendererState;
use crate::ui::field_layout::{FieldLayout, FieldPart};
use crate::ui::game_screen::GameScreen;

/// The local side's places for the pieces over the battlefield.
pub(crate) fn layout(presentation: &MatchPresentationState) -> FieldLayout {
    presentation.sidebar_layout_spec().field
}

/// Whether the side's layout has this piece.
pub(crate) fn shows(presentation: &MatchPresentationState, part: FieldPart) -> bool {
    layout(presentation).shows(part)
}

/// A piece's box in frame pixels (`x, y, width, height`): the whole
/// battlefield in the original interface.
pub(crate) fn rect(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
    part: FieldPart,
) -> [i32; 4] {
    crate::app::presentation::sidebar_surface::field_part_rect_for_spec(
        platform,
        renderer,
        screen,
        presentation.sidebar_layout_spec(),
        settings,
        part,
    )
}

/// What an overlay laid out in a piece's own pixels (its box's corner at
/// 0, 0) adds to them for a screen-space lane: the world camera the UI
/// shader subtracts, plus the box's corner in the frame.
pub(crate) fn lane_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
    part: FieldPart,
) -> [f32; 2] {
    let [x, y, _, _] = rect(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
        part,
    );
    [
        match_state.input.camera_x() + x as f32,
        match_state.input.camera_y() + y as f32,
    ]
}
