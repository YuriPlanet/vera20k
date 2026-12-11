//! The build description text drawn at the top right of the tactical view.
//!
//! Native identity: Phobos hooks `GScreenClass::DrawText @ 0x4F4583` to print
//! `Phobos::VersionDescription` (`src/Phobos.cpp`) on the Composite surface:
//! a black box starting `marginX` (10) pixels in from the view's right edge
//! at `y = 0`, and the text in red five pixels inside it. Retail's own
//! `GScreenClass::DrawText` body draws the optional `ShowGameTime` clock,
//! which VERA20K does not implement, so this module is that site's first
//! VERA writer and carries the version description instead.
//!
//! The text is the native product name, version and build warning from
//! [`crate::app::phobos_version`], drawn while Phobos plays in the game; a
//! game with Phobos off keeps the retail screen, which prints nothing here.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::PlatformState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::phobos_version;
use crate::app::presentation::world::PresentationMatch;
use crate::app::renderer_state::RendererState;
use crate::render::batch::SpriteInstance;
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;

/// Native `marginX` with `MessageDisplayInCenter` off (`src/Phobos.cpp`);
/// VERA20K has no center-message mode, so the small margin is the only one.
const MARGIN_X: i32 = 10;
/// The black box's padding past the text on the right and bottom
/// (`wanted.Width + 10`, `wanted.Height + 10`).
const BOX_PAD: i32 = 10;
/// The text's inset inside the box (`rect.X + 5`, y `5`).
const TEXT_INSET: i32 = 5;
/// Native `COLOR_RED`.
const TEXT_RGB: [u8; 3] = [255, 0, 0];

/// The build description a Phobos build stamps into the tactical view:
/// `Phobos <version>. <build warning>`.
pub(crate) fn description() -> String {
    phobos_version::version_description()
}

/// Where the description prints: its top left, and the black box behind it
/// (`x, y, width, height`), in the tactical view's pixels.
pub(crate) fn place(view_width: i32, text_width: i32, text_height: i32) -> ([i32; 2], [i32; 4]) {
    let box_x = view_width - text_width - MARGIN_X;
    (
        [box_x + TEXT_INSET, TEXT_INSET],
        [box_x, 0, text_width + BOX_PAD, text_height + BOX_PAD],
    )
}

/// Whether the description belongs on this screen: Phobos must play in the
/// game, the description must be compiled in, the screen must be the tactical
/// view, and a map picture must not be capturing it.
fn shows_description(rules: Option<&RuleSet>, screen: &GameScreen, map_picture: bool) -> bool {
    rules.is_some_and(RuleSet::phobos)
        && phobos_version::SHOWS_DESCRIPTION
        && *screen == GameScreen::InGame
        && !map_picture
}

/// The description's fill box and text instances, or empty pairs when Phobos
/// does not play in this game, outside its in-game screen, or in a map picture.
pub(crate) fn build_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> (Vec<SpriteInstance>, Vec<SpriteInstance>) {
    if !shows_description(
        rules,
        screen,
        platform.capture.running() && platform.capture.map_picture(),
    ) {
        return (Vec::new(), Vec::new());
    }
    let (view_width, _) = crate::app::input::camera::tactical_viewport_size(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    // Screen-space lanes add back the world camera the UI shader subtracts,
    // and the battlefield's corner: `place` works in the view's own pixels.
    let camera = crate::app::input::camera::battlefield_lane_camera(
        platform,
        renderer,
        screen,
        &match_state.input,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let font = &renderer.bit_font;
    let text = description();
    let text_width = font.text_width(&text) as i32;
    let text_height = font.cell_height() as i32;
    let (at, fill_rect) = place(view_width as i32, text_width, text_height);
    let fill = SpriteInstance {
        position: [
            fill_rect[0] as f32 + camera[0],
            fill_rect[1] as f32 + camera[1],
        ],
        size: [fill_rect[2] as f32, fill_rect[3] as f32],
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        tint: [0.0; 3],
        alpha: 1.0,
        ..Default::default()
    };
    let tint: [f32; 3] = TEXT_RGB.map(|channel| f32::from(channel) / 255.0);
    let texts = font.build_text(&text, at[0] as f32, at[1] as f32, 1.0, 0.0, tint, camera);
    (vec![fill], texts)
}

#[cfg(all(test, tests_app_presentation))]
#[path = "build_text_tests.rs"]
mod tests;
