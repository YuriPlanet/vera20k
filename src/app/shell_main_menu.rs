use super::*;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::menu_page_render::FamilyPage;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_transition::{ShellExitThen, ShellSlideKind};
use crate::app::frontend::state::FrontendState;
use crate::app::frontend::state::ShellMessageBoxPurpose as Purpose;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::ui::main_menu_dialogs::options::LauncherParentResult;
use crate::ui::main_menu_shell::MainMenuShellState;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::page::PageCue;
use crate::ui::single_player_shell::SinglePlayerShellState;
use crate::util::time::{Duration, Instant};

/// Puts `tag`'s language in use as a pick in the Language list does:
/// from the next frame every label reads in it, as the string table takes
/// its texts and the map titles read from the table follow; the fonts
/// take its script's letter forms and reading direction by themselves
/// (`TextEngine::follow_interface_language`), as after a reload of the
/// language files. False, changing nothing, when no language file
/// provides `tag`.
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

/// Re-resolve the loaded string table and the map titles after a new
/// language, the String Keys box or its hotkey changed what labels answer.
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
    let option_labels = App::launcher_options_labels(frontend.chrome.shell_route(), strings);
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
    crate::app::input::keyboard::refresh_title(frontend.main_menu.keyboard_dialog_slot_mut(), strings);
    // The login form keeps its status line as resolved text; the rest of
    // that page resolves every frame.
    if let Some(visit) = frontend.wol.as_mut()
        && let crate::app::shell_wol::WolPage::Login(login) = &mut visit.page
    {
        for form in login.form.iter_mut().chain(login.account.iter_mut()) {
            form.refresh_text();
        }
    }
}

/// The String Keys hotkey: with the Developer box ticked, keys and texts
/// swap in place; with it off, the key does nothing.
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
    log::info!("String keys: {}", if keys { "keys" } else { "values" });
    window.request_redraw();
}

/// `Main__PrepareSession` before a LAN or WOL session: the typed-code buffer's
/// flags, then the options profile's `HIRES` byte.
pub(crate) fn clear_typed_codes_for_network_session(
    main_menu_shell_state: &mut MainMenuShellState,
    settings: &mut RetailOptionsProfile,
) {
    main_menu_shell_state
        .typed_codes
        .clear_for_network_session();
    settings.prepare_network_session();
}

/// The startup error card's title and text, in the language in use: the card
/// draws VERA's bundled fonts, so any script and any path shows as it is.
/// `menu_assets` says the game archives loaded; `details` is the failure.
/// A `windows` player starts vera20k.exe from a folder of their choosing; the
/// macOS app and the Linux AppImage keep config.toml in their data folder and
/// set up the game folder on first launch (`app_bundle`), or else ask for the
/// game in their own game folder (`StartupFiles::copy_game_to`).
fn shell_error_card(
    windows: bool,
    files: &crate::app::startup::StartupFiles,
    menu_assets: bool,
    game_files: Option<&std::path::Path>,
    log_file: Option<&std::path::Path>,
    details: &str,
) -> (String, String) {
    use crate::app::startup::StartupProblem;
    use crate::i18n::{tr, tr_fill};

    let config = files.config_file.as_deref().map_or_else(
        || "config.toml".to_owned(),
        |path| path.display().to_string(),
    );
    let log = log_file.map_or_else(
        || tr("VERA:NoLogWritten"),
        |path| path.display().to_string(),
    );
    let (title, mut text) = match &files.problem {
        Some(StartupProblem::ConfigFile) => (
            tr("VERA:ConfigUnreadable"),
            tr_fill(
                "VERA:ConfigUnreadableText",
                &[("config", &config), ("log", &log)],
            ),
        ),
        Some(StartupProblem::Settings(folder)) => {
            let folder = folder.as_deref().map_or_else(
                || tr("VERA:SettingsFolderUnknown"),
                |folder| folder.display().to_string(),
            );
            (
                tr("VERA:SettingsFolderUnusable"),
                tr_fill(
                    "VERA:SettingsFolderUnusableText",
                    &[("folder", &folder), ("config", &config), ("log", &log)],
                ),
            )
        }
        None => {
            // No archives at all means the installation is missing or wrong;
            // some archives but no menu artwork means the install is
            // incomplete. Say which, so the player is not sent looking for
            // files that are present.
            let title = tr(if menu_assets {
                "VERA:GameMenuUnavailable"
            } else {
                "VERA:GameFilesNotFound"
            });
            // The app bundle and the AppImage play a game copied into their
            // own game folder; the card's buttons open it and start again.
            let advice = match files.copy_game_to() {
                Some(folder) => tr_fill(
                    "VERA:GameFilesAdviceCopy",
                    &[("own_folder", &folder.display()), ("config", &config)],
                ),
                None => tr_fill(
                    match windows {
                        true => "VERA:GameFilesAdviceWindows",
                        false => "VERA:GameFilesAdviceUnix",
                    },
                    &[("config", &config)],
                ),
            };
            let game_files = game_installation_label(game_files);
            (
                title,
                tr_fill(
                    "VERA:GameFilesNeededText",
                    &[
                        ("advice", &advice),
                        ("game_files", &game_files),
                        ("log", &log),
                    ],
                ),
            )
        }
    };
    text.push_str("\n\n");
    text.push_str(&tr_fill("VERA:StartupDetails", &[("details", &details)]));
    (title, text)
}

/// What the card and the import dialog name as the game installation.
///
/// An unconfigured Android launch resolves the installation to the fallback
/// `<data_dir>/ra2` folder (`util::config::android_unconfigured_asset_root`).
/// Naming that nonexistent path sends the player looking for game files that
/// were never there, so on Android the fallback reads as "no installation
/// configured". The desktop builds keep printing whatever path they resolved.
///
/// One function for both screens: the import dialog sits on the same card and
/// must never name a path the card behind it has stopped naming.
fn game_installation_label(game_files: Option<&std::path::Path>) -> String {
    game_files.map_or_else(
        || crate::i18n::tr("VERA:NoGameInstallation"),
        |path| {
            if cfg!(target_os = "android")
                && crate::util::config::android_unconfigured_asset_root()
                    .ok()
                    .as_deref()
                    == Some(path)
            {
                crate::i18n::tr("VERA:NoGameInstallation")
            } else {
                path.display().to_string()
            }
        },
    )
}

/// VERA: whether the campaign and Cooperative scores show their wide pages in
/// this window, as their layouts decide (`CampaignScorePage::layout`,
/// `input::coop_score::layout`).
fn campaign_score_wide(renderer: &RendererState, shell_layout: &ShellLayout) -> bool {
    let (w, h) = shell_layout::shell_screen_size(&renderer.gpu);
    shell_layout.wide() && crate::ui::shell::menu_page::wide_scale(w as i32, h as i32).is_some()
}

/// What an input handler or poll asks its entry point to run, at the point it
/// returned ([`App::apply_step`]).
#[must_use = "a step runs only when App::apply_step applies it"]
pub(crate) enum ClientStep {
    RoomNotice(&'static str),
    CloseReplays,
    WatchReplay(ShellSlideKind),
    ReturnToReplays,
    StartNetworkGame(crate::ui::multiplayer_setup::SetupDialog, u32),
    /// `leave_shell_dialog(kind, then)`: slide out, run `then` when the slide ends.
    Leave(ShellSlideKind, ShellExitThen),
    /// A route change or rebuild step that runs at once.
    Now(ShellExitThen),
}

/// One thing a transport service's translator would have applied, in its
/// order ([`App::apply_service_steps`]).
#[must_use = "a step runs only when App::apply_service_steps applies it"]
pub(crate) enum ServiceStep {
    /// `shell_network_setup::service_event(event)`: its error stops the list.
    Setup(crate::app::shell_network_setup::NetworkSetupEvent),
    /// A page step or a rebuild step ([`App::apply_step`]).
    Client(ClientStep),
}

impl App {
    /// Shared pre-dialog Session read: Skirmish at52E11E and LAN (including
    /// failed IPX admission) at52E37D. Preferences stay in their process
    /// caches; the original reads INI8870C0, not disk.
    /// VERA starts network selection from cold Rules so an earlier map cannot
    /// add Countries or replace the choices a peer is about to accept.
    pub(crate) fn prepare_multiplayer_settings(
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        shell_rules: &mut crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        random: &crate::app::process_random::ProcessRandom,
        mode: crate::app::match_runtime::session::SessionMode,
    ) -> bool {
        process_assets.clear_room_inis();
        if mode.is_network()
            && let Some(owner) = process_assets.native_rules_mut_with_tile_cache().0
            && let Err(error) = owner.reset_for_network_match()
        {
            frontend.main_menu.set_shell_error(Some(format!(
                "Could not prepare network rules. Restart the game and try again.\n{error}"
            )));
            return false;
        }
        // VERA: setup screens start from the player's own Options switches,
        // which a previous room's replaced; a room's agreement plays its
        // host's.
        process_assets.use_own_personal_rules();
        //6980D6→6722F0 and475540 read the same process INI each visit and
        // may allocate a Country before the52E123 body pass.
        frontend
            .multiplayer_shell_runtime
            .read_multiplayer_settings(process_assets);
        let main = crate::app::state::process_main_draws(random.main());
        (match_state.session).prepare_multiplayer_settings(&main);
        process_assets.refresh_multiplayer_country_bodies();
        // These are compatibility projections of the one process registry.
        // A finished world can remain resident behind the shell. Offline
        // selection keeps its native retaining view; network selection uses
        // the startup frontend projection and the freshly rebuilt Countries.
        shell_rules.project_network_countries(process_assets);
        if !mode.is_network()
            && let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Rules)
        {
            process_assets.project_multiplayer_countries(&mut runtime.resources_mut().rules);
        }
        if let Some(rules) = shell_rules.rules() {
            (frontend.skirmish_shell_state).refresh_country_catalog(rules);
        } else if let Some(runtime) = match_state.sim_runtime.runtime() {
            (frontend.skirmish_shell_state).refresh_country_catalog(&runtime.resources.rules);
        }
        frontend
            .multiplayer_shell_runtime
            .refresh_multiplayer_country_catalog(process_assets);
        // The lobby's colour list comes from the same rules as the shell's
        // catalog above; its random draws and the room's claims follow it.
        let lobby_colors = frontend.skirmish_shell_state.lobby_colors();
        (frontend.multiplayer_shell_runtime).set_lobby_colors(lobby_colors);
        match_state.session.set_lobby_colors(lobby_colors);
        true
    }

