//! VERA's Esc menu: Esc on a front-end page asks, over that page, for Options,
//! Exit Game or Cancel, and offers Full Screen, Performance Stats and Language
//! from the Options page and a Set Window Size button, all of which take
//! effect at once.
//!
//! gamemd has no such dialog: most of its shell dialogs ignore IDCANCEL, and
//! Skirmish and the network rooms take it as Back. The menu is made of retail
//! pieces: the three-button message box `0x121` on the Allied dialog art,
//! launcher Options `0xD5` and the Main Menu's Exit Game quit. Each page
//! answers whether Esc is free, so its own boxes keep the key; the page's
//! widgets then see it first, so an open drop-down takes it and closes.

use winit::event::KeyEvent;
use winit::keyboard::{KeyCode, PhysicalKey};

use super::{App, AppState};
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_transition;
use crate::app::frontend::state::FrontendState;
use crate::app::frontend::state::{ShellMessageBox, ShellMessageBoxPurpose};
use crate::app::input::precedence::ScreenPage;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::strings::Strings;
use crate::ui::main_menu_dialogs::{OptionsDialogState, shell_menu};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::controller::gui_input;
use crate::ui::shell::keyboard::KeyboardParent;

impl App {
    /// An Esc press on `screen`. True when the key was used: the page's
    /// widgets took it (an open drop-down closes, without a cue), or it
    /// opened the menu.
    pub(super) fn shell_menu_key<R>(
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        movie_player: &MoviePlayer<R>,
        movies: &MoviesPage,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        launcher_audio_available: bool,
        options_profile: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
        event: &KeyEvent,
        screen: ScreenPage,
    ) -> bool {
        if event.physical_key != PhysicalKey::Code(KeyCode::Escape)
            || !event.state.is_pressed()
            || event.repeat
            || frontend.main_menu.shell_message_box().is_some()
            || shell_transition::current_shell_slide_target(
                shell_art,
                frontend,
                movie_player,
                movies,
                shell_layout,
                match_state,
            )
            .is_none()
            || !Self::page_leaves_escape(
                renderer,
                frontend,
                dialogs,
                shell_layout,
                maps,
                saved_games,
                match_state,
                rules,
                process_assets,
                strings,
                screen,
            )
        {
            return false;
        }
        // My Information's lists stay open under the menu: its Esc never
        // reached them.
        let my_info = screen == ScreenPage::Wol
            && matches!(
                frontend.wol.as_ref().map(|visit| &visit.page),
                Some(super::shell_wol::WolPage::MyInformation(_))
            );
        let escape =
            gui_input(Some(KeyCode::Escape), false, event.text.as_deref()).filter(|_| !my_info);
        let controller = &mut *dialogs;
        if escape.is_some_and(|escape| controller.on_input(escape)) {
            return true;
        }
        // A focused edit reported the Escape as its cancel; the menu takes it.
        controller.discard_cancelled();
        Self::open_shell_menu(
            platform,
            renderer,
            shell_art,
            frontend,
            dialogs,
            process_assets,
            strings,
            launcher_audio_available,
            options_profile,
        );
        true
    }

    /// Movies, credits, Options, the Keyboard page, score screens and a match
    /// keep their own Esc.
    fn page_leaves_escape(
        renderer: &RendererState,
        frontend: &FrontendState,
        dialogs: &DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        saved_games: &SavedGamesPage,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        screen: ScreenPage,
    ) -> bool {
        let chooser_open = frontend.skirmish_shell_state.choose_map_modal().is_some();
        match screen {
            ScreenPage::MainMenu
            | ScreenPage::SinglePlayer
            | ScreenPage::MoviesAndCredits
            | ScreenPage::MovieList
            | ScreenPage::Mods
            | ScreenPage::Campaign => true,
            ScreenPage::LoadSavedGame => Self::load_saved_game_leaves_escape(saved_games.browser()),
            ScreenPage::LanLobby => crate::app::shell_lan::leaves_escape(frontend.lan.as_ref()),
            ScreenPage::NetworkSetup if !chooser_open => {
                crate::app::input::multiplayer_setup::leaves_escape(
                    renderer,
                    frontend,
                    dialogs,
                    shell_layout,
                    maps,
                    match_state,
                    rules,
                    process_assets,
                    strings,
                )
            }
            ScreenPage::Skirmish | ScreenPage::NetworkSetup => {
                Self::skirmish_leaves_escape(&frontend.skirmish_shell_state)
            }
            ScreenPage::Wol => Self::wol_leaves_escape(frontend),
            _ => false,
        }
    }

    fn open_shell_menu(
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        process_assets: &ProcessAssets,
        strings: &Strings,
        launcher_audio_available: bool,
        options_profile: &RetailOptionsProfile,
    ) {
        // The box's art; without it nothing could draw or close the menu.
        Self::ensure_skirmish_shell_chrome(renderer, shell_art, process_assets, options_profile);
        if shell_art.skirmish_chrome().is_none() {
            return;
        }
        let csf = |key: &str, fallback: &str| strings.label(key, fallback);
        let shell_box = shell_menu(&csf);
        let settings = Box::new(Self::launcher_options_from_state(
            platform,
            &renderer.performance_overlay,
            frontend.chrome.shell_route(),
            strings,
            launcher_audio_available,
            options_profile,
        ));
        Self::open_shell_message_box(
            &platform.window,
            renderer,
            shell_art,
            frontend,
            dialogs,
            process_assets,
            options_profile,
            shell_box,
            ShellMessageBoxPurpose::ShellMenu(settings),
        );
    }

