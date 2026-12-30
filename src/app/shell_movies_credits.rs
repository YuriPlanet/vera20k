//! Movies & Credits route, movie list, fullscreen movie advancement, credits
//! roll, and the recent-replays page.

use crate::sim::trigger_runtime::ThemeRequest;
use crate::util::time::Instant;

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::credits_roll::{
    CreditsReturn, CreditsRoll, CreditsRollSession, CreditsViewport,
};
use crate::app::frontend::frontend_owners::MainMenuOwner;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::{ShellChromeOwner, invalidate_main_menu_dialog_instance};
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::input::state::MatchInputState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::recent_replays::ReplayPage;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_route::ShellRoute;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::render::gpu::GpuContext;
use crate::ui::movies_credits_shell::{
    MOVIE_LIST_DIALOG, MOVIES_CREDITS_PAGE, MovieCatalog, MoviesCreditsAction, family_list_node,
    family_list_selected, find_family_list, wheel_family_list,
};
use crate::ui::replays_shell::{self, DIALOG as REPLAYS_DIALOG, WATCH};
use crate::ui::shell::controller::DialogController;
use winit::keyboard::ModifiersState;

/// The Sneak Peeks movie.
pub const SNEAK_PEEK_MOVIE: &str = "RENEGADE.BIK";
const CREDITS_FILE: &str = "CREDITSMD.TXT";
const CREDITS_THEME: &str = "CREDITS";
const CREDITS_SILENT_SCORE_VOLUME: f32 = 0.4;

/// Host effect requested by the Movies & Credits menu.
#[derive(Clone, Copy)]
pub enum MoviesCreditsEffect {
    SneakPeeks,
    ViewCredits,
}

/// Action produced by pointer input on the Movie List page.
#[derive(Clone, Copy)]
pub enum MovieListAction {
    /// Slide out and play the currently selected movie.
    PlaySelected,
    /// Slide out and return to Movies & Credits.
    BackToMoviesAndCredits,
}

/// Action produced by pointer input on the Replays page.
#[derive(Clone, Copy)]
pub enum ReplaysAction {
    WatchReplay,
    CloseReplays,
}

/// Host effect requested when the credits roll ends on the campaign-end route.
#[derive(Clone, Copy)]
pub enum CreditsReturnAction {
    ResumeShellAfterMatch,
}

/// Destroy the outgoing shell dialog before creating the next dialog or
/// presentation.
pub fn destroy_current_shell_dialog(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
) {
    crate::app::frontend::main_menu_shell_render::clear_ra2ts_movie_session(main_menu);
    invalidate_main_menu_dialog_instance(chrome, dialogs);
}

/// Make `route` the active route with `dialog` as the sole dialog.
pub fn show_shell_page(
    chrome: &mut ShellChromeOwner,
    dialogs: &mut DialogController,
    route: ShellRoute,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
) {
    chrome.set_shell_route(route);
    dialogs.reset_to(dialog);
}

/// Open the Movies & Credits menu.
pub fn open_movies_credits_page(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    movies: &mut MoviesPage,
    dialogs: &mut DialogController,
) {
    destroy_current_shell_dialog(chrome, main_menu, dialogs);
    movies.close_list();
    let dialog = MOVIES_CREDITS_PAGE.dialog;
    show_shell_page(chrome, dialogs, ShellRoute::MoviesAndCredits, dialog);
}

/// Handle a Movies & Credits button press; returns an effect when Sneak Peeks
/// or View Credits needs the host driver to start playback.
#[must_use]
pub fn handle_movies_credits_action(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    movies: &mut MoviesPage,
    dialogs: &mut DialogController,
    options_profile: &RetailOptionsProfile,
    action: MoviesCreditsAction,
) -> Option<MoviesCreditsEffect> {
    match action {
        MoviesCreditsAction::SneakPeeks => Some(MoviesCreditsEffect::SneakPeeks),
        MoviesCreditsAction::PlayMovies => {
            open_movie_list(gpu, chrome, main_menu, movies, dialogs, options_profile);
            None
        }
        MoviesCreditsAction::ViewCredits => Some(MoviesCreditsEffect::ViewCredits),
        MoviesCreditsAction::MainMenu => {
            destroy_current_shell_dialog(chrome, main_menu, dialogs);
            chrome.set_shell_route(ShellRoute::MainMenu);
            None
        }
    }
}

