//! Main menu, single-player, score, and launcher options page helpers.

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::frontend::frontend_owners::{
    CampaignShellOwner, MainMenuOwner, ScorePagesOwner, ShellMessageBox,
    ShellMessageBoxPurpose as Purpose,
};
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::menu_page_render::FamilyPage;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::process_random::ProcessRandom;
use crate::app::recent_replays::ReplayPage;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;
use crate::ui::main_menu_shell::MainMenuShellState;
use crate::ui::shell::controller::DialogController;
use crate::ui::single_player_shell::SinglePlayerShellState;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::util::time::Instant;

/// Reset typed-code flags and options profile state before a LAN or WOL
/// session.
pub fn clear_typed_codes_for_network_session(
    main_menu_shell_state: &mut MainMenuShellState,
    settings: &mut RetailOptionsProfile,
) {
    main_menu_shell_state
        .typed_codes
        .clear_for_network_session();
    settings.prepare_network_session();
}

/// A startup failure in the language in use, for the error card.
///
/// `std::io::Error`'s own message is in the host's language, which need not
/// be the player's. This walks the `anyhow` chain and states each I/O link
/// from the language files, as our own context strings already are.
pub fn describe_startup_error(err: &anyhow::Error) -> String {
    use crate::assets::error::AssetError;

    let mut parts: Vec<String> = Vec::new();
    for cause in err.chain() {
        let part = if let Some(asset) = cause.downcast_ref::<AssetError>() {
            match asset {
                AssetError::Io(io) => describe_io_error(io),
                other => other.to_string(),
            }
        } else if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            describe_io_error(io)
        } else {
            cause.to_string()
        };
        if parts.last() != Some(&part) {
            parts.push(part);
        }
    }
    parts.join(": ")
}

/// One I/O failure in the language in use, with the numeric code kept for
/// the log search.
fn describe_io_error(err: &std::io::Error) -> String {
    use std::io::ErrorKind;

    let text = crate::i18n::tr(match err.kind() {
        ErrorKind::NotFound => "VERA:IoNotFound",
        ErrorKind::PermissionDenied => "VERA:IoPermissionDenied",
        ErrorKind::AlreadyExists => "VERA:IoAlreadyExists",
        ErrorKind::InvalidData => "VERA:IoInvalidData",
        ErrorKind::InvalidInput => "VERA:IoInvalidInput",
        ErrorKind::UnexpectedEof => "VERA:IoTruncated",
        ErrorKind::WouldBlock => "VERA:IoInUse",
        _ => "VERA:IoUnreadable",
    });
    match err.raw_os_error() {
        Some(code) => crate::i18n::tr_fill("VERA:IoOsError", &[("text", &text), ("code", &code)]),
        None => text,
    }
}

