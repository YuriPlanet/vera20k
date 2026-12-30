//! Entry-layer shell orchestration: route transitions, deferred shell exits,
//! movie continuations, campaign/replay launches, language reloads, and
//! launcher options / message-box dispatch.

use anyhow::Context as _;

use super::*;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::credits_roll::CreditsReturn;
use crate::app::frontend::frontend_owners::{ShellMessageBox, ShellMessageBoxPurpose as Purpose};
use crate::app::frontend::fullscreen_movie::{FullscreenMovie, MoviePlayer, movie_stem};
use crate::app::frontend::menu_page_render::FamilyPage;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellSlideKind;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::frontend::shell_transition;
use crate::app::frontend::state::FrontendState;
use crate::app::input::precedence::ScreenPage;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::movie_playback::MovieActivity;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_campaign::{CampaignAction, CampaignSelection};
use crate::app::shell_main_menu::{CampaignScoreAction, ScoreShellAction};
use crate::app::shell_mods::ModsAction;
use crate::app::shell_movies_credits::{CreditsReturnAction, MovieListAction, ReplaysAction};
use crate::app::shell_random_map::RandomMapLeave;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_skirmish::{ChooseMapLeave, SkirmishLeave};
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::ui::main_menu_dialogs::options::LauncherParentResult;
use crate::ui::movies_credits_shell::MovieCatalog;
use crate::ui::shell::controller::{DialogController, gui_input};
use crate::ui::shell::keyboard::KeyboardParent;
use crate::ui::shell::page::PageCue;
use crate::util::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{KeyCode, PhysicalKey};

mod exit;
pub(crate) use exit::ShellExitThen;

/// The continuation owned by fullscreen movie playback: what the movie player
/// hands back when the clip ends.
pub(crate) enum MovieReturn {
    /// Startup presents the splash screen next.
    StartupLogo,
    /// Startup draws the empty shell backdrop next; the main menu follows.
    StartupIntro,
    /// Sneak Peeks returns to Movies & Credits.
    MoviesAndCredits,
    /// Movie list playback reopens the movie list.
    MovieList,
    /// Campaign startup continues into map loading after the Intro/Brief clip.
    CampaignStart(Box<crate::app::loading::pump::LoadingRequest>),
    /// Post-load campaign action movie transitions into tactical play.
    CampaignLoaded(Box<crate::app::loading::init::MapLoadResult>),
    /// Triggered in-game fullscreen movie returns to the active tactical world.
    RunningScenario,
    /// Campaign victory movie resumes the staged scenario exit destination.
    CampaignResult(Box<crate::app::match_runtime::scenario_exit::ScenarioExitDestination>),
    /// Post-score / pre-map-select / final victory movie continues the victory chain.
    CampaignVictory(Box<crate::app::campaign_victory::CampaignVictory>),
    /// Defeat movie returns to the empty backdrop and replay prompt.
    CampaignDefeat(Box<crate::app::campaign_defeat::CampaignDefeat>),
}

impl MovieReturn {
    /// How the clip responds to window focus changes: shell clips behave like
    /// out-of-match movies, while campaign and trigger clips follow the match
    /// session mode.
    pub(crate) fn activity(&self, platform: &PlatformState, session: SessionMode) -> MovieActivity {
        match self {
            Self::StartupLogo | Self::StartupIntro | Self::MoviesAndCredits | Self::MovieList => {
                platform.focus.movie_activity(None)
            }
            _ => platform.focus.movie_activity(Some(session)),
        }
    }
}

/// A step of the fullscreen movie ([`App::fullscreen_movie`]).
pub(crate) enum MovieStep<'a> {
    /// Play the named movie, then return where it says.
    Start(&'a str, MovieReturn),
    /// End the movie now.
    Finish,
    /// Run the movie's frame.
    Advance,
}

/// A step of the credits roll ([`App::credits_roll`]).
pub(crate) enum CreditsStep {
    Start(CreditsReturn),
    Advance,
}

/// Plays movie `stem` over the shell. What it returns to at once: the
/// caller's return when the movie is not installed or cannot be read, and
/// nothing once it plays or when a running scenario has no screen for it.
fn play_movie(
    platform: &PlatformState,
    renderer: &RendererState,
    chrome: &mut crate::app::frontend::shell_chrome::ShellChromeOwner,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    movie_player: &mut MoviePlayer<MovieReturn>,
    stem: &str,
    return_to: MovieReturn,
) -> Option<MovieReturn> {
    let running_scenario = matches!(&return_to, MovieReturn::RunningScenario);
    if running_scenario && renderer.gpu.device_lost().is_some() {
        return None;
    }
    if running_scenario
        && match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| !runtime.simulation.session().uses_campaign_world())
    {
        return None;
    }
    let file_name = format!("{stem}.BIK");
    let resolved = process_assets
        .manager()
        .and_then(|assets| crate::assets::movie_media::open_movie(assets, &file_name));
    let Some(media) = resolved else {
        log::info!(
            target: "vera20k::app::shell_movies_credits",
            "Play_Movie: {file_name} is not installed"
        );
        return Some(return_to);
    };
    let surface = match media.and_then(|(media, source)| {
        crate::render::bink_movie::BinkMovieSurface::from_media(
            &renderer.gpu,
            &renderer.batch_renderer,
            media,
            source,
            false,
            wgpu::FilterMode::Linear,
        )
    }) {
        Ok(surface) => surface,
        Err(err) => {
            log::warn!(
                target: "vera20k::app::shell_movies_credits",
                "Bink Error: {file_name}: {err:#}"
            );
            return Some(return_to);
        }
    };
    let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    audio.set_movie_audio_held(true, wall_ms);
    audio.set_movie_sounds_suspended(true, wall_ms);
    let voice_volume = (settings.voice_volume()).clamp(0.0, 1.0);
    let subtitles = crate::app::movie_subtitles::cues_for_movie(process_assets.manager(), stem)
        .and_then(|cues| {
            crate::app::movie_subtitles::SubtitleTrack::new(
                cues,
                surface.fps_num(),
                surface.fps_den(),
            )
        });
    let activity = return_to.activity(platform, match_state.session_mode());
    let movie = FullscreenMovie::new(
        surface,
        audio.movie_mixer(),
        voice_volume,
        subtitles,
        return_to,
        activity,
        settings.movie_subtitle_outline(),
    );
    movie_player.play(movie);
    if running_scenario {
        chrome.set_screen(GameScreen::MainMenu);
    }
    None
}

/// A step of the Random Map page ([`App::random_map`]).
pub(crate) enum RandomMapStep {
    Leave(RandomMapLeave),
    /// The map generation runs.
    Poll,
    /// The page slid out with its map accepted.
    Accept,
}

/// Input on the Choose Map page ([`App::choose_map`]).
pub(crate) enum ChooseMapInput {
    /// A pointer message on its prompt (`None` moves).
    Pointer(Option<bool>),
    /// A key on its prompt: Enter or Escape.
    Key {
        enter: bool,
    },
    /// Backspace in its search, from the input method.
    #[cfg(any(target_os = "android", target_os = "horizon"))]
    Backspace,
    Leave(ChooseMapLeave),
    /// The page slid out with this map in use.
    Use(crate::ui::skirmish_shell::ChooseMapSelection),
}

/// Puts the chosen map to use: the network room's map, or the skirmish's.
/// The page closes once it is used, and shows again when it is not.
fn use_chosen_map(
    game_config: Option<&crate::util::config::GameConfig>,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    selection: crate::ui::skirmish_shell::ChooseMapSelection,
) {
    let committed = if frontend.chrome.shell_route() == ShellRoute::NetworkSetup {
        super::shell_skirmish::resolve_choose_map_record(maps, selection).is_some_and(
            |(map_idx, _)| {
                let Some(chooser) = frontend.skirmish_shell_state.choose_map_modal() else {
                    return false;
                };
                let row = chooser.highlighted_filtered_index;
                let session_mode = match_state.session_mode();
                crate::app::shell_network_setup::commit_map_selection(
                    game_config,
                    shell_art,
                    frontend.wol.as_ref(),
                    &mut frontend.skirmish_shell_state,
                    &mut frontend.skirmish_aux,
                    &mut frontend.multiplayer_shell_runtime,
                    &mut frontend.network_setup_protocol,
                    shell_layout,
                    maps,
                    &mut match_state.session,
                    session_mode,
                    process_assets,
                    selection.mode.id,
                    map_idx,
                    row,
                )
                .inspect_err(|error| {
                    log::warn!(
                        target: "vera20k::app::shell_skirmish",
                        "Could not accept LAN map selection: {error:#}"
                    )
                })
                .unwrap_or(false)
            },
        )
    } else {
        super::shell_skirmish::commit_choose_map_skirmish_selection(
            shell_art,
            &mut frontend.skirmish_shell_state,
            &mut frontend.skirmish_aux,
            maps,
            selection,
        )
    };
    if committed {
        super::shell_skirmish::close_choose_map_modal(&mut frontend.skirmish_shell_state, dialogs);
    } else if let Some(modal) = frontend.skirmish_shell_state.choose_map_modal_mut() {
        modal.show();
    }
}

/// A step of the replay list ([`App::replays`]).
pub(crate) enum ReplaysStep {
    /// A pointer message on the list (`None` moves).
    Pointer(Option<bool>),
    /// The list slides out.
    Close,
    /// Watch the replay chosen on this page, once it has slid out.
    Watch(ShellSlideKind),
    /// The chosen replay loads: its page has slid out.
    Load(crate::app::loading::pump::ReplayLaunch),
    /// The chosen CnCNet recording plays in a copy of the game of its own
    /// (`Restart::Recording`): the list has slid out.
    PlayRecording(crate::app::restart::Restart),
    /// A watched replay ended: the list comes back.
    Return,
}

/// The replay chosen on the replay list or a result page, ready to load; a
/// replay that cannot be read says so in a box instead.
fn replay_to_watch(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    config: &crate::app::config::Config,
    from: ShellSlideKind,
) -> Option<ShellExitThen> {
    let path = match from {
        ShellSlideKind::Replays => crate::ui::movies_credits_shell::family_list_selected(
            dialogs,
            crate::ui::replays_shell::DIALOG,
        )
        .and_then(|row| frontend.replays.entries().get(row))
        .map(|entry| entry.path.as_path()),
        ShellSlideKind::Score => frontend.replays.result(),
        _ => None,
    }?;
    let chosen = if crate::sim::replay::yrrp::is_recording(path) {
        let encrypted = active_mod_is_encrypted(process_assets, frontend);
        watch_recording(config, path, encrypted).map(ShellExitThen::PlayRecording)
    } else {
        crate::app::loading::pump::ReplayLaunch::load(path, from)
            .map(|launch| ShellExitThen::WatchReplay(Box::new(launch)))
    };
    match chosen {
        Ok(then) => Some(then),
        Err(error) => {
            super::shell_movies_credits::replay_error(
                platform,
                renderer,
                shell_art,
                &mut frontend.main_menu,
                dialogs,
                process_assets,
                strings,
                settings,
                &error,
            );
            None
        }
    }
}

/// The start of another copy of the game that plays the CnCNet client's
/// recording at `path`, once the whole recording was checked here.
fn watch_recording(
    config: &crate::app::config::Config,
    path: &std::path::Path,
    encrypted: bool,
) -> anyhow::Result<crate::app::restart::Restart> {
    use crate::app::{recent_replays::ProtectedMod, restart};
    use crate::sim::headless_scenario::recording::RecordedMatch;

    let game = &config.game_config().context("no game folder")?.paths;
    RecordedMatch::open(path, &game.ra2_dir, None)?;
    anyhow::ensure!(!encrypted || restart::hands_on_decoder(), ProtectedMod);
    Ok(restart::Restart::Recording {
        path: path.to_owned(),
        ra2_dir: game.ra2_dir.clone(),
        encrypted,
    })
}

