//! Host shell (`Layer::Entry`) driver for `Layer::Menus` dialogs.
//!
//! Dispatches events to the narrow, plain-data `Layer::Menus` handlers and
//! applies their returned effects (modal transitions, shell slide-outs,
//! options commits, save/load persistence, and WOL chat notices) against the
//! root `App` owners.

use std::collections::VecDeque;
use std::path::Path;

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellSlideKind;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::in_game_shell_layout::InGameShellSurface;
use crate::app::input::keyboard::{self, KeyboardCloseRequest, KeyboardInput};
use crate::app::input::pause_menu::{OptionsPageOutput, PauseMenuAction};
use crate::app::input::precedence::ScreenPage;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_driver::ShellExitThen;
use crate::app::shell_rules::{RulesSource, ShellRules, active_rules};
use crate::app::shell_saved_games::{
    self, ActiveBrowser, BrowserPlace, SavedGameEffect, SavedGameInput,
};
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::app::{App, AppState, PlatformState};
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::abort::AbortButton;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::keyboard::KeyboardParent;
use crate::ui::skirmish_shell::{SavedSeedLayout, SavedSeedMode};

/// Route one in-game pointer message (`down`: `None` for move) to the active
/// in-game modal dialog and apply its returned host effects.
pub(crate) fn in_game_pointer(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    menu: InGameMenuState,
    down: Option<bool>,
) {
    match menu {
        InGameMenuState::DropshipLoadout => {
            let screen = frontend.chrome.screen();
            let (x, y) = match_state
                .input
                .window_cursor_position(renderer.tactical_zoom(screen));
            let size = [
                renderer.render_width(screen) as i32,
                renderer.render_height(screen) as i32,
            ];
            let settings_dir = config
                .game_config()
                .map(|game| game.paths.settings_dir().to_path_buf());
            let finish = crate::app::dropship_driver::with_screen(
                match_state,
                process_assets,
                audio,
                |screen, keys, rules| {
                    let finish = screen.pointer(
                        [x.round() as i32, y.round() as i32],
                        size,
                        down,
                        keys,
                        rules,
                    );
                    screen.save_layout(settings_dir.as_deref());
                    finish
                },
            )
            .unwrap_or(false);
            if finish {
                crate::app::dropship_driver::commit(match_state);
            }
        }
        InGameMenuState::Menu | InGameMenuState::GameControls => {
            let rules = active_rules(rules_source, shell_rules, match_state.sim_runtime.rules());
            let match_ending =
                match_state.scenario_exit.is_some() || match_state.scenario_outcome.is_some();
            let effects = crate::app::input::pause_menu::pointer(
                platform,
                renderer,
                frontend.chrome.screen(),
                &match_state.sim_runtime,
                &match_state.input,
                &mut match_state.match_presentation,
                &mut match_state.live_network,
                match_ending,
                &mut match_state.menus,
                rules,
                process_assets,
                audio,
                settings,
                down,
            );
            if let Some(output) = effects.options {
                apply_pause_menu_options_output(
                    platform,
                    config,
                    renderer,
                    diag,
                    shell_art,
                    frontend,
                    dialogs,
                    shell_layout,
                    maps,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    persistence,
                    settings,
                    output,
                );
            }
            if let Some(action) = effects.menu_action {
                apply_pause_menu_action(
                    platform,
                    config,
                    renderer,
                    diag,
                    shell_art,
                    frontend,
                    dialogs,
                    shell_layout,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    persistence,
                    settings,
                    action,
                );
            }
        }
        InGameMenuState::AbortConfirm => {
            let rules = active_rules(rules_source, shell_rules, match_state.sim_runtime.rules());
            let outcomes = crate::app::input::abort::pointer(
                platform,
                renderer,
                frontend.chrome.screen(),
                &match_state.sim_runtime,
                &match_state.input,
                &mut match_state.match_presentation,
                &mut match_state.menus,
                rules,
                process_assets,
                audio,
                settings,
                down,
            );
            for outcome in outcomes {
                App::apply_in_game_modal_outcome(
                    platform,
                    config,
                    renderer,
                    diag,
                    shell_art,
                    frontend,
                    dialogs,
                    shell_layout,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    persistence,
                    settings,
                    outcome,
                );
            }
        }
        InGameMenuState::Surrender => {
            let rules = active_rules(rules_source, shell_rules, match_state.sim_runtime.rules());
            let outcomes = crate::app::input::surrender::pointer(
                platform,
                renderer,
                frontend.chrome.screen(),
                &match_state.input,
                &mut match_state.match_presentation,
                rules,
                process_assets,
                audio,
                down,
            );
            for outcome in outcomes {
                App::apply_in_game_modal_outcome(
                    platform,
                    config,
                    renderer,
                    diag,
                    shell_art,
                    frontend,
                    dialogs,
                    shell_layout,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    persistence,
                    settings,
                    outcome,
                );
            }
        }
        InGameMenuState::Sound => {
            let rules = active_rules(rules_source, shell_rules, match_state.sim_runtime.rules());
            if crate::app::input::sound::pointer(
                platform,
                renderer,
                frontend.chrome.screen(),
                &match_state.sim_runtime,
                &match_state.input,
                &mut match_state.match_presentation,
                &mut match_state.menus,
                rules,
                process_assets,
                audio,
                settings,
                down,
            ) {
                App::enter_in_game_menu_state(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    frontend,
                    dialogs,
                    shell_layout,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    persistence,
                    settings,
                    InGameMenuState::GameControls,
                );
            }
        }
        InGameMenuState::Diplomacy => {
            let mode = match_state.session_mode();
            let taunts_on = frontend.multiplayer_shell_runtime.taunts_on(mode);
            let skirmish_map = (!mode.execution_topology().is_lockstep())
                .then(|| {
                    crate::app::frontend::skirmish_shell_render::skirmish_selected_map_name(
                        &frontend.skirmish_shell_state,
                        maps,
                    )
                })
                .flatten();
            let effect = crate::app::input::diplomacy::pointer(
                platform,
                renderer,
                frontend.chrome.screen(),
                &match_state.session,
                &mut match_state.sim_runtime,
                &match_state.input,
                &mut match_state.messages,
                &mut match_state.match_presentation,
                &mut match_state.menus,
                maps,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
                taunts_on,
                skirmish_map,
                down,
            );
            if let Some(next_taunts) = effect.set_taunts {
                frontend
                    .multiplayer_shell_runtime
                    .set_taunts_on(mode, next_taunts);
            }
            if effect.close_menu {
                App::enter_in_game_menu_state(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    frontend,
                    dialogs,
                    shell_layout,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    persistence,
                    settings,
                    InGameMenuState::Closed,
                );
            }
        }
        InGameMenuState::MissionBriefing => {
            let rules = active_rules(rules_source, shell_rules, match_state.sim_runtime.rules());
            if crate::app::input::restate::pointer(
                platform,
                renderer,
                frontend.chrome.screen(),
                &match_state.sim_runtime,
                &match_state.input,
                &mut match_state.match_presentation,
                &mut match_state.menus,
                rules,
                process_assets,
                audio,
                settings,
                down,
            ) {
                App::enter_in_game_menu_state(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    frontend,
                    dialogs,
                    shell_layout,
                    match_state,
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    persistence,
                    settings,
                    InGameMenuState::Closed,
                );
            }
        }
        _ => {}
    }
}

