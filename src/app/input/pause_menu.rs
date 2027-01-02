//! In-game pause menu input, Options page lifecycle, multiplayer shared-pause
//! controls, and online trackbar events (`Layer::Menus`).

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::input::commands::CommandBus;
use crate::app::input::in_game_shell_layout;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::messages::MessageCtx;
use crate::app::input::state::MatchInputState;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::scenario_pause::{held_session_mode, multiplayer_pause_reached};
use crate::app::match_runtime::session::{
    MatchSession, PauseEventLimiters, SessionMode, WallBucketTimer,
};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options::launcher::{
    launcher_options_from_state, launcher_options_labels,
};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{PresentationFrontend, PresentationMatchMut};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::state::PlatformWindow;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::net::live_commands::{LiveCommandSession, MultiplayerPauseStatus};
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::main_menu_dialogs::OptionsDialogState;
use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
use crate::ui::main_menu_dialogs::options::{
    Category, LauncherCheckboxId, LauncherOptionsEvent, LauncherOptionsPacked,
    LauncherParentResult, LauncherTrackbarId,
};
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::in_game_options_state::InGameOptionsState;
use crate::ui::shell::page::{PageCue, PageEvent};
use crate::ui::shell::pause_menu::{
    self, InternetSlider, PauseMenuButton, PauseMenuButtonState, PauseMenuButtonStates,
    PauseMenuLayout, PauseMenuTemplate, pause_menu_layout,
};
use crate::ui::skirmish_shell::SavedSeedMode;

/// Online in-game menu trackbar positions held between open and Resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InternetPauseControls {
    /// Trackbar values in [`InternetSlider`] order.
    pub positions: [i32; 2],
    /// The match may change while this local menu is open. Resume only
    /// sends changes the player made on the Internet controls.
    opened: [i32; 2],
}

impl InternetPauseControls {
    /// Initialize connection and speed trackbars from live match values.
    pub fn open(latency_fudge: i32, game_speed: i32) -> Self {
        let positions = [
            InternetSlider::Connection.range().set_up(3 - latency_fudge),
            InternetSlider::Speed.range().set_up(
                crate::ui::shell::game_speed::SpeedContext::Network.visual_position(game_speed),
            ),
        ];
        Self {
            positions,
            opened: positions,
        }
    }

    fn moved(&self, slider: InternetSlider) -> bool {
        self.positions[slider as usize] != self.opened[slider as usize]
    }

    /// Label key and fallback for the slider's right-hand value readout.
    pub fn value_caption(&self, slider: InternetSlider) -> (&'static str, &'static str) {
        slider.value_caption(self.positions[slider as usize])
    }

    fn set(&mut self, slider: InternetSlider, position: i32) -> bool {
        let stored = &mut self.positions[slider as usize];
        if *stored == position {
            return false;
        }
        *stored = position;
        true
    }
}

/// Options pages embedded on the in-game menu, rebuilt from the profile on open
/// and committed on close.
#[derive(Debug)]
pub struct InGameOptionsPage {
    pub dialog: OptionsDialogState,
    /// Control snapshot at open: only controls moved by the player commit.
    opened: LauncherOptionsPacked,
    /// Profile snapshot at open, compared against live writes on close.
    opened_profile: RetailOptionsProfile,
    /// Whether the Game Speed row was visible at open, and its initial position.
    game_speed_shown: bool,
    opened_speed_position: u8,
}

impl InGameOptionsPage {
    fn untouched(&self, profile: &RetailOptionsProfile) -> bool {
        self.dialog.pack() == self.opened && *profile == self.opened_profile
    }

    fn moved_speed_position(&self) -> Option<u8> {
        let position = self.dialog.trackbar_position(LauncherTrackbarId::GameSpeed);
        (self.game_speed_shown && position != self.opened_speed_position).then_some(position)
    }
}

/// Drained output from the embedded in-game Options page for the host shell to apply.
#[derive(Debug)]
pub struct OptionsPageOutput {
    pub cues: Vec<PageCue>,
    pub events: Vec<LauncherOptionsEvent>,
    pub refit: bool,
    pub child: Option<InGameMenuState>,
    pub edit_layout: bool,
}

impl OptionsPageOutput {
    /// Whether executing this output closes the in-game Options page.
    pub fn closes_page(&self) -> bool {
        self.child.is_some() || self.edit_layout
    }
}

/// Action requested by a pause-menu control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseMenuAction {
    Resume,
    SetCheatPanel(bool),
    SetViewerGifts(bool),
    AbortConfirm,
    OpenSurrender,
    OpenSavedGame(SavedSeedMode),
    OpenControls,
}

/// Host effects emitted by one pointer message on the in-game pause menu.
#[derive(Debug, Default)]
pub struct PauseMenuPointerEffects {
    pub options: Option<OptionsPageOutput>,
    pub menu_action: Option<PauseMenuAction>,
}

/// Fit the match frame and sidebar projection to updated display options.
pub fn refit_match(
    platform: &PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend_view: PresentationFrontend<'_>,
    match_mut: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
) {
    crate::app::renderer_state::sync_zoom_pass(platform, renderer, settings);
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        platform,
        renderer,
        diag,
        frontend_view,
        match_mut,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        settings,
    );
}

/// The template selected when the open in-game menu was created.
pub fn current_template(menus: &MatchMenusState) -> PauseMenuTemplate {
    menus.pause_menu_template()
}

fn select_template(session: &MatchSession, sim_runtime: &SimHost) -> PauseMenuTemplate {
    let mode = held_session_mode(session, sim_runtime.runtime().map(|rt| rt.simulation.session()));
    let local_defeated = sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.local_player_defeated());
    PauseMenuTemplate::select(
        mode.is_single_player(),
        mode == SessionMode::Wol,
        local_defeated,
    )
}