/// The startup error card's title and text, in the language in use: the card
/// draws VERA's bundled fonts, so any script and any path shows as it is.
pub fn shell_error_card(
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
        || "VERA.INI".to_owned(),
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
            let title = tr(if menu_assets {
                "VERA:GameMenuUnavailable"
            } else {
                "VERA:GameFilesNotFound"
            });
            let advice = match files.copy_game_to() {
                Some(folder) => tr_fill(
                    "VERA:GameFilesAdviceCopy",
                    &[("own_folder", &folder.display())],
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
pub fn game_installation_label(game_files: Option<&std::path::Path>) -> String {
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

/// Whether the campaign and Cooperative scores show their wide pages in this
/// window.
fn campaign_score_wide(renderer: &RendererState, shell_layout: &ShellLayout) -> bool {
    let (w, h) = shell_layout::shell_screen_size(&renderer.gpu);
    shell_layout.wide() && crate::ui::shell::menu_page::wide_scale(w as i32, h as i32).is_some()
}

/// Action produced by pointer input on the skirmish/multiplayer score page.
#[derive(Clone, Copy)]
pub enum ScoreShellAction {
    WatchReplay,
    Continue,
}

/// Action produced by pointer input on the campaign score or campaign-end page.
#[derive(Clone, Copy)]
pub enum CampaignScoreAction {
    VictoryContinue,
    CampaignEndContinue,
}

/// Shared pre-dialog session read for Skirmish, LAN, and WOL.
pub fn prepare_multiplayer_settings(
    main_menu: &mut MainMenuOwner,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    session: &mut MatchSession,
    sim_runtime: &mut SimHost,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    random: &ProcessRandom,
    mode: SessionMode,
) -> bool {
    process_assets.clear_room_inis();
    if mode.is_network()
        && let Some(owner) = process_assets.native_rules_mut_with_tile_cache().0
        && let Err(error) = owner.reset_for_network_match()
    {
        main_menu.set_shell_error(Some(format!(
            "Could not prepare network rules. Restart the game and try again.\n{error}"
        )));
        return false;
    }
    process_assets.use_own_personal_rules();
    multiplayer_shell_runtime.read_multiplayer_settings(process_assets);
    let main = crate::app::process_random::process_main_draws(random.main());
    session.prepare_multiplayer_settings(&main);
    process_assets.refresh_multiplayer_country_bodies();
    shell_rules.project_network_countries(process_assets);
    if !mode.is_network()
        && let Some(runtime) = sim_runtime.write_sim(SimWrite::Rules)
    {
        process_assets.project_multiplayer_countries(&mut runtime.resources_mut().rules);
    }
    if let Some(rules) = shell_rules.rules() {
        skirmish_shell.refresh_country_catalog(rules);
    } else if let Some(runtime) = sim_runtime.runtime() {
        skirmish_shell.refresh_country_catalog(&runtime.resources.rules);
    }
    multiplayer_shell_runtime.refresh_multiplayer_country_catalog(process_assets);
    let lobby_colors = skirmish_shell.lobby_colors();
    multiplayer_shell_runtime.set_lobby_colors(lobby_colors);
    session.set_lobby_colors(lobby_colors);
    true
}

/// Whether the skirmish/multiplayer score page owns the result screen.
pub fn score_shell_active(
    shell_art: &ShellArt,
    chrome: &ShellChromeOwner,
    scores: &ScorePagesOwner,
) -> bool {
    matches!(chrome.screen(), GameScreen::MissionResult { .. })
        && scores.score_page().is_some()
        && scores.score_art().is_some()
        && shell_art.main_menu_chrome().is_some()
}

/// Whether the campaign score or campaign-end dialog owns the result screen.
pub fn campaign_score_shell_active(
    shell_art: &ShellArt,
    chrome: &ShellChromeOwner,
    scores: &ScorePagesOwner,
) -> bool {
    matches!(chrome.screen(), GameScreen::MissionResult { .. })
        && scores.campaign_score_page().is_some()
        && shell_art.main_menu_chrome().is_some()
}

/// Open the skirmish/multiplayer score page after a match.
pub fn open_score_page(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    scores: &mut ScorePagesOwner,
    replays: &mut ReplayPage,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    process_assets: &ProcessAssets,
    strings: &Strings,
    model: crate::ui::score_shell::ScoreScreenModel,
    title: String,
    detail: String,
) {
    use crate::ui::score_shell::{ScorePage, ScoreTexts, format_elapsed, format_game_number};
    ensure_main_menu_shell_chrome(renderer, shell_art, main_menu, process_assets);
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
    let mut art = process_assets.side_score_art(model.side);
    if let Some(background) = model.background.as_ref() {
        art.multiplayer_background = Some(background.shape.as_str());
        if let Some(palette) = background.palette.as_deref() {
            art.multiplayer_palette = Some(palette);
        }
    }
    scores.set_score_art(process_assets.manager().and_then(|assets| {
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
    scores.set_campaign_score_page(None);
    scores.set_campaign_score_art(None);
    replays.record_result(None);
    if scores.score_art().is_none() {
        log::warn!("Could not prepare the score art; the result screen falls back");
    }
    scores.set_score_page(Some(ScorePage::open(model, &texts, Instant::now())));
    chrome.set_screen(GameScreen::MissionResult { title, detail });
    dialogs.reset_to(crate::ui::score_shell::SCORE_DIALOG);
}

/// Open the campaign standalone score page from the campaign result projection.
pub fn open_campaign_score_page(
    renderer: &RendererState,
    chrome: &mut ShellChromeOwner,
    scores: &mut ScorePagesOwner,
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

    scores.set_score_page(None);
    scores.set_score_art(None);
    prepare_campaign_score_art(renderer, scores, shell_layout, process_assets, model.side);
    if scores.campaign_score_art().is_none() {
        log::warn!(
            "Could not prepare Campaign StandaloneScore background; Continue remains available"
        );
    }
    let now = Instant::now();
    let theme = model
        .theme
        .clone()
        .unwrap_or_else(|| crate::app::match_runtime::scenario_exit::SCORE_THEME.to_owned());
    let page = CampaignScorePage::open(&model, |key| strings.text(key), now);
    scores.set_campaign_score_page(Some(page));
    chrome.set_first_paint_slide(None);
    chrome.set_screen(GameScreen::MissionResult { title, detail });
    dialogs.reset_to(crate::ui::campaign_score_shell::CAMPAIGN_SCORE_DIALOG);
    if let Some(assets) = process_assets.manager() {
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        let _ = audio.play_theme(&theme, assets, wall_ms);
    }
}

/// Prepare the active side's campaign score art for the standalone and
/// Cooperative result pages.
pub fn prepare_campaign_score_art(
    renderer: &RendererState,
    scores: &mut ScorePagesOwner,
    shell_layout: &ShellLayout,
    process_assets: &ProcessAssets,
    side: i32,
) {
    let wide = campaign_score_wide(renderer, shell_layout);
    scores.set_campaign_score_art(process_assets.manager().and_then(|assets| {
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

/// Rebuild campaign/co-op score art if the window switched between 4:3 and wide.
pub fn sync_campaign_score_art(
    renderer: &RendererState,
    scores: &mut ScorePagesOwner,
    shell_layout: &ShellLayout,
    process_assets: &ProcessAssets,
) {
    let wide = campaign_score_wide(renderer, shell_layout);
    let stale = scores
        .campaign_score_art()
        .filter(|art| art.wide != wide);
    if let Some(side) = stale.map(|art| art.side) {
        prepare_campaign_score_art(renderer, scores, shell_layout, process_assets, side);
    }
}

/// Open the Cooperative campaign-end score page.
pub fn open_campaign_end_page(
    renderer: &RendererState,
    chrome: &mut ShellChromeOwner,
    scores: &mut ScorePagesOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    process_assets: &ProcessAssets,
    strings: &Strings,
    model: crate::ui::campaign_score_shell::CampaignEndModel,
) {
    use crate::ui::campaign_score_shell::{CAMPAIGN_END_DIALOG, CampaignScorePage};
    prepare_campaign_score_art(renderer, scores, shell_layout, process_assets, model.side);
    if scores.campaign_score_art().is_none() {
        log::warn!("Could not prepare the campaign-end score art; Continue remains available");
    }
    let page = CampaignScorePage::open_campaign_end(model, |key| strings.label(key, ""), Instant::now());
    scores.set_campaign_score_page(Some(page));
    chrome.set_first_paint_slide(None);
    chrome.set_screen(GameScreen::MissionResult {
        title: String::new(),
        detail: String::new(),
    });
    dialogs.reset_to(CAMPAIGN_END_DIALOG);
}

/// Handle pointer input on the skirmish/multiplayer score page; returns an
/// action when Watch Replay or Continue is activated.
#[must_use]
pub fn handle_score_shell_mouse(
    gpu: &GpuContext,
    shell_layout: &ShellLayout,
    chrome: &mut ShellChromeOwner,
    scores: &mut ScorePagesOwner,
    replays: &ReplayPage,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    down: Option<bool>,
) -> Option<ScoreShellAction> {
    use crate::ui::score_shell::{self as score, NEXT_PAGE, PREVIOUS_PAGE};
    let layout = shell_layout::score_layout(gpu, shell_layout.wide());
    let paged = scores
        .score_page()
        .is_some_and(|page| page.page_count() > 1);
    let has_replay = replays.result().is_some();
    let rect_of = |id| layout.control_or_static(id, paged, has_replay);
    let dialog = score::SCORE_DIALOG;
    let mut sounds = UiSounds::default();
    let pressed = screen_page_pointer(
        chrome,
        dialogs,
        input,
        &mut sounds,
        dialog,
        score::nodes,
        rect_of,
        &[],
        down,
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
    match pressed {
        Some(score::WATCH_REPLAY) => Some(ScoreShellAction::WatchReplay),
        Some(score::CONTINUE_BUTTON) => Some(ScoreShellAction::Continue),
        Some(id @ (PREVIOUS_PAGE | NEXT_PAGE)) => {
            if let Some(page) = scores.score_page_mut() {
                page.change_page(id == NEXT_PAGE, Instant::now());
            }
            None
        }
        _ => None,
    }
}

/// Handle pointer input on the campaign score or campaign-end page.
#[must_use]
pub fn handle_campaign_score_mouse(
    gpu: &GpuContext,
    shell_layout: &ShellLayout,
    scores: &ScorePagesOwner,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    down: Option<bool>,
) -> Option<CampaignScoreAction> {
    use crate::ui::campaign_score_shell::{CampaignScoreDialog, CampaignScoreLayout};
    let (width, height) = shell_layout::shell_screen_size(gpu);
    let fills_window = shell_layout::fills_window(gpu);
    let wide = shell_layout.wide();
    let page = scores.campaign_score_page();
    let dialog: CampaignScoreDialog = page.map_or_else(Default::default, |page| page.dialog);
    let layout = page.map_or_else(
        || CampaignScoreLayout::compute(Default::default(), width, height, 0),
        |page| page.layout(width, height, fills_window, wide),
    );
    dialogs.ensure_active(dialog.id());
    let rect_of = |id| layout.control_rect(id);
    let nodes = || dialog.nodes();
    let mut sounds = UiSounds::default();
    let pressed = page_pointer(
        dialogs,
        input,
        &mut sounds,
        dialog.id(),
        nodes,
        rect_of,
        &[],
        down,
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
    if pressed != Some(dialog.continue_button()) {
        return None;
    }
    match dialog {
        CampaignScoreDialog::Victory => {
            stop_campaign_score_anim_sound(sfx_player);
            Some(CampaignScoreAction::VictoryContinue)
        }
        CampaignScoreDialog::CampaignEnd => Some(CampaignScoreAction::CampaignEndContinue),
    }
}

/// Ensure the main-menu chrome atlas is built, recording any startup error on
/// failure.
pub fn ensure_main_menu_shell_chrome(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    process_assets: &ProcessAssets,
) -> bool {
    if shell_art.main_menu_chrome().is_some() {
        return true;
    }
    if main_menu.shell_error().is_some() {
        return false;
    }
    match shell_art.ensure_main_menu_chrome(renderer, process_assets) {
        Ok(ready) => ready,
        Err(error) => {
            log::warn!("{error:#}");
            main_menu.set_shell_error(Some(describe_startup_error(&error)));
            false
        }
    }
}

fn refresh_single_player_load_state(
    single_player_shell_state: &mut SinglePlayerShellState,
    repository: &SaveRepository,
) {
    // Replay history is reachable here even when the player has never saved a game.
    single_player_shell_state.load_saved_game_enabled =
        crate::app::recent_replays::AVAILABLE || repository.has_browser_entry();
}

pub fn open_single_player_shell(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    repository: &SaveRepository,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    chrome.set_shell_route(ShellRoute::SinglePlayer);
    dialogs.reset_to(crate::ui::single_player_shell::SINGLE_PLAYER_PAGE.dialog);
    refresh_single_player_load_state(main_menu.single_player_shell_state_mut(), repository);
}

pub fn close_single_player_shell(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    chrome.set_shell_route(ShellRoute::MainMenu);
}

/// Open the Skirmish page from Single Player or on re-entry after a Skirmish
/// match.
pub fn enter_native_skirmish_from_single_player(
    window: &crate::app::state::PlatformWindow,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    skirmish_shell: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &Maps,
    session: &mut MatchSession,
    sim_runtime: &mut SimHost,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    random: &ProcessRandom,
) {
    if process_assets.uses_client_catalog()
        && (maps.modes().is_empty() || maps.catalog().shell_maps().is_empty())
    {
        open_shell_notice(
            window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            "No playable skirmish maps were found in this mod's client catalog. Check that the full mod folder was extracted.".into(),
        );
        return;
    }
    if !prepare_multiplayer_settings(
        main_menu,
        skirmish_shell,
        multiplayer_shell_runtime,
        session,
        sim_runtime,
        shell_rules,
        process_assets,
        random,
        SessionMode::Skirmish,
    ) {
        return;
    }
    if !super::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        options_profile,
    ) {
        log::warn!("Skirmish shell chrome unavailable; retaining the Single Player shell");
        return;
    }
    crate::app::frontend::main_menu_shell_render::clear_ra2ts_movie_session(main_menu);
    chrome.set_shell_route(ShellRoute::Skirmish);
    dialogs.reset_to(crate::ui::skirmish_shell::page::DIALOG);
    skirmish_shell.statics_mut().reset();
    multiplayer_shell_runtime.open_skirmish_page(skirmish_shell, maps.catalog(), maps.modes());
    crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
        config.game_config().map(|cfg| cfg.paths.settings_dir()),
        config.active_mod_profile(),
        skirmish_shell,
        options_profile,
    );
    super::shell_skirmish::refresh_skirmish_copilots(config, skirmish_shell, options_profile);
    chrome.set_first_paint_slide(None);
}

/// Construct a fresh launcher Options dialog from current profile, window,
/// string table, and audio availability.
#[allow(clippy::too_many_arguments)]
pub fn open_launcher_options_dialog(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &AppAudioRuntime,
    options_profile: &RetailOptionsProfile,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    super::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        options_profile,
    );
    if shell_art.skirmish_chrome().is_none() {
        main_menu.set_shell_error(Some(crate::i18n::tr("VERA:OptionsArtworkMissing")));
        platform.window.request_redraw();
        return;
    }
    let copilots_dirs = config
        .game_config()
        .map(|cfg| cfg.paths.copilots_dirs())
        .unwrap_or_default();
    let mut dialog = launcher_options_from_state(
        platform,
        &renderer.performance_overlay,
        chrome.shell_route(),
        strings,
        audio.launcher_audio_available(),
        options_profile,
        &copilots_dirs,
    );
    let mut plan = crate::app::persistence::play_profiles::menu_plan(
        config.game_config().map(|cfg| cfg.paths.settings_dir()),
        config.active_mod_profile(),
        options_profile,
    );
    // A profile that hides Extensions must not hide an installed co-pilot or
    // a permission to give orders: this page is where both are changed.
    dialog.set_other_automation(
        main_menu.options_have_map_module()
            || crate::app::input::hotkeys::offline_controller_configured()
            || process_assets.manager().and_then(|assets| assets.mod_dir())
                .is_some_and(crate::app::mods::has_client_module),
    );
    if dialog.shows_automation() {
        plan.surface_element(crate::util::play_profiles::UiElement::Options(
            crate::util::play_profiles::OptionsControlKey::ExtensionsPage,
        ));
    }
    let has_mods = crate::ui::main_menu_dialogs::options::HAS_MODS
        && (config.active_mod_profile().is_some()
            || config
                .game_config()
                .is_some_and(|cfg| !crate::app::mods::installed(&cfg.paths).is_empty()));
    dialog.set_menu_plan(plan);
    dialog.set_profile_choices(crate::app::persistence::play_profiles::profile_choices(
        config.game_config().map(|cfg| cfg.paths.settings_dir()),
        config.active_mod_profile(),
        options_profile,
    ));
    dialog.set_has_installed_mods(has_mods);
    dialog.select_category(
        main_menu
            .take_options_reopen_at()
            .filter(|category| {
                crate::ui::main_menu_dialogs::options::shell::launcher_category_visible(
                    *category,
                    plan,
                )
            })
            .unwrap_or(crate::ui::main_menu_dialogs::options::Category::LauncherMain),
    );
    main_menu.set_options_dialog(Some(dialog));
}

/// Options slides back in on `category`'s column.
pub fn select_options_category(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    category: crate::ui::main_menu_dialogs::options::Category,
) {
    if let Some(dialog) = main_menu.options_dialog_mut() {
        dialog.select_category(category);
        crate::app::frontend::shell_chrome::invalidate_main_menu_dialog_instance(chrome, dialogs);
    }
}

/// Android Back on an Options category: Options slides back in on its main
/// column with no row hovered.
#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
pub fn return_to_launcher_main(
    platform: &PlatformState,
    renderer: &RendererState,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    options_profile: &RetailOptionsProfile,
    plan: crate::util::play_profiles::MenuPlan,
    has_mods: bool,
) {
    use crate::ui::main_menu_dialogs::options::Category;
    let layout = shell_layout::launcher_options_layout(
        platform,
        renderer,
        chrome.screen(),
        options_profile,
        Category::LauncherMain,
        plan,
        has_mods,
    );
    let Some(dialog) = main_menu.options_dialog_mut() else {
        return;
    };
    dialog.select_category(Category::LauncherMain);
    dialog.shell_mouse_move(-1, -1, &layout);
    crate::app::frontend::shell_chrome::invalidate_main_menu_dialog_instance(chrome, dialogs);
    chrome.status_line_mut().reset();
}

/// Build Options dialog state from current values.
pub fn launcher_options_from_state(
    platform: &PlatformState,
    performance_overlay: &PerformanceOverlay,
    shell_route: ShellRoute,
    strings: &Strings,
    launcher_audio_available: bool,
    options_profile: &RetailOptionsProfile,
    copilots_dirs: &[std::path::PathBuf],
) -> crate::ui::main_menu_dialogs::OptionsDialogState {
    crate::app::persistence::options::launcher::launcher_options_from_state(
        platform,
        performance_overlay,
        shell_route,
        strings,
        launcher_audio_available,
        options_profile,
        copilots_dirs,
    )
}

/// The Options captions the string table names, in the language in use.
pub fn launcher_options_labels(
    shell_route: ShellRoute,
    strings: &Strings,
) -> crate::ui::main_menu_dialogs::options::LauncherOptionsLabels {
    crate::app::persistence::options::launcher::launcher_options_labels(shell_route, strings)
}

pub fn native_launcher_options_active(
    shell_art: &ShellArt,
    chrome: &ShellChromeOwner,
    main_menu: &MainMenuOwner,
) -> bool {
    *chrome.screen() == GameScreen::MainMenu
        && main_menu.options_dialog().is_some()
        && shell_art.skirmish_chrome().is_some()
}

/// One pointer message (`down`: `None` moves) on a family page, returning the
/// activated control id.
pub fn family_page_pointer(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &MainMenuOwner,
    campaign_shell: &CampaignShellOwner,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    sounds: &mut UiSounds,
    page: FamilyPage,
    wide_main_menu: bool,
    down: Option<bool>,
) -> Option<u16> {
    let layout = page.layout(gpu, wide_main_menu);
    let enabled = page.enabled(main_menu.single_player_shell_state(), campaign_shell.state());
    let stock = crate::ui::campaign_shell::CampaignMenu::Stock;
    screen_page_pointer(
        chrome,
        dialogs,
        input,
        sounds,
        page.dialog(),
        || page.nodes(&stock),
        |id| layout.button_rect(id),
        enabled.as_slice(),
        down,
    )
}

/// Route a pointer message on the active screen's dialog and repaint the
/// status line on hover.
pub fn screen_page_pointer(
    chrome: &mut ShellChromeOwner,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    sounds: &mut UiSounds,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
    nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
    rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
    enabled: &[(u16, bool)],
    down: Option<bool>,
) -> Option<u16> {
    dialogs.ensure_active(dialog);
    let activated = page_pointer(
        dialogs, input, sounds, dialog, nodes, rect_of, enabled, down,
    );
    if down.is_none() {
        chrome.status_line_mut().repaint();
    }
    activated
}

/// One pointer message (`down`: `None` moves) on the top dialog `dialog`.
pub fn page_pointer(
    dialogs: &mut DialogController,
    input: &MatchInputState,
    sounds: &mut UiSounds,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
    nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
    rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
    enabled: &[(u16, bool)],
    down: Option<bool>,
) -> Option<u16> {
    let (x, y) = input.cursor_px();
    let event = crate::app::input::dialog_page::event_at(x, y, down);
    page_input(dialogs, sounds, dialog, nodes, rect_of, enabled, event)
}

/// Route any GUI input event on the top dialog `dialog`.
pub fn page_input(
    dialogs: &mut DialogController,
    sounds: &mut UiSounds,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
    nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
    rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
    enabled: &[(u16, bool)],
    event: vera20k_gui::InputEvent,
) -> Option<u16> {
    page_input_cued(
        dialogs, sounds, dialog, nodes, rect_of, enabled, event, true,
    )
}

/// Route any GUI input event on `dialog`, optionally forwarding list-row clicks
/// as generic click cues.
pub fn page_input_cued(
    dialogs: &mut DialogController,
    sounds: &mut UiSounds,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
    nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
    rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
    enabled: &[(u16, bool)],
    event: vera20k_gui::InputEvent,
    list_click: bool,
) -> Option<u16> {
    crate::ui::shell::menu_page::sync_nodes(dialogs, dialog, nodes, rect_of, enabled);
    dialogs.on_input(event);
    let events = shell_page_events(dialogs, sounds, list_click);
    events.into_iter().rev().find_map(|event| match event {
        crate::ui::shell::page::PageEvent::Activated(id) => Some(id),
        _ => None,
    })
}

/// Drain the shell controller's events after extracting control cue sounds.
pub fn shell_page_events(
    dialogs: &mut DialogController,
    sounds: &mut UiSounds,
    list_click: bool,
) -> Vec<crate::ui::shell::page::PageEvent> {
    let raw = dialogs.drain_events();
    let events = crate::ui::shell::page::page_events(dialogs.gui(), raw);
    take_page_cues(sounds, events, list_click)
}

/// Move control cue sounds out of `events` into `sounds` and return remaining
/// events.
pub fn take_page_cues(
    sounds: &mut UiSounds,
    events: Vec<crate::ui::shell::page::PageEvent>,
    list_click: bool,
) -> Vec<crate::ui::shell::page::PageEvent> {
    crate::app::ui_sound::take_page_cues(sounds, events, list_click)
}

/// Route a pointer message on an open shell message box.
pub fn shell_box_pointer(
    main_menu: &MainMenuOwner,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    sounds: &mut UiSounds,
    shell_box: &crate::ui::shell::modal::ShellBox,
    parts: &crate::ui::shell::modal::BoxParts,
    down: Option<bool>,
) -> Option<u16> {
    let (x, y) = input.cursor_px();
    let event = crate::app::input::dialog_page::event_at(x, y, down);
    shell_box_input(main_menu, dialogs, sounds, shell_box, parts, event)
}

/// Route any GUI input event on an open shell message box.
pub fn shell_box_input(
    main_menu: &MainMenuOwner,
    dialogs: &mut DialogController,
    sounds: &mut UiSounds,
    shell_box: &crate::ui::shell::modal::ShellBox,
    parts: &crate::ui::shell::modal::BoxParts,
    event: vera20k_gui::InputEvent,
) -> Option<u16> {
    let nodes = || shell_box.nodes();
    let rect_of = |id| parts.rect_of(id);
    let enabled = shell_box.enabled();
    let list_click = !main_menu
        .shell_message_box()
        .is_some_and(ShellMessageBox::is_mod_import);
    let dialog = shell_box.dialog;
    page_input_cued(
        dialogs, sounds, dialog, nodes, rect_of, &enabled, event, list_click,
    )
}

pub fn maintain_main_menu_intro<R>(
    screen: &GameScreen,
    quit_cascade_active: bool,
    wol_active: bool,
    main_menu: &MainMenuOwner,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
) {
    if *screen != GameScreen::MainMenu || quit_cascade_active {
        return;
    }
    if movie_player.is_playing() {
        return;
    }
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    if movies.credits_rolling() {
        return;
    }
    if matches!(
        main_menu
            .shell_message_box()
            .map(|message| &message.purpose),
        Some(
            Purpose::CampaignReplay(_)
                | Purpose::CampaignVictory(_)
                | Purpose::AuthoredCampaignResult(_)
        )
    ) {
        return;
    }
    if wol_active {
        return;
    }
    if let Some(assets) = process_assets.manager() {
        audio.maintain_main_menu_theme(assets, now_ms);
    }
}

/// Feed a key event to the main menu's typed-code buffer when the bare main
/// menu is showing. Returns `true` if the main menu owns the key.
pub fn handle_main_menu_typed_code_key(
    chrome: &ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    sounds: &mut UiSounds,
    settings: &mut RetailOptionsProfile,
    event: &winit::event::KeyEvent,
) -> bool {
    if *chrome.screen() != GameScreen::MainMenu
        || chrome.shell_route() != ShellRoute::MainMenu
        || main_menu.shell_error().is_some()
    {
        return false;
    }
    if !event.state.is_pressed() || event.repeat {
        return true;
    }
    #[cfg(any(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        target_os = "android"
    ))]
    use crate::app::keyboard_shim::KeyEventExtModifierSupplement;
    #[cfg(not(any(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        target_os = "android"
    )))]
    use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

    let unmodified = event.key_without_modifiers();
    let key = crate::app::input::hotkeys::binding_logical_key(
        &event.logical_key,
        &unmodified,
        event.location,
    );
    let virtual_key =
        crate::app::input::hotkeys::logical_virtual_key(key, event.location).unwrap_or(0);
    let matched = main_menu
        .main_menu_shell_state_mut()
        .typed_codes
        .key_down(virtual_key);
    let Some(code) = matched else {
        return true;
    };
    settings.toggle_typed_code(code);
    sounds.push(UiSound::OptionsChanged);
    true
}

/// Global handle index for the looping campaign score animation sound.
const CAMPAIGN_SCORE_ANIM_HANDLE: u32 = 0;

pub fn play_campaign_score_anim_sound(
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    sound_id: Option<&str>,
) {
    let Some(sound_id) = sound_id else {
        return;
    };
    stop_campaign_score_anim_sound(sfx_player);
    let (Some(sfx), Some(catalog)) = (sfx_player, process_assets.audio_catalog()) else {
        return;
    };
    sfx.play_animation_sound_spatial(
        crate::audio::arbiter::HandleOwner::Global(CAMPAIGN_SCORE_ANIM_HANDLE),
        sound_id,
        crate::audio::sfx::SpatialGain::CENTRED_FULL,
        catalog.sounds(),
    );
}

pub fn stop_campaign_score_anim_sound(sfx_player: &mut Option<SfxPlayer>) {
    if let Some(sfx) = sfx_player.as_mut() {
        sfx.stop_animation_sound(crate::audio::arbiter::HandleOwner::Global(
            CAMPAIGN_SCORE_ANIM_HANDLE,
        ));
    }
}

/// Open the Exit-Game confirmation message box.
pub fn open_exit_confirm(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    open_terminal_confirm(
        window,
        renderer,
        shell_art,
        chrome,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        Purpose::ExitGame,
    );
}

pub fn open_terminal_confirm(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    purpose: Purpose,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    let csf = |key: &str, fallback: &str| strings.label(key, fallback);
    let shell_box = match purpose {
        Purpose::SwitchEdition { ra2 } => {
            crate::ui::main_menu_dialogs::edition_confirm(&csf, ra2)
        }
        _ => crate::ui::main_menu_dialogs::exit_confirm(&csf),
    };
    open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        purpose,
    );
}

/// Open a shell message box over the active shell or empty backdrop.
pub fn open_shell_message_box(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    shell_box: crate::ui::shell::modal::ShellBox,
    purpose: Purpose,
) {
    let _ = super::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        options_profile,
    );
    let message_box = ShellMessageBox { shell_box, purpose };
    main_menu.set_shell_message_box(Some(message_box));
    raise_shell_message_box(main_menu, dialogs);
    window.request_redraw();
}

/// Open an OK notice box in place of any box already open.
pub fn open_shell_notice(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    text: String,
) {
    if main_menu.shell_message_box().is_some() {
        close_shell_message_box_from_controller(main_menu, dialogs);
    }
    let ok = strings.label("TXT_OK", "OK");
    open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        crate::ui::shell::modal::ShellBox::readable_notice(text, ok),
        Purpose::Notice,
    );
}