pub(crate) fn apply_pause_menu_options_output(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    output: OptionsPageOutput,
) {
    let language = App::run_launcher_options_events(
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
    );
    if output.refit {
        let frontend_view = frontend.presentation_view(match_state.session_mode());
        crate::app::input::pause_menu::refit_match(
            platform,
            renderer,
            diag,
            frontend_view,
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
    }
    if language {
        crate::app::input::pause_menu::refresh_options_page_after_language(
            match_state.match_presentation.in_game_options(),
            &mut match_state.menus,
            frontend.chrome.shell_route(),
            strings,
        );
        if !output.refit {
            let frontend_view = frontend.presentation_view(match_state.session_mode());
            crate::app::presentation::sidebar_render::refresh_sidebar_projection(
                platform,
                renderer,
                diag,
                frontend_view,
                &mut match_state.presentation_mut(),
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
            );
        }
    }
    match output.child {
        Some(InGameMenuState::Menu) => App::enter_in_game_menu_state(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            InGameMenuState::Menu,
        ),
        Some(InGameMenuState::Keyboard) => open_keyboard(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            KeyboardParent::GameControls,
        ),
        Some(InGameMenuState::Sound) => open_sound(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
        ),
        _ => {}
    }
    if output.edit_layout {
        apply_pause_menu_action(
            platform,
            config,
            renderer,
            diag,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            PauseMenuAction::Resume,
        );
        let mut sounds = UiSounds::default();
        match_state.cheat_panel_mut().cancel_gesture();
        let frontend_view = frontend.presentation_view(match_state.session_mode());
        crate::app::input::layout_edit::start(
            platform,
            renderer,
            diag,
            frontend_view,
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            strings,
            &mut sounds,
            settings,
        );
        play_ui_sounds(
            active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
            process_assets.audio_catalog(),
            &mut audio.sfx_player,
            sounds,
        );
    }
}

/// Use the current match permissions, including any launch override. A change
/// to Allow cheat codes can take effect without leaving Game Controls.
pub(crate) fn refresh_panel_controls(
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) {
    let facts = match_state.cheat_admission_facts();
    let panel = match_state.cheat_panel();
    let cheat_menu = (crate::app::cheat_panel::USE_PAUSE_MENU
        && panel.cheats_enabled()
        && crate::app::cheat_panel_runtime::admitted(screen, facts, settings))
    .then(|| panel.is_open());
    let gifts = crate::app::cheat_panel_runtime::viewer_gifts_available(
        screen,
        facts,
        &match_state.sim_runtime,
    );
    match_state.menus.set_pause_cheat_menu(cheat_menu);
    match_state.menus.set_pause_menu_viewer_gifts(gifts);
}

pub(crate) fn apply_pause_menu_action(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    action: PauseMenuAction,
) {
    match action {
        PauseMenuAction::SetViewerGifts(visible) => {
            if visible {
                if crate::app::cheat_panel_runtime::viewer_gifts_available(
                    frontend.chrome.screen(),
                    match_state.cheat_admission_facts(),
                    &match_state.sim_runtime,
                ) {
                    match_state.cheat_panel_mut().open_gifts_for_match();
                }
            } else {
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                platform.close_dashboard(match_state.cheat_panel_mut(), audio);
            }
            platform.window.request_redraw();
        }
        PauseMenuAction::SetCheatPanel(visible) => {
            if match_state.menus.pause_cheat_menu().is_none() {
                return;
            }
            if match_state.cheat_panel().is_open() != visible {
                let facts = match_state.cheat_admission_facts();
                crate::app::cheat_panel_runtime::toggle_open(
                    frontend.chrome.screen(),
                    facts,
                    match_state.cheat_panel_mut(),
                    settings,
                );
            }
            refresh_panel_controls(frontend.chrome.screen(), match_state, settings);
            platform.window.request_redraw();
        }
        PauseMenuAction::Resume => {
            let mut sounds = UiSounds::default();
            let scroll_text = frontend
                .multiplayer_shell_runtime
                .scroll_text(match_state.session_mode());
            let message_env = crate::app::input::messages::MessageEnv::from_parts(
                platform,
                renderer,
                diag,
                frontend.chrome.screen(),
                scroll_text,
                match_state.match_presentation.sidebar_layout_spec(),
                &match_state.match_diagnostics,
                &match_state.sim_runtime,
                match_state.match_presentation.house_color_map(),
                rules_source,
                shell_rules,
                settings,
            );
            let mut bus = crate::app::input::commands::CommandBus {
                sim_runtime: &mut match_state.sim_runtime,
                match_diagnostics: &match_state.match_diagnostics,
                live_network: match_state.live_network.as_ref(),
                messages: &mut match_state.messages,
                message_env,
            };
            crate::app::input::pause_menu::resume_internet_events(
                &mut match_state.session,
                &match_state.menus,
                &mut bus,
                &mut sounds,
            );
            play_ui_sounds(
                active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
            App::enter_in_game_menu_state(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                InGameMenuState::Closed,
            );
        }
        PauseMenuAction::OpenSurrender => {
            let outcome = crate::app::input::surrender::open_outcome(
                frontend.multiplayer_shell_runtime.lan_observer(),
                &match_state.sim_runtime,
            );
            App::apply_in_game_modal_outcome(
                platform,
                config,
                renderer,
                diag,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                outcome,
            );
        }
        PauseMenuAction::AbortConfirm => App::enter_in_game_menu_state(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            InGameMenuState::AbortConfirm,
        ),
        PauseMenuAction::OpenSavedGame(mode) => App::open_saved_game_browser(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            mode,
        ),
        PauseMenuAction::OpenControls => App::enter_in_game_menu_state(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            InGameMenuState::GameControls,
        ),
    }
}

pub(crate) fn close_pause_menu(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    apply_speed: bool,
) {
    let commit = if apply_speed {
        crate::app::input::pause_menu::on_close(
            &mut match_state.sim_runtime,
            &match_state.match_diagnostics,
            &mut match_state.live_network,
            &mut match_state.match_presentation,
            &mut match_state.menus,
            settings,
        )
    } else {
        crate::app::input::pause_menu::on_match_end(
            &mut match_state.sim_runtime,
            &match_state.match_diagnostics,
            &mut match_state.live_network,
            &mut match_state.match_presentation,
            &mut match_state.menus,
            settings,
        )
    };
    if let Some((dialog, opened)) = commit {
        App::commit_in_game_options_page(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            dialog,
            opened,
        );
    }
}

pub(crate) fn open_sound(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
) {
    if !audio.launcher_audio_available() {
        return;
    }
    App::enter_in_game_menu_state(
        platform,
        config,
        renderer,
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        persistence,
        settings,
        InGameMenuState::Sound,
    );
    crate::app::input::sound::install_dialog(&mut match_state.menus, audio, strings, settings);
}

pub(crate) fn open_diplomacy(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    request: crate::app::input::diplomacy::DiplomacyRequest,
) {
    if let Some(next) = crate::app::input::diplomacy::open_plan(
        &match_state.session,
        &match_state.sim_runtime,
        match_state.map_meta.source(),
        process_assets,
        strings,
        &mut match_state.menus,
        request,
    ) {
        App::enter_in_game_menu_state(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            next,
        );
    }
}

pub(crate) fn activate_abort(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    button: AbortButton,
) {
    let rules = active_rules(rules_source, shell_rules, match_state.sim_runtime.rules());
    if let Some(outcome) = crate::app::input::abort::activate(
        platform,
        renderer,
        frontend.chrome.screen(),
        &match_state.sim_runtime,
        &match_state.match_presentation,
        &match_state.menus,
        rules,
        settings,
        button,
    ) {
        App::apply_in_game_modal_outcome(
            platform,
            config,
            renderer,
            diag,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            outcome,
        );
    }
}

pub(crate) fn open_keyboard(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    parent: KeyboardParent,
) {
    if parent == KeyboardParent::GameControls {
        match_state.refresh_network_controller_keys();
        App::enter_in_game_menu_state(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            InGameMenuState::Keyboard,
        );
    }
    let rules = active_rules(rules_source, shell_rules, match_state.sim_runtime.rules());
    crate::app::input::keyboard::install(
        &platform.window,
        frontend.main_menu.keyboard_dialog_slot_mut(),
        rules,
        strings,
        parent,
        match parent {
            KeyboardParent::Launcher => crate::app::input::hotkeys::offline_controller_configured(),
            KeyboardParent::GameControls => match_state.input.controller_keys(),
        },
    );
    #[cfg(target_os = "horizon")]
    if !crate::app::input::controller::keyboard_present() {
        let (keyboard, controller) = frontend.main_menu.keyboard_and_controller_slots_mut();
        crate::app::input::controller::open(
            platform,
            config.game_config(),
            keyboard.as_mut(),
            controller,
        );
    }
}

/// The active-game shell and the pointer on it, measured before a page over
/// the running game borrows its own state.
fn in_game_surface(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    shell_rules: &ShellRules,
    settings: &RetailOptionsProfile,
) -> Option<InGameShellSurface> {
    crate::app::input::in_game_shell_layout::current_surface(
        platform,
        renderer,
        frontend.chrome.screen(),
        &match_state.sim_runtime,
        &match_state.input,
        &match_state.match_presentation,
        &match_state.menus,
        active_rules(
            frontend.chrome.rules_source(),
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        settings,
    )
}

/// Route one input to Keyboard Options and do what it asks.
pub(crate) fn keyboard_input(state: &mut AppState, input: KeyboardInput<'_>) {
    #[cfg(target_os = "horizon")]
    let (handled, close) = match input {
        KeyboardInput::Move => (state.frontend.main_menu.controller_dialog().is_some(), None),
        KeyboardInput::Button(button, pressed) => {
            let rules = active_rules(
                state.frontend.chrome.rules_source(),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            let (keyboard_dialog, controller_dialog) =
                state.frontend.main_menu.keyboard_and_controller_slots_mut();
            crate::app::input::controller::mouse(
                &state.platform,
                &state.config,
                &state.renderer,
                state.frontend.chrome.screen(),
                &state.shell_layout,
                keyboard_dialog,
                controller_dialog,
                state.frontend.shell_exit.is_some(),
                &state.match_state.sim_runtime,
                &state.match_state.input,
                &state.match_state.match_presentation,
                &state.match_state.menus,
                rules,
                &state.settings,
                button,
                pressed,
            )
        }
        KeyboardInput::Wheel(lines) => {
            if let Some(page) = state.frontend.main_menu.controller_dialog_mut() {
                page.scroll(lines);
                return;
            }
            (false, None)
        }
        KeyboardInput::Key(event) => {
            let (keyboard_dialog, controller_dialog) =
                state.frontend.main_menu.keyboard_and_controller_slots_mut();
            crate::app::input::controller::key(
                &state.platform,
                &state.config,
                keyboard_dialog,
                controller_dialog,
                event,
            )
        }
        KeyboardInput::Cancel | KeyboardInput::ControllerClose(_) => (false, None),
    };
    #[cfg(target_os = "horizon")]
    let input = match (handled, close) {
        (_, Some(request)) => KeyboardInput::ControllerClose(request),
        (true, None) => return,
        (false, None) => input,
    };
    let Some(parent) = state
        .frontend
        .main_menu
        .keyboard_dialog()
        .map(|dialog| dialog.parent)
    else {
        return;
    };
    let in_game = match parent {
        KeyboardParent::GameControls => in_game_surface(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.shell_rules,
            &state.settings,
        ),
        KeyboardParent::Launcher => None,
    };
    let surface = keyboard::surface(
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.shell_layout,
        parent,
        in_game,
        &state.match_state.input,
    );
    let output = keyboard::input(
        &state.config,
        state.frontend.main_menu.keyboard_dialog_slot_mut(),
        &mut state.match_state.input,
        &mut state.match_state.ui_modules,
        &state.process_assets,
        surface,
        state.platform.modifiers.live(),
        input,
    );
    if output.redraw {
        state.platform.window.request_redraw();
    }
    play_ui_sounds(
        active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        output.sounds,
    );
    match output.close {
        Some(KeyboardCloseRequest::SlideOutLauncher(exit)) => {
            App::leave_shell_dialog_then(
                state,
                ShellSlideKind::Keyboard,
                ShellExitThen::CloseKeyboard(exit),
            );
        }
        Some(KeyboardCloseRequest::CommitImmediate(exit)) => {
            ShellExitThen::CloseKeyboard(exit).run(state);
        }
        None => {}
    }
}

impl App {
    pub(super) fn saved_game_layout(
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
        mode: SavedSeedMode,
    ) -> Option<SavedSeedLayout> {
        crate::app::shell_saved_games::saved_game_layout(
            platform,
            renderer,
            frontend.chrome.screen(),
            &match_state.sim_runtime,
            &match_state.match_presentation,
            &match_state.menus,
            rules,
            settings,
            mode,
        )
    }

    pub(crate) fn open_saved_game_browser(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &mut MatchState,
        rules_source: RulesSource,
        shell_rules: &ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        settings: &mut RetailOptionsProfile,
        mode: SavedSeedMode,
    ) {
        let rules = active_rules(rules_source, shell_rules, match_state.sim_runtime.rules());
        if crate::app::shell_saved_games::open_in_game_browser(
            platform,
            renderer,
            frontend.chrome.screen(),
            match_state.session_mode(),
            &match_state.campaign_names,
            &match_state.sim_runtime,
            &match_state.match_presentation,
            &mut match_state.menus,
            rules,
            strings,
            &persistence.repository,
            settings,
            mode,
        ) {
            Self::enter_in_game_menu_state(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                InGameMenuState::SavedGame(mode),
            );
        }
    }

    pub(crate) fn finish_saved_game_load(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        saved_games: &mut SavedGamesPage,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &mut MatchState,
        rules_source: RulesSource,
        shell_rules: &ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        settings: &mut RetailOptionsProfile,
        path: &Path,
        result: Result<(), crate::app::persistence::PreparedLoadError>,
    ) {
        if crate::app::shell_saved_games::finish_saved_game_load(
            frontend.chrome.screen(),
            saved_games,
            &mut match_state.menus,
            strings,
            path,
            result,
        ) {
            Self::enter_in_game_menu_state(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                InGameMenuState::Closed,
            );
        }
    }

    /// Route one input to the open saved-game browser and do what it asks,
    /// in order.
    pub(crate) fn saved_game_input(state: &mut AppState, input: SavedGameInput<'_>) {
        let moved = matches!(input, SavedGameInput::InGamePointer(None));
        let place = saved_game_place(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.shell_layout,
            &state.match_state,
            &state.shell_rules,
            &state.settings,
        );
        let mut effects = VecDeque::from(shell_saved_games::input(
            ActiveBrowser::on(
                state.frontend.chrome.screen(),
                &mut state.saved_games,
                &mut state.match_state.menus,
            ),
            &place,
            &state.persistence.repository,
            &state.strings,
            input,
        ));
        while let Some(effect) = effects.pop_front() {
            match effect {
                SavedGameEffect::PlayCue(cue) => {
                    play_ui_sounds(
                        active_rules(
                            state.frontend.chrome.rules_source(),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        UiSound::from(cue).into(),
                    );
                }
                SavedGameEffect::SetMainMenuTitle(title) => {
                    state
                        .frontend
                        .chrome
                        .page_title_mut()
                        .set_text(&title, crate::util::time::Instant::now());
                }
                SavedGameEffect::RefreshMainMenuHover => {
                    if *state.frontend.chrome.screen() == GameScreen::MainMenu {
                        App::screen_pointer(state, ScreenPage::LoadSavedGame, None);
                    }
                }
                SavedGameEffect::OpenReplays => {
                    App::leave_shell_dialog_then(
                        state,
                        ShellSlideKind::LoadSavedGame,
                        ShellExitThen::OpenReplays,
                    );
                }
                SavedGameEffect::LeaveMainMenuLoadPage => {
                    App::leave_shell_dialog_then(
                        state,
                        ShellSlideKind::LoadSavedGame,
                        ShellExitThen::CloseLoadSavedGame,
                    );
                }
                SavedGameEffect::CloseInGameToMenu => {
                    let rules_source = state.frontend.chrome.rules_source();
                    App::enter_in_game_menu_state(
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
                        InGameMenuState::Menu,
                    );
                }
                SavedGameEffect::WriteSaveGame { path, description } => {
                    let result = crate::app::persistence::commands::save_game(
                        &state.platform,
                        &state.renderer,
                        state.frontend.chrome.screen(),
                        &mut state.match_state,
                        &state.persistence,
                        &state.settings,
                        &state.audio,
                        &state.diag,
                        &state.process_assets,
                        &description.display_text(),
                        path.as_deref(),
                    );
                    let result = result
                        .as_ref()
                        .map(|_| ())
                        .map_err(|error| error.to_string());
                    shell_saved_games::report_save_game_result(
                        ActiveBrowser::on(
                            state.frontend.chrome.screen(),
                            &mut state.saved_games,
                            &mut state.match_state.menus,
                        ),
                        &state.strings,
                        result.as_ref().map(|()| ()).map_err(String::as_str),
                    );
                }
                SavedGameEffect::Files(work) => {
                    let place = saved_game_place(
                        &state.platform,
                        &state.renderer,
                        &state.frontend,
                        &state.shell_layout,
                        &state.match_state,
                        &state.shell_rules,
                        &state.settings,
                    );
                    let session_mode = state.match_state.session_mode();
                    let follow = shell_saved_games::run_file_work(
                        ActiveBrowser::on(
                            state.frontend.chrome.screen(),
                            &mut state.saved_games,
                            &mut state.match_state.menus,
                        ),
                        &place,
                        session_mode,
                        &state.match_state.campaign_names,
                        &state.persistence.repository,
                        &state.strings,
                        work,
                    );
                    // What the work leads to comes before what was already waiting.
                    for effect in follow.into_iter().rev() {
                        effects.push_front(effect);
                    }
                }
                SavedGameEffect::RequestLoad(path) => {
                    crate::app::persistence::commands::request_saved_game_load(
                        &state.platform,
                        &mut state.persistence,
                        path,
                    );
                }
            }
        }
        if moved {
            shell_saved_games::update_in_game_browser(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &state.match_state.sim_runtime,
                &state.match_state.match_presentation,
                &mut state.match_state.menus,
                active_rules(
                    state.frontend.chrome.rules_source(),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                &state.settings,
            );
        }
    }
}

/// Where the open saved-game browser draws: Load Saved Game's page on the
/// main menu, or the active-game shell.
fn saved_game_place<'a>(
    platform: &PlatformState,
    renderer: &'a RendererState,
    frontend: &FrontendState,
    shell_layout: &'a ShellLayout,
    match_state: &MatchState,
    shell_rules: &ShellRules,
    settings: &RetailOptionsProfile,
) -> BrowserPlace<'a> {
    if *frontend.chrome.screen() == GameScreen::MainMenu {
        BrowserPlace::MainMenu {
            gpu: &renderer.gpu,
            shell_layout,
        }
    } else {
        BrowserPlace::InGame(in_game_surface(
            platform,
            renderer,
            frontend,
            match_state,
            shell_rules,
            settings,
        ))
    }
}