pub fn current_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    live_network: Option<&LiveCommandSession>,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<PauseMenuLayout> {
    let shell = in_game_shell_layout::current_in_game_shell_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
    )?;
    let mut layout = pause_menu_layout(
        shell.width,
        shell.height,
        shell.layout,
        shell.button_size,
        current_template(menus),
    );
    let category = menus.options_page().map(|page| page.dialog.category());
    if let Some(category) = category {
        layout.show_options_column();
        if category == Category::GameControls && live_network.is_none() {
            layout.show_offline_tools(
                shell.width,
                shell.height,
                menus.pause_cheat_menu().is_some(),
                menus.pause_menu_viewer_gifts(),
            );
        }
    } else if multiplayer_control(sim_runtime, live_network).is_some() {
        layout.enable_shared_pause();
    }
    if category == Some(Category::Gameplay) && !relay_match_speed(live_network) {
        layout.raise_internet_group();
    } else {
        layout.internet = None;
    }
    Some(layout)
}

/// Layout for the Options page displayed inside the open in-game menu.
pub fn options_page_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    live_network: Option<&LiveCommandSession>,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<LauncherOptionsLayout> {
    let page = menus.options_page()?;
    let shell = in_game_shell_layout::current_in_game_shell_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
    )?;
    let battle = crate::app::renderer_state::match_zoom_geometry(platform, &renderer.gpu, settings);
    let menu = current_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        live_network,
        menus,
        rules,
        settings,
    )?;
    let has_internet_controls =
        menu.template == PauseMenuTemplate::Internet && !relay_match_speed(live_network);
    Some(
        LauncherOptionsLayout::in_game_with_plan(
            (shell.width, shell.height),
            menu.page_column(),
            page.dialog.category(),
            menu.template,
            menu.internet.is_some() || has_internet_controls,
            page.game_speed_shown,
            (renderer.gpu.config().width, renderer.gpu.config().height),
            page.dialog.menu_plan(),
        )
        .with_battle_frame((battle.src_width, battle.src_height))
        .with_screen_density(platform.window.scale_factor()),
    )
}

/// Drain pending events from the embedded in-game Options page into plain data.
fn drain_options_page(menus: &mut MatchMenusState) -> Option<OptionsPageOutput> {
    let page = menus.options_page_mut()?;
    let output = page.dialog.drain_output();
    let edit_layout = output
        .events
        .contains(&LauncherOptionsEvent::EditLayoutRequested);
    let child = output
        .events
        .iter()
        .find_map(|event| match event {
            LauncherOptionsEvent::InGameKeyboardRequested => Some(InGameMenuState::Keyboard),
            LauncherOptionsEvent::InGameSoundRequested => Some(InGameMenuState::Sound),
            _ => None,
        })
        .or((output.result == Some(LauncherParentResult::Back)).then_some(InGameMenuState::Menu));
    let refit = output.events.iter().any(|event| {
        matches!(
            event,
            LauncherOptionsEvent::ZoomSelected(_)
                | LauncherOptionsEvent::SidebarSelected(_)
                | LauncherOptionsEvent::SidebarColumnsSelected(_)
                | LauncherOptionsEvent::LeftSupportPowerLayoutSelected(_)
                | LauncherOptionsEvent::LeftSupportPowerScaleSelected(_)
                | LauncherOptionsEvent::Toggled(
                    LauncherCheckboxId::OriginalShape
                        | LauncherCheckboxId::HdRadar
                        | LauncherCheckboxId::ExperimentalMaster
                        | LauncherCheckboxId::SidebarSixTabs
                        | LauncherCheckboxId::LeftSupportPowerBar
                        | LauncherCheckboxId::LeftSupportPowerNumbers,
                    _
                )
        )
    });
    Some(OptionsPageOutput {
        cues: output.cues,
        events: output.events,
        refit,
        child,
        edit_layout,
    })
}

/// Re-resolve captions on the embedded in-game Options page after a language change.
pub fn refresh_options_page_after_language(
    in_game_options: &InGameOptionsState,
    menus: &mut MatchMenusState,
    shell_route: ShellRoute,
    strings: &Strings,
) {
    let labels = launcher_options_labels(shell_route, strings);
    let choices = crate::i18n::choices();
    let selected = crate::i18n::selected_language();
    if let Some(page) = menus.options_page_mut() {
        page.dialog.set_labels(labels);
        page.dialog.set_languages(choices, selected);
        refresh_in_game_options_labels(in_game_options, &mut page.dialog, strings);
    }
}

/// Route a pointer message over the embedded Options page, returning
/// `(swallow_for_menu, drained_output)`.
fn options_page_pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    live_network: Option<&LiveCommandSession>,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
    pressed: Option<bool>,
) -> (bool, Option<OptionsPageOutput>) {
    let Some(layout) = options_page_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        live_network,
        menus,
        rules,
        settings,
    ) else {
        return (false, None);
    };
    let (x, y) = in_game_shell_layout::in_game_shell_cursor(
        platform,
        renderer,
        screen,
        input,
        presentation,
        settings,
    );
    let Some(page) = menus.options_page_mut() else {
        return (false, None);
    };
    let was_taken = page.dialog.shell_pointer_taken();
    match pressed {
        Some(true) => page.dialog.shell_mouse_down(x, y, &layout),
        Some(false) => page.dialog.shell_mouse_up(x, y, &layout),
        None => page.dialog.shell_mouse_move(x, y, &layout),
    }
    let output = drain_options_page(menus);
    let closes = output.as_ref().is_some_and(OptionsPageOutput::closes_page);
    (was_taken || closes, output)
}

/// Escape on a secondary Options column page returns to Game Controls.
pub fn back_from_options(menus: &mut MatchMenusState) -> bool {
    let Some(page) = menus.options_page_mut() else {
        return false;
    };
    if page.dialog.category() == Category::GameControls {
        return false;
    }
    page.dialog.select_category(Category::GameControls);
    true
}

