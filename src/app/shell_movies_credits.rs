//! Movies & Credits route: dialog `0x101`, movie list `0x129`, Play_Movie and
//! Show_Credits, following the `Main__PrepareSession` `0x0052D9A0` states
//! 4, `0xD`, `0xE` and `0xF`. Each child destroys its source dialog first and
//! recreates its return dialog afterwards.

use crate::sim::trigger_runtime::ThemeRequest;
use crate::util::time::Instant;

use crate::app::frontend::{shell_layout, shell_transition::ShellSlideKind};
use crate::ui::replays_shell::{self, DIALOG as REPLAYS_DIALOG, WATCH};
use super::{App, AppState};
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::credits_roll::{
    CreditsReturn, CreditsRoll, CreditsRollSession, CreditsViewport,
};
use crate::app::frontend::fullscreen_movie::{FullscreenMovie, MoviePlayer, movie_stem};
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::state::MatchState;
use crate::app::movie_playback::MovieActivity;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::shell_main_menu::ClientStep;
use crate::app::shell_route::ShellRoute;
use crate::app::state::PlatformState;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::render::gpu::GpuContext;
use crate::ui::movies_credits_shell::find_family_list;
use crate::ui::movies_credits_shell::{
    MOVIE_LIST_DIALOG, MOVIES_CREDITS_PAGE, MovieCatalog, MoviesCreditsAction, family_list_node,
    family_list_selected,
};
use crate::ui::shell::controller::DialogController;
use winit::keyboard::ModifiersState;

/// The Sneak Peeks movie (`0x0052DE55`).
const SNEAK_PEEK_MOVIE: &str = "RENEGADE.BIK";
const CREDITS_FILE: &str = "CREDITSMD.TXT";
const CREDITS_THEME: &str = "CREDITS";
/// Set_Score_Volume(0.4f) at `0x004C42C3` when ScoreVolume is exactly 0.
const CREDITS_SILENT_SCORE_VOLUME: f32 = 0.4;

/// The continuation owned by Play_Movie's caller: what the
/// [`MoviePlayer`] hands back when the clip ends.
pub(crate) enum MovieReturn {
    /// `Init_Game` presents the startup splash next (`0x0052C5F3`).
    StartupLogo,
    /// `0x0052CB50` draws the empty shell backdrop next; the main menu's
    /// first paint follows.
    StartupIntro,
    /// State `0xD` (Sneak Peeks) sets state 4: Movies & Credits `0x101`.
    MoviesAndCredits,
    /// State `0xE` stays in place: the movie list `0x129` reopens.
    MovieList,
    /// Start_Scenario683AB0 continues into ReadScenario after the selected
    /// Intro/Brief finishes, is skipped, is unavailable, or fails to decode.
    CampaignStart(Box<crate::app::loading::pump::LoadingRequest>),
    /// Basic.Action plays after ReadScenario, before tactical video mode and
    /// scenario timing begin (StartScenario683D9C..683DB6).
    CampaignLoaded(Box<crate::app::loading::init::MapLoadResult>),
    /// TAction10's5BF260 call returns to the same tactical world. The shared
    /// fullscreen owner holds media/audio; the screen gate stops new frames.
    RunningScenario,
    /// Victory685928 plays Basic.Win before its score/SkipScore destination.
    /// EOF, Escape, missing media and decode failure all resume that outcome.
    CampaignResult(Box<crate::app::match_runtime::scenario_exit::ScenarioExitDestination>),
    /// A won campaign mission's PostScore/PreMapSelect/FinalMovie
    /// (`0x00685928..0x006859E9`) continues its victory tail.
    CampaignVictory(Box<crate::app::campaign_victory::CampaignVictory>),
    /// A lost campaign mission's Lose movie (`0x00686073`) returns to the
    /// empty backdrop and the `TXT_TO_REPLAY` prompt.
    CampaignDefeat(Box<crate::app::campaign_defeat::CampaignDefeat>),
}