/// Open the movie list with unlocked rows and the retained selection.
pub fn open_movie_list(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    movies: &mut MoviesPage,
    dialogs: &mut DialogController,
    options_profile: &RetailOptionsProfile,
) {
    destroy_current_shell_dialog(chrome, main_menu, dialogs);
    movies.open_list(options_profile.unlocked_movies(MovieCatalog::for_launch()));
    show_shell_page(chrome, dialogs, ShellRoute::MovieList, MOVIE_LIST_DIALOG);
    movie_list_sync(gpu, movies, dialogs, options_profile.wide_main_menu());
}

/// Bind the controller to the movie list page and keep its `List` node synced.
fn movie_list_sync(
    gpu: &GpuContext,
    movies: &MoviesPage,
    dialogs: &mut DialogController,
    wide_main_menu: bool,
) -> crate::ui::movies_credits_shell::MovieListLayout {
    let layout = crate::app::frontend::shell_layout::movie_list_layout(gpu, wide_main_menu);
    if let Some((rows, retained)) = movies.list_rows() {
        sync_family_list(
            dialogs,
            MOVIE_LIST_DIALOG,
            &layout,
            crate::ui::movies_credits_shell::movie_list_nodes,
            (rows, retained, 0),
        );
    }
    layout
}

pub fn sync_family_list(
    dialogs: &mut DialogController,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
    layout: &crate::ui::movies_credits_shell::MovieListLayout,
    nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
    list: (usize, Option<usize>, usize),
) {
    use vera20k_gui::{Prop, Value};
    dialogs.ensure_active(dialog);
    dialogs.set_scale(layout.page.scale);
    if let Some(root) = dialogs.root_in(dialog) {
        crate::ui::shell::page::ensure_built(dialogs.gui_mut(), root, nodes);
    }
    if let Some(node) = family_list_node(dialogs, dialog, layout.list, list) {
        let gui = dialogs.gui_mut();
        let _ = gui.set(
            node,
            Prop::Id,
            Value::Int(crate::ui::movies_credits_shell::FAMILY_LIST_ID),
        );
        let _ = gui.set(node, Prop::Align, Value::Int(0));
    }
}

/// The movie or Mods list's scrollbar arrow repeat while its page shows;
/// returns the next wake deadline.
pub fn poll_family_list(
    window: &crate::app::state::PlatformWindow,
    controller: &mut DialogController,
) -> Option<Instant> {
    controller.poll_then(|| window.request_redraw())
}

/// One pointer message on the movie list (`down`: `None` moves).
#[must_use]
pub fn handle_movie_list_mouse(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    movies: &mut MoviesPage,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    sounds: &mut UiSounds,
    wide_main_menu: bool,
    down: Option<bool>,
) -> Option<MovieListAction> {
    let layout = movie_list_sync(gpu, movies, dialogs, wide_main_menu);
    let rect_of = |id| layout.rect_of(id);
    let nodes = crate::ui::movies_credits_shell::movie_list_nodes;
    match super::shell_main_menu::screen_page_pointer(
        chrome,
        dialogs,
        input,
        sounds,
        MOVIE_LIST_DIALOG,
        nodes,
        rect_of,
        &[],
        down,
    ) {
        Some(crate::ui::movies_credits_shell::PLAY_MOVIE_CONTROL) => {
            if family_list_selected(dialogs, MOVIE_LIST_DIALOG).is_some() {
                Some(MovieListAction::PlaySelected)
            } else {
                // No selection: record the empty selection and stay on the dialog.
                let _ = play_selected_movie(dialogs, movies);
                None
            }
        }
        Some(0x0686) => Some(MovieListAction::BackToMoviesAndCredits),
        _ => None,
    }
}