/// Escape closes an open dropdown list on the Options page before anything else
/// sees it, returning the drained output when a list was closed.
pub fn close_options_list(menus: &mut MatchMenusState) -> Option<OptionsPageOutput> {
    let closed = menus
        .options_page_mut()
        .is_some_and(|page| page.dialog.shell_close_list());
    closed.then(|| drain_options_page(menus)).flatten()
}

#[derive(Debug, Clone, Copy)]
pub struct MultiplayerPauseControl {
    /// Localized i18n label key for the shared pause button.
    pub caption: &'static str,
    pub enabled: bool,
    /// Optional status notice key shown while the shared pause is active/pending.
    pub status: Option<&'static str>,
}

fn multiplayer_control_for(
    pause: MultiplayerPauseStatus,
    stopped_here: bool,
) -> Option<MultiplayerPauseControl> {
    pause.available.then(|| {
        let (caption, status) = if pause.pending {
            if pause.paused {
                ("VERA:Resuming", Some("VERA:ResumeRequested"))
            } else {
                ("VERA:Pausing", Some("VERA:PauseRequested"))
            }
        } else if pause.paused && !stopped_here {
            ("VERA:Pausing", Some("VERA:FinishingPause"))
        } else if pause.paused {
            ("VERA:ResumeAllPlayers", Some("VERA:PausedForAllPlayers"))
        } else {
            ("VERA:PauseAllPlayers", None)
        };
        MultiplayerPauseControl {
            caption,
            enabled: !pause.pending && (!pause.paused || stopped_here),
            status,
        }
    })
}

fn multiplayer_paused(sim_runtime: &SimHost, live_network: Option<&LiveCommandSession>) -> bool {
    live_network
        .and_then(|live| live.multiplayer_pause())
        .zip(sim_runtime.runtime())
        .is_some_and(|(pause, runtime)| {
            multiplayer_pause_reached(
                pause,
                runtime.simulation.session().binary_frame(),
                runtime.simulation.pending_network_wait(),
            )
        })
}

pub fn multiplayer_control(
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
) -> Option<MultiplayerPauseControl> {
    let pause = live_network?.multiplayer_pause()?;
    multiplayer_control_for(pause, multiplayer_paused(sim_runtime, live_network))
}

fn multiplayer_status_notice_for(
    pause: MultiplayerPauseStatus,
    stopped_here: bool,
) -> Option<&'static str> {
    if pause.available {
        return multiplayer_control_for(pause, stopped_here).and_then(|control| control.status);
    }
    pause.paused.then_some(if stopped_here {
        "VERA:PausedForAllPlayers"
    } else {
        "VERA:FinishingPause"
    })
}

/// Passive HUD notice key for the shared pause banner. Unlike
/// [`multiplayer_control`], live watchers still see stream pause notices even
/// though they cannot request pause or resume.
pub fn multiplayer_status_notice(
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
) -> Option<&'static str> {
    let pause = live_network?.multiplayer_pause()?;
    multiplayer_status_notice_for(pause, multiplayer_paused(sim_runtime, live_network))
}

/// Toggle the explicit relay shared pause; repeats while awaiting confirmation
/// are consumed without queueing a second toggle.
pub fn toggle_multiplayer_pause(
    window: &PlatformWindow,
    sim_runtime: &SimHost,
    live_network: &mut Option<LiveCommandSession>,
    match_ending: bool,
) -> bool {
    let Some(control) = multiplayer_control(sim_runtime, live_network.as_ref()) else {
        return false;
    };
    if control.enabled
        && let Some(pause) = live_network.as_ref().and_then(|live| live.multiplayer_pause())
    {
        request_multiplayer_pause(window, live_network, match_ending, !pause.paused);
    }
    true
}

fn request_multiplayer_pause(
    window: &PlatformWindow,
    live_network: &mut Option<LiveCommandSession>,
    match_ending: bool,
    paused: bool,
) -> bool {
    let sent = !match_ending
        && live_network
            .as_mut()
            .is_some_and(|live| live.request_multiplayer_pause(paused));
    if sent {
        window.request_redraw();
    }
    sent
}

fn chat_command_for(
    control: Option<MultiplayerPauseControl>,
    paused: bool,
    want: bool,
) -> (bool, Option<&'static str>) {
    match control {
        None => (false, Some("VERA:PauseNotAvailable")),
        Some(control) if !control.enabled || paused == want => (false, control.status),
        Some(_) if want => (true, Some("VERA:PauseRequested")),
        Some(_) => (true, Some("VERA:ResumeRequested")),
    }
}

/// Handle `/pause` (`want = true`) and `/resume` (`want = false`) chat commands.
pub fn chat_command(
    window: &PlatformWindow,
    sim_runtime: &SimHost,
    live_network: &mut Option<LiveCommandSession>,
    match_ending: bool,
    mut message_ctx: MessageCtx<'_>,
    sounds: &mut UiSounds,
    want: bool,
) {
    let paused = live_network
        .as_ref()
        .and_then(|live| live.multiplayer_pause())
        .is_some_and(|pause| pause.paused);
    let (ask, answer) = chat_command_for(
        multiplayer_control(sim_runtime, live_network.as_ref()),
        paused,
        want,
    );
    if let Some(label) = answer
        && (!ask || request_multiplayer_pause(window, live_network, match_ending, want))
    {
        crate::app::input::messages::post_chat_command_answer(
            &mut message_ctx,
            sounds,
            &crate::i18n::tr(label),
        );
    }
}

fn current_game_speed(sim_runtime: &SimHost) -> i32 {
    sim_runtime.runtime().map_or(0, |runtime| {
        runtime.simulation.session().game_options().game_speed
    })
}

