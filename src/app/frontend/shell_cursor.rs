//! Shell cursor scaling and software-cursor sprite helper for front-end and
//! in-game shell pages.

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::{
    ShellLayout, shell_scale_for_screen, shell_screen_size,
};
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolPage;
use crate::app::state::PlatformState;
use crate::render::batch::{BatchTexture, SpriteInstance};

/// The fitted shell sets the cursor scale. VERA's visible online lobby and
/// rooms use a compact cursor. In-game shell cursors follow the match zoom.
pub(crate) fn menu_cursor_scale<R>(
    platform: &PlatformState,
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
) -> f32 {
    if *frontend.chrome.screen() == crate::ui::game_screen::GameScreen::InGame {
        return 1.0;
    }
    let fitted = shell_scale_for_screen(shell_screen_size(&renderer.gpu)).factor();
    if crate::app::input::precedence::modal_page(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        match_state,
        rules,
        settings,
        saved_games,
    )
    .is_some()
    {
        return fitted;
    }

    let route = frontend.chrome.shell_route();
    if route == ShellRoute::WolLobby
        && let Some(visit) = frontend.wol.as_ref()
    {
        // The visit keeps the lobby route while a separate page or dialog owns the screen.
        let visible = visit
            .lobby()
            .is_some_and(|lobby| lobby.ui.is_modern() && lobby.shown && !lobby.covered);
        let dialog = visit.message().is_some()
            || visit.wait_box().is_some_and(|wait| wait.shown)
            || crate::app::shell_wol::page::page_dialog(frontend.wol.as_ref()).is_some()
            || crate::app::shell_wol::page::page_received(frontend.wol.as_ref()).is_some();
        return wol_lobby_cursor_scale(fitted, &visit.page, visible, dialog);
    }
    if route == ShellRoute::NetworkSetup {
        let dialog = crate::app::shell_network_setup::dialog(frontend, shell_layout, match_state);
        if dialog.wol() && dialog.modern {
            return fitted * 0.5;
        }
    }
    fitted
}

fn wol_lobby_cursor_scale(fitted: f32, page: &WolPage, visible: bool, dialog: bool) -> f32 {
    if matches!(page, WolPage::Lobby) && visible && !dialog {
        fitted * 0.5
    } else {
        fitted
    }
}

/// Precomputed shell cursor scale and message-box suppression flag.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShellCursorContext {
    pub(crate) scale: f32,
    pub(crate) suppressed_by_message_box: bool,
}

/// Computes the shell cursor scale and suppression state for the current frame.
pub(crate) fn cursor_context<R>(
    platform: &PlatformState,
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
) -> ShellCursorContext {
    let suppressed_by_message_box = crate::app::input::precedence::modal_page(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        match_state,
        rules,
        settings,
        saved_games,
    ) == Some(crate::app::input::precedence::ModalPage::ShellMessageBox);
    let scale = menu_cursor_scale(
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
    );
    ShellCursorContext {
        scale,
        suppressed_by_message_box,
    }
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
    if !platform.owns_pointer() {
        return None;
    }
    let cursor = presentation.shell_cursor()?;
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

/// The cursor a page draws. A message box over the page draws it above itself
/// instead ([`top_software_cursor`]).
pub(crate) fn software_cursor<'a, R>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    match_state: &'a mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &'a crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    depth: f32,
) -> Option<(&'a BatchTexture, SpriteInstance)> {
    use crate::app::input::precedence::{ModalPage, modal_page};
    if modal_page(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        settings,
        saved_games,
    ) == Some(ModalPage::ShellMessageBox)
    {
        return None;
    }
    top_software_cursor(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        settings,
        saved_games,
        depth,
    )
}

/// Default software cursor in screen space (camera at the origin): the raw
/// pointer minus the hotspot, sized to the current animation frame and grown
/// with a fitted menu's art, drawn from the sequence's frame-0 texture. `None`
/// without a software cursor.
pub(crate) fn top_software_cursor<'a, R>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    match_state: &'a mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &'a crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    depth: f32,
) -> Option<(&'a BatchTexture, SpriteInstance)> {
    // Outside the client area, or over an inactive window, the system arrow
    // owns the pointer; mouse.shp would otherwise stay painted next to it.
    if !platform.owns_pointer() {
        return None;
    }
    let cursor = match_state.match_presentation.shell_cursor()?;
    // Shell screens (menu, skirmish setup, score) only ever show the default
    // arrow, which is a single static frame.
    let sequence = cursor.get(crate::app::types::CursorId::Default)?;
    let frame = sequence.frames.get(
        match_state
            .input
            .software_cursor_frame_index(crate::app::types::CursorId::Default, sequence)?,
    )?;
    if crate::app::input::hardware_cursor::takes_shell_cursor(
        platform,
        renderer,
        frontend.chrome.screen(),
        &match_state.input,
    ) {
        return None;
    }
    let texture = &sequence.frames.first()?.texture;
    let scale = menu_cursor_scale(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        shell_layout,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        settings,
        saved_games,
    );
    Some((
        texture,
        SpriteInstance {
            position: [
                match_state.input.cursor_x() - sequence.hotspot[0] * scale,
                match_state.input.cursor_y() - sequence.hotspot[1] * scale,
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

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    #[test]
    fn only_the_visible_online_lobby_uses_the_compact_cursor() {
        use crate::app::shell_wol::options::WolOptionsPage;

        let options = WolPage::Options(Box::new(WolOptionsPage {
            shown: Default::default(),
            sound: None,
        }));
        let sound = WolPage::Options(Box::new(WolOptionsPage {
            shown: Default::default(),
            sound: Some(([0; 3], true)),
        }));
        for (size, full, compact) in [((800, 600), 1.0, 0.5), ((1200, 900), 1.5, 0.75)] {
            let fitted = shell_scale_for_screen(size).factor();
            assert_eq!(
                wol_lobby_cursor_scale(fitted, &WolPage::Lobby, true, false),
                compact
            );
            assert_eq!(
                wol_lobby_cursor_scale(fitted, &WolPage::Lobby, true, true),
                full
            );
            assert_eq!(
                wol_lobby_cursor_scale(fitted, &WolPage::Lobby, false, false),
                full
            );
            assert_eq!(wol_lobby_cursor_scale(fitted, &options, true, false), full);
            assert_eq!(wol_lobby_cursor_scale(fitted, &sound, true, false), full);
        }
    }
}
