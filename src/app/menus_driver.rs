//! Host shell (`Layer::Entry`) driver for `Layer::Menus` dialogs.
//!
//! Dispatches events to the narrow, plain-data `Layer::Menus` handlers and
//! applies their returned effects (modal transitions, shell slide-outs,
//! options commits, save/load persistence, and WOL chat notices) against the
//! root `App` owners.

use std::path::{Path, PathBuf};

use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::KeyCode;

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::pause_menu::{OptionsPageOutput, PauseMenuAction};
use crate::app::input::precedence::ScreenPage;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_rules::{RulesSource, ShellRules, active_rules};
use crate::app::shell_saved_games::SavedGameEffect;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::app::{App, AppState, PlatformState};
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::abort::AbortButton;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::keyboard::KeyboardParent;
use crate::ui::shell::saved_file_input::BrowserInputResult;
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
    );
}

pub(crate) fn apply_keyboard_close(
    state: &mut AppState,
    request: crate::app::input::keyboard::KeyboardCloseRequest,
) {
    use crate::app::input::keyboard::KeyboardCloseRequest;
    match request {
        KeyboardCloseRequest::SlideOutLauncher(exit) => {
            App::leave_shell_dialog(
                state,
                crate::app::frontend::shell_transition::ShellSlideKind::Keyboard,
                move |state| commit_keyboard_close(state, exit),
            );
        }
        KeyboardCloseRequest::CommitImmediate(exit) => commit_keyboard_close(state, exit),
    }
}

pub(crate) fn commit_keyboard_close(
    state: &mut AppState,
    exit: crate::app::input::keyboard::KeyboardExit,
) {
    let Some(parent) = crate::app::input::keyboard::commit_close(
        &state.platform.window,
        &state.config,
        state.frontend.main_menu.keyboard_dialog_slot_mut(),
        &mut state.match_state.input,
        &mut state.match_state.ui_modules,
        &state.process_assets,
        exit,
    ) else {
        return;
    };
    let rules_source = RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen());
    match parent {
        KeyboardParent::Launcher => crate::app::shell_main_menu::open_launcher_options_dialog(
            &state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
            &state.process_assets,
            &state.strings,
            &state.audio,
            &state.settings,
        ),
        KeyboardParent::GameControls => App::enter_in_game_menu_state(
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
            InGameMenuState::GameControls,
        ),
    }
}