fn in_game_options_labels(
    options: &InGameOptionsState,
    strings: &Strings,
) -> (String, Vec<String>) {
    let context = options.speed_context;
    let label = |key: &str, fallback: &str| strings.label(key, fallback);
    let speed_names = (0..=options.game_speed_fastest as i32)
        .map(|position| label(context.label_key(context.stored_speed(position)), ""))
        .collect();
    let speed_caption = label("GUI:GameSpeed", "Game Speed");
    (speed_caption, speed_names)
}

/// Re-resolve the open in-game Options dialog's Game Speed labels.
pub fn refresh_in_game_options_labels(
    options: &InGameOptionsState,
    dialog: &mut OptionsDialogState,
    strings: &Strings,
) {
    let (speed_caption, speed_names) = in_game_options_labels(options, strings);
    dialog.set_in_game_labels(speed_caption, speed_names);
}

/// The root menu needs no display or audio device enumeration. The online
/// sliders remain staged across visits to Game Controls until Resume.
pub fn on_open(session: &MatchSession, sim_runtime: &SimHost, menus: &mut MatchMenusState) {
    menus.set_pause_menu_template(select_template(session, sim_runtime));
    menus.set_internet_pause(InternetPauseControls::open(
        session.latency_fudge(),
        current_game_speed(sim_runtime),
    ));
}

/// Open Game Controls or restore the page that opened Keyboard or Themes.
pub fn open_controls(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    performance_overlay: &PerformanceOverlay,
    shell_route: ShellRoute,
    session: &MatchSession,
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    strings: &Strings,
    launcher_audio_available: bool,
    options_profile: &RetailOptionsProfile,
) {
    let plan = crate::app::persistence::play_profiles::menu_plan(
        config.game_config().map(|cfg| cfg.paths.settings_dir()),
        config.active_mod_profile(),
        options_profile,
    );
    let saved = menus
        .options_page_category()
        .unwrap_or(Category::GameControls);
    let has_internet_controls =
        current_template(menus) == PauseMenuTemplate::Internet && !relay_match_speed(live_network);
    let category = if plan.shows_battle(crate::util::play_profiles::BattleElement::SettingsTabs)
        || saved == Category::GameControls
        || (has_internet_controls && saved == Category::Gameplay)
        || (cfg!(target_os = "android") && saved == Category::Controls)
    {
        saved
    } else {
        Category::GameControls
    };
    let mode = held_session_mode(session, sim_runtime.runtime().map(|rt| rt.simulation.session()));
    let relay_speed = live_network.and_then(|live| live.match_speed());
    let world = sim_runtime.runtime().map(|runtime| &runtime.simulation);
    crate::app::input::in_game_options::on_open(
        presentation.in_game_options_mut(),
        world,
        mode,
        relay_speed,
    );
    let options = presentation.in_game_options();
    let game_speed_shown = !options.game_speed_hidden;
    let speed_position = u8::try_from(options.game_speed_position()).unwrap_or(0);
    let (speed_caption, speed_names) = in_game_options_labels(options, strings);
    let mut dialog = launcher_options_from_state(
        platform,
        performance_overlay,
        shell_route,
        strings,
        launcher_audio_available,
        options_profile,
        &[],
    );
    dialog.set_menu_plan(plan);
    dialog.set_in_game_controls(speed_caption, speed_names, speed_position);
    dialog.select_category(category);
    let opened = dialog.pack();
    let opened_profile = options_profile.clone();
    menus.set_options_page(Some(InGameOptionsPage {
        opened_speed_position: dialog.trackbar_position(LauncherTrackbarId::GameSpeed),
        dialog,
        opened,
        opened_profile,
        game_speed_shown,
    }));
}

/// Close the pause menu's embedded Options page, applying any Game Speed change
/// and returning `Some((dialog, opened))` when the host must commit and persist
/// the changed Options controls.
pub fn on_close(
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: &mut Option<LiveCommandSession>,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    settings: &mut RetailOptionsProfile,
) -> Option<(OptionsDialogState, LauncherOptionsPacked)> {
    close_page(
        sim_runtime,
        match_diagnostics,
        live_network,
        presentation,
        menus,
        settings,
        true,
    )
}

/// Close the pause menu's embedded Options page on match end or shutdown:
/// changed settings still commit, while a moved Game Speed is dropped.
pub fn on_match_end(
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: &mut Option<LiveCommandSession>,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    settings: &mut RetailOptionsProfile,
) -> Option<(OptionsDialogState, LauncherOptionsPacked)> {
    close_page(
        sim_runtime,
        match_diagnostics,
        live_network,
        presentation,
        menus,
        settings,
        false,
    )
}

fn close_page(
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: &mut Option<LiveCommandSession>,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    settings: &mut RetailOptionsProfile,
    apply_speed: bool,
) -> Option<(OptionsDialogState, LauncherOptionsPacked)> {
    let page = menus.take_options_page()?;
    menus.set_options_page_category(Some(page.dialog.category()));
    let context = presentation.in_game_options().speed_context;
    let speed = page
        .moved_speed_position()
        .filter(|_| apply_speed)
        .map(|position| context.stored_speed(i32::from(position)));
    let speed = match speed {
        Some(stored) if relay_match_speed(live_network.as_ref()) => {
            request_relay_speed(live_network, stored);
            None
        }
        speed => speed,
    };
    if let Some(stored) = speed {
        let options = presentation.in_game_options_mut();
        options.game_speed = u32::try_from(stored).unwrap_or(0);
        settings.choose_game_speed(stored);
        crate::app::input::in_game_options::apply_in_game_speed(
            sim_runtime,
            match_diagnostics,
            live_network.as_ref(),
            options,
        );
    }
    (speed.is_some() || !page.untouched(settings)).then_some((page.dialog, page.opened))
}

fn relay_match_speed(live_network: Option<&LiveCommandSession>) -> bool {
    live_network.is_some_and(|live| live.match_speed().is_some())
}