/// Whether the active mod needs the launcher's content decoder.
fn active_mod_is_encrypted(process_assets: &ProcessAssets, frontend: &FrontendState) -> bool {
    crate::util::content_crypt::installed()
        && (process_assets
            .manager()
            .is_some_and(|assets| assets.has_encrypted_content())
            || (frontend.mods.active())
                .is_some_and(|active| crate::app::mods::mod_has_encrypted_files(&active.dir)))
}

/// A result page's replay leaves the match's network room first; answers
/// whether that also ends the online visit.
fn left_match_for_replay(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    external_launch: &crate::app::external_launch::ExternalLaunch,
) -> bool {
    let session_mode = match_state.session_mode();
    if !super::shell_network_setup::leave_match_for_replay(
        shell_art,
        frontend.wol.as_ref(),
        &mut frontend.multiplayer_shell_runtime,
        &mut frontend.multiplayer_setup,
        &mut frontend.network_setup_protocol,
        &mut frontend.skirmish_shell_state,
        shell_layout,
        maps,
        &mut match_state.lan_service,
        match_state.live_network.as_mut(),
        &mut match_state.session,
        session_mode,
    ) {
        return false;
    }
    match_state.session.take_network_room_return();
    super::shell_wol::match_returned(frontend.wol.as_mut(), external_launch, &match_state.session);
    true
}

/// After a watched replay the world forgets it and the replay list opens
/// over the main menu.
fn reopen_replays(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    config: &crate::app::config::Config,
) {
    match_state.match_diagnostics.end_playback();
    if let Some(runtime) = match_state
        .sim_runtime
        .write_sim(super::match_runtime::sim_host::SimWrite::Presentation)
    {
        runtime.simulation.set_replay_observer(false);
    }
    match_state.control.set_sandbox_full_visibility(false);
    match_state
        .session
        .begin_offline(SessionMode::Campaign, None);
    process_assets.use_own_personal_rules();
    shell_art.release_in_game_pictures();
    super::shell_movies_credits::open_replays(
        renderer,
        shell_layout,
        config,
        &mut frontend.chrome,
        &mut frontend.main_menu,
        &mut frontend.replays,
        dialogs,
        None,
    );
}

/// A copy of the game that starts on the Replays page, once another was to
/// play a recording. If that one could not, a box says why.
pub(super) fn open_replays_first(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    config: &crate::app::config::Config,
    page: crate::app::restart::OpenReplays,
) {
    let recording = page.recording.as_path();
    super::shell_movies_credits::open_replays(
        renderer,
        shell_layout,
        config,
        &mut frontend.chrome,
        &mut frontend.main_menu,
        &mut frontend.replays,
        dialogs,
        Some(recording),
    );
    if let Some(problem) = page.problem {
        // The recording changed since it was checked, or else its own copy of
        // the game failed.
        let error = watch_recording(config, recording, false)
            .err()
            .unwrap_or_else(|| anyhow::Error::msg(problem));
        super::shell_movies_credits::replay_error(
            platform,
            renderer,
            shell_art,
            &mut frontend.main_menu,
            dialogs,
            process_assets,
            strings,
            settings,
            &error,
        );
    }
}

/// The copy of the game that played a CnCNet client's recording ends, and the
/// launch it came from starts again, with `problem` if the recording did not
/// start. This copy's menu would have the client's files, so it never shows.
/// Answers whether this is that copy.
pub(super) fn leave_own_copy(
    replays: &crate::app::recent_replays::ReplayPage,
    exit: &mut crate::app::process_exit::ProcessExit,
    problem: Option<String>,
) -> bool {
    let own_copy = replays.watches_in_own_copy();
    if own_copy {
        exit.ask_restart(crate::app::restart::Restart::ReplayList { problem });
        exit.leave();
    }
    own_copy
}

/// Switch interface language and refresh all live labels across shell, match,
/// loading, and online screens.
pub(crate) fn use_language(
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &mut Strings,
    tag: &str,
) -> bool {
    if !crate::i18n::select(tag) {
        return false;
    }
    refresh_string_key_labels(
        frontend,
        maps,
        match_state,
        rules_source,
        shell_rules,
        strings,
    );
    true
}

/// Re-resolve the loaded string table, map titles, open option/keyboard/WOL
/// labels, and loading status texts after a language or string-keys toggle.
pub(crate) fn refresh_string_key_labels(
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &mut Strings,
) {
    if let Some(csf) = strings.apply_language() {
        maps.relabel(csf);
    }
    let choices = crate::i18n::choices();
    let selected = crate::i18n::selected_language();
    let option_labels =
        super::shell_main_menu::launcher_options_labels(frontend.chrome.shell_route(), strings);
    if let Some(dialog) = frontend.main_menu.options_dialog_mut() {
        dialog.set_labels(option_labels.clone());
        dialog.set_languages(choices.clone(), selected.clone());
    }
    if let Some(message_box) = frontend.main_menu.shell_message_box_mut()
        && message_box.menu_settings_mut().is_some()
    {
        let csf = |key: &str, fallback: &str| strings.label(key, fallback);
        message_box.shell_box = crate::ui::main_menu_dialogs::shell_menu(&csf);
        if let Some(dialog) = message_box.menu_settings_mut() {
            dialog.set_labels(option_labels.clone());
            dialog.set_languages(choices.clone(), selected.clone());
        }
    }
    if let Some(page) = match_state.menus.options_page_mut() {
        page.dialog.set_labels(option_labels);
        page.dialog.set_languages(choices, selected);
        crate::app::input::pause_menu::refresh_in_game_options_labels(
            match_state.match_presentation.in_game_options(),
            &mut page.dialog,
            strings,
        );
    }
    crate::app::loading::transitions::resolve_status_texts(
        match_state,
        rules_source,
        shell_rules,
        strings,
    );
    crate::app::input::keyboard::refresh_title(
        frontend.main_menu.keyboard_dialog_slot_mut(),
        strings,
    );
    crate::app::persistence::play_profiles::relocalize_skirmish_profile_choices(
        &mut frontend.skirmish_shell_state,
    );
    if let Some(visit) = frontend.wol.as_mut()
        && let crate::app::shell_wol::WolPage::Login(login) = visit.page_mut()
    {
        for form in login.form.iter_mut().chain(login.account.iter_mut()) {
            form.refresh_text();
        }
    }
}

/// Toggle the developer string-keys display hotkey.
pub(crate) fn toggle_string_keys_view(
    window: &crate::app::state::PlatformWindow,
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &mut Strings,
) {
    if !crate::i18n::string_keys_enabled() {
        return;
    }
    let keys = crate::i18n::toggle_string_keys();
    refresh_string_key_labels(
        frontend,
        maps,
        match_state,
        rules_source,
        shell_rules,
        strings,
    );
    log::info!(target: "vera20k::app::shell_main_menu", "String keys: {}", if keys { "keys" } else { "values" });
    window.request_redraw();
}

/// A startup card's own buttons, on the import dialog, the game folder and
/// the restart request. Returns whether the event loop ends.
fn startup_card_action(
    window: &crate::app::state::PlatformWindow,
    startup: &mut crate::app::startup::Startup,
    exit: &mut crate::app::process_exit::ProcessExit,
    action: crate::app::frontend::status_screen::Action,
) -> bool {
    use crate::app::frontend::status_screen::Action;
    use crate::util::folder_picker::Pick;
    match action {
        Action::ImportAssets => {
            startup.asset_import_mut().open();
        }
        Action::Choose(pick) => {
            if !crate::ui::asset_import::choose(pick) {
                let reason = match pick {
                    Pick::Folder => "VERA:NoFolderPicker",
                    Pick::Zip => "VERA:NoZipPicker",
                };
                startup.asset_import_mut().fail(crate::i18n::tr(reason));
            }
        }
        Action::CancelImport => {
            startup.asset_import_mut().press_right();
            if crate::util::folder_picker::cancel_import() {
                startup.asset_import_mut().cancel_copy();
            }
        }
        Action::TryAgain => {
            exit.ask_restart(crate::app::restart::Restart::GameFolder);
            return true;
        }
        _ => return false,
    }
    window.request_redraw();
    false
}