impl MovieReturn {
    /// How the clip follows the window: the shell's own clips as outside a
    /// match, a campaign or trigger clip as the match `session` does on
    /// focus loss.
    pub(crate) fn activity(&self, platform: &PlatformState, session: SessionMode) -> MovieActivity {
        match self {
            Self::StartupLogo | Self::StartupIntro | Self::MoviesAndCredits | Self::MovieList => {
                platform.focus.movie_activity(None)
            }
            _ => platform.focus.movie_activity(Some(session)),
        }
    }
}

impl App {
    /// The shell dialog being left is destroyed (child `0x71A` with it)
    /// before the next dialog or presentation is created.
    pub(super) fn destroy_current_shell_dialog(
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
    ) {
        crate::app::frontend::main_menu_shell_render::clear_ra2ts_movie_session(
            &mut frontend.main_menu,
        );
        crate::app::frontend::shell_transition::invalidate_main_menu_dialog_instance(
            frontend, dialogs,
        );
    }

    /// `route` shows with `dialog` the shell's sole dialog.
    pub(super) fn show_shell_page(
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        route: ShellRoute,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
    ) {
        frontend.chrome.set_shell_route(route);
        dialogs.reset_to(dialog);
    }

    /// State 4: create Movies & Credits `0x101`.
    pub(super) fn open_movies_credits_page(
        frontend: &mut FrontendState,
        movies: &mut MoviesPage,
        dialogs: &mut DialogController,
    ) {
        Self::destroy_current_shell_dialog(frontend, dialogs);
        movies.close_list();
        let dialog = MOVIES_CREDITS_PAGE.dialog;
        Self::show_shell_page(frontend, dialogs, ShellRoute::MoviesAndCredits, dialog);
    }

    /// The result of Movies & Credits `0x101`. Sneak Peeks (state `0xD`) and
    /// View Credits (state `0xF`) return the step that starts them.
    #[must_use]
    pub(super) fn handle_movies_credits_action(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        movies: &mut MoviesPage,
        dialogs: &mut DialogController,
        options_profile: &RetailOptionsProfile,
        action: MoviesCreditsAction,
    ) -> Option<ClientStep> {
        match action {
            MoviesCreditsAction::SneakPeeks => {
                Some(ClientStep::Now(Box::new(|state: &mut AppState| {
                    Self::start_fullscreen_movie(
                        state,
                        SNEAK_PEEK_MOVIE,
                        MovieReturn::MoviesAndCredits,
                    )
                })))
            }
            MoviesCreditsAction::PlayMovies => {
                Self::open_movie_list(gpu, frontend, movies, dialogs, options_profile);
                None
            }
            MoviesCreditsAction::ViewCredits => {
                Some(ClientStep::Now(Box::new(|state: &mut AppState| {
                    Self::start_credits_roll(state, CreditsReturn::MoviesAndCredits)
                })))
            }
            MoviesCreditsAction::MainMenu => {
                Self::destroy_current_shell_dialog(frontend, dialogs);
                frontend.chrome.set_shell_route(ShellRoute::MainMenu);
                None
            }
        }
    }

    /// State `0xE`: create movie list `0x129` with the rows `0x005FC000` adds
    /// and the retained selection `DAT_00825C80`.
    pub(super) fn open_movie_list(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        movies: &mut MoviesPage,
        dialogs: &mut DialogController,
        options_profile: &RetailOptionsProfile,
    ) {
        Self::destroy_current_shell_dialog(frontend, dialogs);
        movies.open_list(options_profile.unlocked_movies(MovieCatalog::for_launch()));
        Self::show_shell_page(frontend, dialogs, ShellRoute::MovieList, MOVIE_LIST_DIALOG);
        Self::movie_list_sync(gpu, movies, dialogs, options_profile.wide_main_menu());
    }

    /// Binds the controller to the page and keeps its list `0x744`, the
    /// dialog's `List` node: a hover target for status help and its own
    /// press handler, never a button press.
    fn movie_list_sync(
        gpu: &GpuContext,
        movies: &MoviesPage,
        dialogs: &mut DialogController,
        wide_main_menu: bool,
    ) -> crate::ui::movies_credits_shell::MovieListLayout {
        let layout = crate::app::frontend::shell_layout::movie_list_layout(gpu, wide_main_menu);
        if let Some((rows, retained)) = movies.list_rows() {
            Self::sync_family_list(
                dialogs,
                MOVIE_LIST_DIALOG,
                &layout,
                crate::ui::movies_credits_shell::movie_list_nodes,
                (rows, retained, 0),
            );
        }
        layout
    }