fn request_relay_speed(live_network: &mut Option<LiveCommandSession>, stored: i32) {
    let frames_per_second = crate::net::lockstep::frame_rate_for_game_speed(stored);
    let requested = live_network
        .as_mut()
        .is_some_and(|live| live.request_match_speed(frames_per_second));
    if !requested {
        log::info!("The relay takes no speed change to {frames_per_second} frames a second now");
    }
}

pub fn button_states(
    _platform: &PlatformState,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    live_network: Option<&LiveCommandSession>,
    menus: &MatchMenusState,
) -> PauseMenuButtonStates {
    let ui = presentation.dialog_ui();
    let template = current_template(menus);
    let has_saves = menus.pause_menu_has_saves();
    PauseMenuButton::ALL.map(|button| PauseMenuButtonState {
        pressed: super::dialog_page::pressed(ui, template.id(button)),
        highlighted: match button {
            PauseMenuButton::CheatMenu => menus.pause_cheat_menu() == Some(true),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            PauseMenuButton::ViewerGifts => _platform.dashboard_is_open(),
            _ => false,
        },
        enabled: if button == PauseMenuButton::CheatMenu {
            menus.pause_cheat_menu().is_some() && live_network.is_none()
        } else if button == PauseMenuButton::ViewerGifts {
            menus.pause_menu_viewer_gifts() && live_network.is_none()
        } else if button == PauseMenuButton::SharedPause {
            multiplayer_control(sim_runtime, live_network).is_some_and(|control| control.enabled)
        } else {
            has_saves || !matches!(button, PauseMenuButton::Load | PauseMenuButton::Delete)
        },
    })
}

/// Status-line help for the Options page: hovered control help, or the page's
/// default GPU-memory reminder when no control is under the pointer.
fn options_status_help(menus: &MatchMenusState) -> Option<&str> {
    let page = menus.options_page()?;
    page.dialog
        .shell_status_help()
        .or_else(|| page.dialog.category().gpu_risk_hint())
}

/// Status-line help key for the control currently under the pointer.
pub fn hovered_help<'a>(
    presentation: &'a MatchPresentationState,
    menus: &'a MatchMenusState,
) -> Option<&'a str> {
    if let Some(help) = options_status_help(menus) {
        return Some(help);
    }
    super::dialog_page::help(presentation.dialog_ui(), None)
}

fn sync_values(
    gui: &mut vera20k_gui::Gui,
    root: vera20k_gui::NodeId,
    layout: &PauseMenuLayout,
    states: &PauseMenuButtonStates,
    positions: [i32; 2],
) {
    use crate::ui::shell::page::set;
    use vera20k_gui::{Prop, Value};
    let template = layout.template;
    for button in PauseMenuButton::ALL
        .into_iter()
        .filter(|b| template.id(*b) != 0)
    {
        let (id, look) = (template.id(button), states[button as usize]);
        set(gui, root, id, Prop::Enabled, Value::Bool(look.enabled));
        if button.is_toggle() {
            // The caption and the square share one click target.
            let rect = layout.rect(id).unwrap_or_default();
            set(gui, root, id, Prop::HitRect, Value::Rect(rect));
            set(gui, root, id, Prop::Checked, Value::Bool(look.highlighted));
        }
    }
    for slider in InternetSlider::ALL {
        let position = Value::Int(positions[slider as usize]);
        set(gui, root, slider.id(), Prop::Pos, position);
    }
}

/// Synchronize the pause menu and embedded Options page nodes before painting.
pub fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &mut MatchPresentationState,
    live_network: Option<&LiveCommandSession>,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
    states: &PauseMenuButtonStates,
) -> Option<(PauseMenuLayout, Option<LauncherOptionsLayout>)> {
    let layout = current_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        live_network,
        menus,
        rules,
        settings,
    )?;
    let page_layout = options_page_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        live_network,
        menus,
        rules,
        settings,
    );
    if let (Some(page_layout), Some(page)) = (&page_layout, menus.options_page_mut()) {
        page.dialog.shell_sync(page_layout);
    }
    let template = layout.template;
    let positions = menus.internet_pause().positions;
    super::dialog_page::sync_dialog(
        presentation.dialog_ui_mut(),
        template.dialog(),
        || pause_menu::spec(template, positions),
        |id| layout.rect(id),
        |gui, root| sync_values(gui, root, &layout, states, positions),
    );
    Some((layout, page_layout))
}

/// Route one pointer message (`down`: `None` for move) on the pause menu and
/// embedded Options page, returning plain effects for the host shell.
pub fn pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &mut MatchPresentationState,
    live_network: &mut Option<LiveCommandSession>,
    match_ending: bool,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    down: Option<bool>,
) -> PauseMenuPointerEffects {
    let mut effects = PauseMenuPointerEffects::default();
    let Some(layout) = current_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        live_network.as_ref(),
        menus,
        rules,
        settings,
    ) else {
        return effects;
    };
    let (swallow, options_output) = options_page_pointer(
        platform,
        renderer,
        screen,
        sim_runtime,
        input,
        presentation,
        live_network.as_ref(),
        menus,
        rules,
        settings,
        down,
    );
    effects.options = options_output;
    if swallow {
        return effects;
    }
    let states = button_states(platform, sim_runtime, presentation, live_network.as_ref(), menus);
    let template = layout.template;
    let positions = menus.internet_pause().positions;
    let event = super::dialog_page::shell_event(
        platform,
        renderer,
        screen,
        input,
        presentation,
        settings,
        down,
    );
    let ui = presentation.dialog_ui_mut();
    let rect = |id| {
        let enabled = template
            .button(id)
            .is_none_or(|button| states[button as usize].enabled);
        layout.rect(id).filter(|_| enabled)
    };
    let events = super::dialog_page::route(
        ui,
        template.dialog(),
        || pause_menu::spec(template, positions),
        rect,
        |gui, root| sync_values(gui, root, &layout, &states, positions),
        event,
    );
    let mut sounds = UiSounds::default();
    let events = super::dialog_page::take_cues(&mut sounds, events);
    play_ui_sounds(rules, process_assets.audio_catalog(), &mut audio.sfx_player, sounds);
    for event in events {
        match event {
            PageEvent::Toggled(id, checked) => {
                effects.menu_action = match template.button(id) {
                    Some(PauseMenuButton::CheatMenu) => {
                        Some(PauseMenuAction::SetCheatPanel(checked))
                    }
                    Some(PauseMenuButton::ViewerGifts) => {
                        Some(PauseMenuAction::SetViewerGifts(checked))
                    }
                    _ => None,
                };
            }
            PageEvent::Activated(id) => {
                if let Some(button) = template.button(id)
                    && let Some(action) = activate(
                        &platform.window,
                        sim_runtime,
                        live_network,
                        match_ending,
                        button,
                    )
                {
                    effects.menu_action = Some(action);
                }
            }
            PageEvent::Slid {
                id,
                value,
                final_: false,
            } => {
                if let Some(slider) = InternetSlider::from_id(id)
                    && menus.internet_pause_mut().set(slider, value)
                {
                    play_ui_sounds(
                        rules,
                        process_assets.audio_catalog(),
                        &mut audio.sfx_player,
                        UiSound::GenericClick.into(),
                    );
                }
            }
            _ => {}
        }
    }
    effects
}