/// Plays a shell page's cues under the rules the shown page uses.
pub(super) fn play_shell_sounds(
    chrome: &crate::app::frontend::shell_chrome::ShellChromeOwner,
    shell_rules: &crate::app::shell_rules::ShellRules,
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    sounds: UiSounds,
) {
    let rules = crate::app::shell_rules::active_rules(
        chrome.rules_source(),
        shell_rules,
        sim_runtime.rules(),
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
}

/// Input on the campaign page: a pointer message (`down`: `None` moves) or a
/// key on the campaign catalog.
pub(crate) enum CampaignPageInput {
    Pointer(Option<bool>),
    Key(vera20k_gui::Key),
}

impl App {
    pub(super) fn handle_score_shell_mouse(state: &mut AppState, down: Option<bool>) {
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        match super::shell_main_menu::handle_score_shell_mouse(
            &state.renderer.gpu,
            &state.shell_layout,
            &mut state.frontend.chrome,
            &mut state.frontend.scores,
            &state.frontend.replays,
            &mut state.dialogs,
            &state.match_state.input,
            rules,
            &state.process_assets,
            &mut state.audio.sfx_player,
            down,
        ) {
            Some(ScoreShellAction::WatchReplay) => {
                Self::replays(state, ReplaysStep::Watch(ShellSlideKind::Score))
            }
            Some(ScoreShellAction::Continue) => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Score,
                ShellExitThen::LeaveMissionResult,
            ),
            None => {}
        }
    }

    pub(super) fn handle_campaign_score_mouse(state: &mut AppState, down: Option<bool>) {
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        match super::shell_main_menu::handle_campaign_score_mouse(
            &state.renderer.gpu,
            &state.shell_layout,
            &state.frontend.scores,
            &mut state.dialogs,
            &state.match_state.input,
            rules,
            &state.process_assets,
            &mut state.audio.sfx_player,
            down,
        ) {
            Some(CampaignScoreAction::VictoryContinue) => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::CampaignScore,
                ShellExitThen::LeaveMissionResult,
            ),
            Some(CampaignScoreAction::CampaignEndContinue) => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::CampaignEnd,
                ShellExitThen::CampaignEndReturn,
            ),
            None => {}
        }
    }

    /// Shared teardown for result-screen exit: flush replay log, retire the
    /// scenario, and either advance a campaign victory or return to the shell.
    pub(super) fn leave_mission_result_screen(state: &mut AppState) {
        if leave_own_copy(&state.frontend.replays, &mut state.exit, None) {
            return;
        }
        super::shell_main_menu::stop_campaign_score_anim_sound(&mut state.audio.sfx_player);
        let campaign_victory = Self::take_campaign_victory(
            &mut state.match_state,
            &state.process_assets,
            &state.settings,
        );
        Self::close_finished_scenario(state);
        match campaign_victory {
            Some(victory) => Self::advance_campaign_victory(state, victory),
            None => Self::resume_shell_after_match(state),
        }
    }

    pub(super) fn close_finished_scenario(state: &mut AppState) {
        Self::retire_finished_scenario(state);
        Self::persist_returned_session_toggles(&mut state.frontend, &state.match_state);
        state.frontend.scores.set_score_page(None);
        state.frontend.replays.record_result(None);
        state.frontend.scores.set_campaign_score_page(None);
        state.frontend.scores.set_score_art(None);
        state.frontend.scores.set_campaign_score_art(None);
        state.frontend.chrome.set_screen(GameScreen::MainMenu);
    }

    pub(crate) fn retire_finished_scenario(state: &mut AppState) {
        crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
        if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {
            runtime.simulation.retire_scenario_started();
        }
        if let Some(report) = crate::app::lan_service::return_transport(
            &state.match_state.sim_runtime,
            &mut state.match_state.live_network,
            &mut state.match_state.network_quality,
            &mut state.match_state.session,
            &mut state.match_state.lan_service,
        ) {
            crate::app::shell_wol::keep_network_report(state.frontend.wol.as_mut(), &report);
        }
        let _ = crate::app::match_runtime::sim_tick_driver::flush_replay_log(state);
        Self::capture_returned_multiplayer_scenario(
            &mut state.frontend,
            &state.match_state.sim_runtime,
        );
        state.match_state.startup.clear();
        state.match_state.scenario_elapsed_clock.reset();
        state.match_state.input.set_zoom_immediate(1.0);
        state.shell_art.release_in_game_pictures();
    }

    pub(crate) fn resume_shell_after_match(state: &mut AppState) {
        if state.external_launch.is_external() {
            if !crate::app::shell_wol::end_spawned_match(state.frontend.wol.as_mut()) {
                let rules_source = state.frontend.chrome.rules_source();
                Self::start_quit_cascade(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.settings,
                );
            }
            return;
        }
        if state.match_state.session.network_return_context().is_some() {
            crate::app::online_driver::setup::return_after_match(state);
            return;
        }
        if state.frontend.chrome.shell_route() == ShellRoute::Skirmish {
            super::shell_main_menu::enter_native_skirmish_from_single_player(
                &state.platform.window,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.dialogs,
                &state.maps,
                &mut state.match_state.session,
                &mut state.match_state.sim_runtime,
                &mut state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &state.settings,
                &state.random,
            );
        }
    }

    /// Title and body of the startup error/recovery dialog, shared by the
    /// in-window status card and the desktop modal recovery window.
    pub(crate) fn shell_error_content(
        game_config: Option<&GameConfig>,
        frontend: &mut FrontendState,
        startup: &mut crate::app::startup::Startup,
        process_assets: &ProcessAssets,
    ) -> (String, String) {
        crate::app::frontend::status_screen::apply_import_events(startup.asset_import_mut());
        let error = frontend
            .main_menu
            .ensure_shell_error(|| crate::i18n::tr("VERA:MenuResourcesMissing"))
            .to_owned();
        let game_files = game_config.map(|config| config.paths.ra2_dir.clone());
        if crate::ui::asset_import::AVAILABLE && startup.asset_import().is_open() {
            let game_files_text =
                super::shell_main_menu::game_installation_label(game_files.as_deref());
            return (
                startup.asset_import().title(),
                startup.asset_import().body(&game_files_text, ""),
            );
        }
        let (title, mut text) = super::shell_main_menu::shell_error_card(
            cfg!(target_os = "windows"),
            startup.files(),
            process_assets.manager().is_some(),
            game_files.as_deref(),
            crate::util::logging::log_file(),
            &error,
        );
        if let Some(active) = frontend.mods.active() {
            text.push_str("\n\n");
            text.push_str(&crate::app::mods::start_failed_text(&active.title));
        }
        if let Some(error) = startup.game_folder_error() {
            text.push_str("\n\n");
            text.push_str(error);
        }
        (title, text)
    }

    pub(super) fn render_shell_error(
        game_config: Option<&GameConfig>,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        input: &MatchInputState,
        process_assets: &ProcessAssets,
        strings: &Strings,
        startup: &mut crate::app::startup::Startup,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> Result<()> {
        let (title, text) =
            Self::shell_error_content(game_config, frontend, startup, process_assets);
        let buttons =
            crate::app::frontend::status_screen::shell_error_buttons(startup, process_assets);
        crate::app::frontend::status_screen::render(
            renderer,
            frontend.chrome.screen(),
            input,
            strings,
            startup,
            crate::app::BUILD_STAMP,
            encoder,
            view,
            &title,
            &text,
            buttons,
        );
        Ok(())
    }

    pub(super) fn handle_status_screen_event(
        state: &mut AppState,
        event: &winit::event::WindowEvent,
        event_loop: &winit::event_loop::ActiveEventLoop,
    ) -> bool {
        use crate::app::frontend::status_screen::{Buttons, CardEvent};
        use crate::app::input::precedence::{InputLayer, ModalPage, ScreenPage, input_layer};
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let buttons = match input_layer(
            &state.platform,
            &state.renderer,
            &state.shell_art,
            &state.frontend,
            &state.movie_player,
            &state.movies,
            &state.match_state,
            rules,
            &state.settings,
            &state.saved_games,
            &state.exit,
        ) {
            InputLayer::Page(ModalPage::ShellError) => Some(Buttons::for_shell_error(
                &state.startup,
                &state.process_assets,
            )),
            InputLayer::Screen(ScreenPage::ResultCard) => Some(Buttons::for_result(
                state.frontend.replays.result().is_some(),
            )),
            InputLayer::Screen(ScreenPage::InGameCard) => Some(
                if state.match_state.menus.in_game_menu()
                    == crate::ui::pause_menu::InGameMenuState::AbortConfirm
                {
                    Buttons::ABORT_CONFIRM
                } else {
                    Buttons::MISSING_MENU
                },
            ),
            _ => None,
        };
        let Some(buttons) = buttons else {
            return false;
        };
        match crate::app::frontend::status_screen::handle_event(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.input,
            &mut state.startup,
            buttons,
            event,
        ) {
            CardEvent::Passed => false,
            CardEvent::Taken => true,
            CardEvent::Pressed(actions) => {
                for action in actions {
                    Self::commit_status_card_action(action, state, event_loop);
                }
                state.platform.window.request_redraw();
                true
            }
        }
    }

    pub(crate) fn commit_status_card_action(
        action: crate::app::frontend::status_screen::Action,
        state: &mut AppState,
        event_loop: &winit::event_loop::ActiveEventLoop,
    ) {
        use crate::app::frontend::status_screen::Action;
        use crate::ui::pause_menu::{InGameMenuState, ModalOutcome};
        match action {
            Action::Quit => event_loop.exit(),
            Action::BackToMenu => Self::leave_mission_result_screen(state),
            Action::WatchReplay => Self::replays(state, ReplaysStep::Watch(ShellSlideKind::Score)),
            Action::Resume => ShellExitThen::InGameMenu(InGameMenuState::Closed).run(state),
            Action::Abort => ShellExitThen::InGameMenu(InGameMenuState::AbortConfirm).run(state),
            Action::Leave => {
                let rules_source = state.frontend.chrome.rules_source();
                Self::apply_in_game_modal_outcome(
                    &mut state.platform,
                    &state.config,
                    &state.renderer,
                    &state.diag,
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
                    ModalOutcome::LeaveMatch { destruct: false },
                )
            }
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            Action::ChangeGameFolder => {
                if crate::app::startup_popup::change_game_folder(state) {
                    event_loop.exit();
                }
            }
            other => {
                if startup_card_action(
                    &state.platform.window,
                    &mut state.startup,
                    &mut state.exit,
                    other,
                ) {
                    event_loop.exit();
                }
            }
        }
    }

    pub(super) fn poll_language_files(
        platform: &PlatformState,
        config: &crate::app::config::Config,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        strings: &mut Strings,
    ) -> Option<Instant> {
        if !crate::i18n::string_keys_enabled() {
            return None;
        }
        let settings_dir = config
            .game_config()
            .map(|config| config.paths.settings_dir().to_path_buf());
        if strings.poll_language_files(settings_dir.as_deref()) {
            refresh_string_key_labels(
                frontend,
                maps,
                match_state,
                rules_source,
                shell_rules,
                strings,
            );
            platform.window.request_redraw();
        }
        Some(Instant::now() + Duration::from_secs(1))
    }

    pub(crate) fn run_launcher_options_events(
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
        cues: Vec<PageCue>,
        events: Vec<crate::ui::main_menu_dialogs::options::LauncherOptionsEvent>,
    ) -> bool {
        use crate::ui::main_menu_dialogs::options::{LauncherCheckboxId, LauncherOptionsEvent};
        let mut sounds = UiSounds::default();
        sounds.extend(cues.into_iter().map(UiSound::from));
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets.audio_catalog(),
            &mut audio.sfx_player,
            sounds,
        );
        let language = events.iter().any(|event| {
            matches!(
                event,
                LauncherOptionsEvent::LanguageSelected(_)
                    | LauncherOptionsEvent::Toggled(LauncherCheckboxId::ShowStringKeys, _)
            )
        });
        for event in events {
            crate::app::persistence::launcher_apply::dispatch_launcher_preview_event(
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
                event,
            );
        }
        language
    }

    #[cfg(target_os = "android")]
    pub(crate) fn back_from_launcher_options(state: &mut AppState) {
        use crate::ui::main_menu_dialogs::options::Category;
        let Some(mut dialog) = state.frontend.main_menu.take_options_dialog() else {
            return;
        };
        if dialog.shell_close_list() {
            Self::dispatch_launcher_options_output(state, dialog);
            return;
        }
        if dialog.category() != Category::LauncherMain {
            let plan = dialog.menu_plan();
            let has_mods = dialog.has_installed_mods();
            Self::dispatch_launcher_options_output(state, dialog);
            Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Options,
                ShellExitThen::ReturnToLauncherMain { plan, has_mods },
            );
            return;
        }
        dialog.request_result(LauncherParentResult::Back);
        Self::dispatch_launcher_options_output(state, dialog);
    }

    pub(crate) fn dispatch_launcher_options_output(
        state: &mut AppState,
        mut dialog: crate::ui::main_menu_dialogs::OptionsDialogState,
    ) {
        let output = dialog.drain_output();
        let profile_id = output.events.iter().find_map(|event| match event {
            crate::ui::main_menu_dialogs::options::LauncherOptionsEvent::ProfileSelected(id) => {
                Some(id.clone())
            }
            _ => None,
        });
        let rules_source = state.frontend.chrome.rules_source();
        if Self::run_launcher_options_events(
            &mut state.platform,
            &state.config,
            &mut state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.maps,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &mut state.process_assets,
            &mut state.strings,
            &mut state.audio,
            &mut state.settings,
            output.cues,
            output.events,
        ) {
            dialog.set_labels(super::shell_main_menu::launcher_options_labels(
                state.frontend.chrome.shell_route(),
                &state.strings,
            ));
            dialog.set_languages(crate::i18n::choices(), crate::i18n::selected_language());
            dialog.set_profile_choices(crate::app::persistence::play_profiles::profile_choices(
                state
                    .config
                    .game_config()
                    .map(|cfg| cfg.paths.settings_dir()),
                state.config.active_mod_profile(),
                &state.settings,
            ));
        }
        if let Some(id) = profile_id {
            crate::app::persistence::launcher_apply::switch_play_profile(
                &mut state.platform,
                &state.config,
                &mut state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &mut state.shell_layout,
                &mut state.match_state,
                &mut state.process_assets,
                &state.strings,
                &mut state.audio,
                &mut state.settings,
                dialog.pack(),
                &id,
            );
            return;
        }
        match output.result {
            Some(
                result @ (LauncherParentResult::Back
                | LauncherParentResult::Keyboard
                | LauncherParentResult::Mods
                | LauncherParentResult::Profiles),
            ) => {
                state.frontend.main_menu.set_options_dialog(Some(dialog));
                Self::leave_shell_dialog_then(
                    state,
                    ShellSlideKind::Options,
                    ShellExitThen::CommitLauncherOptions(result),
                );
            }
            Some(result) => {
                let rules_source = state.frontend.chrome.rules_source();
                crate::app::persistence::launcher_apply::dispatch_launcher_parent_result(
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
                    dialog,
                    result,
                    None,
                );
            }
            None => {
                state.frontend.main_menu.set_options_dialog(Some(dialog));
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                if output.check_for_updates {
                    Self::leave_shell_dialog_then(
                        state,
                        ShellSlideKind::Options,
                        ShellExitThen::CheckForUpdates,
                    );
                }
            }
        }
    }

    pub(super) fn commit_launcher_options_result(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &mut MatchState,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        settings: &mut RetailOptionsProfile,
        result: LauncherParentResult,
    ) {
        let rules_source = frontend.chrome.rules_source();
        frontend.main_menu.set_options_reopen_at(match result {
            LauncherParentResult::Keyboard
            | LauncherParentResult::Mods
            | LauncherParentResult::Profiles => frontend
                .main_menu
                .options_dialog()
                .map(|dialog| dialog.category()),
            _ => None,
        });
        let Some(dialog) = frontend.main_menu.take_options_dialog() else {
            return;
        };
        crate::app::persistence::launcher_apply::dispatch_launcher_parent_result(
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
            result,
            None,
        );
    }

    pub(crate) fn commit_in_game_options_page(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        settings: &mut RetailOptionsProfile,
        dialog: crate::ui::main_menu_dialogs::OptionsDialogState,
        opened: crate::ui::main_menu_dialogs::options::LauncherOptionsPacked,
    ) {
        crate::app::persistence::launcher_apply::dispatch_launcher_parent_result(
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
            LauncherParentResult::Back,
            Some(opened),
        );
    }

    pub(crate) fn handle_launcher_options_mouse(state: &mut AppState, down: Option<bool>) {
        if down.is_none() {
            state.frontend.chrome.status_line_mut().repaint();
        }
        let Some(mut dialog) = state.frontend.main_menu.take_options_dialog() else {
            return;
        };
        let (x, y) = (
            state.match_state.input.cursor_x() as i32,
            state.match_state.input.cursor_y() as i32,
        );
        let layout = shell_layout::launcher_options_layout(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.settings,
            dialog.category(),
            dialog.menu_plan(),
            dialog.has_installed_mods(),
        );
        match down {
            Some(true) => dialog.shell_mouse_down(x, y, &layout),
            Some(false) => dialog.shell_mouse_up(x, y, &layout),
            None => dialog.shell_mouse_move(x, y, &layout),
        }
        let next = dialog.category();
        if next != layout.category
            && crate::ui::main_menu_dialogs::options::shell::launcher_slide_column(next).is_some()
        {
            dialog.select_category(layout.category);
            Self::dispatch_launcher_options_output(state, dialog);
            Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Options,
                ShellExitThen::SelectOptionsCategory(next),
            );
            return;
        }
        Self::dispatch_launcher_options_output(state, dialog);
    }

    pub(crate) fn close_launcher_options_terminal(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        settings: &mut RetailOptionsProfile,
    ) {
        let Some(dialog) = frontend.main_menu.take_options_dialog() else {
            return;
        };
        crate::app::persistence::launcher_apply::dispatch_launcher_parent_result(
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
            LauncherParentResult::Terminal,
            None,
        );
    }

    pub(super) fn handle_family_page_mouse(
        state: &mut AppState,
        page: FamilyPage,
        down: Option<bool>,
    ) {
        let mut sounds = UiSounds::default();
        let pressed = super::shell_main_menu::family_page_pointer(
            &state.renderer.gpu,
            &mut state.frontend.chrome,
            &state.frontend.main_menu,
            &state.frontend.campaign_shell,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            page,
            state.settings.wide_main_menu(),
            down,
        );
        play_shell_sounds(
            &state.frontend.chrome,
            &state.shell_rules,
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio.sfx_player,
            sounds,
        );
        let Some(id) = pressed else {
            return;
        };
        match page {
            FamilyPage::MainMenu => {
                use crate::ui::main_menu_shell::{
                    MainMenuControlId, MainMenuShellAction as Action,
                };
                if let Some(action) = MainMenuControlId::from_resource_id(id)
                    .map(crate::ui::main_menu_shell::action_for_control)
                    && !matches!(action, Action::None)
                {
                    Self::leave_shell_dialog_then(
                        state,
                        ShellSlideKind::MainMenu,
                        ShellExitThen::MainMenuAction(action),
                    )
                }
            }
            FamilyPage::SinglePlayer => {
                if let Some(action) =
                    crate::ui::single_player_shell::SinglePlayerControlId::from_resource_id(id)
                        .map(crate::ui::single_player_shell::action_for_control)
                {
                    Self::leave_shell_dialog_then(
                        state,
                        ShellSlideKind::SinglePlayer,
                        ShellExitThen::SinglePlayerAction(action),
                    );
                }
            }
            FamilyPage::MoviesAndCredits => {
                if let Some(action) = crate::ui::movies_credits_shell::action_for_control(id) {
                    Self::leave_shell_dialog_then(
                        state,
                        ShellSlideKind::MoviesAndCredits,
                        ShellExitThen::MoviesCreditsAction(action),
                    );
                }
            }
            FamilyPage::Campaign => {}
        }
    }

    pub(super) fn handle_shell_message_box_mouse(state: &mut AppState, down: bool) {
        let Some(shell_box) = state
            .frontend
            .main_menu
            .shell_message_box()
            .map(|b| b.shell_box.clone())
        else {
            return;
        };
        if state.dialogs.top_id() != Some(shell_box.dialog) {
            return;
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        crate::app::updater::notes::sync(
            &state.renderer.gpu,
            &state.frontend.main_menu,
            &mut state.dialogs,
        );
        let rules_source = state.frontend.chrome.rules_source();
        if Self::shell_menu_pointer(
            &mut state.platform,
            &state.config,
            &mut state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.maps,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &mut state.process_assets,
            &mut state.strings,
            &mut state.audio,
            &mut state.settings,
            Some(down),
        ) && down
        {
            return;
        }
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        super::shell_mod_import::sync(
            &state.renderer,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
        );
        let parts = shell_layout::shell_box_parts(&state.renderer.gpu, &shell_box);
        let mut sounds = UiSounds::default();
        let id = super::shell_main_menu::shell_box_pointer(
            &state.frontend.main_menu,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            &shell_box,
            &parts,
            Some(down),
        );
        play_shell_sounds(
            &state.frontend.chrome,
            &state.shell_rules,
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio.sfx_player,
            sounds,
        );
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        if let Some(id) = id
            && super::shell_mod_import::is_preview_button(id)
        {
            super::shell_mod_import::activate_mod_import_button(
                &mut state.platform,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.settings,
                id,
            );
            return;
        }
        if let Some(answer) = id.and_then(|id| shell_box.answer(id)) {
            Self::resolve_shell_message_box(state, answer);
            return;
        }
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        super::shell_mod_import::follow_list(
            &state.renderer.gpu,
            &mut state.frontend.main_menu,
            &state.dialogs,
        );
    }

    pub(super) fn resolve_shell_message_box(state: &mut AppState, answer: usize) {
        let Some(message_box) = state.frontend.main_menu.take_shell_message_box() else {
            return;
        };
        super::shell_main_menu::close_shell_message_box_from_controller(
            &mut state.frontend.main_menu,
            &mut state.dialogs,
        );
        let yes = answer == 0;
        match message_box.purpose {
            Purpose::ShellMenu(_) => Self::answer_shell_menu(state, answer),
            Purpose::ExitGame if yes => ShellExitThen::ConfirmQuit.run(state),
            Purpose::SwitchEdition { ra2 } if yes => Self::confirm_edition_switch(state, ra2),
            Purpose::ExitGame | Purpose::SwitchEdition { .. } | Purpose::Notice => {
                state.platform.window.request_redraw();
            }
            Purpose::CampaignReplay(retry) => Self::answer_campaign_replay(state, retry, answer),
            Purpose::CampaignVictory(victory) => Self::advance_campaign_victory(state, *victory),
            Purpose::AuthoredCampaignResult(index) => {
                crate::app::online_driver::stage_result_event(
                    state,
                    crate::app::match_runtime::stage_result::StageEvent::Answered {
                        index,
                        response: answer,
                    },
                )
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateOffer(_) => crate::app::updater::answer_offer(
                &state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.frontend.updater,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &mut state.settings,
                answer,
            ),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateProgress => crate::app::updater::cancel_download(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &state.frontend.updater,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
            ),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateCheck => crate::app::updater::cancel_check(&mut state.frontend.updater),
            Purpose::ModRestart(folder) => {
                if super::shell_mods::answer_mod_restart(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &mut state.exit,
                    folder,
                    yes,
                ) {
                    ShellExitThen::ConfirmQuit.run(state);
                }
            }
            Purpose::MultiModRestart(folders) => {
                if super::shell_mods::answer_multi_mod_restart(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &mut state.exit,
                    folders,
                    yes,
                ) {
                    ShellExitThen::ConfirmQuit.run(state);
                }
            }
            #[cfg(target_os = "android")]
            Purpose::ModNotice => state.platform.window.request_redraw(),
            #[cfg(target_os = "android")]
            Purpose::ModDelete(folder) => {
                let on_mods_page = crate::app::input::precedence::route_page(
                    &state.frontend,
                    &state.saved_games,
                    &state.movies,
                ) == ScreenPage::Mods;
                super::shell_mods::answer_mod_delete(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    on_mods_page,
                    &folder,
                    yes,
                );
            }
            Purpose::ModMade(dir) => super::shell_mods::answer_mod_made(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                &dir,
                yes,
            ),
            // Android asks for the new mod's name first.
            #[cfg(target_os = "android")]
            Purpose::ModImport(dialog) if super::shell_mod_import::is_make_own(&dialog, answer) => {
                crate::util::mod_actions::clear_picked();
                super::shell_mods::open_name_dialog(
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                    crate::app::mods::NameDialog::New,
                );
                state.platform.window.request_redraw();
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Purpose::ModImport(dialog) if super::shell_mod_import::is_make_own(&dialog, answer) => {
                let on_mods_page = crate::app::input::precedence::route_page(
                    &state.frontend,
                    &state.saved_games,
                    &state.movies,
                ) == ScreenPage::Mods;
                super::shell_mods::make_new_mod(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    on_mods_page,
                    &crate::i18n::tr("VERA:ModNewFolder"),
                );
            }
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            Purpose::ModImport(dialog) => super::shell_mod_import::answer_mod_import(
                &mut state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                *dialog,
                answer,
            ),
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            Purpose::ModAddChoice(folder) => {
                if !state.settings.effective_multi_mod_mode() {
                    match answer {
                        0 => super::shell_mod_import::open_add_mod(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.main_menu,
                            &mut state.dialogs,
                            &state.process_assets,
                            &state.settings,
                        ),
                        2 => super::shell_mod_import::open_append_import(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.main_menu,
                            &mut state.dialogs,
                            &state.process_assets,
                            &state.settings,
                            folder,
                        ),
                        _ => {}
                    }
                }
            },
            #[cfg(target_os = "android")]
            Purpose::ModExportChoice(folder) => match answer {
                0 | 2 => super::shell_mods::answer_mod_export(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &folder,
                    answer == 0,
                ),
                _ => {}
            },
        }
    }

    pub(super) fn confirm_quit(
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        settings: &RetailOptionsProfile,
    ) {
        super::shell_main_menu::close_shell_message_box_from_controller(
            &mut frontend.main_menu,
            dialogs,
        );
        Self::persist_settings_on_quit(config, settings);
        Self::start_quit_cascade(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
    }

    pub(super) fn prepare_shell_terminal_exit(state: &mut AppState) {
        if crate::app::input::keyboard::commit_close(
            &state.platform.window,
            &state.config,
            state.frontend.main_menu.keyboard_dialog_slot_mut(),
            &mut state.match_state.input,
            &mut state.match_state.ui_modules,
            &state.process_assets,
            crate::app::input::keyboard::KeyboardExit::PumpTerminated,
        ) == Some(crate::ui::shell::keyboard::KeyboardParent::Launcher)
        {
            ShellExitThen::OpenLauncherOptions.run(state);
        }
        let rules_source = state.frontend.chrome.rules_source();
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
        let rules_source = state.frontend.chrome.rules_source();
        if let Some((dialog, opened)) = crate::app::input::pause_menu::on_match_end(
            &mut state.match_state.sim_runtime,
            &state.match_state.match_diagnostics,
            &mut state.match_state.live_network,
            &mut state.match_state.match_presentation,
            &mut state.match_state.menus,
            &mut state.settings,
        ) {
            Self::commit_in_game_options_page(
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
                dialog,
                opened,
            );
        }
        if crate::app::input::precedence::route_page(
            &state.frontend,
            &state.saved_games,
            &state.movies,
        ) == crate::app::input::precedence::ScreenPage::Skirmish
        {
            state.frontend.multiplayer_shell_runtime.pack_durable_state(
                &state.frontend.skirmish_shell_state,
                state.maps.catalog().shell_maps(),
                state.maps.modes(),
            );
            super::shell_skirmish::teardown_skirmish_shell(
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
            );
            state.frontend.multiplayer_shell_runtime.persist_snapshot();
        }
    }

    pub(super) fn leave_network_setup_dialog(
        state: &mut AppState,
        dialog: crate::ui::multiplayer_setup::SetupDialog,
    ) {
        Self::leave_shell_dialog_then(
            state,
            ShellSlideKind::NetworkSetup(dialog),
            ShellExitThen::NetworkSetupBack,
        );
    }

    pub(super) fn show_network_room_notice(state: &mut AppState, key: &'static str) {
        let route = state.frontend.chrome.shell_route();
        let session_mode = state.match_state.session_mode();
        super::shell_network_setup::room_notice(
            &state.renderer,
            route,
            &mut state.frontend.multiplayer_setup,
            &mut state.frontend.wol,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state.session,
            session_mode,
            &crate::i18n::tr(key),
        );
        state.platform.window.request_redraw();
    }

    /// The replay list and the replays it plays: a pointer message on the
    /// list, the list sliding out, a replay chosen there or on a result page,
    /// its loading once that page slid out, and the list again after it.
    pub(crate) fn replays(state: &mut AppState, step: ReplaysStep) {
        match step {
            ReplaysStep::Pointer(down) => {
                match super::shell_movies_credits::handle_replays_mouse(
                    &state.renderer,
                    &state.shell_layout,
                    &mut state.frontend.chrome,
                    &state.frontend.replays,
                    &mut state.dialogs,
                    &state.match_state.input,
                    &state.shell_rules,
                    &state.process_assets,
                    &mut state.audio,
                    down,
                ) {
                    Some(ReplaysAction::WatchReplay) => {
                        Self::replays(state, ReplaysStep::Watch(ShellSlideKind::Replays))
                    }
                    Some(ReplaysAction::CloseReplays) => Self::replays(state, ReplaysStep::Close),
                    None => {}
                }
            }
            ReplaysStep::Close => {
                Self::leave_shell_dialog_then(
                    state,
                    ShellSlideKind::Replays,
                    ShellExitThen::CloseReplays,
                );
            }
            ReplaysStep::Watch(from) => {
                if let Some(then) = replay_to_watch(
                    &state.platform,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &state.config,
                    from,
                ) {
                    Self::leave_shell_dialog_then(state, from, then);
                }
            }
            ReplaysStep::PlayRecording(restart) => {
                state.exit.ask_restart(restart);
                Self::persist_settings_on_quit(&state.config, &state.settings);
                let rules_source = state.frontend.chrome.rules_source();
                Self::start_quit_cascade(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.settings,
                );
            }
            ReplaysStep::Load(launch) => {
                let crate::app::loading::pump::ReplayLaunch {
                    from,
                    replay,
                    sha256,
                    loading,
                } = launch;
                if from == ShellSlideKind::Score {
                    Self::close_finished_scenario(state);
                    if left_match_for_replay(
                        &mut state.shell_art,
                        &mut state.frontend,
                        &state.shell_layout,
                        &state.maps,
                        &mut state.match_state,
                        &state.external_launch,
                    ) {
                        App::return_from_wol(state);
                    }
                }
                super::shell_movies_credits::destroy_current_shell_dialog(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                );
                state.frontend.chrome.set_shell_route(ShellRoute::Replays);
                state.frontend.replays.begin_watch();
                state
                    .match_state
                    .match_diagnostics
                    .begin_playback(replay, None, sha256);
                super::loading::pump::begin_loading(state, loading);
            }
            ReplaysStep::Return => {
                if leave_own_copy(&state.frontend.replays, &mut state.exit, None) {
                    return;
                }
                state.frontend.replays.end_watch();
                super::loading::pump::clear_loading_state(
                    &mut state.renderer,
                    &mut state.loading,
                    &mut state.process_assets,
                );
                Self::return_to_main_menu(state);
                reopen_replays(
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state,
                    &mut state.process_assets,
                    &state.config,
                );
            }
        }
    }

    pub(super) fn handle_single_player_shell_action(
        state: &mut AppState,
        action: crate::ui::single_player_shell::SinglePlayerShellAction,
    ) {
        use crate::ui::single_player_shell::SinglePlayerShellAction as Action;
        match action {
            Action::None => {}
            Action::Skirmish => super::shell_main_menu::enter_native_skirmish_from_single_player(
                &state.platform.window,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.dialogs,
                &state.maps,
                &mut state.match_state.session,
                &mut state.match_state.sim_runtime,
                &mut state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &state.settings,
                &state.random,
            ),
            Action::MainMenu => super::shell_main_menu::close_single_player_shell(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            ),
            Action::LoadSavedGame
                if state
                    .frontend
                    .main_menu
                    .single_player_shell_state()
                    .load_saved_game_enabled =>
            {
                let sounds = super::shell_load_saved_game::open_load_saved_game_page(
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.input,
                    state.match_state.session_mode(),
                    &state.match_state.campaign_names,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &state.persistence.repository,
                    &mut state.saved_games,
                );
                play_shell_sounds(
                    &state.frontend.chrome,
                    &state.shell_rules,
                    &state.match_state.sim_runtime,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
            Action::LoadSavedGame => {}
            Action::NewCampaign => super::shell_campaign::open_campaign_page(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.campaign_shell,
                &mut state.dialogs,
                &state.shell_rules,
                &state.settings,
                &mut state.process_assets,
            ),
        }
    }

    pub(super) fn handle_main_menu_shell_action(
        state: &mut AppState,
        action: crate::ui::main_menu_shell::MainMenuShellAction,
    ) {
        use crate::ui::main_menu_shell::MainMenuShellAction as Action;
        match action {
            Action::None => {}
            Action::ExitGame => super::shell_main_menu::open_exit_confirm(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
            ),
            Action::SwitchEdition => {
                let ra2 = !crate::util::ra2_launch::enabled();
                super::shell_main_menu::open_terminal_confirm(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    Purpose::SwitchEdition { ra2 },
                );
            }
            Action::SinglePlayer => super::shell_main_menu::open_single_player_shell(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.persistence.repository,
            ),
            Action::Options => ShellExitThen::OpenLauncherOptions.run(state),
            Action::MoviesAndCredits => super::shell_movies_credits::open_movies_credits_page(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
            ),
            Action::Network | Action::WwOnline if state.process_assets.uses_client_catalog() => {
                super::shell_main_menu::open_shell_notice(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    "This mod's client catalog is available in Skirmish. Choose No mod under Options, Mods to play online or on a network.".into(),
                );
            }
            Action::Network | Action::WwOnline => {
                state.process_assets.read_mod_files_ahead();
                match action {
                    Action::Network => {
                        crate::app::online_driver::lan::open_lan_lobby(state);
                    }
                    _ => {
                        let provider = state.frontend.wol_test.capture_provider();
                        crate::app::online_driver::wol::route(
                            state,
                            crate::app::online_driver::wol::WolCall::OpenWelcome(provider),
                        );
                    }
                }
            }
        }
    }

    fn confirm_edition_switch(state: &mut AppState, ra2: bool) {
        let settings_dir = state
            .config
            .game_config()
            .map(|config| config.paths.settings_dir());
        if let Err(error) = state.settings.save_edition(ra2, settings_dir) {
            log::warn!(
                target: "vera20k::app::shell_main_menu",
                "Could not save the selected game edition: {error}"
            );
            super::shell_main_menu::open_shell_notice(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                crate::i18n::tr("VERA:SwitchEditionNotSaved"),
            );
            return;
        }

        let encrypted = active_mod_is_encrypted(&state.process_assets, &state.frontend);
        state
            .exit
            .ask_restart(crate::app::restart::Restart::Edition { encrypted });
        let rules_source = state.frontend.chrome.rules_source();
        Self::start_quit_cascade(
            &state.platform,
            &state.renderer,
            &state.diag,
            &mut state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
        );
    }

    pub(super) fn route_shell_message_box_key(state: &mut AppState, key: vera20k_gui::Key) {
        let Some(shell_box) = state
            .frontend
            .main_menu
            .shell_message_box()
            .map(|b| b.shell_box.clone())
        else {
            return;
        };
        super::shell_main_menu::raise_shell_message_box(
            &state.frontend.main_menu,
            &mut state.dialogs,
        );
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        if key == vera20k_gui::Key::Enter
            && let Some(activate) =
                super::shell_mod_import::enter(state.frontend.main_menu.shell_message_box())
        {
            if activate {
                Self::resolve_shell_message_box(state, 0);
            }
            return;
        }
        let parts = shell_layout::shell_box_parts(&state.renderer.gpu, &shell_box);
        let event = vera20k_gui::InputEvent::Key(key);
        let mut sounds = UiSounds::default();
        let pressed = super::shell_main_menu::shell_box_input(
            &state.frontend.main_menu,
            &mut state.dialogs,
            &mut sounds,
            &shell_box,
            &parts,
            event,
        );
        play_shell_sounds(
            &state.frontend.chrome,
            &state.shell_rules,
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(answer) = pressed.and_then(|id| shell_box.answer(id)) {
            Self::resolve_shell_message_box(state, answer);
        }
    }

    // --- Campaign selection driver ---

    /// One input on the campaign page. A chosen campaign starts once the page
    /// has slid out.
    pub(super) fn campaign_page(state: &mut AppState, input: CampaignPageInput) {
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let action = match input {
            CampaignPageInput::Pointer(None) => {
                super::shell_campaign::handle_campaign_mouse_move(
                    &state.renderer.gpu,
                    &mut state.frontend.chrome,
                    &mut state.frontend.campaign_shell,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.input,
                    rules,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                );
                None
            }
            CampaignPageInput::Pointer(Some(true)) => {
                super::shell_campaign::handle_campaign_mouse_down(
                    &state.renderer.gpu,
                    &mut state.frontend.chrome,
                    &mut state.frontend.campaign_shell,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.input,
                    rules,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                );
                None
            }
            CampaignPageInput::Pointer(Some(false)) => {
                super::shell_campaign::handle_campaign_mouse_up(
                    &state.renderer.gpu,
                    &mut state.frontend.chrome,
                    &mut state.frontend.campaign_shell,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.input,
                    rules,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                )
            }
            CampaignPageInput::Key(key) => super::shell_campaign::campaign_catalog_key(
                &state.renderer.gpu,
                &state.shell_layout,
                &mut state.frontend.campaign_shell,
                &mut state.dialogs,
                &state.process_assets,
                key,
            )
            .map(CampaignAction::Select),
        };
        match action {
            Some(CampaignAction::Back) => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Campaign,
                ShellExitThen::CampaignBack,
            ),
            Some(CampaignAction::Select(selection)) => {
                if super::shell_campaign::prepare_campaign_selection(
                    &mut state.frontend.campaign_shell,
                    &mut state.persistence,
                    &mut state.settings,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    selection,
                ) {
                    Self::leave_shell_dialog_then(
                        state,
                        ShellSlideKind::Campaign,
                        ShellExitThen::StartCampaign(selection),
                    );
                }
            }
            None => {}
        }
    }

    fn commit_campaign_start(state: &mut AppState, selection: CampaignSelection) {
        let Some(startup) = super::shell_campaign::prepare_campaign_startup(
            &state.frontend.campaign_shell,
            &state.process_assets,
            &state.settings,
            selection,
        ) else {
            log::warn!(
                target: "vera20k::app::shell_campaign",
                "The selected campaign is unavailable"
            );
            super::shell_campaign::commit_campaign_back(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.campaign_shell,
                &mut state.dialogs,
                &state.persistence.repository,
            );
            return;
        };
        state.frontend.campaign_shell.set_state(None);
        state.frontend.campaign_shell.set_art(None);
        super::shell_movies_credits::destroy_current_shell_dialog(
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
        );
        state.frontend.chrome.set_shell_route(ShellRoute::MainMenu);
        state.frontend.chrome.set_first_paint_slide(None);
        let request = crate::app::loading::pump::LoadingRequest::campaign(startup);
        Self::start_campaign_scenario(state, request);
    }

    pub(super) fn start_campaign_scenario(
        state: &mut AppState,
        request: crate::app::loading::pump::LoadingRequest,
    ) {
        let movie = (|| -> anyhow::Result<Option<String>> {
            let (Some(assets), Some(rules), Some(config)) = (
                state.process_assets.manager(),
                state.process_assets.native_rules(),
                state.config.game_config(),
            ) else {
                return Ok(None);
            };
            let loaded = crate::map::source::load_map_by_name_or_path_with_assets(
                &config.paths.ra2_dir,
                request.selected_map_file(),
                assets,
            )?;
            let Some(basic) = loaded.map.ini.section("Basic") else {
                return Ok(None);
            };
            let movies = rules.movies();
            let intro = basic.read_movie("Intro", -1, movies);
            let selected = if intro == -1 {
                basic.read_movie("Brief", -1, movies)
            } else {
                intro
            };
            Ok(movies.name(selected).map(str::to_owned))
        })()
        .unwrap_or_else(|error| {
            log::warn!(
                target: "vera20k::app::shell_campaign",
                "Campaign Intro/Brief lookup failed: {error:#}"
            );
            None
        });
        state.match_state.input.set_zoom_immediate(1.0);
        if let Some(movie) = movie {
            state.audio.stop_theme();
            Self::fullscreen_movie(
                state,
                MovieStep::Start(&movie, MovieReturn::CampaignStart(Box::new(request))),
            );
        } else {
            crate::app::loading::pump::begin_loading(state, request);
        }
    }

    // --- Fullscreen movie, movie list, credits roll, and replays driver ---

    pub(super) fn handle_movie_list_mouse(state: &mut AppState, down: Option<bool>) {
        let mut sounds = UiSounds::default();
        let action = super::shell_movies_credits::handle_movie_list_mouse(
            &state.renderer.gpu,
            &mut state.frontend.chrome,
            &mut state.movies,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            state.settings.wide_main_menu(),
            down,
        );
        play_shell_sounds(
            &state.frontend.chrome,
            &state.shell_rules,
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio.sfx_player,
            sounds,
        );
        match action {
            Some(MovieListAction::PlaySelected) => {
                Self::leave_shell_dialog_then(
                    state,
                    ShellSlideKind::MovieList,
                    ShellExitThen::PlaySelectedMovie,
                );
            }
            Some(MovieListAction::BackToMoviesAndCredits) => {
                Self::leave_shell_dialog_then(
                    state,
                    ShellSlideKind::MovieList,
                    ShellExitThen::OpenMoviesCredits,
                );
            }
            None => {}
        }
    }

    /// The fullscreen movie: start one, end it early, or run its frame. A
    /// movie that ends, or one that cannot play, returns where its
    /// [`MovieReturn`] says; answers whether it did.
    pub(super) fn fullscreen_movie(state: &mut AppState, step: MovieStep<'_>) -> bool {
        let return_to = match step {
            MovieStep::Start(name, return_to) => {
                super::shell_movies_credits::destroy_current_shell_dialog(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                );
                state.movies.close_list();
                let stem = movie_stem(name);
                state
                    .settings
                    .note_movie_played(MovieCatalog::for_launch(), stem);
                play_movie(
                    &state.platform,
                    &state.renderer,
                    &mut state.frontend.chrome,
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &state.settings,
                    &mut state.movie_player,
                    stem,
                    return_to,
                )
            }
            MovieStep::Finish => super::shell_movies_credits::finish_fullscreen_movie(
                &mut state.movie_player,
                &mut state.audio,
            ),
            MovieStep::Advance => super::shell_movies_credits::advance_fullscreen_movie(
                &state.renderer.gpu,
                &mut state.movie_player,
                &mut state.audio,
                &state.settings,
            ),
        };
        let Some(return_to) = return_to else {
            return false;
        };
        match return_to {
            MovieReturn::StartupLogo | MovieReturn::StartupIntro => {
                state.platform.window.request_redraw();
            }
            MovieReturn::MoviesAndCredits => super::shell_movies_credits::open_movies_credits_page(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
            ),
            MovieReturn::MovieList => super::shell_movies_credits::open_movie_list(
                &state.renderer.gpu,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
                &state.settings,
            ),
            MovieReturn::CampaignStart(request) => {
                crate::app::loading::pump::begin_loading(state, *request)
            }
            MovieReturn::CampaignLoaded(result) => {
                crate::app::loading::transitions::apply_map_load_result(state, *result)
            }
            MovieReturn::RunningScenario => {
                state.frontend.chrome.set_screen(GameScreen::InGame);
                state.platform.window.request_redraw();
            }
            MovieReturn::CampaignResult(destination) => {
                Self::complete_scenario_exit(state, *destination)
            }
            MovieReturn::CampaignVictory(victory) => {
                Self::advance_campaign_victory(state, *victory)
            }
            MovieReturn::CampaignDefeat(defeat) => Self::open_campaign_replay_prompt(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                *defeat,
            ),
        }
        true
    }

    /// The credits roll: start it, or run its frame. A roll that ends after
    /// a match resumes the shell.
    pub(super) fn credits_roll(state: &mut AppState, step: CreditsStep) {
        let action = match step {
            CreditsStep::Start(return_to) => super::shell_movies_credits::start_credits_roll(
                &state.renderer,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &mut state.settings,
                return_to,
            ),
            CreditsStep::Advance => super::shell_movies_credits::advance_credits_roll(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
                &mut state.audio,
                &mut state.settings,
            ),
        };
        if let Some(CreditsReturnAction::ResumeShellAfterMatch) = action {
            Self::resume_shell_after_match(state);
        }
    }

    // --- Esc shell menu driver ---

    pub(super) fn shell_menu_key<R>(
        platform: &PlatformState,
        config: &crate::app::config::Config,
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
                &frontend.slide_context(),
                movie_player.is_playing(),
                movies,
                shell_layout,
                &match_state.session,
                match_state.session_mode(),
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
        let my_info = screen == ScreenPage::Wol
            && matches!(
                frontend.wol.as_ref().map(|visit| visit.page()),
                Some(super::shell_wol::WolPage::MyInformation(_))
            );
        let escape =
            gui_input(Some(KeyCode::Escape), false, event.text.as_deref()).filter(|_| !my_info);
        let controller = &mut *dialogs;
        if escape.is_some_and(|escape| controller.on_input(escape)) {
            return true;
        }
        controller.discard_cancelled();
        super::shell_menu::open_shell_menu(
            platform,
            config,
            renderer,
            shell_art,
            &frontend.chrome,
            &mut frontend.main_menu,
            dialogs,
            process_assets,
            strings,
            launcher_audio_available,
            options_profile,
        );
        true
    }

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
            | ScreenPage::GetMods
            | ScreenPage::Campaign => true,
            ScreenPage::LoadSavedGame => {
                super::shell_load_saved_game::load_saved_game_leaves_escape(saved_games.browser())
            }
            ScreenPage::LanLobby => crate::app::shell_lan::leaves_escape(frontend.lan.as_ref()),
            ScreenPage::NetworkSetup if !chooser_open => {
                let ctx = frontend.setup_view_ctx(&match_state.session, match_state.session_mode());
                crate::app::input::multiplayer_setup::leaves_escape(
                    renderer,
                    &ctx,
                    dialogs,
                    shell_layout,
                    maps,
                    rules,
                    process_assets,
                    strings,
                )
            }
            ScreenPage::Skirmish | ScreenPage::NetworkSetup => {
                super::shell_skirmish::skirmish_leaves_escape(&frontend.skirmish_shell_state)
            }
            ScreenPage::Wol => crate::app::shell_wol::wol_leaves_escape(
                frontend.wol.as_ref(),
                frontend.network_setup_protocol.as_ref(),
            ),
            _ => false,
        }
    }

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
        let (took_open_list, output) = super::shell_menu::shell_menu_pointer_output(
            &renderer.gpu,
            &renderer.bit_font,
            &mut frontend.main_menu,
            &match_state.input,
            pressed,
        );
        if let Some(output) = output {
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
                output,
            );
        }
        took_open_list
    }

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
        let Some(output) = super::shell_menu::close_shell_menu_list_output(&mut frontend.main_menu)
        else {
            return false;
        };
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
            output,
        );
        true
    }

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
        output: crate::ui::main_menu_dialogs::options::LauncherOptionsFrameOutput,
    ) {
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
            super::shell_menu::refresh_shell_menu_labels(
                &frontend.chrome,
                &mut frontend.main_menu,
                strings,
            );
            crate::app::persistence::options::persist_options_profile_mut(config, settings);
        }
    }

    pub(super) fn answer_shell_menu(state: &mut AppState, answer: usize) {
        match answer {
            0 => match shell_transition::current_shell_slide_target(
                &state.shell_art,
                &state.frontend.slide_context(),
                state.movie_player.is_playing(),
                &state.movies,
                &state.shell_layout,
                &state.match_state.session,
                state.match_state.session_mode(),
            ) {
                Some(kind) => {
                    Self::leave_shell_dialog_then(state, kind, ShellExitThen::OpenLauncherOptions);
                }
                None => ShellExitThen::OpenLauncherOptions.run(state),
            },
            2 => {
                Self::prepare_shell_terminal_exit(state);
                ShellExitThen::ConfirmQuit.run(state);
            }
            _ => {}
        }
    }

    pub(crate) fn close_shell_menu_at_launch(state: &mut AppState) {
        if state
            .frontend
            .main_menu
            .keyboard_dialog()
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
            ShellExitThen::OpenLauncherOptions.run(state);
        }
        let rules_source = state.frontend.chrome.rules_source();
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
            .main_menu
            .shell_message_box()
            .is_some_and(ShellMessageBox::keeps_page)
        {
            super::shell_main_menu::close_shell_message_box_from_controller(
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            );
        }
    }

    // --- Desktop updater poll driver ---

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(super) fn poll_updater(state: &mut AppState) -> Option<Instant> {
        let main_menu_ready = state.frontend.updater.has_pending_offer() && {
            let rules = crate::app::shell_rules::active_rules(
                state.frontend.chrome.rules_source(),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            crate::app::state::main_menu_at_rest(
                &state.platform,
                &state.renderer,
                &state.shell_art,
                &state.frontend,
                &state.movie_player,
                &state.movies,
                &state.match_state,
                rules,
                &state.settings,
                &state.saved_games,
                &state.startup,
                &state.exit,
            ) || crate::app::state::main_menu_not_shown(&state.frontend)
        };
        let polled = crate::app::updater::poll(
            &state.platform,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.frontend.updater,
            &mut state.dialogs,
            &state.process_assets,
            &state.strings,
            &state.settings,
            main_menu_ready,
        );
        match polled.effect {
            Some(crate::app::updater::UpdateEffect::LeaveMainMenuForOffer) => {
                Self::leave_shell_dialog_then(
                    state,
                    ShellSlideKind::MainMenu,
                    ShellExitThen::OpenUpdateOffer,
                );
            }
            Some(crate::app::updater::UpdateEffect::ConfirmQuit) => {
                ShellExitThen::ConfirmQuit.run(state)
            }
            None => {}
        }
        polled.next
    }

    // --- Mods and Get Mods page mouse driver ---

    pub(super) fn handle_mods_mouse(state: &mut AppState, down: Option<bool>) {
        let page = crate::app::input::precedence::route_page(
            &state.frontend,
            &state.saved_games,
            &state.movies,
        );
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        if page == ScreenPage::GetMods {
            if super::shell_get_mods::handle_get_mods_mouse(
                &state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &state.frontend.mods,
                &mut state.dialogs,
                &state.shell_layout,
                &state.match_state.input,
                rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio.sfx_player,
                &state.settings,
                down,
            ) {
                let then = ShellExitThen::CloseGetMods;
                Self::leave_shell_dialog_then(state, ShellSlideKind::GetMods, then);
            }
            return;
        }
        let then = match super::shell_mods::handle_mods_mouse(
            &state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.frontend.mods,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state.input,
            rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio.sfx_player,
            &state.settings,
            down,
        ) {
            Some(ModsAction::BackToOptions) => ShellExitThen::CloseMods,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Some(ModsAction::GetMods) => ShellExitThen::OpenGetMods,
            None => return,
        };
        Self::leave_shell_dialog_then(state, ShellSlideKind::Mods, then);
    }

    // --- Skirmish, Choose Map, and Random Map Entry drivers ---

    /// The Random Map page: it slides out to accept or cancel, its map
    /// generation runs, or its accepted map is put to use. Answers, for the
    /// generation, whether the page changed.
    pub(super) fn random_map(state: &mut AppState, step: RandomMapStep) -> bool {
        let (leave, changed) = match step {
            RandomMapStep::Leave(leave) => (leave, false),
            RandomMapStep::Poll => {
                let (changed, accept_ready) = super::shell_random_map::poll_random_map_generation(
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.skirmish_aux,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &mut state.match_state.sim_runtime,
                    &mut state.process_assets,
                    &state.random,
                );
                if !accept_ready {
                    return changed;
                }
                (RandomMapLeave::Accept, changed)
            }
            RandomMapStep::Accept => {
                let layout = shell_layout::choose_map_layout(
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    state.frontend.chrome.shell_route(),
                    &state.frontend.skirmish_shell_state,
                );
                let selection = super::shell_random_map::accept_random_map_setup(
                    state.config.game_config(),
                    &layout,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.skirmish_aux,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &mut state.maps,
                    &state.match_state.session,
                    &state.process_assets,
                );
                if let Some(selection) = selection {
                    Self::choose_map(state, ChooseMapInput::Use(selection));
                }
                super::shell_random_map::show_choose_map_after_random_map(
                    &mut state.frontend.skirmish_shell_state,
                );
                state.platform.window.request_redraw();
                return false;
            }
        };
        let then = match leave {
            RandomMapLeave::Accept => ShellExitThen::AcceptRandomMap,
            RandomMapLeave::Cancel => ShellExitThen::CancelRandomMap,
        };
        Self::leave_shell_dialog_then(state, ShellSlideKind::RandomMap, then);
        changed
    }

    /// The Choose Map page: a pointer message (`down`: `None` moves) or key
    /// on its prompt, its search's Backspace, the page sliding out, or its
    /// map put to use. Answers whether the prompt or the search took the
    /// input.
    pub(super) fn choose_map(state: &mut AppState, input: ChooseMapInput) -> bool {
        use crate::ui::shell::modal::control::OK;
        // The prompt's hit, and for a pointer message its `down`.
        let (prompt, dialog, answer, pointer) = match input {
            ChooseMapInput::Leave(leave) => {
                let then = match leave {
                    ChooseMapLeave::UseSavedSeed(file) => ShellExitThen::ChooseMapSavedSeed(file),
                    ChooseMapLeave::UseSelection => ShellExitThen::ChooseMapSelection,
                    ChooseMapLeave::FinishGeneration { accept } => {
                        // The editor already slid out before the question.
                        if accept {
                            ShellExitThen::AcceptRandomMap.run(state);
                        } else {
                            ShellExitThen::CancelRandomMap.run(state);
                        }
                        return true;
                    }
                    ChooseMapLeave::UseMission(pick) => ShellExitThen::ChooseMission(pick),
                    ChooseMapLeave::Cancel => ShellExitThen::CloseChooseMap,
                    ChooseMapLeave::CreateRandomMap => ShellExitThen::ChooseMapRandomMap,
                };
                Self::leave_shell_dialog_then(state, ShellSlideKind::ChooseMap, then);
                return true;
            }
            ChooseMapInput::Use(selection) => {
                use_chosen_map(
                    state.config.game_config(),
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &mut state.match_state,
                    &state.process_assets,
                    selection,
                );
                return true;
            }
            #[cfg(any(target_os = "android", target_os = "horizon"))]
            ChooseMapInput::Backspace => {
                let rules = crate::app::shell_rules::active_rules(
                    state.frontend.chrome.rules_source(),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let on_choose_map_screen = matches!(
                    crate::app::input::precedence::input_layer(
                        &state.platform,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend,
                        &state.movie_player,
                        &state.movies,
                        &state.match_state,
                        rules,
                        &state.settings,
                        &state.saved_games,
                        &state.exit,
                    ),
                    crate::app::input::precedence::InputLayer::Screen(
                        ScreenPage::NetworkSetup | ScreenPage::Skirmish
                    )
                );
                return super::shell_skirmish::choose_map_search_input(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.dialogs,
                    &state.maps,
                    on_choose_map_screen,
                    vera20k_gui::InputEvent::Key(vera20k_gui::Key::Backspace),
                );
            }
            ChooseMapInput::Pointer(down) => {
                let mut sounds = UiSounds::default();
                let Some((prompt, dialog, pressed)) =
                    super::shell_skirmish::choose_map_prompt_pointer_hit(
                        &state.renderer,
                        &state.frontend.chrome,
                        &state.frontend.main_menu,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                        &state.match_state.input,
                        &mut sounds,
                        down,
                    )
                else {
                    return false;
                };
                play_shell_sounds(
                    &state.frontend.chrome,
                    &state.shell_rules,
                    &state.match_state.sim_runtime,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    sounds,
                );
                (prompt, dialog, pressed, Some(down))
            }
            ChooseMapInput::Key { enter } => {
                let Some((prompt, dialog, answer)) =
                    super::shell_skirmish::choose_map_prompt_key_hit(
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                        enter,
                    )
                else {
                    return false;
                };
                (prompt, dialog, answer, None)
            }
        };
        if let Some(id) = answer {
            let leave = super::shell_skirmish::answer_choose_map_prompt(
                &state.platform,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.maps,
                &state.match_state.session,
                prompt,
                id == OK,
            );
            if let Some(leave) = leave {
                Self::choose_map(state, ChooseMapInput::Leave(leave));
            }
            super::shell_skirmish::drop_choose_map_prompt(
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                dialog,
            );
            if pointer.is_some() {
                Self::skirmish_pointer(state, None);
            }
        }
        // A key, a press or a release redraws; a move does not.
        if pointer != Some(None) {
            state.platform.window.request_redraw();
        }
        true
    }

    pub(super) fn apply_skirmish_leave(state: &mut AppState, leave: SkirmishLeave) {
        match leave {
            SkirmishLeave::Start(session) => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Skirmish,
                ShellExitThen::StartSkirmish(Box::new(session)),
            ),
            SkirmishLeave::Back => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Skirmish,
                ShellExitThen::SkirmishBack,
            ),
            SkirmishLeave::ChooseMap => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Skirmish,
                ShellExitThen::SkirmishChooseMap,
            ),
            SkirmishLeave::SwitchLayout => {
                super::shell_skirmish::switch_skirmish_layout(
                    &state.platform.window,
                    &state.config,
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &state.maps,
                    &mut state.settings,
                );
            }
            SkirmishLeave::SwitchProfile(target_id) => {
                let result = super::shell_play_profiles::switch_profile_by_id(
                    &mut state.platform,
                    &state.config,
                    &mut state.renderer,
                    &mut state.shell_art,
                    &mut state.shell_layout,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &mut state.match_state.match_presentation,
                    &state.frontend.play_profiles,
                    &mut state.dialogs,
                    &mut state.process_assets,
                    &mut state.settings,
                    &target_id,
                );
                if let Ok(Some(message)) | Err(message) = result {
                    state
                        .frontend
                        .skirmish_shell_state
                        .statics_mut()
                        .hover(&message, Instant::now());
                    state.platform.window.request_redraw();
                }
            }
            SkirmishLeave::OpenPlayProfiles => {
                super::shell_play_profiles::open_play_profiles_page(
                    &state.config,
                    &state.renderer.gpu,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.skirmish_shell_state,
                    &state.frontend.multiplayer_shell_runtime,
                    &mut state.frontend.play_profiles,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.settings,
                    crate::app::play_profiles::PlayProfilesReturn::Skirmish,
                );
            }
            SkirmishLeave::SelectCopilot(file) => {
                super::shell_skirmish::select_copilot_from_skirmish(
                    &state.platform.window,
                    &state.config,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.process_assets,
                    &mut state.settings,
                    file,
                );
            }
        }
    }

    pub(super) fn handle_skirmish_back(state: &mut AppState) {
        super::shell_skirmish::prepare_skirmish_back(
            &state.frontend.skirmish_shell_state,
            &mut state.frontend.multiplayer_shell_runtime,
            &state.maps,
        );
        Self::apply_skirmish_leave(state, SkirmishLeave::Back);
    }

    pub(super) fn commit_skirmish_start(
        state: &mut AppState,
        session: crate::skirmish_launch::SkirmishLaunchSession,
    ) {
        super::shell_skirmish::teardown_skirmish_shell(
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
        );
        state.frontend.multiplayer_shell_runtime.persist_snapshot();
        if let Err(error) = Self::start_skirmish_session(
            state,
            session,
            &mut crate::app::match_bootstrap::OrdinaryMatchSeedClock,
        ) {
            log::error!(
                target: "vera20k::app::shell_skirmish",
                "Cannot start skirmish: {error:#}"
            );
        }
    }

    pub(super) fn start_skirmish_session(
        state: &mut AppState,
        mut session: crate::skirmish_launch::SkirmishLaunchSession,
        clock: &mut impl crate::app::match_bootstrap::MatchSeedClock,
    ) -> anyhow::Result<()> {
        session.options.apply_fog_start();
        let accepted_random_map = state
            .frontend
            .skirmish_aux
            .random_map_retention_mut()
            .take_acceptance_for_loading(session.selected_map_file.as_deref());
        let rematch_staging = accepted_random_map
            .is_none()
            .then(|| {
                crate::app::shell_random_map::AcceptedRmgStartStaging::from_retained_staging(
                    &state.frontend.multiplayer_shell_runtime.start_staging(),
                    session.selected_map_file.as_deref(),
                )
            })
            .flatten();
        let request = match crate::app::match_bootstrap::classify_startup_session(&session) {
            crate::app::match_bootstrap::StartupSessionClassification::AcceptedExplicitFixedBattle(
                accepted,
            ) => {
                let correlation = state.match_state.session.next_match_correlation()?;
                let startup = crate::app::match_bootstrap::prepare_match_startup(
                    correlation,
                    *accepted,
                    clock,
                );
                crate::app::loading::pump::LoadingRequest::accepted_skirmish(startup)
            }
            crate::app::match_bootstrap::StartupSessionClassification::UnverifiedLegacy(reason) => {
                log::warn!(
                    target: "vera20k::app::shell_skirmish",
                    "Skirmish startup uses unverified compatibility path: {reason:?}"
                );
                let seed = crate::app::match_bootstrap::read_match_seed(clock);
                crate::app::loading::pump::LoadingRequest::unverified_legacy_skirmish(session, seed)
            }
        }
        .with_accepted_random_map(accepted_random_map)
        .with_start_staging(rematch_staging);
        Self::prepare_skirmish_loading_handoff(
            &mut state.frontend.chrome,
            &mut state.shell_art,
            &mut state.match_state.input,
            ShellRoute::Skirmish,
        );
        crate::app::loading::pump::begin_loading(state, request);
        Ok(())
    }

    /// Shared frontend-to-loading handoff for both ordinary Skirmish Start Game
    /// (`ShellRoute::Skirmish`) and hidden tactical capture (`ShellRoute::MainMenu`,
    /// which intentionally bypasses the 0x102 Start Game input/slide transaction).
    pub(crate) fn prepare_skirmish_loading_handoff(
        chrome: &mut crate::app::frontend::shell_chrome::ShellChromeOwner,
        shell_art: &mut ShellArt,
        input: &mut MatchInputState,
        return_route: ShellRoute,
    ) {
        chrome.set_shell_route(return_route);
        chrome.set_first_paint_slide(None);
        shell_art.clear_map_preview();
        input.set_zoom_immediate(1.0);
    }

    /// One pointer message on the Skirmish page (`down`: `None` moves). The
    /// validation box, the Choose Map prompt and a dialog over the page each
    /// take it before the page does.
    pub(super) fn skirmish_pointer(state: &mut AppState, down: Option<bool>) {
        use crate::ui::skirmish_shell::SkirmishShellDialog;
        use crate::ui::skirmish_shell::page::Pointer;
        let at = match down {
            None => Pointer::Move,
            Some(true) => Pointer::Down,
            Some(false) => Pointer::Up,
        };
        if let Some(down) = down {
            let mut sounds = UiSounds::default();
            let taken = super::shell_skirmish::route_validation_modal_mouse(
                &state.platform.window,
                &state.renderer,
                &state.frontend.chrome,
                &state.frontend.main_menu,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                &state.match_state.input,
                &mut sounds,
                down,
            );
            play_shell_sounds(
                &state.frontend.chrome,
                &state.shell_rules,
                &state.match_state.sim_runtime,
                &state.process_assets,
                &mut state.audio.sfx_player,
                sounds,
            );
            if taken {
                return;
            }
        }
        if Self::choose_map(state, ChooseMapInput::Pointer(down)) {
            return;
        }
        let setup_open = crate::app::shell_network_setup::setup_dialog_open(
            state.frontend.network_setup_protocol.as_ref(),
        );
        let top = state.frontend.skirmish_shell_state.top_dialog();
        let mut sounds = UiSounds::default();
        let mut random_map_leave = None;
        let mut choose_map_leave = None;
        let covered = match top {
            Some(SkirmishShellDialog::Skirmish) => super::shell_skirmish::route_game_options_mouse(
                &state.platform,
                &state.config,
                &state.renderer,
                &state.shell_art,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                &state.maps,
                &state.match_state.input,
                &mut state.process_assets,
                &state.strings,
                &mut sounds,
                &mut state.settings,
                at,
            ),
            Some(SkirmishShellDialog::SeedBrowser) if down.is_some() => {
                let _ = super::shell_saved_seeds::saved_seed_browser_pointer(
                    state.config.game_config(),
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.skirmish_aux,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &state.maps,
                    &state.match_state.input,
                    &state.match_state.session,
                    &mut state.match_state.sim_runtime,
                    &mut state.process_assets,
                    &state.strings,
                    &mut state.random,
                    &mut sounds,
                    down,
                );
                true
            }
            Some(SkirmishShellDialog::SeedBrowser) => {
                super::shell_saved_seeds::update_saved_seed_browser_scroll(
                    state.config.game_config(),
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.skirmish_aux,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &state.maps,
                    &state.match_state.input,
                    &state.match_state.session,
                    &mut state.match_state.sim_runtime,
                    &mut state.process_assets,
                    &state.strings,
                    &mut state.random,
                    &mut sounds,
                    true,
                );
                true
            }
            Some(SkirmishShellDialog::Setups) => {
                if down.is_some() {
                    super::shell_skirmish_setups::skirmish_setups_pointer(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.maps,
                        &state.match_state.input,
                        &state.strings,
                        &mut sounds,
                        down,
                    );
                    if state
                        .frontend
                        .skirmish_shell_state
                        .setups_browser()
                        .is_none()
                    {
                        crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
                            state
                                .config
                                .game_config()
                                .map(|cfg| cfg.paths.settings_dir()),
                            state.config.active_mod_profile(),
                            &mut state.frontend.skirmish_shell_state,
                            &state.settings,
                        );
                    }
                }
                if down != Some(false) {
                    super::shell_skirmish_setups::update_skirmish_setups_scroll(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.maps,
                        &state.match_state.input,
                        &state.strings,
                        &mut sounds,
                        down.is_none(),
                    );
                }
                true
            }
            Some(SkirmishShellDialog::RandomMap) => {
                random_map_leave = match down {
                    Some(true) => {
                        let _ = super::shell_random_map::handle_random_map_setup_mouse_down(
                            &state.platform.window,
                            &state.renderer,
                            &state.shell_art,
                            &state.frontend.chrome,
                            &mut state.frontend.skirmish_shell_state,
                            &mut state.frontend.skirmish_aux,
                            &mut state.dialogs,
                            &state.match_state.input,
                            &mut sounds,
                        );
                        None
                    }
                    Some(false) => super::shell_random_map::handle_random_map_setup_mouse_up(
                        &mut state.platform,
                        &state.config,
                        &state.renderer,
                        &mut state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        state.frontend.scores.coop_score_page_mut(),
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        &mut state.match_state.sim_runtime,
                        &mut state.process_assets,
                        &state.strings,
                        &state.random,
                        &mut sounds,
                    ),
                    None => {
                        super::shell_random_map::handle_random_map_setup_mouse_move(
                            &state.platform.window,
                            &state.renderer,
                            &state.frontend.chrome,
                            &mut state.frontend.skirmish_shell_state,
                            &mut state.dialogs,
                            &state.match_state.input,
                            &state.strings,
                            &mut sounds,
                        );
                        None
                    }
                };
                true
            }
            Some(SkirmishShellDialog::ChooseMap) => {
                choose_map_leave = match down {
                    Some(true) => {
                        super::shell_skirmish::handle_choose_map_modal_mouse_down(
                            &state.platform,
                            &state.config,
                            &state.renderer,
                            &state.shell_art,
                            &state.frontend.chrome,
                            &mut state.frontend.skirmish_shell_state,
                            &mut state.frontend.skirmish_aux,
                            &mut state.frontend.multiplayer_shell_runtime,
                            &mut state.dialogs,
                            &mut state.maps,
                            &state.match_state.input,
                            &state.match_state.session,
                            setup_open,
                            &state.strings,
                            &mut sounds,
                        )
                        .1
                    }
                    Some(false) => super::shell_skirmish::handle_choose_map_modal_mouse_up(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        setup_open,
                        &state.strings,
                        &mut sounds,
                    ),
                    None => super::shell_skirmish::choose_map_pointer(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        setup_open,
                        &state.strings,
                        &mut sounds,
                        Pointer::Move,
                    ),
                };
                true
            }
            None => true,
        };
        play_shell_sounds(
            &state.frontend.chrome,
            &state.shell_rules,
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(leave) = random_map_leave {
            Self::random_map(state, RandomMapStep::Leave(leave));
        }
        if let Some(leave) = choose_map_leave {
            Self::choose_map(state, ChooseMapInput::Leave(leave));
        }
        if down.is_none() && matches!(top, Some(SkirmishShellDialog::ChooseMap)) {
            super::shell_skirmish::update_choose_map_modal_status_help(
                &state.platform.window,
                &state.shell_art,
                &mut state.frontend.skirmish_shell_state,
                &state.dialogs,
                &state.maps,
                &state.match_state.input,
                &state.strings,
            );
        }
        if covered {
            return;
        }
        let (x, y) = state.match_state.input.cursor_px();
        let over_name =
            down == Some(true) && crate::ui::skirmish_shell::page::over_name(&state.dialogs, x, y);
        if over_name {
            super::shell_skirmish::close_skirmish_list(&mut state.dialogs);
        }
        let zoom = down == Some(true)
            && !over_name
            && crate::app::frontend::preview_zoom::over_box(
                &state.dialogs,
                &state.match_state.input,
                crate::ui::skirmish_shell::page::DIALOG,
            )
            && !super::shell_skirmish::skirmish_list_open(&state.dialogs);
        let held = down == Some(false)
            && crate::ui::skirmish_shell::page::pointer_held(state.dialogs.gui());
        if down.is_some()
            || state
                .frontend
                .skirmish_shell_state
                .validation_modal()
                .is_none()
        {
            let mut sounds = UiSounds::default();
            let rules = crate::app::shell_rules::active_rules(
                state.frontend.chrome.rules_source(),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            let leave = super::shell_skirmish::skirmish_page_pointer(
                &state.platform,
                &state.config,
                &state.renderer,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &state.frontend.skirmish_aux,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.dialogs,
                &state.maps,
                &state.match_state.input,
                rules,
                &state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &mut sounds,
                &state.settings,
                at,
            );
            play_shell_sounds(
                &state.frontend.chrome,
                &state.shell_rules,
                &state.match_state.sim_runtime,
                &state.process_assets,
                &mut state.audio.sfx_player,
                sounds,
            );
            if let Some(leave) = leave {
                Self::apply_skirmish_leave(state, leave);
            }
        }
        if over_name {
            let font = &state.renderer.bit_font;
            crate::ui::skirmish_shell::page::scroll_player_name(&mut state.dialogs, |text| {
                font.text_width(text)
            });
        } else if zoom {
            crate::app::frontend::preview_zoom::press_on_box(
                &state.shell_art,
                &mut state.frontend.skirmish_aux,
                &mut state.dialogs,
                &state.match_state.input,
                true,
            );
        } else if held || down.is_none() {
            let (x, y) = state.match_state.input.cursor_px();
            super::shell_skirmish::update_skirmish_shell_status_help(
                &state.platform.window,
                &state.shell_art,
                &mut state.frontend.skirmish_shell_state,
                &state.dialogs,
                &state.maps,
                &state.strings,
                x,
                y,
            );
        }
    }
}