    pub(super) fn sync_family_list(
        dialogs: &mut DialogController,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        layout: &crate::ui::movies_credits_shell::MovieListLayout,
        nodes: impl FnOnce() -> vera20k_gui::NodeSpec,
        list: (usize, Option<usize>, usize),
    ) {
        use vera20k_gui::{Prop, Value};
        dialogs.ensure_active(dialog);
        dialogs.set_scale(layout.page.scale);
        // Build the buttons and prompt first; the list's id counts as built.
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

    /// The movie or Mods list's scrollbar arrow repeat
    /// (`0x0061D215..0x0061D2C8`) while its page shows; returns the next
    /// wake deadline.
    pub(super) fn poll_family_list(
        window: &crate::app::state::PlatformWindow,
        controller: &mut DialogController,
    ) -> Option<Instant> {
        (*controller).poll_then(|| window.request_redraw())
    }

    /// One pointer message (`down`: `None` moves). A press on a button
    /// plays GUIMainButtonSound, one in the list (0x0061A948) selects the
    /// row under it (presses below the last row are ignored) and plays
    /// GenericClick; the scrollbar child (0x0061C690) captures its own
    /// presses without a sound, and the second press of a double-click
    /// selects nothing. Every hover message repaints the status line
    /// (0x00615EF7). Play and Back return their leave as the step.
    #[must_use]
    pub(super) fn handle_movie_list_mouse(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        movies: &mut MoviesPage,
        dialogs: &mut DialogController,
        match_state: &MatchState,
        sounds: &mut UiSounds,
        wide_main_menu: bool,
        down: Option<bool>,
    ) -> Option<ClientStep> {
        use crate::app::frontend::shell_transition::ShellSlideKind::MovieList;
        let layout = Self::movie_list_sync(gpu, movies, dialogs, wide_main_menu);
        let rect_of = |id| layout.rect_of(id);
        let nodes = crate::ui::movies_credits_shell::movie_list_nodes;
        match Self::screen_page_pointer(
            frontend,
            dialogs,
            match_state,
            sounds,
            MOVIE_LIST_DIALOG,
            nodes,
            rect_of,
            &[],
            down,
        ) {
            Some(crate::ui::movies_credits_shell::PLAY_MOVIE_CONTROL) => {
                if family_list_selected(dialogs, MOVIE_LIST_DIALOG).is_some() {
                    Some(ClientStep::Leave(
                        MovieList,
                        Box::new(|state: &mut AppState| {
                            if let Some(step) =
                                App::play_selected_movie(&state.dialogs, &mut state.movies)
                            {
                                App::apply_step(state, step);
                            }
                        }),
                    ))
                } else {
                    // No selection: the proc stores it and keeps the dialog.
                    Self::play_selected_movie(dialogs, movies)
                }
            }
            // Back writes -1: state 4 recreates Movies & Credits.
            Some(0x0686) => Some(ClientStep::Leave(
                MovieList,
                Box::new(|state: &mut AppState| {
                    App::open_movies_credits_page(
                        &mut state.frontend,
                        &mut state.movies,
                        &mut state.dialogs,
                    )
                }),
            )),
            _ => None,
        }
    }

    /// Play Movie (`0x0052D960..0x0052D98D`): the current selection is saved
    /// to `DAT_00825C80`; no selection plays nothing and keeps the dialog.
    /// The movie's start is the returned step.
    #[must_use]
    pub(super) fn play_selected_movie(
        controller: &DialogController,
        movies: &mut MoviesPage,
    ) -> Option<ClientStep> {
        let selected = family_list_selected(controller, MOVIE_LIST_DIALOG);
        let entry = movies.play_selected(selected)?;
        // State 0xE's CD check (0x004790E0 with entry.cd) passes for a
        // complete install: every movie is read from the installed MIX set.
        Some(ClientStep::Now(Box::new(move |state: &mut AppState| {
            Self::start_fullscreen_movie(state, entry.file, MovieReturn::MovieList)
        })))
    }

    /// Play_Movie `0x005BED40` from the shell.
    pub(super) fn start_fullscreen_movie(state: &mut AppState, name: &str, return_to: MovieReturn) {
        let running_scenario = matches!(&return_to, MovieReturn::RunningScenario);
        // The calling dialog is destroyed before the movie state runs.
        Self::destroy_current_shell_dialog(&mut state.frontend, &mut state.dialogs);
        state.movies.close_list();
        let stem = movie_stem(name);
        // MovieFile__ResolveExtension (gamemd 0x005C0640, RA2 0x005A1BB0)
        // raises campaign movie progress before the existence check.
        state
            .settings
            .note_movie_played(MovieCatalog::for_launch(), stem);
        // A worker can hand back a movie request as device-loss recovery
        // joins its tick. The recovery save finishes that frame without video.
        if running_scenario && state.renderer.gpu.device_lost().is_some() {
            return;
        }
        // 0x005BED61..0x005BED6A: outside a campaign world Play_Movie
        // returns right after that note, with no video, audio hold or suspend,
        // so a skirmish or multiplayer map's movie action only moves on.
        if running_scenario
            && state
                .match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| !runtime.simulation.session().uses_campaign_world())
        {
            return;
        }
        let file_name = format!("{stem}.BIK");
        // `<stem>.webm` plays in its place when installed (docs/en/webm-movies.md).
        let resolved = state
            .process_assets
            .manager()
            .and_then(|assets| crate::assets::movie_media::open_movie(assets, &file_name));
        let Some(media) = resolved else {
            // No .BIK (and no VQA decoder is needed: retail YR ships none):
            // Play_Movie returns with no visible or audible change.
            log::info!("Play_Movie: {file_name} is not installed");
            Self::return_from_fullscreen_movie(state, return_to);
            return;
        };
        let surface = match media.and_then(|(media, source)| {
            crate::render::bink_movie::BinkMovieSurface::from_media(
                &state.renderer.gpu,
                &state.renderer.batch_renderer,
                media,
                source,
                false,
                // Fitted windows scale the frame (fullscreen_movie::movie_rect);
                // at the native 1:1 size linear sampling returns exact texels.
                wgpu::FilterMode::Linear,
            )
        }) {
            Ok(surface) => surface,
            Err(err) => {
                log::warn!("Bink Error: {file_name}: {err:#}");
                Self::return_from_fullscreen_movie(state, return_to);
                return;
            }
        };
        // 5BEDFB..5BEE38 enters the same ABF35C movie hold as radar 5BF580
        // (Vox/streams pause, both masters glide to 0x2000), then 5BEE3E
        // suspends the sound events, which the radar movie does not. The
        // separate menu pause owner must not acquire another movie credit.
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        state.audio.set_movie_audio_held(true, wall_ms);
        state.audio.set_movie_sounds_suspended(true, wall_ms);
        // The Bink soundtrack plays at VoiceVolume: BinkSetVolume(ftol(
        // VoiceVolume * 32768.0)) at `0x00432897` (32768 = unity gain).
        let voice_volume = (state.settings.voice_volume()).clamp(0.0, 1.0);
        // 0x006C99D0: the movie's cues, when it has any.
        let subtitles =
            crate::app::movie_subtitles::cues_for_movie(state.process_assets.manager(), stem)
                .and_then(|cues| {
                    crate::app::movie_subtitles::SubtitleTrack::new(
                        cues,
                        surface.fps_num(),
                        surface.fps_den(),
                    )
                });
        let activity = return_to.activity(&state.platform, state.match_state.session_mode());
        let movie = FullscreenMovie::new(
            surface,
            // BinkMovie_Open 0x0043279F selects the shared sound device.
            state.audio.movie_mixer(),
            voice_volume,
            subtitles,
            return_to,
            activity,
            state.settings.movie_subtitle_outline(),
        );
        state.movie_player.play(movie);
        if running_scenario {
            state.frontend.chrome.set_screen(crate::ui::game_screen::GameScreen::MainMenu);
        }
    }