fn activate(
    window: &PlatformWindow,
    sim_runtime: &SimHost,
    live_network: &mut Option<LiveCommandSession>,
    match_ending: bool,
    button: PauseMenuButton,
) -> Option<PauseMenuAction> {
    match button {
        PauseMenuButton::GameControls => Some(PauseMenuAction::OpenControls),
        PauseMenuButton::CheatMenu | PauseMenuButton::ViewerGifts => None,
        PauseMenuButton::Resume => Some(PauseMenuAction::Resume),
        PauseMenuButton::Abort => {
            if sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.session().wol_tournament_game())
            {
                Some(PauseMenuAction::OpenSurrender)
            } else {
                Some(PauseMenuAction::AbortConfirm)
            }
        }
        PauseMenuButton::Load => Some(PauseMenuAction::OpenSavedGame(SavedSeedMode::Load)),
        PauseMenuButton::Save => Some(PauseMenuAction::OpenSavedGame(SavedSeedMode::Save)),
        PauseMenuButton::Delete => Some(PauseMenuAction::OpenSavedGame(SavedSeedMode::Delete)),
        PauseMenuButton::SharedPause => {
            toggle_multiplayer_pause(window, sim_runtime, live_network, match_ending);
            None
        }
    }
}

/// Events emitted when resuming from the online pause menu's trackbars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InternetResume {
    pub latency_fudge: Option<i32>,
    pub game_speed: Option<i32>,
}

/// Evaluate rate-limited latency and game-speed slider changes on Resume.
pub fn internet_resume(
    controls: &InternetPauseControls,
    latency_fudge: i32,
    game_speed: i32,
    limiters: &mut PauseEventLimiters,
    now_bucket: u32,
    relay_paced: bool,
) -> InternetResume {
    let mut out = InternetResume::default();
    if relay_paced {
        return out;
    }
    let fudge = 3 - controls.positions[InternetSlider::Connection as usize];
    if controls.moved(InternetSlider::Connection) && fudge != latency_fudge {
        if limiters.latency.remaining(now_bucket) == 0 {
            limiters.latency =
                WallBucketTimer::start(now_bucket, PauseEventLimiters::COOLDOWN_BUCKETS);
            out.latency_fudge = Some(fudge);
        } else {
            log::info!("Ignoring latency change to avoid congestion");
        }
    }
    let speed = crate::ui::shell::game_speed::SpeedContext::Network
        .stored_speed(controls.positions[InternetSlider::Speed as usize]);
    if controls.moved(InternetSlider::Speed) && speed != game_speed {
        if limiters.speed.remaining(now_bucket) == 0 {
            limiters.speed =
                WallBucketTimer::start(now_bucket, PauseEventLimiters::COOLDOWN_BUCKETS);
            out.game_speed = Some(speed);
        } else {
            log::info!("Ignoring speed change to avoid congestion");
        }
    }
    out
}