    /// The score page `0x108` owns the result screen once its model is set
    /// and its art and the shell chrome exist; otherwise the result screen
    /// uses the asset-independent status card when retail score art is absent.
    pub(super) fn score_shell_active(shell_art: &ShellArt, frontend: &FrontendState) -> bool {
        matches!(frontend.chrome.screen(), GameScreen::MissionResult { .. })
            && frontend.scores.score_page().is_some()
            && frontend.scores.score_art().is_some()
            && shell_art.main_menu_chrome().is_some()
    }

    /// Campaign victories own the native StandaloneScore dialog `0x103`.
    /// This page has no Skirmish score-art dependency.
    pub(super) fn campaign_score_shell_active(
        shell_art: &ShellArt,
        frontend: &FrontendState,
    ) -> bool {
        matches!(frontend.chrome.screen(), GameScreen::MissionResult { .. })
            && frontend.scores.campaign_score_page().is_some()
            && shell_art.main_menu_chrome().is_some()
    }

    /// `ScoreDialog__Run` `0x005C9720` after a skirmish win or loss: the side
    /// art (`ScoreArt__Load` `0x0072D730`), then dialog `0x108` with every
    /// text its init (`0x497`) sets. The exit cascade has already restored the
    /// shell size and started SCORE.
    pub(crate) fn open_score_page(
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        process_assets: &ProcessAssets,
        strings: &Strings,
        model: crate::ui::score_shell::ScoreScreenModel,
        title: String,
        detail: String,
    ) {
        use crate::ui::score_shell::{ScorePage, ScoreTexts, format_elapsed, format_game_number};
        // The page draws the main menu's chrome, dropped for the match.
        Self::ensure_main_menu_shell_chrome(renderer, shell_art, frontend, process_assets);
        let texts = ScoreTexts {
            game: format_game_number(&model, &strings.text("TXT_GAME")),
            time: format_elapsed(&model, &strings.text("TXT_TIME_FORMAT_HOURS")),
            headers: [
                "GUI:Player",
                "GUI:Kills",
                "GUI:Losses",
                "GUI:Built",
                "GUI:Score",
            ]
            .map(|key| strings.text(key)),
        };
        // A rules set may name its own picture for this country
        // (`[EndGameScreens]`). A name the install cannot open is not fatal:
        // the side's own picture is still a correct score page, and the model
        // then names no card, so the page keeps the retail paint order.
        let mut model = model;
        if let Some(background) = model.background.as_ref()
            && !process_assets
                .manager()
                .is_some_and(|assets| assets.contains(&background.shape))
        {
            log::warn!(
                "[EndGameScreens] {} is not installed; the side's score art stays",
                background.shape
            );
            model.background = None;
        }
        // The side's own name table still supplies what the override leaves
        // out: an art with no palette keeps the side's.
        let mut art = process_assets.side_score_art(model.side);
        if let Some(background) = model.background.as_ref() {
            art.multiplayer_background = Some(background.shape.as_str());
            if let Some(palette) = background.palette.as_deref() {
                art.multiplayer_palette = Some(palette);
            }
        }
        frontend.scores.set_score_art(process_assets.manager().and_then(|assets| {
            crate::render::main_menu_shell_chrome::build_score_art(
                &renderer.gpu,
                &renderer.batch_renderer,
                assets,
                model.side,
                shell_layout::art_key_screen_width(&renderer.gpu),
                art,
                shell_layout.wide(),
            )
        }));
        frontend.scores.set_campaign_score_page(None);
        frontend.scores.set_campaign_score_art(None);
        frontend.replays.record_result(None);
        if frontend.scores.score_art().is_none() {
            log::warn!("Could not prepare the score art; the result screen falls back");
        }
        frontend.scores.set_score_page(Some(ScorePage::open(model, &texts, Instant::now())));
        frontend.chrome.set_screen(GameScreen::MissionResult { title, detail });
        dialogs.reset_to(crate::ui::score_shell::SCORE_DIALOG);
    }

    /// Open retail Campaign StandaloneScore dialog `0x103` from the app-owned
    /// projection of the campaign result fields.
    pub(crate) fn open_campaign_score_page(
        renderer: &RendererState,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        model: crate::ui::campaign_score_shell::CampaignScoreScreenModel,
        title: String,
        detail: String,
    ) {
        use crate::ui::campaign_score_shell::CampaignScorePage;

        frontend.scores.set_score_page(None);
        frontend.scores.set_score_art(None);
        Self::prepare_campaign_score_art(
            renderer,
            frontend,
            shell_layout,
            process_assets,
            model.side,
        );
        if frontend.scores.campaign_score_art().is_none() {
            log::warn!(
                "Could not prepare Campaign StandaloneScore background; Continue remains available"
            );
        }
        let now = Instant::now();
        // ScoreDialog_Handle_ScoreThemeA/B (0x1002F920/0x1002F9A0) replace the
        // literal the dialog pushes with the side's par-branch theme.
        let theme = model
            .theme
            .clone()
            .unwrap_or_else(|| crate::app::match_runtime::scenario_exit::SCORE_THEME.to_owned());
        let page = CampaignScorePage::open(&model, |key| strings.text(key), now);
        frontend.scores.set_campaign_score_page(Some(page));
        frontend.chrome.set_first_paint_slide(None);
        frontend.chrome.set_screen(GameScreen::MissionResult { title, detail });
        dialogs.reset_to(crate::ui::campaign_score_shell::CAMPAIGN_SCORE_DIALOG);
        // gamemd StandaloneScore dialog proc6C8FF0, WM_INIT6C9357..6C936C:
        // the theme starts here, after Victory685928's Win movie has returned.
        if let Some(assets) = process_assets.manager() {
            let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            let _ = audio.play_theme(&theme, assets, wall_ms);
        }
    }

    /// `ScoreArt__Load` (`0x0072D300`): prepare the active side's campaign
    /// score art for the standalone and Cooperative result pages.
    pub(super) fn prepare_campaign_score_art(
        renderer: &RendererState,
        frontend: &mut FrontendState,
        shell_layout: &ShellLayout,
        process_assets: &ProcessAssets,
        side: i32,
    ) {
        let wide = campaign_score_wide(renderer, shell_layout);
        frontend.scores.set_campaign_score_art(process_assets.manager().and_then(|assets| {
            crate::render::main_menu_shell_chrome::build_campaign_score_art(
                &renderer.gpu,
                &renderer.batch_renderer,
                assets,
                side,
                shell_layout::art_key_screen_width(&renderer.gpu),
                process_assets.side_score_art(side),
                wide,
            )
        }));
    }

    /// VERA: the open campaign or Cooperative score's art again once the
    /// window changes between its 4:3 and wide pages, whose SCRT and SCRA
    /// differ (`build_campaign_score_art`'s `wide`).
    pub(super) fn sync_campaign_score_art(
        renderer: &RendererState,
        frontend: &mut FrontendState,
        shell_layout: &ShellLayout,
        process_assets: &ProcessAssets,
    ) {
        let wide = campaign_score_wide(renderer, shell_layout);
        let stale = frontend
            .scores.campaign_score_art()
            .filter(|art| art.wide != wide);
        if let Some(side) = stale.map(|art| art.side) {
            Self::prepare_campaign_score_art(
                renderer,
                frontend,
                shell_layout,
                process_assets,
                side,
            );
        }
    }

    /// Cooperative `+0xA4`'s campaign end (`0x00471420`): the side's score
    /// art again (`0x0072D300`, `ScoreArt__Load`), the empty backdrop, then
    /// dialog `0xBC7` with the texts its init writes. No theme changes.
    pub(crate) fn open_campaign_end_page(
        renderer: &RendererState,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        process_assets: &ProcessAssets,
        strings: &Strings,
        model: crate::ui::campaign_score_shell::CampaignEndModel,
    ) {
        use crate::ui::campaign_score_shell::{CAMPAIGN_END_DIALOG, CampaignScorePage};
        Self::prepare_campaign_score_art(
            renderer,
            frontend,
            shell_layout,
            process_assets,
            model.side,
        );
        if frontend.scores.campaign_score_art().is_none() {
            log::warn!("Could not prepare the campaign-end score art; Continue remains available");
        }
        let page = CampaignScorePage::open_campaign_end(
            model,
            |key| strings.label(key, ""),
            Instant::now(),
        );
        frontend.scores.set_campaign_score_page(Some(page));
        frontend.chrome.set_first_paint_slide(None);
        frontend.chrome.set_screen(GameScreen::MissionResult {
            title: String::new(),
            detail: String::new(),
        });
        dialogs.reset_to(CAMPAIGN_END_DIALOG);
    }