    /// End of Play_Movie: resume the paused music and recreate the caller's
    /// dialog (state 4 for Sneak Peeks, state `0xE` for the list). Release
    ///5BEE69..5BEE9E's shared movie hold; a separate menu pause stays held.
    /// The return to the caller is the returned step.
    #[must_use]
    pub(super) fn finish_fullscreen_movie(
        movie_player: &mut MoviePlayer<MovieReturn>,
        audio: &mut AppAudioRuntime,
    ) -> Option<ClientStep> {
        let return_to = movie_player.finish()?;
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        audio.retire_movie_audio(wall_ms);
        Some(ClientStep::Now(Box::new(move |state: &mut AppState| {
            Self::return_from_fullscreen_movie(state, return_to)
        })))
    }

    /// Per-frame Play_Movie service: step video and soundtrack, then finish
    /// once the last frame or an abort is reached; the finish's step is
    /// returned.
    #[must_use]
    pub(super) fn advance_fullscreen_movie(
        gpu: &GpuContext,
        movie_player: &mut MoviePlayer<MovieReturn>,
        audio: &mut AppAudioRuntime,
        options_profile: &RetailOptionsProfile,
    ) -> Option<ClientStep> {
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
            return Self::finish_fullscreen_movie(movie_player, audio);
        }
        None
    }

    /// Per-frame Show_Credits service on the native 16 ms bucket schedule;
    /// the finish's step is returned.
    #[must_use]
    pub(super) fn advance_credits_roll(
        frontend: &mut FrontendState,
        movies: &mut MoviesPage,
        dialogs: &mut DialogController,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
    ) -> Option<ClientStep> {
        let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        let bucket = crate::app::frontend::credits_roll::wall_bucket(now_ms);
        if movies.advance_credits(bucket) {
            return Self::finish_credits_roll(frontend, movies, dialogs, audio, settings);
        }
        None
    }

    fn return_from_fullscreen_movie(state: &mut AppState, return_to: MovieReturn) {
        match return_to {
            // The frame loop presents the splash, then starts the pending
            // intro, then paints the shell (`App::render_frame`).
            MovieReturn::StartupLogo | MovieReturn::StartupIntro => {
                state.platform.window.request_redraw();
            }
            MovieReturn::MoviesAndCredits => Self::open_movies_credits_page(
                &mut state.frontend,
                &mut state.movies,
                &mut state.dialogs,
            ),
            MovieReturn::MovieList => Self::open_movie_list(
                &state.renderer.gpu,
                &mut state.frontend,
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
                state.frontend.chrome.set_screen(crate::ui::game_screen::GameScreen::InGame);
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
    }

    /// Only a bare Escape release (`Keyboard::Get() == 0x081B`) aborts a
    /// movie; every other key and mouse event is consumed and ignored.
    pub(super) fn fullscreen_movie_key(
        live_modifiers: ModifiersState,
        movie_player: &mut MoviePlayer<MovieReturn>,
        code: winit::keyboard::KeyCode,
        pressed: bool,
    ) {
        let modifiers = live_modifiers;
        let bare = !(modifiers.shift_key() || modifiers.control_key() || modifiers.alt_key());
        if code == winit::keyboard::KeyCode::Escape && !pressed && bare {
            movie_player.skip();
        }
    }

    /// State `0xF`, or a won campaign's EndOfGame (`0x006859EE`):
    /// Show_Credits `0x004C3E30`.
    pub(super) fn start_credits_roll(state: &mut AppState, return_to: CreditsReturn) {
        Self::destroy_current_shell_dialog(&mut state.frontend, &mut state.dialogs);
        let bytes = state
            .process_assets
            .manager()
            .and_then(|assets| assets.get_ref(CREDITS_FILE).map(<[u8]>::to_vec));
        let Some(bytes) = bytes else {
            log::info!("Show_Credits: {CREDITS_FILE} is not installed");
            let step = Self::finish_credits_roll_return(
                &mut state.frontend,
                &mut state.movies,
                &mut state.dialogs,
                &mut state.audio,
                return_to,
            );
            if let Some(step) = step {
                Self::apply_step(state, step);
            }
            return;
        };
        let lookup = |key: &str| state.strings.label(key, &format!("MISSING:'{key}'"));
        let config = state.renderer.gpu.config();
        let viewport = CreditsViewport::new(config.width, config.height);
        let lines = crate::ui::movies_credits_shell::parse_credits(
            &bytes,
            viewport.surface_height,
            &lookup,
        );
        let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        // ThemeClass::Stop(0), then a silent ScoreVolume is lifted to 0.4 for
        // the CREDITS theme; the saved value is restored afterwards.
        state.audio.stop_theme();
        let saved_score_volume = state.settings.score_volume();
        if saved_score_volume == 0.0 {
            crate::app::persistence::options::audio::set_volume(
                &mut state.audio,
                &mut state.settings,
                crate::app::persistence::options::audio::AudioVolume::Score,
                CREDITS_SILENT_SCORE_VOLUME,
            );
        }
        (state.audio).queue_theme(&ThemeRequest::Name(CREDITS_THEME.into()), now_ms);
        let roll = CreditsRoll::new(
            lines,
            &state.renderer.bit_font,
            crate::app::frontend::credits_roll::wall_bucket(now_ms),
        );
        state.movies.start_credits(CreditsRollSession {
            roll,
            saved_score_volume,
            last_drawn: Vec::new(),
            return_to,
        });
    }

    /// Show_Credits tail: Stop(0), restore ScoreVolume, then
    /// `Main__PrepareSession` queues INTRO and recreates `0x101`, or the main
    /// menu after a campaign's end. The main menu's shell resume is the
    /// returned step.
    #[must_use]
    pub(super) fn finish_credits_roll(
        frontend: &mut FrontendState,
        movies: &mut MoviesPage,
        dialogs: &mut DialogController,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
    ) -> Option<ClientStep> {
        let session = movies.finish_credits()?;
        audio.stop_theme();
        crate::app::persistence::options::audio::set_volume(
            audio,
            settings,
            crate::app::persistence::options::audio::AudioVolume::Score,
            session.saved_score_volume,
        );
        Self::finish_credits_roll_return(frontend, movies, dialogs, audio, session.return_to)
    }

    /// Queue INTRO, then recreate `0x101`, or leave for the main menu after a
    /// campaign's end: that shell resume is the returned step.
    #[must_use]
    fn finish_credits_roll_return(
        frontend: &mut FrontendState,
        movies: &mut MoviesPage,
        dialogs: &mut DialogController,
        audio: &mut AppAudioRuntime,
        return_to: CreditsReturn,
    ) -> Option<ClientStep> {
        let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        audio.queue_theme(&ThemeRequest::Name("INTRO".into()), now_ms);
        match return_to {
            CreditsReturn::MoviesAndCredits => {
                Self::open_movies_credits_page(frontend, movies, dialogs);
                None
            }
            CreditsReturn::MainMenu => {
                Self::destroy_current_shell_dialog(frontend, dialogs);
                frontend.chrome.set_shell_route(ShellRoute::MainMenu);
                Some(ClientStep::Now(Box::new(Self::resume_shell_after_match)))
            }
        }
    }
}

#[cfg(all(test, tests_app, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::assets::bink_file::BinkFile;
    use crate::render::batch::BatchRenderer;
    use crate::render::bink_movie::BinkMovieSurface;
    use std::sync::Arc;
    use winit::keyboard::KeyCode;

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
                MovieReturn::RunningScenario,
                MovieActivity::Playing,
                false,
            )
        };

        assert!(open(Arc::from(&b"invalid Bink"[..])).is_err());
        player.play(playing(open(Arc::from(bytes)).unwrap()));
        App::fullscreen_movie_key(ModifiersState::empty(), &mut player, KeyCode::Escape, true);
        assert!(App::advance_fullscreen_movie(&gpu, &mut player, &mut audio, &settings).is_none());
        App::fullscreen_movie_key(ModifiersState::empty(), &mut player, KeyCode::Escape, false);
        assert!(App::advance_fullscreen_movie(&gpu, &mut player, &mut audio, &settings).is_some());
        assert!(!player.is_playing());

        let mut surface = open(Arc::from(bytes)).unwrap();
        surface.advance_frames(&gpu, surface.frame_count()).unwrap();
        surface.resume_clock();
        player.play(playing(surface));
        let wait_for_return = |player: &mut MoviePlayer<MovieReturn>,
                               audio: &mut AppAudioRuntime| {
            let deadline = Instant::now() + std::time::Duration::from_secs(2);
            while Instant::now() < deadline {
                if App::advance_fullscreen_movie(&gpu, player, audio, &settings).is_some() {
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

// The recent-replays page shares the shell family list and pointer controls.
impl App {
    pub(super) fn open_replays(
        renderer: &crate::app::renderer_state::RendererState,
        shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
        frontend: &mut crate::app::frontend::state::FrontendState,
        dialogs: &mut crate::ui::shell::controller::DialogController,
    ) {
        Self::destroy_current_shell_dialog(frontend, dialogs);
        frontend.replays.open();
        Self::show_shell_page(frontend, dialogs, ShellRoute::Replays, REPLAYS_DIALOG);
        Self::sync_replays_list(renderer, shell_layout, frontend, dialogs);
    }

    fn sync_replays_list(
        renderer: &crate::app::renderer_state::RendererState,
        shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
        frontend: &crate::app::frontend::state::FrontendState,
        dialogs: &mut crate::ui::shell::controller::DialogController,
    ) -> crate::ui::movies_credits_shell::MovieListLayout {
        let layout = shell_layout::replays_layout(&renderer.gpu, shell_layout.wide());
        let rows = frontend.replays.entries().len();
        Self::sync_family_list(
            dialogs,
            REPLAYS_DIALOG,
            &layout,
            replays_shell::nodes,
            (rows, (rows != 0).then_some(0), 0),
        );
        layout
    }

    pub(super) fn handle_replays_mouse(
        renderer: &crate::app::renderer_state::RendererState,
        shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
        frontend: &mut crate::app::frontend::state::FrontendState,
        dialogs: &mut crate::ui::shell::controller::DialogController,
        match_state: &crate::app::match_runtime::state::MatchState,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &crate::app::process_assets::ProcessAssets,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        down: Option<bool>,
    ) -> Option<ClientStep> {
        let layout = Self::sync_replays_list(renderer, shell_layout, frontend, dialogs);
        let has_selection = family_list_selected(dialogs, REPLAYS_DIALOG).is_some();
        let mut sounds = UiSounds::default();
        let pressed = Self::screen_page_pointer(
            frontend,
            dialogs,
            match_state,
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
            Some(WATCH) => Some(ClientStep::WatchReplay(ShellSlideKind::Replays)),
            Some(replays_shell::BACK) => Some(ClientStep::CloseReplays),
            _ => None,
        }
    }

    pub(super) fn handle_replays_wheel(
        renderer: &crate::app::renderer_state::RendererState,
        shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
        frontend: &crate::app::frontend::state::FrontendState,
        dialogs: &mut crate::ui::shell::controller::DialogController,
        lines: f32,
    ) {
        Self::sync_replays_list(renderer, shell_layout, frontend, dialogs);
        if let Some(node) = find_family_list(dialogs, REPLAYS_DIALOG) {
            let now = dialogs.now();
            let gui = dialogs.gui_mut();
            gui.wheel_list(node, (lines * 3.0) as i32, now);
            gui.drain_events();
        }
    }

    pub(crate) fn replay_error(
        platform: &crate::app::state::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        shell_art: &mut crate::app::frontend::shell_art::ShellArt,
        frontend: &mut crate::app::frontend::state::FrontendState,
        dialogs: &mut crate::ui::shell::controller::DialogController,
        process_assets: &crate::app::process_assets::ProcessAssets,
        strings: &crate::app::strings::Strings,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        error: &anyhow::Error,
    ) {
        log::warn!("Could not watch replay: {error:#}");
        let detail: String = format!("{error:#}").chars().take(240).collect();
        let text = crate::i18n::tr_fill("VERA:ReplayUnavailable", &[("error", &detail)]);
        Self::open_shell_notice(
            &platform.window,
            renderer,
            shell_art,
            frontend,
            dialogs,
            process_assets,
            strings,
            settings,
            text,
        );
    }
}