    /// The pointer over the menu, for its settings: `pressed` is the left
    /// button's new state, `None` a move. True when an open list took a press,
    /// as a click outside the list only closes it.
    pub(super) fn shell_menu_pointer(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &mut Strings,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
        pressed: Option<bool>,
    ) -> bool {
        let size = shell_layout::shell_screen_size(&renderer.gpu);
        let Some(dialog) = frontend
            .main_menu.shell_message_box_mut()
            .and_then(ShellMessageBox::menu_settings_mut)
        else {
            return false;
        };
        let layout = shell_layout::shell_menu_settings_layout(size, &renderer.bit_font);
        let (x, y) = match_state.input.cursor_px();
        let list_open = dialog.shell_list_open();
        match pressed {
            Some(true) => dialog.shell_mouse_down(x, y, &layout),
            Some(false) => dialog.shell_mouse_up(x, y, &layout),
            None => dialog.shell_mouse_move(x, y, &layout),
        }
        Self::run_shell_menu_settings(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
        list_open && pressed == Some(true)
    }

    /// Esc closes the menu's open list before the menu.
    pub(super) fn close_shell_menu_list(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &mut Strings,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
    ) -> bool {
        if !Self::shell_menu_settings(frontend.main_menu.shell_message_box_mut())
            .is_some_and(|dialog| dialog.shell_close_list())
        {
            return false;
        }
        Self::run_shell_menu_settings(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
        true
    }

    fn shell_menu_settings(
        message_box: Option<&mut ShellMessageBox>,
    ) -> Option<&mut OptionsDialogState> {
        message_box.and_then(ShellMessageBox::menu_settings_mut)
    }

    /// What the settings did takes effect through the Options page's own
    /// path. Unlike that page, the menu keeps no accept to write them out at,
    /// so a language is written as it is picked.
    fn run_shell_menu_settings(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &mut Strings,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
    ) {
        let Some(dialog) = Self::shell_menu_settings(frontend.main_menu.shell_message_box_mut()) else {
            return;
        };
        let output = dialog.drain_output();
        if Self::run_launcher_options_events(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            output.cues,
            output.events,
        ) {
            let csf = |key: &str, fallback: &str| strings.label(key, fallback);
            let shell_box = shell_menu(&csf);
            let option_labels = Self::launcher_options_labels(frontend.chrome.shell_route(), strings);
            if let Some(message_box) = frontend.main_menu.shell_message_box_mut() {
                message_box.shell_box = shell_box;
                if let Some(dialog) = message_box.menu_settings_mut() {
                    dialog.set_labels(option_labels);
                }
            }
            crate::app::persistence::options::persist_options_profile(config, settings);
        }
    }

    /// The menu's box shows what the window is. A change is written once the
    /// window has made it, which is what the box and the profile follow.
    pub(super) fn shell_menu_follow_full_screen(
        config: &crate::app::config::Config,
        shell_message_box: Option<&mut ShellMessageBox>,
        options_profile: &RetailOptionsProfile,
        full_screen: bool,
        changed: bool,
    ) {
        let Some(settings) = Self::shell_menu_settings(shell_message_box) else {
            return;
        };
        settings.sync_full_screen(full_screen);
        if changed {
            crate::app::persistence::options::persist_options_profile(config, options_profile);
        }
    }

    /// The stats' own hotkey works with the menu up.
    pub(crate) fn shell_menu_follow_performance_stats(
        message_box: Option<&mut ShellMessageBox>,
        shown: bool,
    ) {
        if let Some(settings) = Self::shell_menu_settings(message_box) {
            settings.sync_performance_stats(shown);
        }
    }

    /// The menu has closed with `answer`: 0 is Options, 2 Exit Game, 1 Cancel
    /// or Esc. The page slides out for Options as it does for any button of
    /// its own, and slides back in when Options closes.
    pub(super) fn answer_shell_menu(state: &mut AppState, answer: usize) {
        match answer {
            0 => match shell_transition::current_shell_slide_target(
                &state.shell_art,
                &state.frontend,
                &state.movie_player,
                &state.movies,
                &state.shell_layout,
                &state.match_state,
            ) {
                Some(kind) => {
                    Self::leave_shell_dialog(state, kind, |state| {
                        App::open_launcher_options_dialog(
                            &state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.process_assets,
                            &state.strings,
                            &state.audio,
                            &state.settings,
                        )
                    });
                }
                None => Self::open_launcher_options_dialog(
                    &state.platform,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.audio,
                    &state.settings,
                ),
            },
            2 => {
                Self::prepare_shell_terminal_exit(state);
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::confirm_quit(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.settings,
                );
            }
            _ => {}
        }
    }

    /// A match is launching under the menu, because a room's host started it.
    /// The menu and the Options it opened end here, Options applying as a
    /// terminated pump does.
    pub(crate) fn close_shell_menu_at_launch(state: &mut AppState) {
        if state
            .frontend
            .main_menu.keyboard_dialog()
            .is_some_and(|dialog| dialog.parent == KeyboardParent::Launcher)
            && crate::app::input::keyboard::commit_close(
                &state.platform.window,
                &state.config,
                state.frontend.main_menu.keyboard_dialog_slot_mut(),
                &mut state.match_state.input,
                &mut state.match_state.ui_modules,
                &state.process_assets,
                crate::app::input::keyboard::KeyboardExit::PumpTerminated,
            ) == Some(KeyboardParent::Launcher)
        {
            Self::open_launcher_options_dialog(
                &mut state.platform,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &mut state.settings,
            );
        }
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        Self::close_launcher_options_terminal(
            &mut state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.persistence,
            &mut state.settings,
        );
        if state
            .frontend
            .main_menu.shell_message_box()
            .is_some_and(ShellMessageBox::keeps_page)
        {
            Self::close_shell_message_box_from_controller(&mut state.frontend, &mut state.dialogs);
        }
    }
}
