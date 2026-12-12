//! Entry-layer shell cursor scaling and software-cursor context helpers.
//!
//! Computes `ShellCursorContext` and software-cursor sprites from full
//! `FrontendState` and `MatchState` so lower-layer renderers only consume
//! precomputed `ShellCursorContext` via `frontend::shell_cursor`.

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_cursor::ShellCursorContext;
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
        return wol_lobby_cursor_scale(fitted, visit.page(), visible, dialog);
    }
    if route == ShellRoute::NetworkSetup {
        let dialog = crate::app::shell_network_setup::dialog(
            frontend.wol.as_ref(),
            shell_layout,
            &match_state.session,
            match_state.session_mode(),
        );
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

#[cfg(all(test, any(tests_app, tests_app_frontend)))]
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