    /// Continue and VERA's result paging. Only Continue has help. Everywhere
    /// else the proc's common handler (`0x00622B50`, `WM_NCHITTEST` at
    /// `0x00622CCB..0x00622E83`) finds the dialog, a band (bands sit above
    /// the cells in Z-order) or another static without help and writes an
    /// empty text: every move writes the status line, which repaints it
    /// (`0x00615EF7`). Continue (`0x6D1`, result 1 at `0x005CA06C`) tears
    /// `0x108` down with its slide; the match then ends and the shell resumes.
    pub(super) fn handle_score_shell_mouse(state: &mut AppState, down: Option<bool>) {
        use crate::ui::score_shell::{self as score, NEXT_PAGE, PREVIOUS_PAGE};
        let layout = shell_layout::score_layout(&state.renderer.gpu, state.shell_layout.wide());
        let paged = state
            .frontend
            .scores.score_page()
            .is_some_and(|page| page.page_count() > 1);
        let has_replay = state.frontend.replays.result().is_some();
        let rect_of = |id| layout.control_or_static(id, paged, has_replay);
        let dialog = score::SCORE_DIALOG;
        let mut sounds = UiSounds::default();
        let pressed = Self::screen_page_pointer(
            &mut state.frontend,
            &mut state.dialogs,
            &state.match_state,
            &mut sounds,
            dialog,
            score::nodes,
            rect_of,
            &[],
            down,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        match pressed {
            Some(score::WATCH_REPLAY) => Self::apply_step(
                state,
                crate::app::shell_main_menu::ClientStep::WatchReplay(
                    crate::app::frontend::shell_transition::ShellSlideKind::Score,
                ),
            ),
            Some(score::CONTINUE_BUTTON) => Self::leave_shell_dialog(
                state,
                ShellSlideKind::Score,
                App::leave_mission_result_screen,
            ),
            Some(id @ (PREVIOUS_PAGE | NEXT_PAGE)) => {
                if let Some(page) = state.frontend.scores.score_page_mut() {
                    page.change_page(id == NEXT_PAGE, Instant::now());
                }
            }
            _ => {}
        }
    }

    /// `0x103`'s and `0xBC7`'s pointer: hover tracks the value statics' help,
    /// and only Continue presses. Native `0x103` Continue (`0x423`, result 1)
    /// tears the dialog down with its slide before GameExit::Victory advances
    /// the campaign; `0xBC7`'s (`0x6D1`, result 1) before Main_Game returns
    /// to the shell.
    pub(super) fn handle_campaign_score_mouse(state: &mut AppState, down: Option<bool>) {
        use crate::ui::campaign_score_shell::{CampaignScoreDialog, CampaignScoreLayout};
        let (width, height) = shell_layout::shell_screen_size(&state.renderer.gpu);
        let fills_window = shell_layout::fills_window(&state.renderer.gpu);
        let wide = state.shell_layout.wide();
        let page = state.frontend.scores.campaign_score_page();
        let dialog: CampaignScoreDialog = page.map_or_else(Default::default, |page| page.dialog);
        let layout = page.map_or_else(
            || CampaignScoreLayout::compute(Default::default(), width, height, 0),
            |page| page.layout(width, height, fills_window, wide),
        );
        state.dialogs.ensure_active(dialog.id());
        let rect_of = |id| layout.control_rect(id);
        let nodes = || dialog.nodes();
        let mut sounds = UiSounds::default();
        let pressed = Self::page_pointer(
            &mut state.dialogs,
            &state.match_state,
            &mut sounds,
            dialog.id(),
            nodes,
            rect_of,
            &[],
            down,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if pressed != Some(dialog.continue_button()) {
            return;
        }
        match dialog {
            CampaignScoreDialog::Victory => {
                // `0x423` ends the global VocHandle before the result returns.
                Self::stop_campaign_score_anim_sound(&mut state.audio.sfx_player);
                Self::leave_shell_dialog(
                    state,
                    ShellSlideKind::CampaignScore,
                    App::leave_mission_result_screen,
                );
            }
            CampaignScoreDialog::CampaignEnd => Self::leave_shell_dialog(
                state,
                ShellSlideKind::CampaignEnd,
                crate::app::cooperative_round::campaign_end_continue,
            ),
        }
    }

    /// Shared teardown for both result-screen forms: flush the deterministic log
    /// while its simulation is still alive, hand the scenario stream back to the
    /// offline shell, retaining the runtime and presentation resources.
    pub(super) fn leave_mission_result_screen(state: &mut AppState) {
        // WM_DESTROY ends 0x103's global VocHandle even when no Continue
        // command did; the stop is idempotent.
        Self::stop_campaign_score_anim_sound(&mut state.audio.sfx_player);
        // A won campaign mission continues in GameExit::Victory instead of
        // returning to the shell; read it before the teardown below.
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

    /// Retire a scenario whose outcome teardown has run: flush the
    /// deterministic log while its simulation is still alive and hand the
    /// scenario stream back to the offline shell, retaining the runtime and
    /// presentation resources.
    pub(super) fn close_finished_scenario(state: &mut AppState) {
        Self::retire_finished_scenario(state);
        Self::persist_returned_session_toggles(&mut state.frontend, &state.match_state);
        state.frontend.scores.set_score_page(None);
        state.frontend.replays.record_result(None);
        state.frontend.scores.set_campaign_score_page(None);
        // 0x0072D780 releases the score art.
        state.frontend.scores.set_score_art(None);
        state.frontend.scores.set_campaign_score_art(None);
        state.frontend.chrome.set_screen(GameScreen::MainMenu);
    }

    /// The teardown every finished scenario shares, the co-op continuation
    /// included, which never reaches Main_Game's shell return.
    pub(crate) fn retire_finished_scenario(state: &mut AppState) {
        crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
        // Main_Game48CEBF also retires ScenarioStarted after score Continue;
        // source: original gamemd.exe Main_Game48CCC0 (EBX=0 at48CCD4).
        if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {
            runtime.simulation.retire_scenario_started();
        }
        // The accepted match owns the socket until either exit path returns
        // it to the visit's shared transport owner, including score Continue.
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
        // VERA: the match's menus' picture (`prepare_in_game_pictures`).
        state.shell_art.release_in_game_pictures();
    }

    /// The main menu's chrome atlas: built at startup, dropped when a match
    /// starts (`loading::transitions`) and built again here before a shell
    /// screen reads it (the score page as it opens, the frame loop for the
    /// menu). `false` when it cannot be built: the error card
    /// (`main_menu_shell_error`) keeps the words a startup failure gets, and
    /// no frame tries again.
    pub(crate) fn ensure_main_menu_shell_chrome(
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
    ) -> bool {
        if shell_art.main_menu_chrome().is_some() {
            return true;
        }
        if frontend.main_menu.shell_error().is_some() {
            return false;
        }
        match shell_art.ensure_main_menu_chrome(renderer, process_assets) {
            Ok(ready) => ready,
            Err(error) => {
                log::warn!("{error:#}");
                frontend.main_menu.set_shell_error(Some(super::initialize::describe_startup_error(&error)));
                false
            }
        }
    }

    /// PrepareSession re-enters the active mode's shell: LAN starts a new BB,
    /// WOL its lobby 0x113, Skirmish a new0x102. The session keeps the
    /// admitted network return owner.
    pub(crate) fn resume_shell_after_match(state: &mut AppState) {
        if state.external_launch.is_external() {
            // A relay launch first reports its result to the match service;
            // its live service starts the same quit once that settles.
            if !crate::app::shell_wol::end_spawned_match(state.frontend.wol.as_mut()) {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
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
            crate::app::shell_network_setup::return_after_match(state);
            return;
        }
        if state.frontend.chrome.shell_route() == ShellRoute::Skirmish {
            Self::enter_native_skirmish_from_single_player(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.maps,
                &mut state.match_state,
                &mut state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &state.settings,
                &state.random,
            );
        }
    }

    /// `0x497` enables Load Saved Game when the scan `0x00559C20` finds a
    /// save the list reader accepts; the list `0x005596A0` uses the same
    /// reader, so an enabled button always opens a non-empty list.
    fn refresh_single_player_load_state(
        single_player_shell_state: &mut SinglePlayerShellState,
        repository: &SaveRepository,
    ) {
        single_player_shell_state.load_saved_game_enabled = repository.has_browser_entry();
    }

    pub(super) fn open_single_player_shell(
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        repository: &SaveRepository,
    ) {
        // Native destroys 0xE2 (including child 0x71A) before constructing
        // 0x100. Invalidate at the route edge rather than waiting for a paint:
        // a queued Back/Escape can otherwise return to 0xE2 before 0x100 draws
        // and incorrectly preserve the old main-menu movie timeline.
        Self::destroy_current_shell_dialog(frontend, dialogs);
        frontend.chrome.set_shell_route(ShellRoute::SinglePlayer);
        // A new 0x100 instance starts with no press or hover.
        dialogs.reset_to(crate::ui::single_player_shell::SINGLE_PLAYER_PAGE.dialog);
        Self::refresh_single_player_load_state(frontend.main_menu.single_player_shell_state_mut(), repository);
    }

    pub(super) fn close_single_player_shell(
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
    ) {
        // Result 0x12 destroys 0x100 before the main-menu loop constructs a new
        // 0xE2. Clear immediately so a same-event-loop round trip cannot reuse
        // the source dialog's movie session.
        Self::destroy_current_shell_dialog(frontend, dialogs);
        frontend.chrome.set_shell_route(ShellRoute::MainMenu);
    }

    /// A new `0x102` from Single Player's Skirmish or, after a Skirmish game,
    /// from PrepareSession: GameMode stays 5, so state `0x10` re-reads the
    /// settings and runs the Skirmish runner again (`0x0052DB09..0x0052DB24`,
    /// `0x0052E119`, `0x0052E168` -> `0x006AE2C0`). Its Back returns to
    /// Single Player either way (GameMode 0, state 1, `0x0052E175`).
    pub(super) fn enter_native_skirmish_from_single_player(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        maps: &Maps,
        match_state: &mut MatchState,
        shell_rules: &mut crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &Strings,
        options_profile: &RetailOptionsProfile,
        random: &crate::app::process_random::ProcessRandom,
    ) {
        if process_assets.uses_client_catalog()
            && (maps.modes().is_empty() || maps.catalog().shell_maps().is_empty())
        {
            Self::open_shell_notice(
                window, renderer, shell_art, frontend,
                dialogs, process_assets, strings, options_profile,
                "No playable skirmish maps were found in this mod's client catalog. Check that the full mod folder was extracted.".into(),
            );
            return;
        }
        if !Self::prepare_multiplayer_settings(
            frontend,
            match_state,
            shell_rules,
            process_assets,
            random,
            crate::app::match_runtime::session::SessionMode::Skirmish,
        ) {
            return;
        }
        // Prepare dialog 0x102 from the process-lifetime MIX list before
        // destroying its 0x100 source. Active YR's FUN_00534E50 registers the
        // neutral pair on that shared list before the shell SHPs are loaded.
        if !Self::ensure_skirmish_shell_chrome(renderer, shell_art, process_assets, options_profile)
        {
            log::warn!("Skirmish shell chrome unavailable; retaining the Single Player shell");
            return;
        }

        // Native destroys dialog 0x100 and its child 0x71A movie handle before
        // constructing 0x102. Drop the hidden Rust session as well so returning
        // to 0x100 cannot continue the pre-Skirmish RA2TS timeline.
        crate::app::frontend::main_menu_shell_render::clear_ra2ts_movie_session(
            &mut frontend.main_menu,
        );
        frontend.chrome.set_shell_route(ShellRoute::Skirmish);
        // A fresh `0x102`: its widgets build on the first sync.
        dialogs.reset_to(crate::ui::skirmish_shell::page::DIALOG);
        // A new 0x102 creates its kind-1 statics hidden (0x0060A5B0).
        frontend.skirmish_shell_state.statics_mut().reset();
        // Native constructs 0x102 fresh on every visit, and
        // `SkirmishDialog__OnSetup497` hands its controls the Session values that
        // `prepare_multiplayer_settings` just refreshed above. The retained Rust
        // controls follow that same order, so a durable record changed since the
        // last visit reaches the page instead of the page keeping its old face.
        frontend.multiplayer_shell_runtime.open_skirmish_page(
            &mut frontend.skirmish_shell_state,
            maps.catalog(),
            maps.modes(),
        );
        // The skirmish dialog (0x102) slides its controls in on first paint like
        // every shell dialog; the per-frame slide trigger starts that wave once
        // the skirmish shell becomes the showing screen. Clear any stale wave
        // from the source shell here so the trigger restarts cleanly.
        frontend.chrome.set_first_paint_slide(None);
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
        let error = frontend
            .main_menu
            .ensure_shell_error(|| crate::i18n::tr("VERA:MenuResourcesMissing"))
            .to_owned();
        let game_files = game_config.map(|config| config.paths.ra2_dir.clone());
        let (title, text) =
            if crate::ui::asset_import::AVAILABLE && startup.asset_import().is_open() {
                // Same label as the card behind it: the dialog must not name a
                // fallback path the card has just stopped naming.
                let game_files_text = game_installation_label(game_files.as_deref());
                (
                    startup.asset_import().title(),
                    startup.asset_import().body(&game_files_text, ""),
                )
            } else {
                let (title, mut text) = shell_error_card(
                    cfg!(target_os = "windows"),
                    startup.files(),
                    process_assets.manager().is_some(),
                    game_files.as_deref(),
                    crate::util::logging::log_file(),
                    &error,
                );
                // The next start is without the mod (`mods::finish_start`).
                if let Some(active) = frontend.mods.active() {
                    text.push_str("\n\n");
                    text.push_str(&crate::app::mods::start_failed_text(&active.title));
                }
                // Open Folder started no file manager (`status_screen`).
                if let Some(folder) = startup.unopened_folder() {
                    text.push_str("\n\n");
                    text.push_str(&crate::i18n::tr_fill(
                        "VERA:ModsFolderIsHere",
                        &[("folder", &folder.display())],
                    ));
                }
                (title, text)
            };
        let buttons =
            crate::app::frontend::status_screen::shell_error_buttons(startup, process_assets);
        crate::app::frontend::status_screen::render(
            renderer,
            frontend.chrome.screen(),
            input,
            strings,
            startup,
            encoder,
            view,
            &title,
            &text,
            buttons,
        );
        Ok(())
    }

    /// While the Developer page's String Keys box is ticked, reload a language
    /// file rewritten in the settings folder or the checkout's `src/i18n`, so
    /// its texts (and their keys) follow without a restart, as after a pick
    /// in the Language list ([`use_language`]). Returns the next check,
    /// keeping the event loop awake for it even on a still screen.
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

    /// Construct a fresh launcher Options primary from the current retained
    /// profile, the window's full-screen state, live CSF table, and frozen
    /// process-start common audio gate. Nothing is applied here.
    pub(crate) fn open_launcher_options_dialog(
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &AppAudioRuntime,
        options_profile: &RetailOptionsProfile,
    ) {
        // State 5 destroys `0xE2` (and its RA2TS static) before Options runs;
        // closing Options creates a new `0xE2` with its own entry slide.
        Self::destroy_current_shell_dialog(frontend, dialogs);
        Self::ensure_skirmish_shell_chrome(renderer, shell_art, process_assets, options_profile);
        if shell_art.skirmish_chrome().is_none() {
            frontend.main_menu.set_shell_error(Some(crate::i18n::tr("VERA:OptionsArtworkMissing")));
            platform.window.request_redraw();
            return;
        }
        let mut dialog = Self::launcher_options_from_state(
            platform,
            &renderer.performance_overlay,
            frontend.chrome.shell_route(),
            strings,
            audio.launcher_audio_available(),
            options_profile,
        );
        dialog.select_category(
            frontend
                .main_menu.take_options_reopen_at()
                .unwrap_or(crate::ui::main_menu_dialogs::options::Category::LauncherMain),
        );
        frontend.main_menu.set_options_dialog(Some(dialog));
    }

    /// The Options values as they stand now.
    pub(crate) fn launcher_options_from_state(
        platform: &PlatformState,
        performance_overlay: &PerformanceOverlay,
        shell_route: ShellRoute,
        strings: &Strings,
        launcher_audio_available: bool,
        options_profile: &RetailOptionsProfile,
    ) -> crate::ui::main_menu_dialogs::OptionsDialogState {
        crate::app::persistence::options::launcher::launcher_options_from_state(
            platform,
            performance_overlay,
            shell_route,
            strings,
            launcher_audio_available,
            options_profile,
        )
    }

    /// The Options captions the string table names, in the language in use.
    pub(crate) fn launcher_options_labels(
        shell_route: ShellRoute,
        strings: &Strings,
    ) -> crate::ui::main_menu_dialogs::options::LauncherOptionsLabels {
        crate::app::persistence::options::launcher::launcher_options_labels(shell_route, strings)
    }

    pub(crate) fn native_launcher_options_active(
        shell_art: &ShellArt,
        frontend: &FrontendState,
    ) -> bool {
        *frontend.chrome.screen() == GameScreen::MainMenu
            && frontend.main_menu.options_dialog().is_some()
            && shell_art.skirmish_chrome().is_some()
    }

    /// Play an Options dialog's cues, then run its preview events in order;
    /// true when one picked a language, after which the dialog's captions
    /// read again ([`Self::launcher_options_labels`]).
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

    /// Android: BACK on the launcher Options page. A page other than the one
    /// Options opens on returns to that one first (the Enhancements, Experimental
    /// and Extensions pages sit beside it, and their last sidebar row is its
    /// Previous Page button); the opening page itself leaves, as its Back button
    /// does.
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
            // Slide the current page out first, then show the page Options
            // opens on — the same pair a category button plays (its sidebar
            // plate retracts, then extends), not a bare category swap.
            Self::dispatch_launcher_options_output(state, dialog);
            Self::leave_shell_dialog(state, ShellSlideKind::Options, |state| {
                let layout = crate::app::frontend::shell_layout::launcher_options_layout(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.settings,
                    Category::LauncherMain,
                );
                {
                    let Some(dialog) = state.frontend.main_menu.options_dialog_mut() else {
                        return;
                    };
                    dialog.select_category(Category::LauncherMain);
                    // The pointer still reads as hovering the old page's
                    // category button, whose help line would stay: clear it.
                    dialog.shell_mouse_move(-1, -1, &layout);
                }
                crate::app::frontend::shell_transition::invalidate_main_menu_dialog_instance(
                    &mut state.frontend,
                    &mut state.dialogs,
                );
                state.frontend.chrome.status_line_mut().reset();
            });
            return;
        }
        dialog.request_result(LauncherParentResult::Back);
        Self::dispatch_launcher_options_output(state, dialog);
    }

    /// What the dialog's controls did: its cues and preview events, then a
    /// parent result or Check for Updates; profile and audio authority remain
    /// in their owners.
    pub(crate) fn dispatch_launcher_options_output(
        state: &mut AppState,
        mut dialog: crate::ui::main_menu_dialogs::OptionsDialogState,
    ) {
        let output = dialog.drain_output();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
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
            dialog.set_labels(Self::launcher_options_labels(
                state.frontend.chrome.shell_route(),
                &state.strings,
            ));
            dialog.set_languages(crate::i18n::choices(), crate::i18n::selected_language());
        }
        match output.result {
            // 0x0055FD06 slides D5 out before opening Keyboard or returning
            // to the main menu. VERA's Mods leaves the same way.
            Some(
                result @ (LauncherParentResult::Back
                | LauncherParentResult::Keyboard
                | LauncherParentResult::Mods),
            ) => {
                state.frontend.main_menu.set_options_dialog(Some(dialog));
                Self::leave_shell_dialog(state, ShellSlideKind::Options, move |state| {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    App::commit_launcher_options_result(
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
                        result,
                    )
                });
            }
            Some(result) => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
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
                    Self::leave_shell_dialog(state, ShellSlideKind::Options, |state| {
                        // Options closes as through Back, keeping and saving
                        // its values; the main menu returns after the
                        // updater's last box.
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
                        Self::commit_launcher_options_result(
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
                            LauncherParentResult::Back,
                        );
                        crate::app::updater::open_check(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                        );
                    });
                }
            }
        }
    }

    /// `0xD5`'s teardown slide has run: commit the controls (`0x0055FAA0`),
    /// then write the profile and build `0xE2` (Main Menu, `0x005FAD10`), or
    /// run the Keyboard page or VERA's Mods page.
    pub(super) fn commit_launcher_options_result(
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
        result: crate::ui::main_menu_dialogs::options::LauncherParentResult,
    ) {
        // The key page and VERA's Mods page are children of Options: closing
        // one reopens the dialog on the page the player left. Back and
        // Terminal end the dialog for good.
        frontend.main_menu.set_options_reopen_at(match result {
            LauncherParentResult::Keyboard | LauncherParentResult::Mods => frontend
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

    /// The in-game menu's Options page has closed: the controls the player
    /// moved commit as the main menu's do, and the profile is written once.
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
            // Every hover message repaints the status line (0x00615EF7).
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
            Self::leave_shell_dialog(state, ShellSlideKind::Options, move |state| {
                if let Some(dialog) = state.frontend.main_menu.options_dialog_mut() {
                    dialog.select_category(next);
                    crate::app::frontend::shell_transition::invalidate_main_menu_dialog_instance(
                        &mut state.frontend,
                        &mut state.dialogs,
                    );
                }
            });
            return;
        }
        Self::dispatch_launcher_options_output(state, dialog);
    }

    /// Pump-terminal completion enters the same always-apply parent transaction
    /// as Back, then writes once before the caller performs unrelated exit work.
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

    /// One pointer message (`down`: `None` moves) on a family page, with its
    /// nodes on their layout rects and its runtime-disabled controls; the
    /// activated control.
    pub(super) fn family_page_pointer(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        match_state: &MatchState,
        sounds: &mut UiSounds,
        page: FamilyPage,
        wide_main_menu: bool,
        down: Option<bool>,
    ) -> Option<u16> {
        let layout = page.layout(gpu, wide_main_menu);
        let enabled = page.enabled(
            frontend.main_menu.single_player_shell_state(),
            frontend.campaign_shell.state(),
        );
        // `0x94` routes its pointer itself (`shell_campaign`), with its menu.
        let stock = crate::ui::campaign_shell::CampaignMenu::Stock;
        Self::screen_page_pointer(
            frontend,
            dialogs,
            match_state,
            sounds,
            page.dialog(),
            || page.nodes(&stock),
            |id| layout.button_rect(id),
            enabled.as_slice(),
            down,
        )
    }

    /// [`Self::page_pointer`] on the screen's own `dialog`: binds the
    /// controller to it (`ensure_active` resets only on a dialog change, so a
    /// gesture's press survives to its release), and every hover message
    /// repaints status line `0x695` (`0x00615EF7`).
    pub(super) fn screen_page_pointer(
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        match_state: &MatchState,
        sounds: &mut UiSounds,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
        rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
        enabled: &[(u16, bool)],
        down: Option<bool>,
    ) -> Option<u16> {
        dialogs.ensure_active(dialog);
        let activated = Self::page_pointer(
            dialogs,
            match_state,
            sounds,
            dialog,
            nodes,
            rect_of,
            enabled,
            down,
        );
        if down.is_none() {
            frontend.chrome.status_line_mut().repaint();
        }
        activated
    }

    /// One pointer message (`down`: `None` moves) on the top dialog `dialog`,
    /// whose controls are `nodes`: builds them once, keeps them on `rect_of`
    /// with the `enabled` overrides, routes the pointer and puts each
    /// control's cue sound in `sounds` (an enabled button's
    /// GUIMainButtonSound on mouse DOWN, `0x0061374B`). Returns the activated
    /// control.
    pub(crate) fn page_pointer(
        dialogs: &mut DialogController,
        match_state: &MatchState,
        sounds: &mut UiSounds,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
        rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
        enabled: &[(u16, bool)],
        down: Option<bool>,
    ) -> Option<u16> {
        let (x, y) = match_state.input.cursor_px();
        let event = crate::app::input::dialog_page::event_at(x, y, down);
        Self::page_input(dialogs, sounds, dialog, nodes, rect_of, enabled, event)
    }

    /// [`Self::page_pointer`] for any input: a key reaches the dialog's
    /// `Default`/`Cancel` buttons.
    pub(crate) fn page_input(
        dialogs: &mut DialogController,
        sounds: &mut UiSounds,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
        rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
        enabled: &[(u16, bool)],
        event: vera20k_gui::InputEvent,
    ) -> Option<u16> {
        Self::page_input_cued(
            dialogs, sounds, dialog, nodes, rect_of, enabled, event, true,
        )
    }

    /// [`Self::page_input`]; a list row's GenericClick goes in `sounds` only
    /// with `list_click`.
    pub(crate) fn page_input_cued(
        dialogs: &mut DialogController,
        sounds: &mut UiSounds,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
        rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
        enabled: &[(u16, bool)],
        event: vera20k_gui::InputEvent,
        list_click: bool,
    ) -> Option<u16> {
        let controller = &mut *dialogs;
        crate::ui::shell::menu_page::sync_nodes(controller, dialog, nodes, rect_of, enabled);
        controller.on_input(event);
        let events = Self::shell_page_events(dialogs, sounds, list_click);
        events.into_iter().rev().find_map(|event| match event {
            crate::ui::shell::page::PageEvent::Activated(id) => Some(id),
            _ => None,
        })
    }

    /// The shell controller's events of the last input, in order, after
    /// [`Self::take_page_cues`].
    pub(crate) fn shell_page_events(
        dialogs: &mut DialogController,
        sounds: &mut UiSounds,
        list_click: bool,
    ) -> Vec<crate::ui::shell::page::PageEvent> {
        let controller = dialogs;
        let raw = controller.drain_events();
        let events = crate::ui::shell::page::page_events(controller.gui(), raw);
        Self::take_page_cues(sounds, events, list_click)
    }

    /// Moves the sounds of `events`' control cues, in order, into `sounds`
    /// and returns the other events. A list row's GenericClick goes in only
    /// with `list_click`; otherwise the page cues it where its list proc does.
    pub(crate) fn take_page_cues(
        sounds: &mut UiSounds,
        events: Vec<crate::ui::shell::page::PageEvent>,
        list_click: bool,
    ) -> Vec<crate::ui::shell::page::PageEvent> {
        crate::app::ui_sound::take_page_cues(sounds, events, list_click)
    }

    /// A pointer message on the main menu or a menu page, and the dialog
    /// result its activated button writes.
    pub(super) fn handle_family_page_mouse(
        state: &mut AppState,
        page: FamilyPage,
        down: Option<bool>,
    ) {
        let mut sounds = UiSounds::default();
        let pressed = Self::family_page_pointer(
            &state.renderer.gpu,
            &mut state.frontend,
            &mut state.dialogs,
            &state.match_state,
            &mut sounds,
            page,
            state.settings.wide_main_menu(),
            down,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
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
                // Every result destroys 0xE2 (Exit's confirmation is state 6,
                // shown over the empty shell backdrop).
                if let Some(action) = MainMenuControlId::from_resource_id(id)
                    .map(crate::ui::main_menu_shell::action_for_control)
                    && !matches!(action, Action::None)
                {
                    Self::leave_shell_dialog(state, ShellSlideKind::MainMenu, move |state| {
                        App::handle_main_menu_shell_action(state, action)
                    })
                }
            }
            // States 0x12, 8, 9 and 0xB destroy 0x100.
            FamilyPage::SinglePlayer => {
                if let Some(action) =
                    crate::ui::single_player_shell::SinglePlayerControlId::from_resource_id(id)
                        .map(crate::ui::single_player_shell::action_for_control)
                {
                    Self::leave_shell_dialog(state, ShellSlideKind::SinglePlayer, move |state| {
                        App::handle_single_player_shell_action(state, action)
                    });
                }
            }
            FamilyPage::MoviesAndCredits => {
                if let Some(action) = crate::ui::movies_credits_shell::action_for_control(id) {
                    Self::leave_shell_dialog(
                        state,
                        ShellSlideKind::MoviesAndCredits,
                        move |state| {
                            let step = App::handle_movies_credits_action(
                                &state.renderer.gpu,
                                &mut state.frontend,
                                &mut state.movies,
                                &mut state.dialogs,
                                &state.settings,
                                action,
                            );
                            if let Some(step) = step {
                                App::apply_step(state, step);
                            }
                        },
                    );
                }
            }
            // `0x94` routes its pointer itself (`shell_campaign`).
            FamilyPage::Campaign => {}
        }
    }

    pub(super) fn handle_main_menu_shell_mouse(state: &mut AppState, down: Option<bool>) {
        Self::handle_family_page_mouse(state, FamilyPage::MainMenu, down);
    }

    /// A press (`down`) or release on the open box, after the update offer's
    /// change list and the Esc menu's settings (a press either takes is
    /// theirs). The box (`0x005D3490`, proc `0x005D36A0`) subclasses its
    /// owner-draw OK/Cancel to `0x00612B70`, which plays GUIMainButtonSound
    /// on the press (`0x0061374B`).
    pub(super) fn handle_shell_message_box_mouse(state: &mut AppState, down: bool) {
        let Some(shell_box) = state
            .frontend
            .main_menu.shell_message_box()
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
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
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
        let id = Self::shell_box_pointer(
            &state.frontend,
            &mut state.dialogs,
            &state.match_state,
            &mut sounds,
            &shell_box,
            &parts,
            Some(down),
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        // Add Mod's More and reorder buttons act inside the box.
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        if let Some(id) = id
            && super::shell_mod_import::is_preview_button(id)
        {
            Self::activate_mod_import_button(
                &mut state.platform,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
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

    /// A pointer message (`down`, or `None` for a move) on `shell_box`, open
    /// on the controller with `parts`: its owner-draw buttons (`0x00612B70`)
    /// play GUIMainButtonSound on the press. The button released on, if any.
    pub(crate) fn shell_box_pointer(
        frontend: &FrontendState,
        dialogs: &mut DialogController,
        match_state: &MatchState,
        sounds: &mut UiSounds,
        shell_box: &crate::ui::shell::modal::ShellBox,
        parts: &crate::ui::shell::modal::BoxParts,
        down: Option<bool>,
    ) -> Option<u16> {
        let (x, y) = match_state.input.cursor_px();
        let event = crate::app::input::dialog_page::event_at(x, y, down);
        Self::shell_box_input(frontend, dialogs, sounds, shell_box, parts, event)
    }

    /// [`Self::shell_box_pointer`] for any input: Enter and Escape reach
    /// the box's hidden IDOK ([`crate::ui::shell::modal::ShellBox::nodes`]).
    pub(crate) fn shell_box_input(
        frontend: &FrontendState,
        dialogs: &mut DialogController,
        sounds: &mut UiSounds,
        shell_box: &crate::ui::shell::modal::ShellBox,
        parts: &crate::ui::shell::modal::BoxParts,
        event: vera20k_gui::InputEvent,
    ) -> Option<u16> {
        let nodes = || shell_box.nodes();
        let rect_of = |id| parts.rect_of(id);
        let enabled = shell_box.enabled();
        // Add Mod's parts list selects a row without a sound.
        let list_click = !frontend
            .main_menu.shell_message_box()
            .is_some_and(|message_box| message_box.is_mod_import());
        let dialog = shell_box.dialog;
        Self::page_input_cued(
            dialogs, sounds, dialog, nodes, rect_of, &enabled, event, list_click,
        )
    }

    /// The box's answer (the button's index: callback `0x005D36A0` writes 0
    /// for `0x5AE` and 1 for control 2 or IDOK) returns to its caller once
    /// the box has closed through the controller pop (D-B3), so mouse and Esc
    /// converge on the same teardown.
    pub(super) fn resolve_shell_message_box(state: &mut AppState, answer: usize) {
        let Some(message_box) = state.frontend.main_menu.take_shell_message_box() else {
            return;
        };
        Self::close_shell_message_box_from_controller(&mut state.frontend, &mut state.dialogs);
        let yes = answer == 0;
        match message_box.purpose {
            Purpose::ShellMenu(_) => Self::answer_shell_menu(state, answer),
            Purpose::ExitGame if yes => {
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
                )
            }
            Purpose::SwitchEdition { ra2 } if yes => Self::confirm_edition_switch(state, ra2),
            Purpose::ExitGame | Purpose::SwitchEdition { .. } | Purpose::Notice => {
                state.platform.window.request_redraw();
            }
            Purpose::CampaignReplay(retry) => Self::answer_campaign_replay(state, retry, answer),
            Purpose::CampaignVictory(victory) => Self::advance_campaign_victory(state, *victory),
            Purpose::AuthoredCampaignResult(choice) => {
                crate::app::match_runtime::stage_result::answer(state, choice, answer)
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateOffer(_) => crate::app::updater::answer_offer(
                &state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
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
                &mut state.frontend,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
            ),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateCheck => crate::app::updater::cancel_check(&mut state.frontend),
            Purpose::ModRestart(folder) => Self::answer_mod_restart(
                &state.platform,
                &state.config,
                &state.renderer,
                &state.diag,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &mut state.match_state,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
                &mut state.exit,
                folder,
                yes,
            ),
            Purpose::ModFiles(which) => Self::answer_mod_files(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                which,
                yes,
            ),
            #[cfg(target_os = "android")]
            Purpose::ModNotice => state.platform.window.request_redraw(),
            #[cfg(target_os = "android")]
            Purpose::ModDelete(folder) => Self::answer_mod_delete(
                &state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &state.movies,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                &state.saved_games,
                &folder,
                yes,
            ),
            Purpose::ModMade(dir) => Self::answer_mod_made(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                &dir,
                yes,
            ),
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            Purpose::ModImport(dialog) => Self::answer_mod_import(
                &mut state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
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
            Purpose::ModAddChoice(folder) => match answer {
                0 => Self::open_add_mod(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.settings,
                ),
                2 => Self::open_append_import(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.settings,
                    folder,
                ),
                _ => {}
            },
            #[cfg(target_os = "android")]
            Purpose::ModExportChoice(folder) => match answer {
                0 | 2 => Self::answer_mod_export(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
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

    /// Exit Game's OK: dismiss the confirmation first, persist settings to
    /// VERA.INI, then run the graceful cascade (music fade → trailing-voice
    /// wait → hard stop → exit) via render_frame instead of exiting
    /// immediately. The updater quits the same way once its update is ready.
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
        Self::close_shell_message_box_from_controller(frontend, dialogs);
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

    /// What ending the program from any shell page saves first.
    pub(super) fn prepare_shell_terminal_exit(state: &mut AppState) {
        // Active YR treats a terminated launcher Options pump as an
        // always-apply final result: Apply -> destroy -> one write.
        // Complete that transaction before unrelated shell teardown.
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
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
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
            // A terminal exit has no Start/Back transaction, so pack the
            // page's current controls into the durable record first. The
            // pack spends no `Scenario` draw: Random markers keep the
            // value already cached behind them.
            state.frontend.multiplayer_shell_runtime.pack_durable_state(
                &state.frontend.skirmish_shell_state,
                state.maps.catalog().shell_maps(),
                state.maps.modes(),
            );
            Self::teardown_skirmish_shell(
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
            );
            state.frontend.multiplayer_shell_runtime.persist_snapshot();
        }
    }

    /// Leave the showing family dialog `kind` with the result `then`: its
    /// teardown (`0x00622720`) slides the buttons out first (`0x00608070`),
    /// and the result runs when the slide has ended. A dialog that is not
    /// showing steady commits at once; a dialog already sliding out keeps its
    /// result.
    pub(super) fn leave_shell_dialog(
        state: &mut AppState,
        kind: crate::app::frontend::shell_transition::ShellSlideKind,
        then: impl FnOnce(&mut AppState) + 'static,
    ) {
        Self::begin_leaving_shell_dialog(state, kind, false, Box::new(then));
    }

    /// Run the step a handler returned, where it returned: a leave begins as
    /// [`Self::leave_shell_dialog`] begins it, and a route change or rebuild
    /// step runs at once.
    pub(super) fn apply_step(state: &mut AppState, step: ClientStep) {
        enum AfterSlide {
            CloseReplays,
            StartReplay(Box<crate::app::loading::pump::ReplayLaunch>),
            StartNetworkGame(u32),
        }
        let (kind, after) = match step {
            ClientStep::Leave(kind, then) => {
                return Self::begin_leaving_shell_dialog(state, kind, false, then);
            }
            ClientStep::Now(then) => return then(state),
            ClientStep::RoomNotice(key) => {
                super::shell_network_setup::room_notice(
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    state.shell_rules.rules(),
                    &state.process_assets,
                    &state.strings,
                    &crate::i18n::tr(key),
                );
                state.platform.window.request_redraw();
                return;
            }
            ClientStep::ReturnToReplays => {
                state.frontend.replays.end_watch();
                super::loading::pump::clear_loading_state(
                    &mut state.renderer,
                    &mut state.loading,
                    &mut state.process_assets,
                );
                Self::return_to_main_menu(state);
                state.match_state.match_diagnostics.end_playback();
                if let Some(runtime) = state
                    .match_state
                    .sim_runtime
                    .write_sim(super::match_runtime::sim_host::SimWrite::Presentation)
                {
                    runtime.simulation.set_replay_observer(false);
                }
                state.match_state.control.set_sandbox_full_visibility(false);
                state
                    .match_state
                    .session
                    .begin_offline(super::match_runtime::session::SessionMode::Campaign, None);
                state.process_assets.use_own_personal_rules();
                state.shell_art.release_in_game_pictures();
                Self::open_replays(
                    &state.renderer,
                    &state.shell_layout,
                    &mut state.frontend,
                    &mut state.dialogs,
                );
                return;
            }
            ClientStep::CloseReplays => (ShellSlideKind::Replays, AfterSlide::CloseReplays),
            ClientStep::StartNetworkGame(dialog, seed) => (
                ShellSlideKind::NetworkSetup(dialog),
                AfterSlide::StartNetworkGame(seed),
            ),
            ClientStep::WatchReplay(from) => {
                let path = match from {
                    ShellSlideKind::Replays => {
                        crate::ui::movies_credits_shell::family_list_selected(
                            &state.dialogs,
                            crate::ui::replays_shell::DIALOG,
                        )
                        .and_then(|row| state.frontend.replays.entries().get(row))
                        .map(|entry| entry.path.as_path())
                    }
                    ShellSlideKind::Score => state.frontend.replays.result(),
                    _ => None,
                };
                let Some(path) = path else {
                    return;
                };

                match crate::app::loading::pump::ReplayLaunch::load(path, from) {
                    Ok(launch) => (from, AfterSlide::StartReplay(Box::new(launch))),
                    Err(error) => {
                        return Self::replay_error(
                            &state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            &error,
                        );
                    }
                }
            }
        };
        Self::begin_leaving_shell_dialog(
            state,
            kind,
            matches!(after, AfterSlide::StartNetworkGame(_)),
            Box::new(move |state| match after {
                AfterSlide::StartNetworkGame(seed) => {
                    crate::app::shell_network_setup::commit_start(state, seed)
                }
                AfterSlide::CloseReplays => {
                    Self::destroy_current_shell_dialog(&mut state.frontend, &mut state.dialogs);
                    state.frontend.replays.close();
                    state.frontend.chrome.set_shell_route(ShellRoute::MainMenu);
                }
                AfterSlide::StartReplay(launch) => {
                    let crate::app::loading::pump::ReplayLaunch {
                        from,
                        replay,
                        sha256,
                        loading,
                    } = *launch;

                    if from == ShellSlideKind::Score {
                        Self::close_finished_scenario(state);
                        if super::shell_network_setup::leave_match_for_replay(
                            &mut state.shell_art,
                            &mut state.frontend,
                            &state.shell_layout,
                            &state.maps,
                            &mut state.match_state,
                        ) {
                            state.match_state.session.take_network_room_return();
                            super::shell_wol::match_returned(
                                &mut state.frontend,
                                &state.external_launch,
                                &state.match_state.session,
                            );
                            App::return_from_wol(state);
                        }
                    }
                    Self::destroy_current_shell_dialog(&mut state.frontend, &mut state.dialogs);
                    state.frontend.chrome.set_shell_route(ShellRoute::Replays);
                    state.frontend.replays.begin_watch();
                    state
                        .match_state
                        .match_diagnostics
                        .begin_playback(replay, None, sha256);
                    super::loading::pump::begin_loading(state, loading);
                }
            }),
        );
    }

    /// Run a translator's steps in order, where it returned them. The first
    /// setup error stops the rest and is returned, as the translator's `?`
    /// stopped it.
    pub(super) fn apply_service_steps(
        state: &mut AppState,
        steps: Vec<ServiceStep>,
    ) -> anyhow::Result<()> {
        for step in steps {
            match step {
                ServiceStep::Setup(event) => {
                    crate::app::shell_network_setup::service_event(state, event)?
                }
                ServiceStep::Client(step) => Self::apply_step(state, step),
            }
        }
        Ok(())
    }

    /// Leave network setup `dialog` for the agreed start: the only result the
    /// covered room commits without a presented slide.
    pub(super) fn leave_shell_dialog_for_network_start(
        state: &mut AppState,
        dialog: crate::ui::multiplayer_setup::SetupDialog,
        agreed_seed: u32,
    ) {
        Self::apply_step(state, ClientStep::StartNetworkGame(dialog, agreed_seed));
    }

    fn begin_leaving_shell_dialog(
        state: &mut AppState,
        kind: crate::app::frontend::shell_transition::ShellSlideKind,
        network_start: bool,
        then: crate::app::frontend::shell_transition::ShellExitThen,
    ) {
        use crate::app::frontend::shell_transition::{ShellExitStart, begin_shell_exit};
        match begin_shell_exit(
            &state.renderer,
            &state.shell_art,
            &mut state.frontend,
            &state.movie_player,
            &state.movies,
            &state.shell_layout,
            &state.match_state,
            kind,
            network_start,
            then,
        ) {
            // GUIMoveOutSound (stock `MenuSlideOut`) as `0x00608070` starts.
            ShellExitStart::Sliding => {
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    UiSound::GuiMoveOut.into(),
                );
            }
            ShellExitStart::Immediate(then) => then(state),
            ShellExitStart::AlreadyLeaving => {}
        }
    }

    /// Run a finished teardown slide's result.
    pub(super) fn drive_shell_exit(state: &mut AppState) {
        if let Some(then) = crate::app::frontend::shell_transition::advance_shell_exit(
            &state.platform,
            &state.shell_art,
            &mut state.frontend,
            &state.movie_player,
            &state.movies,
            &state.shell_layout,
            &state.match_state,
            &mut state.audio.sfx_player,
            Instant::now(),
        ) {
            then(state);
        }
    }

    pub(super) fn maintain_main_menu_intro<R>(
        frontend: &FrontendState,
        movie_player: &MoviePlayer<R>,
        movies: &MoviesPage,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
    ) {
        if *frontend.chrome.screen() != GameScreen::MainMenu || frontend.quit_cascade.is_some() {
            return;
        }
        // Play_Movie runs no audio pump; the paused theme resumes afterwards.
        if movie_player.is_playing() {
            return;
        }
        let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        // The common service pumps Theme for Credits and WOL too, without
        // these routes running the menu loop's Play_Song(INTRO).
        if movies.credits_rolling() {
            return;
        }
        // GameExit::Defeat6860E5's replay prompt is still inside Main_Game.
        // Its modal pump services the retained Theme; PrepareSession52D9BF
        // selects INTRO only after No leaves the game. Yes uses StartScenario.
        // Source: original gamemd.exe 6860EA..686296, 48CFAA, 52D9A0.
        if matches!(
            frontend
                .main_menu.shell_message_box()
                .map(|message| &message.purpose),
            Some(
                Purpose::CampaignReplay(_)
                    | Purpose::CampaignVictory(_)
                    | Purpose::AuthoredCampaignResult(_)
            )
        ) {
            return;
        }
        // WOL_Main owns lobby music throughout the visit, including game
        // rooms on the NetworkSetup route. PrepareSession plays INTRO on
        // re-entry after a match (0x0052D9BF), which the visit does in
        // reenter_wol_lobby_music, and on leaving WOL (0x0052E2C4).
        if frontend.wol.is_some() {
            return;
        }
        if let Some(assets) = process_assets.manager() {
            audio.maintain_main_menu_theme(assets, now_ms);
        }
    }

    /// `MainMenuDialog0xE2__Run` `0x00531CC0` reads the Keyboard queue while
    /// the bare 0xE2 runs, and only there: every other shell page runs its
    /// own loop. True when that loop owns the key.
    ///
    /// RESIDUAL: VERA drops keys typed during 0xE2's entry slide
    /// (`blocks_shell_input`), and no mouse click reaches the buffer.
    pub(super) fn handle_main_menu_typed_code_key(
        frontend: &mut FrontendState,
        sounds: &mut UiSounds,
        settings: &mut RetailOptionsProfile,
        event: &winit::event::KeyEvent,
    ) -> bool {
        if *frontend.chrome.screen() != GameScreen::MainMenu
            || frontend.chrome.shell_route() != ShellRoute::MainMenu
            || frontend.main_menu.shell_error().is_some()
        {
            return false;
        }
        // InputManagerClass__HandleWindowMessage `0x0054F790` queues no
        // key-down repeat (lParam bit 30); 0xE2 skips releases (`0x00531E13`).
        if !event.state.is_pressed() || event.repeat {
            return true;
        }
        let unmodified = event.key_without_modifiers();
        let key = crate::app::input::hotkeys::binding_logical_key(
            &event.logical_key,
            &unmodified,
            event.location,
        );
        // A key with no virtual key here is no letter either.
        let virtual_key =
            crate::app::input::hotkeys::logical_virtual_key(key, event.location).unwrap_or(0);
        let matched = frontend
            .main_menu.main_menu_shell_state_mut()
            .typed_codes
            .key_down(virtual_key);
        let Some(code) = matched else {
            return true;
        };
        settings.toggle_typed_code(code);
        // 0x00531ECB..0x00531EDB: PlayGlobal(Rules->OptionsChanged, centre, 1.0).
        sounds.push(UiSound::OptionsChanged);
        // RESIDUAL: 0x00531EE4..0x00531EFA paints the empty backdrop with
        // every right-panel tile shuttered (`Shell__DrawEmptyBackdrop
        // 0x0052FEC0`, DL=1) and nothing invalidates 0xE2 afterwards, so
        // retail may briefly show shuttered buttons on a match. VERA redraws
        // the whole menu.
        true
    }

    /// `Dialog0x103__DlgProc`'s global `VocHandle` at `0x00B0BF28`: 0x4EC
    /// starts the looping `ScoreAnimSound`; Continue and WM_DESTROY end it.
    /// `HandleOwner::Global` is the process-global VocHandle kind, unused by
    /// other VERA cues.
    const CAMPAIGN_SCORE_ANIM_HANDLE: u32 = 0;

    pub(crate) fn play_campaign_score_anim_sound(
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        sound_id: Option<&str>,
    ) {
        let Some(sound_id) = sound_id else {
            return;
        };
        // 0x4EC runs `VocHandle__StopAndClear` before the new PlayGlobal, so a
        // repeated SHOW completion cannot stack two loops on the handle.
        Self::stop_campaign_score_anim_sound(sfx_player);
        let (Some(sfx), Some(catalog)) = (sfx_player, process_assets.audio_catalog()) else {
            return;
        };
        sfx.play_animation_sound_spatial(
            crate::audio::arbiter::HandleOwner::Global(Self::CAMPAIGN_SCORE_ANIM_HANDLE),
            sound_id,
            crate::audio::sfx::SpatialGain::CENTRED_FULL,
            catalog.sounds(),
        );
    }

    pub(crate) fn stop_campaign_score_anim_sound(sfx_player: &mut Option<SfxPlayer>) {
        if let Some(sfx) = sfx_player.as_mut() {
            sfx.stop_animation_sound(crate::audio::arbiter::HandleOwner::Global(
                Self::CAMPAIGN_SCORE_ANIM_HANDLE,
            ));
        }
    }

    pub(super) fn handle_single_player_shell_action(
        state: &mut AppState,
        action: crate::ui::single_player_shell::SinglePlayerShellAction,
    ) {
        use crate::ui::single_player_shell::SinglePlayerShellAction as Action;
        match action {
            Action::None => {}
            Action::Skirmish => Self::enter_native_skirmish_from_single_player(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.maps,
                &mut state.match_state,
                &mut state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &state.settings,
                &state.random,
            ),
            Action::MainMenu => {
                Self::close_single_player_shell(&mut state.frontend, &mut state.dialogs)
            }
            Action::LoadSavedGame
                if state
                    .frontend
                    .main_menu.single_player_shell_state()
                    .load_saved_game_enabled =>
            {
                let sounds = Self::open_load_saved_game_page(
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &state.persistence.repository,
                    &mut state.saved_games,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
            Action::LoadSavedGame => {}
            Action::NewCampaign => Self::open_campaign_page(
                &mut state.frontend,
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
            // The original pops a confirm message box here; it does NOT quit on
            // the first Exit click. Quitting happens only on confirm.
            Action::ExitGame => Self::open_exit_confirm(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
            ),
            Action::SwitchEdition => {
                let ra2 = !crate::util::ra2_launch::enabled();
                Self::open_terminal_confirm(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    Purpose::SwitchEdition { ra2 },
                );
            }
            Action::SinglePlayer => Self::open_single_player_shell(
                &mut state.frontend,
                &mut state.dialogs,
                &state.persistence.repository,
            ),
            Action::Replays => Self::open_replays(
                &state.renderer,
                &state.shell_layout,
                &mut state.frontend,
                &mut state.dialogs,
            ),
            Action::Options => Self::open_launcher_options_dialog(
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
            Action::MoviesAndCredits => Self::open_movies_credits_page(
                &mut state.frontend,
                &mut state.movies,
                &mut state.dialogs,
            ),
            Action::Network | Action::WwOnline if state.process_assets.uses_client_catalog() => {
                Self::open_shell_notice(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    "This mod's client catalog is available in Skirmish. Choose No mod under Options, Mods to play online or on a network.".into(),
                );
            }
            // Both lead to a pre-match check, which compares a mod's files.
            Action::Network | Action::WwOnline => {
                state.process_assets.read_mod_files_ahead();
                match action {
                    Action::Network => {
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
                        Self::open_lan_lobby(
                            &state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &state.maps,
                            &mut state.match_state,
                            rules_source,
                            &mut state.shell_rules,
                            &mut state.process_assets,
                            &state.strings,
                            &mut state.audio.sfx_player,
                            &mut state.settings,
                            &state.random,
                        );
                    }
                    _ => {
                        let step = Self::open_wol_welcome_page(
                            &mut state.shell_art,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.shell_layout,
                            state.config.game_config(),
                            &state.process_assets,
                            &state.renderer,
                            &mut state.settings,
                            &mut state.audio,
                        );
                        Self::apply_step(state, step);
                    }
                }
            }
        }
    }

    /// Open the Exit-Game confirm message box, resolving its labels from CSF.
    fn open_exit_confirm(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        process_assets: &ProcessAssets,
        strings: &Strings,
        options_profile: &RetailOptionsProfile,
    ) {
        Self::open_terminal_confirm(
            window,
            renderer,
            shell_art,
            frontend,
            dialogs,
            process_assets,
            strings,
            options_profile,
            Purpose::ExitGame,
        );
    }

    fn open_terminal_confirm(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        process_assets: &ProcessAssets,
        strings: &Strings,
        options_profile: &RetailOptionsProfile,
        purpose: Purpose,
    ) {
        // State 6 runs after 0xE2 is destroyed: it paints the empty shell
        // backdrop (`0x0052FEC0`) and asks; Cancel builds a new 0xE2 (state
        // 0x12, `0x0052DE39..0x0052DE42`).
        Self::destroy_current_shell_dialog(frontend, dialogs);
        let csf = |key: &str, fallback: &str| strings.label(key, fallback);
        let shell_box = match purpose {
            Purpose::SwitchEdition { ra2 } => {
                crate::ui::main_menu_dialogs::edition_confirm(&csf, ra2)
            }
            _ => crate::ui::main_menu_dialogs::exit_confirm(&csf),
        };
        Self::open_shell_message_box(
            window,
            renderer,
            shell_art,
            frontend,
            dialogs,
            process_assets,
            options_profile,
            shell_box,
            purpose,
        );
    }

    fn confirm_edition_switch(state: &mut AppState, ra2: bool) {
        let settings_dir = state
            .config
            .game_config()
            .map(|config| config.paths.settings_dir());
        if let Err(error) = state.settings.save_edition(ra2, settings_dir) {
            log::warn!("Could not save the selected game edition: {error}");
            Self::open_shell_notice(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                crate::i18n::tr("VERA:SwitchEditionNotSaved"),
            );
            return;
        }

        state
            .exit
            .ask_restart(crate::app::restart::Restart::Edition);
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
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

    /// ShellMessageBox__Run `0x005D3490` over the empty shell backdrop.
    pub(super) fn open_shell_message_box(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        process_assets: &ProcessAssets,
        options_profile: &RetailOptionsProfile,
        shell_box: crate::ui::shell::modal::ShellBox,
        purpose: Purpose,
    ) {
        // The SHP modal sources PUDLGBGN/MNBTTN from the skirmish chrome atlas; load
        // it on demand so the box renders straight from the main menu.
        let _ = Self::ensure_skirmish_shell_chrome(
            renderer,
            shell_art,
            process_assets,
            options_profile,
        );
        // Host the modal as a TRUE LIFO push over the active shell (D-B3):
        // teardown pops back to it with focus restored. (ensure_active would
        // reset_to-clobber the stack — the prior "0x120 over 0xE2" comment
        // described behavior that never happened.)
        let message_box = crate::app::frontend::state::ShellMessageBox { shell_box, purpose };
        frontend.main_menu.set_shell_message_box(Some(message_box));
        Self::raise_shell_message_box(frontend, dialogs);
        window.request_redraw();
    }

    /// An OK box that only says `text`, in place of any box already open.
    pub(crate) fn open_shell_notice(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        process_assets: &ProcessAssets,
        strings: &Strings,
        options_profile: &RetailOptionsProfile,
        text: String,
    ) {
        if frontend.main_menu.shell_message_box().is_some() {
            Self::close_shell_message_box_from_controller(frontend, dialogs);
        }
        let ok = strings.label("TXT_OK", "OK");
        Self::open_shell_message_box(
            window,
            renderer,
            shell_art,
            frontend,
            dialogs,
            process_assets,
            options_profile,
            crate::ui::shell::modal::ShellBox::notice(text, ok),
            Purpose::Notice,
        );
    }

    /// Put the open box on top of the controller. A page under the box still
    /// runs, and its network events can reset the controller to itself.
    pub(super) fn raise_shell_message_box(
        frontend: &FrontendState,
        dialogs: &mut DialogController,
    ) {
        let Some(message_box) = frontend.main_menu.shell_message_box() else {
            return;
        };
        let dialog = message_box.shell_box.dialog;
        if dialogs.top_id() != Some(dialog) {
            dialogs.push_modal(dialog);
        }
    }

    /// Close retained main-menu child dialogs (options — never on the
    /// controller stack). The exit-confirm modal closes through
    /// close_shell_message_box_from_controller (D-B3).
    /// Controller-routed exit-confirm teardown (D-B3): dismiss the modal UI
    /// state, then LIFO-pop its 0x120 instance so focus returns to the shell
    /// beneath. Mirrors `close_validation_modal_from_controller` — every Esc
    /// and mouse close path converges here.
    pub(super) fn close_shell_message_box_from_controller(
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
    ) {
        frontend.main_menu.set_shell_message_box(None);
        if matches!(
            dialogs.top_id(),
            Some(crate::ui::shell::descriptor::DialogResourceId(
                0x00CE | 0x0120 | 0x0121
            ))
        ) {
            dialogs.pop();
        }
    }

    /// A key on the open box, raised over the page under it: Enter and
    /// Escape answer through its hidden IDOK.
    pub(super) fn route_shell_message_box_key(state: &mut AppState, key: vera20k_gui::Key) {
        let Some(shell_box) = state
            .frontend
            .main_menu.shell_message_box()
            .map(|b| b.shell_box.clone())
        else {
            return;
        };
        Self::raise_shell_message_box(&state.frontend, &mut state.dialogs);
        // Add Mod's boxes keep Enter from cancelling the choice or a running
        // import: it answers OK, or nothing while the import prepares.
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
        let pressed = Self::shell_box_input(
            &state.frontend,
            &mut state.dialogs,
            &mut sounds,
            &shell_box,
            &parts,
            event,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(answer) = pressed.and_then(|id| shell_box.answer(id)) {
            Self::resolve_shell_message_box(state, answer);
        }
    }

    pub(super) fn invalidate_main_menu_movie_if_base_changed(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
    ) {
        let movie_base =
            crate::ui::main_menu_shell::movie_base_for_screen_width(gpu.config().width);
        if frontend
            .main_menu.movie_identity()
            .is_some_and(|identity| identity.base() != movie_base)
        {
            crate::app::frontend::main_menu_shell_render::clear_ra2ts_movie_session(
            &mut frontend.main_menu,
        );
        }
    }
}

#[cfg(all(test, tests_app))]
mod status_error_tests {
    use super::shell_error_card;
    use crate::app::startup::{StartupFiles, StartupProblem};
    use std::path::Path;

    #[test]
    fn a_broken_config_or_settings_folder_is_not_called_missing_game_files() {
        let root = std::env::temp_dir().join(format!("vera20k-card-{}", std::process::id()));
        let launch = root.join("launch");
        std::fs::create_dir_all(&launch).unwrap();
        std::fs::create_dir_all(root.join("app")).unwrap();
        let config = launch.join("config.toml");
        std::fs::write(&config, b"[paths]\nra2_dir = 'C:/Gr\xfcn'\n").unwrap();
        let executable = root.join("app/vera20k");
        let error = crate::util::config::GameConfig::load_from(&launch, &executable).unwrap_err();
        let files = StartupFiles {
            config_file: crate::util::config::GameConfig::path_for(&launch, &executable).ok(),
            problem: Some(StartupProblem::of_config_load(&error)),
            own_game_folder: None,
        };
        let _ = std::fs::remove_dir_all(&root);
        let details = format!("{error:#}");
        let (title, text) = shell_error_card(false, &files, false, None, None, &details);
        assert_eq!(title, "config.toml could not be read");
        assert!(text.contains(config.to_str().unwrap()), "{text}");
        assert!(text.contains("not UTF-8 text"), "{text}");

        let files = StartupFiles {
            config_file: None,
            problem: Some(StartupProblem::Settings(Some("/locked/VERA20k".into()))),
            // Not asked for while the settings folder stops the launch.
            own_game_folder: Some("/locked/VERA20k/ra2".into()),
        };
        let (title, text) = shell_error_card(
            true,
            &files,
            false,
            None,
            None,
            "Could not prepare VERA.INI: access was denied (os error 5)",
        );
        assert_eq!(title, "Cannot use the settings folder");
        assert!(text.contains("/locked/VERA20k"), "{text}");
    }

    #[test]
    fn the_game_files_card_gives_this_platforms_advice_and_real_paths() {
        let mut files = StartupFiles {
            config_file: Some("~/.local/share/VERA20k/config.toml".into()),
            problem: None,
            own_game_folder: None,
        };
        let log = Path::new("~/.local/share/VERA20k/logs/ra2.log");
        let (title, text) = shell_error_card(false, &files, false, None, Some(log), "missing");
        assert_eq!(title, "Game files not found");
        assert!(!text.contains("vera20k.exe"), "{text}");
        assert!(!text.contains("Try Again"), "{text}");
        assert!(text.contains("VERA20k/config.toml"), "{text}");
        assert!(text.contains("VERA20k/logs/ra2.log"), "{text}");

        let (_, text) = shell_error_card(true, &files, false, None, Some(log), "missing");
        assert!(text.contains("Copy vera20k.exe"), "{text}");

        // The app bundle and the AppImage ask for a copy in their own folder.
        files.own_game_folder = Some("~/.local/share/VERA20k/ra2".into());
        let (title, text) = shell_error_card(false, &files, false, None, Some(log), "missing");
        assert_eq!(title, "Game files not found");
        assert!(
            text.contains("press Try Again:\n~/.local/share/VERA20k/ra2"),
            "{text}"
        );
        assert!(text.contains("VERA20k/config.toml"), "{text}");
    }

    #[test]
    fn paths_and_details_in_any_script_reach_the_card_whole() {
        // The card draws VERA's bundled fonts, so a Chinese folder name and a
        // zh-CN host's ERROR_PATH_NOT_FOUND sentence show as they are, with no
        // note about boxes.
        let files = StartupFiles {
            config_file: Some("C:/\u{6e38}\u{620f}/config.toml".into()),
            problem: None,
            own_game_folder: None,
        };
        let details = "Could not load the game archives: IO error reading asset file: \
\u{7cfb}\u{7edf}\u{627e}\u{4e0d}\u{5230}\u{6307}\u{5b9a}\u{7684}\u{8def}\u{5f84}\u{3002} (os error 3)";
        let (_, text) = shell_error_card(true, &files, false, None, None, details);
        assert!(text.contains("C:/\u{6e38}\u{620f}/config.toml"), "{text}");
        assert!(text.ends_with(&format!("Details: {details}")), "{text}");
        assert!(!text.contains("boxes"), "{text}");
    }
}

/// Fill `dialog`'s Output Device list with the playback devices the system has
/// now, `saved` being the pick it shows.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use crate::app::persistence::options::launcher::read_audio_outputs;

/// Every open Options page (the main menu's and the in-game menu's) reads the
/// playback devices again once a second, so its Output Device list follows a
/// default changed in the system's sound settings and devices plugged in or
/// out. The Esc menu's settings have no Output Device list.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn follow_audio_outputs(
    frontend: &mut crate::app::frontend::state::FrontendState,
    menus: &mut crate::app::input::menus_state::MatchMenusState,
    now_ms: u64,
) {
    let dialogs = [
        frontend.main_menu.options_dialog_mut(),
        menus.options_page_mut().map(|page| &mut page.dialog),
    ];
    for dialog in dialogs.into_iter().flatten() {
        if dialog.audio_outputs_due(now_ms) {
            let saved = dialog.audio_output().to_owned();
            read_audio_outputs(dialog, saved);
        }
    }
}