/// Record the selected movie and return its filename, if a row is selected.
#[must_use]
pub fn play_selected_movie(
    controller: &DialogController,
    movies: &mut MoviesPage,
) -> Option<&'static str> {
    let selected = family_list_selected(controller, MOVIE_LIST_DIALOG);
    let entry = movies.play_selected(selected)?;
    Some(entry.file)
}

/// End fullscreen movie playback, releasing movie audio hold and returning the
/// caller's continuation token.
#[must_use]
pub fn finish_fullscreen_movie<R>(
    movie_player: &mut MoviePlayer<R>,
    audio: &mut AppAudioRuntime,
) -> Option<R> {
    let return_to = movie_player.finish()?;
    let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    audio.retire_movie_audio(wall_ms);
    Some(return_to)
}

/// Step fullscreen movie video and soundtrack; returns the caller's
/// continuation token once playback finishes or errors.
#[must_use]
pub fn advance_fullscreen_movie<R>(
    gpu: &GpuContext,
    movie_player: &mut MoviePlayer<R>,
    audio: &mut AppAudioRuntime,
    options_profile: &RetailOptionsProfile,
) -> Option<R> {
    if !movie_player.is_playing() {
        return None;
    }
    let voice_volume = (options_profile.voice_volume()).clamp(0.0, 1.0);
    let ended = match movie_player.advance(gpu, voice_volume) {
        Ok(ended) => ended,
        Err(err) => {
            log::warn!("Bink Error during playback: {err:#}");
            true
        }
    };
    if ended {
        return finish_fullscreen_movie(movie_player, audio);
    }
    None
}

/// Per-frame credits roll service on its 16 ms bucket schedule.
#[must_use]
pub fn advance_credits_roll(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    movies: &mut MoviesPage,
    dialogs: &mut DialogController,
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
) -> Option<CreditsReturnAction> {
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let bucket = crate::app::frontend::credits_roll::wall_bucket(now_ms);
    if movies.advance_credits(bucket) {
        return finish_credits_roll(chrome, main_menu, movies, dialogs, audio, settings);
    }
    None
}

/// Only a bare Escape release aborts a fullscreen movie.
pub fn fullscreen_movie_key<R>(
    live_modifiers: ModifiersState,
    movie_player: &mut MoviePlayer<R>,
    code: winit::keyboard::KeyCode,
    pressed: bool,
) {
    let modifiers = live_modifiers;
    let bare = !(modifiers.shift_key() || modifiers.control_key() || modifiers.alt_key());
    if code == winit::keyboard::KeyCode::Escape && !pressed && bare {
        movie_player.skip();
    }
}

/// Start the credits roll; returns a return action immediately if the credits
/// text file is not installed and the return route is the main menu.
#[must_use]
pub fn start_credits_roll(
    renderer: &RendererState,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    movies: &mut MoviesPage,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
    return_to: CreditsReturn,
) -> Option<CreditsReturnAction> {
    destroy_current_shell_dialog(chrome, main_menu, dialogs);
    let bytes = process_assets
        .manager()
        .and_then(|assets| assets.get_ref(CREDITS_FILE).map(<[u8]>::to_vec));
    let Some(bytes) = bytes else {
        log::info!("Show_Credits: {CREDITS_FILE} is not installed");
        return finish_credits_roll_return(chrome, main_menu, movies, dialogs, audio, return_to);
    };
    let lookup = |key: &str| strings.label(key, &format!("MISSING:'{key}'"));
    let config = renderer.gpu.config();
    let viewport = CreditsViewport::new(config.width, config.height);
    let lines =
        crate::ui::movies_credits_shell::parse_credits(&bytes, viewport.surface_height, &lookup);
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    audio.stop_theme();
    let saved_score_volume = settings.score_volume();
    if saved_score_volume == 0.0 {
        crate::app::persistence::options::audio::set_volume(
            audio,
            settings,
            crate::app::persistence::options::audio::AudioVolume::Score,
            CREDITS_SILENT_SCORE_VOLUME,
        );
    }
    audio.queue_theme(&ThemeRequest::Name(CREDITS_THEME.into()), now_ms);
    let roll = CreditsRoll::new(
        lines,
        &renderer.bit_font,
        crate::app::frontend::credits_roll::wall_bucket(now_ms),
    );
    movies.start_credits(CreditsRollSession {
        roll,
        saved_score_volume,
        last_drawn: Vec::new(),
        return_to,
    });
    None
}

