//! Which page owns the window: one ordered decision for render, the status
//! cards and the key, cursor, button and wheel paths, so a page is ordered in
//! one place. Top first:
//!
//! - The shell error card replaces every main-menu page, a sliding one
//!   included, so it takes input even while a transition runs.
//! - Two blocking layers take input without a page of their own: the house
//!   outcome wait (in game), then a shell transition or the quit cascade.
//! - Modal pages over the current screen. The in-game connection wait 0xEA
//!   sits over the Keyboard page A3: A3's pump (`0x005FBF2E`) runs
//!   `ProcessModalServicePump 0x00623120`, which in network modes enters
//!   `Main_Tick 0x0055D360` and from it `Wait_For_Players 0x00648710`, which
//!   opens 0xEA. Last, a shell message box over a page that keeps drawing
//!   under it (VERA's Esc menu, and the updater's boxes after Options); the
//!   main menu paints its own boxes.
//! - The current screen's page: a main-menu overlay or route page, the
//!   loading screen, an in-game modal or the battlefield, or a score page.
//!   An in-game modal or a result without its retail page is a status card.

use crate::app::PlatformState;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_route::ShellRoute;
use crate::app::{App, GameScreen};
use crate::ui::pause_menu::InGameMenuState;

/// A page drawn over the current screen, top first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModalPage {
    /// The main-menu shell error card.
    ShellError,
    NetworkFailure,
    /// 0xEA, the in-game connection wait.
    NetworkWait,
    /// A3, from the launcher or in-game Options.
    Keyboard,
    /// A shell message box over a page other than the main menu.
    ShellMessageBox,
}

/// The page that owns the current screen when no modal page is open.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScreenPage {
    FullscreenMovie,
    CreditsRoll,
    MovieList,
    Replays,
    /// VERA's Mods page.
    Mods,
    Campaign,
    LanLobby,
    NetworkSetup,
    Wol,
    LoadSavedGame,
    /// Launcher Options 0xD5, over the main menu.
    LauncherOptions,
    Skirmish,
    SinglePlayer,
    MoviesAndCredits,
    /// The main menu 0xE2, also for a route whose page is not built.
    #[default]
    MainMenu,
    Loading,
    /// An in-scenario modal drawn as its active-game shell.
    InGameShell(InGameMenuState),
    /// An in-scenario modal without its retail art.
    InGameCard,
    /// The battlefield, under any popup it keeps drawing (0xCF, Surrender).
    Battlefield,
    CoopScore,
    CampaignScore,
    Score,
    /// A result with no native score page.
    ResultCard,
}

/// The layer that takes a window input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputLayer {
    /// Takes every event; a release still drops held input state.
    HouseOutcomeWait,
    /// A shell slide or the quit cascade: no page takes input.
    ShellTransition,
    Page(ModalPage),
    Screen(ScreenPage),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Screen {
    #[default]
    MainMenu,
    Loading,
    InGame,
    MissionResult,
}

#[derive(Debug, Default, Clone, Copy)]
struct Layers {
    house_outcome_wait: bool,
    shell_transition: bool,
    shell_error: bool,
    network_failure: bool,
    network_wait: bool,
    keyboard: bool,
    shell_message_box: bool,
    screen: Screen,
    /// The page the shell route shows ([`route_page`]).
    route_page: ScreenPage,
    fullscreen_movie: bool,
    credits_roll: bool,
    launcher_options: bool,
    in_game_menu: InGameMenuState,
    /// The active-game shell art for `in_game_menu` is loaded.
    in_game_shell: bool,
    coop_score: bool,
    campaign_score: bool,
    score: bool,
}

