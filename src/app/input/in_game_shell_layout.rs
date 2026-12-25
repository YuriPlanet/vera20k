//! Active-scenario shell geometry and pointer mapping (`Layer::Menus`).
//!
//! Computes the in-game modal shell's pixel dimensions, native layout rects,
//! and sidebar-scaled cursor position solely from lower-layer platform,
//! renderer, input, presentation, and menu owners so `Layer::Menus` dialogs
//! do not depend upward on `Layer::Pages` shell renderers.

use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::sidebar_chrome::{SidebarChromeAtlas, SidebarChromeEntry};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::in_game_shell::{InGameShellLayout, InGameShellSizes};
use crate::ui::sidebar::{ArtKey, SidebarPart};

/// Compute the in-game shell's rectangle layout from the active sidebar chrome atlas.
pub fn shell_layout(
    atlas: &SidebarChromeAtlas,
    width: i32,
    height: i32,
    center_background: bool,
) -> Option<InGameShellLayout> {
    let size = |entry: SidebarChromeEntry| entry.pixel_size.map(|v| v as i32);
    let layout = InGameShellLayout::new(
        width,
        height,
        InGameShellSizes {
            background_small: size(atlas.background_small?),
            background_medium: size(atlas.background_medium?),
            background_large: size(atlas.background_large?),
            credits: size(atlas.art(SidebarPart::Credits, ArtKey::Art, 0)?),
            top: size(atlas.art(SidebarPart::Top, ArtKey::Art, 0)?),
            radar: size(atlas.art(SidebarPart::Radar, ArtKey::Art, 0)?),
            side1: size(atlas.art(SidebarPart::Middle, ArtKey::Art, 0)?),
            side2: size(atlas.art(SidebarPart::Cameos, ArtKey::RowArt, 0)?),
            side3: size(atlas.art(SidebarPart::Cameos, ArtKey::EndArt, 0)?),
            addon: size(atlas.art(SidebarPart::Cameos, ArtKey::FootArt, 0)?),
            bottom_spacer: size(atlas.command_bar.spacer?),
            left_cap: size(atlas.command_bar.left_cap[2]?),
            button_background: size(atlas.command_bar.background?),
            right_cap: size(atlas.command_bar.right_cap?),
        },
    )?;
    // Apply Phobos `[Sidebar] CenterPauseMenuBackground` when enabled;
    // otherwise keep the retail battlefield-aligned background placement.
    Some(if center_background {
        layout.with_centered_background(width, height)
    } else {
        layout.with_battlefield_background()
    })
}

/// Active-game shell dimensions in sidebar layout pixels.
pub fn in_game_shell_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> (i32, i32) {
    let (width, height) = crate::app::presentation::sidebar_surface::sidebar_frame_in(
        platform,
        settings,
        renderer,
        screen,
        presentation.sidebar_layout_spec(),
        renderer.window_chrome_size(screen),
    )
    .layout_size();
    (width as i32, height as i32)
}

/// Map the current frame cursor position into active-game shell layout pixels.
pub fn in_game_shell_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> (i32, i32) {
    let (x, y) = input.cursor_position();
    crate::app::presentation::sidebar_surface::sidebar_frame_in(
        platform,
        settings,
        renderer,
        screen,
        presentation.sidebar_layout_spec(),
        renderer.window_chrome_size(screen),
    )
    .pixel_to_layout(x.round() as i32, y.round() as i32)
}

/// An active-game shell's pixel space and its resolved dialog layout.
#[derive(Debug, Clone, Copy)]
pub struct InGameShellGeometry {
    pub width: i32,
    pub height: i32,
    pub layout: InGameShellLayout,
    /// The shell button art's canvas.
    pub button_size: [i32; 2],
}

impl InGameShellGeometry {
    /// Place a dialog's layout onto this shell from its pixel size, layout,
    /// and button canvas.
    pub fn place<L>(
        self,
        layout: impl FnOnce(i32, i32, InGameShellLayout, [i32; 2]) -> L,
    ) -> L {
        layout(self.width, self.height, self.layout, self.button_size)
    }
}

/// The active-game shell and the pointer on it, as values, so that a dialog
/// over it can change its own state while it handles the pointer.
#[derive(Debug, Clone, Copy)]
pub struct InGameShellSurface {
    pub shell: InGameShellGeometry,
    pub pointer: (i32, i32),
}

/// Measure the active-game shell for one input; nothing without its art.
pub fn current_surface(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<InGameShellSurface> {
    Some(InGameShellSurface {
        shell: current_in_game_shell_layout(
            platform,
            renderer,
            screen,
            sim_runtime,
            presentation,
            menus,
            rules,
            settings,
        )?,
        pointer: in_game_shell_cursor(platform, renderer, screen, input, presentation, settings),
    })
}

/// Resolve the active-game shell geometry for the current sidebar chrome atlas.
pub fn current_in_game_shell_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<InGameShellGeometry> {
    let atlas = crate::app::presentation::sidebar_render::current_sidebar_chrome_parts(
        sim_runtime,
        presentation,
        rules,
    )?;
    let (width, height) = in_game_shell_size(platform, renderer, screen, presentation, settings);
    let center_background = menus.center_pause_menu_background();
    Some(InGameShellGeometry {
        width,
        height,
        layout: shell_layout(atlas, width, height, center_background)?,
        button_size: atlas.in_game_shell.buttons[0]?
            .pixel_size
            .map(|value| value as i32),
    })
}