/// End the credits roll, restore the saved score volume, queue `INTRO`, and
/// return to the caller's screen.
#[must_use]
pub fn finish_credits_roll(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    movies: &mut MoviesPage,
    dialogs: &mut DialogController,
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
) -> Option<CreditsReturnAction> {
    let session = movies.finish_credits()?;
    audio.stop_theme();
    crate::app::persistence::options::audio::set_volume(
        audio,
        settings,
        crate::app::persistence::options::audio::AudioVolume::Score,
        session.saved_score_volume,
    );
    finish_credits_roll_return(chrome, main_menu, movies, dialogs, audio, session.return_to)
}

#[must_use]
fn finish_credits_roll_return(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    movies: &mut MoviesPage,
    dialogs: &mut DialogController,
    audio: &mut AppAudioRuntime,
    return_to: CreditsReturn,
) -> Option<CreditsReturnAction> {
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    audio.queue_menu_theme(now_ms);
    match return_to {
        CreditsReturn::MoviesAndCredits => {
            open_movies_credits_page(chrome, main_menu, movies, dialogs);
            None
        }
        CreditsReturn::MainMenu => {
            destroy_current_shell_dialog(chrome, main_menu, dialogs);
            chrome.set_shell_route(ShellRoute::MainMenu);
            Some(CreditsReturnAction::ResumeShellAfterMatch)
        }
    }
}

/// Opens the replay list at `recording`, if it lists that, or at its first row.
pub fn open_replays(
    renderer: &RendererState,
    shell_layout: &ShellLayout,
    config: &crate::app::config::Config,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    replays: &mut ReplayPage,
    dialogs: &mut DialogController,
    recording: Option<&std::path::Path>,
) {
    destroy_current_shell_dialog(chrome, main_menu, dialogs);
    let game = config.game_config();
    replays.open(game.map(|game| game.paths.ra2_dir.as_path()));
    show_shell_page(chrome, dialogs, ShellRoute::Replays, REPLAYS_DIALOG);
    let row = recording.and_then(|recording| replays.row_of(recording));
    sync_replays_list_at(
        renderer,
        shell_layout,
        replays,
        dialogs,
        row.unwrap_or_default(),
    );
}

/// Resume the Load browser with its selection and scroll position intact.
/// Replays started from match results have no parent browser.
pub fn commit_replays_back(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    replays: &mut ReplayPage,
    saved_games: &SavedGamesPage,
) {
    destroy_current_shell_dialog(chrome, main_menu, dialogs);
    replays.close();
    if saved_games.browser().is_some() {
        let dialog = crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE.dialog;
        show_shell_page(chrome, dialogs, ShellRoute::LoadSavedGame, dialog);
    } else {
        chrome.set_shell_route(ShellRoute::MainMenu);
    }
}

fn sync_replays_list(
    renderer: &RendererState,
    shell_layout: &ShellLayout,
    replays: &ReplayPage,
    dialogs: &mut DialogController,
) -> crate::ui::movies_credits_shell::MovieListLayout {
    sync_replays_list_at(renderer, shell_layout, replays, dialogs, 0)
}

/// A list built by this call starts at `row`; one that stands keeps its own.
fn sync_replays_list_at(
    renderer: &RendererState,
    shell_layout: &ShellLayout,
    replays: &ReplayPage,
    dialogs: &mut DialogController,
    row: usize,
) -> crate::ui::movies_credits_shell::MovieListLayout {
    let layout = shell_layout::replays_layout(&renderer.gpu, shell_layout.wide());
    let rows = replays.entries().len();
    sync_family_list(
        dialogs,
        REPLAYS_DIALOG,
        &layout,
        replays_shell::nodes,
        (rows, (rows != 0).then_some(row), row),
    );
    layout
}