impl Layers {
    fn of<R>(
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &FrontendState,
        movie_player: &MoviePlayer<R>,
        movies: &MoviesPage,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
    ) -> Self {
        let frontend = frontend;
        Self {
            house_outcome_wait: App::house_outcome_wait_pending(&match_state.sim_runtime),
            // Only input reads it: `input_layer` decides it.
            shell_transition: false,
            shell_error: frontend.screen == GameScreen::MainMenu
                && frontend.main_menu_shell_error.is_some(),
            network_failure: crate::app::match_runtime::network_failure::pending(
                &frontend.screen,
                match_state,
            ),
            network_wait: frontend.screen == GameScreen::InGame
                && match_state.network_wait.dialog_open(),
            keyboard: frontend.keyboard_dialog.is_some(),
            shell_message_box: frontend.screen == GameScreen::MainMenu
                && frontend.shell_message_box.is_some(),
            screen: match frontend.screen {
                GameScreen::MainMenu => Screen::MainMenu,
                GameScreen::Loading => Screen::Loading,
                GameScreen::InGame => Screen::InGame,
                GameScreen::MissionResult { .. } => Screen::MissionResult,
            },
            route_page: route_page(frontend, saved_games, movies),
            fullscreen_movie: movie_player.is_playing(),
            credits_roll: movies.credits_rolling(),
            launcher_options: App::native_launcher_options_active(shell_art, frontend),
            in_game_menu: match_state.match_presentation.in_game_menu,
            in_game_shell: crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                platform,
                renderer,
                shell_art,
                frontend,
                match_state,
                rules,
                settings,
            ),
            coop_score: crate::app::input::coop_score::active(frontend),
            campaign_score: App::campaign_score_shell_active(shell_art, frontend),
            score: App::score_shell_active(shell_art, frontend),
        }
    }

    fn page(self) -> Option<ModalPage> {
        [
            (self.shell_error, ModalPage::ShellError),
            (self.network_failure, ModalPage::NetworkFailure),
            (self.network_wait, ModalPage::NetworkWait),
            (self.keyboard, ModalPage::Keyboard),
            (self.message_box_over_page(), ModalPage::ShellMessageBox),
        ]
        .into_iter()
        .find_map(|(open, page)| open.then_some(page))
    }

    /// The main menu paints its boxes in its own pass; a movie or the credits
    /// run with no dialog to ask over.
    fn message_box_over_page(self) -> bool {
        self.shell_message_box
            && !matches!(
                self.screen_page(),
                ScreenPage::MainMenu | ScreenPage::FullscreenMovie | ScreenPage::CreditsRoll
            )
    }

    fn screen_page(self) -> ScreenPage {
        let first = |pages: &[(bool, ScreenPage)], otherwise| {
            pages
                .iter()
                .find_map(|&(open, page)| open.then_some(page))
                .unwrap_or(otherwise)
        };
        match self.screen {
            Screen::MainMenu => first(
                &[
                    // Play_Movie and Show_Credits run after their dialog is gone.
                    (self.fullscreen_movie, ScreenPage::FullscreenMovie),
                    (self.credits_roll, ScreenPage::CreditsRoll),
                    // The Esc menu opens Options over any route's page.
                    (self.launcher_options, ScreenPage::LauncherOptions),
                ],
                self.route_page,
            ),
            Screen::Loading => ScreenPage::Loading,
            Screen::InGame => first(
                &[
                    (
                        self.in_game_shell,
                        ScreenPage::InGameShell(self.in_game_menu),
                    ),
                    (
                        self.in_game_menu.is_open() && !self.in_game_menu.draws_over_battlefield(),
                        ScreenPage::InGameCard,
                    ),
                ],
                ScreenPage::Battlefield,
            ),
            Screen::MissionResult => first(
                &[
                    (self.coop_score, ScreenPage::CoopScore),
                    (self.campaign_score, ScreenPage::CampaignScore),
                    (self.score, ScreenPage::Score),
                ],
                ScreenPage::ResultCard,
            ),
        }
    }

    fn input(self) -> InputLayer {
        if self.shell_error {
            InputLayer::Page(ModalPage::ShellError)
        } else if self.house_outcome_wait {
            InputLayer::HouseOutcomeWait
        } else if self.shell_transition {
            InputLayer::ShellTransition
        } else {
            self.page()
                .map_or_else(|| InputLayer::Screen(self.screen_page()), InputLayer::Page)
        }
    }
}

/// The page the shell route shows on the main-menu screen once its model is
/// built, else the main menu, which also stands in for a page not built.
/// Overlays (a movie, the credits, Options) are left to [`Layers`].
pub(crate) fn route_page(
    frontend: &FrontendState,
    saved_games: &SavedGamesPage,
    movies: &MoviesPage,
) -> ScreenPage {
    if frontend.screen != GameScreen::MainMenu {
        return ScreenPage::MainMenu;
    }
    match frontend.shell_route {
        ShellRoute::MovieList if movies.list().is_some() => ScreenPage::MovieList,
        ShellRoute::Replays => ScreenPage::Replays,
        ShellRoute::Mods if frontend.mods.page.is_some() => ScreenPage::Mods,
        ShellRoute::Campaign if frontend.campaign.is_some() => ScreenPage::Campaign,
        ShellRoute::LanLobby => ScreenPage::LanLobby,
        ShellRoute::NetworkSetup => ScreenPage::NetworkSetup,
        // One WOL visit owns both routes.
        ShellRoute::Wol | ShellRoute::WolLobby if frontend.wol.is_some() => ScreenPage::Wol,
        ShellRoute::LoadSavedGame if saved_games.browser().is_some() => ScreenPage::LoadSavedGame,
        ShellRoute::Skirmish => ScreenPage::Skirmish,
        ShellRoute::SinglePlayer => ScreenPage::SinglePlayer,
        ShellRoute::MoviesAndCredits => ScreenPage::MoviesAndCredits,
        _ => ScreenPage::MainMenu,
    }
}