/// Schedule any rate-limited online pause-menu latency/speed commands on Resume.
pub fn resume_internet_events(
    session: &mut MatchSession,
    menus: &MatchMenusState,
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
) {
    let local_defeated = bus
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.local_player_defeated());
    let mode = held_session_mode(
        session,
        bus.sim_runtime.runtime().map(|rt| rt.simulation.session()),
    );
    if current_template(menus) != PauseMenuTemplate::Internet
        || mode != SessionMode::Wol
        || local_defeated
    {
        return;
    }
    let controls = *menus.internet_pause();
    let latency_fudge = session.latency_fudge();
    let game_speed = current_game_speed(bus.sim_runtime);
    let now_bucket = crate::app::match_runtime::frame_pacer::wall_clock_bucket();
    let relay_paced = bus
        .live_network
        .is_some_and(|live| live.relay_frames_per_second().is_some());
    let resume = internet_resume(
        &controls,
        latency_fudge,
        game_speed,
        session.pause_event_limiters_mut(),
        now_bucket,
        relay_paced,
    );
    let Some(owner) = crate::app::input::commands::preferred_local_owner(bus.sim_runtime) else {
        return;
    };
    if let Some(value) = resume.latency_fudge {
        bus.schedule(
            sounds,
            &owner,
            crate::sim::command::Command::SetLatencyFudge { value },
        );
    }
    if let Some(speed) = resume.game_speed {
        bus.schedule(
            sounds,
            &owner,
            crate::sim::command::Command::LiveGameSpeed { speed: speed as u8 },
        );
    }
}

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;

    #[test]
    fn offline_toggles_accept_the_caption_and_square_only_in_game_controls() {
        use crate::app::input::dialog_page::{event_at, route};
        use crate::ui::shell::controller::DialogController;
        use crate::ui::shell::in_game_shell::allied_fixture_layout;

        let template = PauseMenuTemplate::Offline;
        let menu = pause_menu_layout(800, 600, allied_fixture_layout(800, 600), [125, 25], template);
        let mut controls = menu;
        controls.show_options_column();
        controls.show_offline_tools(800, 600, true, true);
        let mut ui = DialogController::default();
        let mut states = [PauseMenuButtonState::default(); PauseMenuButton::ALL.len()];
        for button in [PauseMenuButton::CheatMenu, PauseMenuButton::ViewerGifts] {
            let id = template.id(button);
            let rect = controls.rect(id).unwrap();
            let y = rect.y + rect.h / 2;
            for (layout, x, expected) in [
                (&controls, rect.x + 38, Some(true)),
                (&controls, rect.x + 8, Some(false)),
                (&menu, rect.x + 8, None),
            ] {
                for down in [true, false] {
                    let events = route(
                        &mut ui,
                        template.dialog(),
                        || pause_menu::spec(template, [0; 2]),
                        |id| layout.rect(id),
                        |gui, root| sync_values(gui, root, layout, &states, [0; 2]),
                        event_at(x, y, Some(down)),
                    );
                    if let Some(on) = expected.filter(|_| down) {
                        assert_eq!(
                            events,
                            [PageEvent::Cue(PageCue::Checkbox), PageEvent::Toggled(id, on)]
                        );
                        states[button as usize].highlighted = on;
                    } else {
                        assert!(
                            events.is_empty(),
                            "unexpected action for {button:?}: {events:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn only_a_moved_control_or_live_change_commits_the_page() {
        use crate::ui::main_menu_dialogs::options::{
            LauncherCheckboxId, LauncherOptionsLabels, LauncherTrackbarId,
        };
        let profile = RetailOptionsProfile::default();
        let dialog = crate::app::persistence::options::launcher::launcher_dialog_from_profile(
            &profile,
            LauncherOptionsLabels::resolve(&|_| None),
            false,
            false,
            true,
            Vec::new(),
        );
        let opened = dialog.pack();
        let mut page = InGameOptionsPage {
            dialog,
            opened,
            opened_profile: profile.clone(),
            game_speed_shown: true,
            opened_speed_position: 0,
        };
        assert!(page.untouched(&profile));
        assert_eq!(page.moved_speed_position(), None);

        page.dialog
            .set_in_game_controls(String::new(), Vec::new(), 6);
        assert_eq!(page.moved_speed_position(), Some(6));
        page.game_speed_shown = false;
        assert_eq!(page.moved_speed_position(), None);
        page.game_speed_shown = true;
        page.dialog
            .set_in_game_controls(String::new(), Vec::new(), 0);

        page.dialog.select_category(Category::Display);
        assert!(page.untouched(&profile), "a page only shows other controls");

        let mut live = profile.clone();
        live.tick_box(LauncherCheckboxId::ShiftQueue, !profile.shift_queue());
        assert!(!page.untouched(&live), "a list or box that applies at once");

        let row = |row| crate::ui::shell::geom::RectPx::new(653, 227 + row * 25, 125, 25);
        let column: Vec<_> = (0..8).map(row).collect();
        let layout = LauncherOptionsLayout::in_game(
            (800, 600),
            &column,
            Category::Display,
            PauseMenuTemplate::Offline,
            false,
            true,
            (800, 600),
        );
        let detail = layout
            .trackbar_rect(LauncherTrackbarId::Detail)
            .expect("Visual Details is on this page");
        let (x, y) = (detail.x + 5, detail.y + detail.h - 3);
        page.dialog.shell_mouse_down(x, y, &layout);
        page.dialog.shell_mouse_up(x, y, &layout);
        assert!(!page.untouched(&profile), "a control the close commits");
    }

    #[test]
    fn gpu_hint_is_the_status_fallback_behind_control_help() {
        use crate::ui::main_menu_dialogs::options::{LauncherOptionsLabels, LauncherTrackbarId};
        let make_page = |category: Category| {
            let profile = RetailOptionsProfile::default();
            let mut dialog =
                crate::app::persistence::options::launcher::launcher_dialog_from_profile(
                    &profile,
                    LauncherOptionsLabels::resolve(&|_| None),
                    false,
                    false,
                    true,
                    Vec::new(),
                );
            dialog.select_category(category);
            let opened = dialog.pack();
            InGameOptionsPage {
                dialog,
                opened,
                opened_profile: profile,
                game_speed_shown: true,
                opened_speed_position: 0,
            }
        };

        let mut menus = MatchMenusState::default();
        menus.set_options_page(Some(make_page(Category::Display)));
        assert_eq!(
            options_status_help(&menus),
            Some("VERA:GpuMemoryRiskHintHelp")
        );

        menus
            .options_page_mut()
            .expect("page open")
            .dialog
            .select_category(Category::Gameplay);
        assert_eq!(options_status_help(&menus), None);

        let mut page = make_page(Category::Display);
        let row = |row| crate::ui::shell::geom::RectPx::new(653, 227 + row * 25, 125, 25);
        let column: Vec<_> = (0..8).map(row).collect();
        let layout = LauncherOptionsLayout::in_game(
            (800, 600),
            &column,
            Category::Display,
            PauseMenuTemplate::Offline,
            false,
            true,
            (800, 600),
        );
        let detail = layout
            .trackbar_rect(LauncherTrackbarId::Detail)
            .expect("Visual Details is on this page");
        page.dialog
            .shell_mouse_move(detail.x + 5, detail.y + detail.h - 3, &layout);
        menus.set_options_page(Some(page));
        assert_eq!(options_status_help(&menus), Some("STT:MainOptSliderVisual"));
    }

    #[test]
    fn shared_pause_control_waits_for_confirmation_and_remains_resumable() {
        let mut pause = MultiplayerPauseStatus {
            available: true,
            paused: false,
            frame: 42,
            epoch: 0,
            pending: false,
        };
        let running = multiplayer_control_for(pause, false).unwrap();
        assert!(running.enabled);
        assert_eq!(running.caption, "VERA:PauseAllPlayers");
        pause.pending = true;
        assert!(!multiplayer_control_for(pause, false).unwrap().enabled);
        pause.paused = true;
        pause.pending = false;
        assert!(!multiplayer_control_for(pause, false).unwrap().enabled);
        let stopped = multiplayer_control_for(pause, true).unwrap();
        assert!(stopped.enabled);
        assert_eq!(stopped.caption, "VERA:ResumeAllPlayers");
        pause.pending = true;
        assert_eq!(
            multiplayer_control_for(pause, true).unwrap().caption,
            "VERA:Resuming"
        );
        pause.available = false;
        assert!(multiplayer_control_for(pause, true).is_none());
        pause.pending = false;
        assert_eq!(
            multiplayer_status_notice_for(pause, false),
            Some("VERA:FinishingPause")
        );
        assert_eq!(
            multiplayer_status_notice_for(pause, true),
            Some("VERA:PausedForAllPlayers")
        );
        pause.paused = false;
        assert_eq!(multiplayer_status_notice_for(pause, true), None);
    }

    #[test]
    fn chat_pause_commands_ask_only_for_a_change_the_control_allows() {
        let mut pause = MultiplayerPauseStatus {
            available: true,
            ..Default::default()
        };
        let running = multiplayer_control_for(pause, false);
        assert_eq!(
            chat_command_for(running, false, true),
            (true, Some("VERA:PauseRequested"))
        );
        assert_eq!(chat_command_for(running, false, false), (false, None));
        pause.paused = true;
        let stopped = multiplayer_control_for(pause, true);
        assert_eq!(
            chat_command_for(stopped, true, false),
            (true, Some("VERA:ResumeRequested"))
        );
        assert_eq!(
            chat_command_for(stopped, true, true),
            (false, Some("VERA:PausedForAllPlayers"))
        );
        assert_eq!(
            chat_command_for(multiplayer_control_for(pause, false), true, false),
            (false, Some("VERA:FinishingPause"))
        );
        assert_eq!(
            chat_command_for(None, false, true),
            (false, Some("VERA:PauseNotAvailable"))
        );
    }

    #[test]
    fn ff_init_projects_latency_and_speed_onto_the_trackbars() {
        let controls = InternetPauseControls::open(1, 3);
        assert_eq!(controls.positions, [2, 3]);
        assert_eq!(
            controls.value_caption(InternetSlider::Connection).0,
            "TXT_GOOD_CONNECTION"
        );
        assert_eq!(
            controls.value_caption(InternetSlider::Speed).0,
            "TXT_MEDIUM"
        );
        assert_eq!(InternetPauseControls::open(5, 9).positions, [0, 0]);
    }

    #[test]
    fn a_changed_position_updates_the_right_static() {
        let mut controls = InternetPauseControls::open(1, 3);
        assert!(!controls.set(InternetSlider::Speed, 3));
        assert!(controls.set(InternetSlider::Speed, 7));
        assert_eq!(
            controls.value_caption(InternetSlider::Speed).0,
            "VERA:GameSpeed90"
        );
        assert!(controls.set(InternetSlider::Connection, 0));
        assert_eq!(
            controls.value_caption(InternetSlider::Connection).0,
            "TXT_WORST_CONNECTION"
        );
    }

    #[test]
    fn resume_does_not_restore_stale_values_from_unedited_internet_sliders() {
        let mut controls = InternetPauseControls::open(1, 3);
        let mut limiters = PauseEventLimiters::default();
        assert_eq!(
            internet_resume(&controls, 2, 1, &mut limiters, 100, false),
            InternetResume::default()
        );
        controls.set(InternetSlider::Connection, 3);
        assert_eq!(
            internet_resume(&controls, 2, 1, &mut limiters, 100, false),
            InternetResume {
                latency_fudge: Some(0),
                game_speed: None
            }
        );
    }

    #[test]
    fn resume_rate_limits_each_event_for_900_buckets() {
        let mut limiters = PauseEventLimiters::default();
        let mut controls = InternetPauseControls::open(1, 3);
        assert_eq!(
            internet_resume(&controls, 1, 3, &mut limiters, 100, false),
            InternetResume::default()
        );
        controls.set(InternetSlider::Connection, 3);
        controls.set(InternetSlider::Speed, 5);
        assert_eq!(
            internet_resume(&controls, 1, 3, &mut limiters, 100, false),
            InternetResume {
                latency_fudge: Some(0),
                game_speed: Some(1),
            }
        );
        assert_eq!(
            internet_resume(&controls, 2, 4, &mut limiters, 999, false),
            InternetResume::default()
        );
        assert_eq!(
            internet_resume(&controls, 2, 4, &mut limiters, 1000, false),
            InternetResume {
                latency_fudge: Some(0),
                game_speed: Some(1),
            }
        );
    }

    #[test]
    fn a_relay_paced_match_sends_neither_slider_event() {
        let mut limiters = PauseEventLimiters::default();
        let mut controls = InternetPauseControls::open(1, 3);
        controls.set(InternetSlider::Connection, 3);
        controls.set(InternetSlider::Speed, 5);
        assert_eq!(
            internet_resume(&controls, 1, 3, &mut limiters, 100, true),
            InternetResume::default()
        );
        assert_eq!(
            internet_resume(&controls, 1, 3, &mut limiters, 101, false),
            InternetResume {
                latency_fudge: Some(0),
                game_speed: Some(1),
            }
        );
    }
}