#[must_use]
pub fn handle_replays_mouse(
    renderer: &RendererState,
    shell_layout: &ShellLayout,
    chrome: &mut ShellChromeOwner,
    replays: &ReplayPage,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    down: Option<bool>,
) -> Option<ReplaysAction> {
    let layout = sync_replays_list(renderer, shell_layout, replays, dialogs);
    let has_selection = family_list_selected(dialogs, REPLAYS_DIALOG).is_some();
    let mut sounds = UiSounds::default();
    let pressed = super::shell_main_menu::screen_page_pointer(
        chrome,
        dialogs,
        input,
        &mut sounds,
        REPLAYS_DIALOG,
        replays_shell::nodes,
        |id| layout.rect_of(id),
        &[(WATCH, has_selection)],
        down,
    );
    play_ui_sounds(
        shell_rules.rules(),
        process_assets.audio_catalog(),
        &mut audio.sfx_player,
        sounds,
    );
    match pressed {
        Some(WATCH) => Some(ReplaysAction::WatchReplay),
        Some(replays_shell::BACK) => Some(ReplaysAction::CloseReplays),
        _ => None,
    }
}

/// The wheel on the movie list, wherever the pointer is, as on Replays
/// ([`wheel_family_list`]).
pub fn handle_movie_list_wheel(
    gpu: &GpuContext,
    movies: &MoviesPage,
    dialogs: &mut DialogController,
    wide_main_menu: bool,
    lines: f32,
) {
    movie_list_sync(gpu, movies, dialogs, wide_main_menu);
    if let Some(node) = find_family_list(dialogs, MOVIE_LIST_DIALOG) {
        let now = dialogs.now();
        wheel_family_list(dialogs.gui_mut(), node, lines, now);
    }
}

pub fn handle_replays_wheel(
    renderer: &RendererState,
    shell_layout: &ShellLayout,
    replays: &ReplayPage,
    dialogs: &mut DialogController,
    lines: f32,
) {
    sync_replays_list(renderer, shell_layout, replays, dialogs);
    if let Some(node) = find_family_list(dialogs, REPLAYS_DIALOG) {
        let now = dialogs.now();
        wheel_family_list(dialogs.gui_mut(), node, lines, now);
    }
}

pub fn replay_error(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    error: &anyhow::Error,
) {
    log::warn!("Could not watch replay: {error:#}");
    let detail = crate::app::recent_replays::recording_problem(error)
        .unwrap_or_else(|| format!("{error:#}").chars().take(240).collect());
    let text = crate::i18n::tr_fill("VERA:ReplayUnavailable", &[("error", &detail)]);
    super::shell_main_menu::open_shell_notice(
        &platform.window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        settings,
        text,
    );
}