/// What render draws: the top modal page, and the screen's page under it.
pub(crate) fn presented<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
) -> (Option<ModalPage>, ScreenPage) {
    let layers = Layers::of(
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
    );
    (layers.page(), layers.screen_page())
}

/// The modal page drawn over the current screen.
pub(crate) fn modal_page<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
) -> Option<ModalPage> {
    Layers::of(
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
    .page()
}

/// The layer that takes a window input event now.
pub(crate) fn input_layer<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    exit: &crate::app::process_exit::ProcessExit,
) -> InputLayer {
    Layers {
        shell_transition: crate::app::frontend::shell_transition::blocks_shell_input(
            frontend, exit,
        ),
        ..Layers::of(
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
    }
    .input()
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    /// The launcher A3 slides out with its dialog still retained: the slide
    /// takes a key as it takes every other input, while render still draws A3.
    #[test]
    fn a_shell_transition_takes_input_from_a_retained_keyboard_page() {
        let layers = Layers {
            shell_transition: true,
            keyboard: true,
            ..Default::default()
        };
        assert_eq!(layers.input(), InputLayer::ShellTransition);
        assert_eq!(layers.page(), Some(ModalPage::Keyboard));
    }

    /// 0xEA opens over in-game A3; it is drawn and takes input there.
    #[test]
    fn the_connection_wait_covers_the_in_game_keyboard_page() {
        let layers = Layers {
            network_wait: true,
            keyboard: true,
            ..Default::default()
        };
        assert_eq!(layers.input(), InputLayer::Page(ModalPage::NetworkWait));
        assert_eq!(layers.page(), Some(ModalPage::NetworkWait));
    }

    /// Input goes to the page render draws: a movie played from the movie
    /// list, a network failure over the art-less in-game menu card, and the
    /// shell error card that replaced a sliding page.
    #[test]
    fn input_goes_to_the_page_render_draws() {
        let movie = Layers {
            route_page: ScreenPage::MovieList,
            fullscreen_movie: true,
            ..Default::default()
        };
        assert_eq!(movie.screen_page(), ScreenPage::FullscreenMovie);
        assert_eq!(
            movie.input(),
            InputLayer::Screen(ScreenPage::FullscreenMovie)
        );

        let mut menu = Layers {
            screen: Screen::InGame,
            in_game_menu: InGameMenuState::Menu,
            ..Default::default()
        };
        assert_eq!(menu.input(), InputLayer::Screen(ScreenPage::InGameCard));
        menu.network_failure = true;
        assert_eq!(menu.page(), Some(ModalPage::NetworkFailure));
        assert_eq!(menu.input(), InputLayer::Page(ModalPage::NetworkFailure));

        let stopped_slide = Layers {
            shell_error: true,
            shell_transition: true,
            route_page: ScreenPage::MovieList,
            ..Default::default()
        };
        assert_eq!(stopped_slide.page(), Some(ModalPage::ShellError));
        assert_eq!(
            stopped_slide.input(),
            InputLayer::Page(ModalPage::ShellError)
        );
    }

    /// A box over a page takes the input while the page stays the one drawn
    /// beneath it. Over the main menu it stays on that page's own paths.
    #[test]
    fn a_message_box_over_a_page_takes_input_and_keeps_the_page() {
        let over_page = Layers {
            shell_message_box: true,
            route_page: ScreenPage::LanLobby,
            ..Default::default()
        };
        assert_eq!(
            over_page.input(),
            InputLayer::Page(ModalPage::ShellMessageBox)
        );
        assert_eq!(over_page.screen_page(), ScreenPage::LanLobby);

        let over_menu = Layers {
            shell_message_box: true,
            ..Default::default()
        };
        assert_eq!(over_menu.page(), None);
        assert_eq!(over_menu.input(), InputLayer::Screen(ScreenPage::MainMenu));
    }

    /// VERA's Mods page takes input while it is open; its restart question
    /// takes it over the page, which stays drawn.
    #[test]
    fn the_mods_page_takes_input_until_its_question_is_asked() {
        let mut layers = Layers {
            route_page: ScreenPage::Mods,
            ..Default::default()
        };
        assert_eq!(layers.input(), InputLayer::Screen(ScreenPage::Mods));
        layers.shell_message_box = true;
        assert_eq!(layers.input(), InputLayer::Page(ModalPage::ShellMessageBox));
        assert_eq!(layers.screen_page(), ScreenPage::Mods);
    }

    /// Options opened from a page is what shows and takes input; the route
    /// stays, so closing Options returns to that page.
    #[test]
    fn options_opened_from_a_page_covers_it() {
        for route_page in [ScreenPage::Campaign, ScreenPage::NetworkSetup] {
            let layers = Layers {
                launcher_options: true,
                route_page,
                ..Default::default()
            };
            assert_eq!(
                layers.input(),
                InputLayer::Screen(ScreenPage::LauncherOptions)
            );
        }
    }
}