pub(crate) fn keyboard_cursor_moved(state: &mut AppState) {
    let rules = active_rules(
        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    if let Some(close) = crate::app::input::keyboard::cursor_moved(
        &state.platform,
        &state.config,
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.shell_layout,
        state.frontend.main_menu.keyboard_dialog_slot_mut(),
        &state.match_state.sim_runtime,
        &mut state.match_state.input,
        &state.match_state.match_presentation,
        &state.match_state.menus,
        &mut state.match_state.ui_modules,
        rules,
        &state.process_assets,
        &mut state.audio,
        &state.settings,
    ) {
        apply_keyboard_close(state, close);
    }
}

pub(crate) fn keyboard_mouse(state: &mut AppState, button: MouseButton, pressed: bool) {
    let rules = active_rules(
        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    if let Some(close) = crate::app::input::keyboard::mouse(
        &state.platform,
        &state.config,
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.shell_layout,
        state.frontend.main_menu.keyboard_dialog_slot_mut(),
        &state.match_state.sim_runtime,
        &mut state.match_state.input,
        &state.match_state.match_presentation,
        &state.match_state.menus,
        &mut state.match_state.ui_modules,
        rules,
        &state.process_assets,
        &mut state.audio,
        &state.settings,
        button,
        pressed,
    ) {
        apply_keyboard_close(state, close);
    }
}

pub(crate) fn keyboard_wheel(state: &mut AppState, lines: f32) {
    let rules = active_rules(
        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    if let Some(close) = crate::app::input::keyboard::wheel(
        &state.platform,
        &state.config,
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.shell_layout,
        state.frontend.main_menu.keyboard_dialog_slot_mut(),
        &state.match_state.sim_runtime,
        &mut state.match_state.input,
        &state.match_state.match_presentation,
        &state.match_state.menus,
        &mut state.match_state.ui_modules,
        rules,
        &state.process_assets,
        &mut state.audio,
        &state.settings,
        lines,
    ) {
        apply_keyboard_close(state, close);
    }
}

pub(crate) fn keyboard_key(state: &mut AppState, event: &KeyEvent) {
    let rules = active_rules(
        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    if let Some(close) = crate::app::input::keyboard::key(
        &state.platform,
        &state.config,
        state.frontend.main_menu.keyboard_dialog_slot_mut(),
        &mut state.match_state.input,
        &mut state.match_state.ui_modules,
        rules,
        &state.process_assets,
        &mut state.audio,
        event,
    ) {
        apply_keyboard_close(state, close);
    }
}

#[cfg(target_os = "android")]
pub(crate) fn keyboard_cancel(state: &mut AppState) {
    let req = crate::app::input::keyboard::plan_close(
        state.frontend.main_menu.keyboard_dialog(),
        crate::app::input::keyboard::KeyboardExit::Cancel,
    );
    apply_keyboard_close(state, req);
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

    #[cfg(target_os = "android")]
    pub(super) fn close_saved_game_browser(state: &mut AppState) {
        let rules = active_rules(
            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let effects = crate::app::shell_saved_games::close_saved_game_browser(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.shell_layout,
            state.match_state.session_mode(),
            &state.match_state.campaign_names,
            &state.match_state.sim_runtime,
            &state.match_state.match_presentation,
            &mut state.saved_games,
            &mut state.match_state.menus,
            &state.persistence.repository,
            rules,
            &state.strings,
            &state.settings,
        );
        apply_saved_game_effects(state, effects);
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

    pub(super) fn apply_saved_game_input(
        state: &mut AppState,
        results: Vec<BrowserInputResult<PathBuf>>,
    ) {
        let rules = active_rules(
            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let effects = crate::app::shell_saved_games::apply_saved_game_input(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.shell_layout,
            state.match_state.session_mode(),
            &state.match_state.campaign_names,
            &state.match_state.sim_runtime,
            &state.match_state.match_presentation,
            &mut state.saved_games,
            &mut state.match_state.menus,
            &state.persistence.repository,
            rules,
            &state.strings,
            &state.settings,
            results,
        );
        apply_saved_game_effects(state, effects);
    }

    pub(crate) fn saved_game_key(state: &mut AppState, code: Option<KeyCode>, text: Option<&str>) {
        let rules = active_rules(
            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let effects = crate::app::shell_saved_games::saved_game_key(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.shell_layout,
            state.match_state.session_mode(),
            &state.match_state.campaign_names,
            &state.match_state.sim_runtime,
            &state.match_state.match_presentation,
            &mut state.saved_games,
            &mut state.match_state.menus,
            &state.persistence.repository,
            rules,
            &state.strings,
            &state.settings,
            code,
            text,
        );
        apply_saved_game_effects(state, effects);
    }

    pub(crate) fn saved_game_mouse(state: &mut AppState, pressed: bool) {
        saved_game_pointer(state, Some(pressed));
    }

    pub(crate) fn update_saved_game_browser(state: &mut AppState, pointer_moved: bool) {
        if pointer_moved {
            saved_game_pointer(state, None);
        }
        let rules = active_rules(
            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        crate::app::shell_saved_games::update_in_game_browser(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.match_state.sim_runtime,
            &state.match_state.match_presentation,
            &mut state.match_state.menus,
            rules,
            &state.settings,
        );
    }
}

fn saved_game_pointer(state: &mut AppState, down: Option<bool>) {
    let rules = active_rules(
        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let effects = crate::app::shell_saved_games::saved_game_pointer(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.shell_layout,
        state.match_state.session_mode(),
        &state.match_state.campaign_names,
        &state.match_state.sim_runtime,
        &state.match_state.input,
        &state.match_state.match_presentation,
        &mut state.saved_games,
        &mut state.match_state.menus,
        &state.persistence.repository,
        rules,
        &state.strings,
        &state.settings,
        down,
    );
    apply_saved_game_effects(state, effects);
}

fn apply_saved_game_effects(state: &mut AppState, effects: Vec<SavedGameEffect>) {
    for effect in effects {
        match effect {
            SavedGameEffect::PlayCue(cue) => {
                play_ui_sounds(
                    active_rules(
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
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
                    .chrome.page_title_mut()
                    .set_text(&title, crate::util::time::Instant::now());
            }
            SavedGameEffect::RefreshMainMenuHover => {
                if *state.frontend.chrome.screen() == GameScreen::MainMenu {
                    App::screen_pointer(state, ScreenPage::LoadSavedGame, None);
                }
            }
            SavedGameEffect::OpenReplays | SavedGameEffect::LeaveMainMenuLoadPage => {
                let slide = crate::app::frontend::shell_transition::ShellSlideKind::LoadSavedGame;
                let open_replays = matches!(effect, SavedGameEffect::OpenReplays);
                App::leave_shell_dialog(state, slide, move |state| {
                    if open_replays {
                        crate::app::shell_movies_credits::open_replays(
                            &state.renderer,
                            &state.shell_layout,
                            &mut state.frontend.chrome,
                            &mut state.frontend.main_menu,
                            &mut state.frontend.replays,
                            &mut state.dialogs,
                        );
                    } else {
                        crate::app::shell_load_saved_game::commit_load_saved_game_back(
                            &mut state.saved_games,
                            &mut state.frontend.chrome,
                            &mut state.frontend.main_menu,
                            &mut state.dialogs,
                            &state.persistence.repository,
                        );
                    }
                });
            }
            SavedGameEffect::CloseInGameToMenu => {
                let rules_source =
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen());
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
                let result_msg = result.as_ref().map(|_| ()).map_err(|e| e.to_string());
                crate::app::shell_saved_games::report_save_game_result(
                    state.frontend.chrome.screen(),
                    &mut state.saved_games,
                    &mut state.match_state.menus,
                    &state.strings,
                    result_msg.as_ref().map(|()| ()).map_err(String::as_str),
                );
            }
            SavedGameEffect::ConvertSaveGame {
                source,
                description,
                target_path,
            } => {
                let result = state.persistence.repository.migrate_to_slot(
                    &source,
                    &description.display_text(),
                    target_path.as_deref(),
                );
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let follow = crate::app::shell_saved_games::report_convert_save_result(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.shell_layout,
                    state.match_state.session_mode(),
                    &state.match_state.campaign_names,
                    &state.match_state.sim_runtime,
                    &state.match_state.match_presentation,
                    &mut state.saved_games,
                    &mut state.match_state.menus,
                    &state.persistence.repository,
                    rules,
                    &state.strings,
                    &state.settings,
                    &source,
                    result,
                );
                apply_saved_game_effects(state, follow);
            }
            SavedGameEffect::DeleteSaveGame { file_name } => {
                let result = state.persistence.repository.delete(&file_name);
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let follow = crate::app::shell_saved_games::report_delete_save_result(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.shell_layout,
                    state.match_state.session_mode(),
                    &state.match_state.campaign_names,
                    &state.match_state.sim_runtime,
                    &state.match_state.match_presentation,
                    &mut state.saved_games,
                    &mut state.match_state.menus,
                    &state.persistence.repository,
                    rules,
                    &state.strings,
                    &state.settings,
                    &file_name,
                    result,
                );
                apply_saved_game_effects(state, follow);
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
}