#[cfg(all(test, tests_app_frontend_pages, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::app::frontend::fullscreen_movie::FullscreenMovie;
    use crate::app::movie_playback::MovieActivity;
    use crate::assets::bink_file::BinkFile;
    use crate::render::batch::BatchRenderer;
    use crate::render::bink_movie::BinkMovieSurface;
    use std::sync::Arc;
    use winit::keyboard::KeyCode;

    #[test]
    fn replay_back_resumes_load_only_when_opened_from_the_browser() {
        use crate::app::persistence::SaveRepository;
        use crate::ui::game_screen::GameScreen;
        use crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE;
        use crate::ui::skirmish_shell::{SavedSeedBrowserState, SavedSeedMode};

        let mut chrome = ShellChromeOwner::new(GameScreen::MainMenu, ShellRoute::MainMenu);
        let mut menu = MainMenuOwner::default();
        let mut dialogs = DialogController::default();
        let mut replays = ReplayPage::default();
        let mut saves = SavedGamesPage::default();
        let repository = SaveRepository::at(
            std::env::temp_dir().join(format!("vera20k-no-saves-{}", std::process::id())),
        );
        crate::app::shell_main_menu::open_single_player_shell(
            &mut chrome,
            &mut menu,
            &mut dialogs,
            &repository,
        );
        assert!(menu.single_player_shell_state().load_saved_game_enabled);
        saves.show_rows(SavedSeedBrowserState::open_rows(
            SavedSeedMode::Load,
            vec![],
            "".into(),
            "".into(),
            0,
            5,
        ));
        let revision = saves.rows_revision();
        show_shell_page(
            &mut chrome,
            &mut dialogs,
            ShellRoute::Replays,
            REPLAYS_DIALOG,
        );
        commit_replays_back(&mut chrome, &mut menu, &mut dialogs, &mut replays, &saves);
        assert_eq!(chrome.shell_route(), ShellRoute::LoadSavedGame);
        assert_eq!(dialogs.top_id(), Some(LOAD_SAVED_GAME_PAGE.dialog));
        assert_eq!(saves.rows_revision(), revision);

        saves.close();
        show_shell_page(
            &mut chrome,
            &mut dialogs,
            ShellRoute::Replays,
            REPLAYS_DIALOG,
        );
        commit_replays_back(&mut chrome, &mut menu, &mut dialogs, &mut replays, &saves);
        assert_eq!(chrome.shell_route(), ShellRoute::MainMenu);
    }

    #[test]
    #[ignore = "requires installed retail movies and an offscreen GPU adapter"]
    fn fullscreen_movie_returns_on_eof_escape_and_playback_error() {
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
        assets.load_nested("MOVIES01.MIX").unwrap();
        let bytes = assets.get_ref("A01_F04E.BIK").expect("ALL01 movie");
        let gpu = GpuContext::new_offscreen((800, 600), wgpu::Backends::PRIMARY).unwrap();
        let batch = BatchRenderer::new(&gpu);
        let open = |bytes: Arc<[u8]>| {
            BinkMovieSurface::from_bytes(
                &gpu,
                &batch,
                bytes,
                "MOVIES01.MIX".into(),
                false,
                wgpu::FilterMode::Linear,
            )
        };
        let mut audio = AppAudioRuntime::new(Default::default(), None, None, false, false);
        let settings = RetailOptionsProfile::default();
        let mut player = MoviePlayer::default();
        let playing = |surface| {
            FullscreenMovie::new(
                surface,
                None,
                1.0,
                None,
                (),
                MovieActivity::Playing,
                false,
            )
        };

        assert!(open(Arc::from(&b"invalid Bink"[..])).is_err());
        player.play(playing(open(Arc::from(bytes)).unwrap()));
        fullscreen_movie_key(ModifiersState::empty(), &mut player, KeyCode::Escape, true);
        assert!(advance_fullscreen_movie(&gpu, &mut player, &mut audio, &settings).is_none());
        fullscreen_movie_key(ModifiersState::empty(), &mut player, KeyCode::Escape, false);
        assert!(advance_fullscreen_movie(&gpu, &mut player, &mut audio, &settings).is_some());
        assert!(!player.is_playing());

        let mut surface = open(Arc::from(bytes)).unwrap();
        surface.advance_frames(&gpu, surface.frame_count()).unwrap();
        surface.resume_clock();
        player.play(playing(surface));
        let wait_for_return = |player: &mut MoviePlayer<()>, audio: &mut AppAudioRuntime| {
            let deadline = Instant::now() + std::time::Duration::from_secs(2);
            while Instant::now() < deadline {
                if advance_fullscreen_movie(&gpu, player, audio, &settings).is_some() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("the fullscreen movie did not return to its caller");
        };
        wait_for_return(&mut player, &mut audio);

        let parsed = BinkFile::parse(Arc::from(bytes)).unwrap();
        assert!(parsed.header.num_audio_tracks > 0);
        let bad_slot = parsed.frame_index[1].offset as usize;
        let mut damaged = bytes.to_vec();
        damaged[bad_slot..bad_slot + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        player.play(playing(open(damaged.into()).unwrap()));
        wait_for_return(&mut player, &mut audio);
        assert!(!player.is_playing());
    }
}