/// Put the open box on top of the controller stack.
pub fn raise_shell_message_box(
    main_menu: &MainMenuOwner,
    dialogs: &mut DialogController,
) {
    let Some(message_box) = main_menu.shell_message_box() else {
        return;
    };
    let dialog = message_box.shell_box.dialog;
    if dialogs.top_id() != Some(dialog) {
        dialogs.push_modal(dialog);
    }
}

/// Dismiss the active shell message box and pop its modal instance from the
/// controller stack.
pub fn close_shell_message_box_from_controller(
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
) {
    main_menu.set_shell_message_box(None);
    if matches!(
        dialogs.top_id(),
        Some(crate::ui::shell::descriptor::DialogResourceId(
            0x00CE | 0x0120 | 0x0121
        ))
    ) {
        dialogs.pop();
    }
}

pub fn invalidate_main_menu_movie_if_base_changed(
    gpu: &GpuContext,
    main_menu: &mut MainMenuOwner,
) {
    let movie_base =
        crate::ui::main_menu_shell::movie_base_for_screen_width(gpu.config().width);
    if main_menu
        .movie_identity()
        .is_some_and(|identity| identity.base() != movie_base)
    {
        crate::app::frontend::main_menu_shell_render::clear_ra2ts_movie_session(main_menu);
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use crate::app::persistence::options::launcher::read_audio_outputs;

/// Refresh the playback output device list once per second on open Options
/// pages.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn follow_audio_outputs(
    main_menu: &mut MainMenuOwner,
    menus: &mut crate::app::input::menus_state::MatchMenusState,
    now_ms: u64,
) {
    let dialogs = [
        main_menu.options_dialog_mut(),
        menus.options_page_mut().map(|page| &mut page.dialog),
    ];
    for dialog in dialogs.into_iter().flatten() {
        if dialog.audio_outputs_due(now_ms) {
            let saved = dialog.audio_output().to_owned();
            read_audio_outputs(dialog, saved);
        }
    }
}

#[cfg(all(test, tests_app_frontend_pages))]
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
        let config = launch.join("VERA.INI");
        std::fs::write(&config, b"[Paths]\nGameDir=C:/Gr\xfcn\n").unwrap();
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
        assert_eq!(title, "VERA.INI could not be read");
        assert!(text.contains(config.to_str().unwrap()), "{text}");
        assert!(text.contains("must be UTF-8"), "{text}");

        let files = StartupFiles {
            config_file: None,
            problem: Some(StartupProblem::Settings(Some("/locked/VERA20k".into()))),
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
            config_file: Some("~/.local/share/VERA20k/VERA.INI".into()),
            problem: None,
            own_game_folder: None,
        };
        let log = Path::new("~/.local/share/VERA20k/logs/ra2.log");
        let (title, text) = shell_error_card(false, &files, false, None, Some(log), "missing");
        assert_eq!(title, "Game files not found");
        assert!(!text.contains("vera20k.exe"), "{text}");
        assert!(!text.contains("Try Again"), "{text}");
        assert!(text.contains("VERA20k/VERA.INI"), "{text}");
        assert!(text.contains("VERA20k/logs/ra2.log"), "{text}");

        let (_, text) = shell_error_card(true, &files, false, None, Some(log), "missing");
        assert!(text.contains("Change Game Folder"), "{text}");
        assert!(text.contains("Or copy vera20k.exe"), "{text}");

        files.own_game_folder = Some("~/.local/share/VERA20k/ra2".into());
        let (title, text) = shell_error_card(false, &files, false, None, Some(log), "missing");
        assert_eq!(title, "Game files not found");
        assert!(
            text.contains("press Try Again:\n~/.local/share/VERA20k/ra2"),
            "{text}"
        );
        assert!(text.contains("Change Game Folder"), "{text}");
    }

    #[test]
    fn paths_and_details_in_any_script_reach_the_card_whole() {
        let files = StartupFiles {
            config_file: Some("C:/\u{6e38}\u{620f}/VERA.INI".into()),
            problem: None,
            own_game_folder: None,
        };
        let details = "Could not load the game archives: IO error reading asset file: \
\u{7cfb}\u{7edf}\u{627e}\u{4e0d}\u{5230}\u{6307}\u{5b9a}\u{7684}\u{8def}\u{5f84}\u{3002} (os error 3)";
        let (_, text) = shell_error_card(true, &files, false, None, None, details);
        assert!(text.contains("C:/\u{6e38}\u{620f}/VERA.INI"), "{text}");
        assert!(text.ends_with(&format!("Details: {details}")), "{text}");
        assert!(!text.contains("boxes"), "{text}");
    }
}
