//! Tactical communications FIFO (5BF390/5BF450) and the shared Bink adapter.
//! RadarPresentation owns mode/prelude and the requested pause; RadarMovies
//! retains its acquired ScenarioPause credit. Vox owns selected EVA completion;
//! AppAudioRuntime owns the separate movie stream hold.
//!
//! Native evidence: Steam gamemd,653963/6578F0/6579E0 and the executed
//! prerequisite/lifecycle controls in the ALL01 native evidence packet.
//! Queued pause transitions: original657BFA/657C7D controls in
//! tools/scenario_pause.json.
//! GPU/rodio, failed media decode and missing device are Rust substitutes;
//! the full native copy/final-paint remains unproven.

use std::collections::VecDeque;

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::movie_playback::{MovieActivity, MoviePlayback};
use crate::app::movie_subtitles::SubtitleTrack;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{
    PresentationFrontend, PresentationMatch, PresentationMatchMut,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::assets::asset_manager::AssetManager;
use crate::assets::audio_bag::AudioIndex;
use crate::assets::movie_media;
use crate::audio::arbiter::HandleOwner;
use crate::audio::sfx::SpatialGain;
use crate::render::bink_movie::BinkMovieSurface;
use crate::render::radar::anim::RadarMovieCommand;
use crate::rules::sound_ini::{EvaPriority, EvaRegistry, EvaType};
use crate::sim::replay::ScenarioPauseInput;

const INCOMING: &str = "EVA_IncomingTransmission"; //652D6E literal8392C0

/// The radar's own VocHandle, RadarClass+0x14C0 on the radar singleton
/// `0x0087F7E8`. Only MovieOn/MovieOff use it; RadarOn/RadarOff play unbound.
const RADAR_SOUND: HandleOwner = HandleOwner::Global(0x00880CA8);

/// `VocHandle__EndLooping @ 0x00406060` on the radar's handle. Native ends
/// the loop when the housing finishes opening or closing (`RadarClass::Draw`
/// `0x00653267`, `0x0065328C`) and on an availability change
/// (`ActivateDeactivate` `0x00656C0E`, `0x00656C4E`).
pub(crate) fn end_radar_sound_loop(audio: &mut AppAudioRuntime) {
    if let Some(sfx) = audio.sfx_player.as_mut() {
        end_radar_sound_loop_with(sfx);
    }
}

pub(crate) fn end_radar_sound_loop_with(sfx: &mut crate::audio::sfx::SfxPlayer) {
    sfx.release_animation_sound(RADAR_SOUND);
}

/// EndLooping, then `PlayGlobal(Rules MovieOn or MovieOff, 0x2000, 1.0)`
/// bound to the radar's handle (`VocHandle__SetEvent 0x004060F0`). Retail
/// `[MovieOn]`/`[MovieOff]` are a `random loop all attack decay` static, so
/// it runs until the housing settles.
fn play_radar_sound_loop(
    audio: &mut AppAudioRuntime,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    movie_on: bool,
) {
    end_radar_sound_loop(audio);
    let sound = rules.and_then(|rules| {
        if movie_on {
            rules.general.movie_on.clone()
        } else {
            rules.general.movie_off.clone()
        }
    });
    if let (Some(sound), Some(catalog), Some(sfx)) = (
        sound,
        process_assets.audio_catalog(),
        audio.sfx_player.as_mut(),
    ) {
        sfx.play_animation_sound_spatial(
            RADAR_SOUND,
            &sound,
            SpatialGain::CENTRED_FULL,
            catalog.sounds(),
        );
    }
}

/// The radar modal parks the clip (EnterPause 0x00683F4D and ExitPause
/// 0x0068403C). Its own action-117 scenario hold leaves playback running.
fn activity(platform: &PlatformState, session: SessionMode, menu_open: bool) -> MovieActivity {
    if menu_open {
        MovieActivity::Paused
    } else {
        platform.focus.movie_activity(Some(session))
    }
}

pub fn sync_activity(
    platform: &PlatformState,
    session: SessionMode,
    menu_open: bool,
    presentation: &mut MatchPresentationState,
) {
    let activity = activity(platform, session, menu_open);
    if let Some(player) = presentation
        .radar_mut()
        .radar_movies_mut()
        .head
        .as_mut()
        .and_then(|head| head.playing.as_mut())
    {
        player.set_activity(activity);
    }
}

struct QueuedMovie {
    stem: String,
    pause_simulation: bool,
}

struct MovieHead {
    surface: Option<BinkMovieSurface>,
    playing: Option<MoviePlayback>,
    subtitles: Option<SubtitleTrack>,
    pause_simulation: bool,
}

/// Only the FIFO head owns a decoder, its temporary media and a GPU surface.
/// VecDeque keeps repeated requests in order without limiting admission.
#[derive(Default)]
pub struct RadarMovies {
    head: Option<Box<MovieHead>>,
    waiting: VecDeque<QueuedMovie>,
    /// This FIFO's actual684060 credit, independent of other pause callers.
    scenario_hold: bool,
}
impl RadarMovies {
    pub const fn scenario_hold(&self) -> bool {
        self.scenario_hold
    }

    fn set_scenario_pause(&mut self, paused: bool) -> Option<ScenarioPauseInput> {
        //657C85..657CD4 compares the requested flag with the retained credit.
        if paused == self.scenario_hold {
            return None;
        }
        self.scenario_hold = paused;
        Some(if paused {
            ScenarioPauseInput::Pause
        } else {
            ScenarioPauseInput::Resume
        })
    }

    fn has_pending(&self) -> bool {
        self.head.is_some() || !self.waiting.is_empty()
    }

    fn enqueue(
        &mut self,
        stem: &str,
        pause_simulation: bool,
        open: impl FnOnce(&str, bool) -> Option<MovieHead>,
    ) -> bool {
        if !self.has_pending() {
            self.head = open(stem, pause_simulation).map(Box::new);
            return self.head.is_some();
        }
        self.waiting.push_back(QueuedMovie {
            stem: stem.to_owned(),
            pause_simulation,
        });
        true
    }

    /// Try at most one waiting clip per pass. If it fails and other clips
    /// remain, leave the housing and pause intact until the next pass.
    fn finish_playing(
        &mut self,
        open: impl FnOnce(&str, bool) -> Option<MovieHead>,
    ) -> Option<(bool, Option<ScenarioPauseInput>)> {
        // Release both decoders before starting another.
        self.head = None;
        if let Some(request) = self.waiting.pop_front() {
            self.head = open(&request.stem, request.pause_simulation).map(Box::new);
        }
        if self.head.is_some() {
            //657BFA..657C37 keeps the finishing clip's pause through a queued
            //transition. The next head draw decides whether that credit changes.
            Some((true, None))
        } else if self.waiting.is_empty() {
            Some((false, self.set_scenario_pause(false)))
        } else {
            None
        }
    }

    fn clear_for_load(&mut self) {
        self.head = None;
        self.waiting.clear();
    }
}

/// Request5BF390: campaign world, fixed catalogue ordinal, unlock progress
/// before the asset check, source-preserving YR media resolution, then append.
pub fn enqueue(
    match_state: &mut PresentationMatchMut<'_>,
    settings: &mut crate::app::persistence::options_profile::RetailOptionsProfile,
    process_assets: &ProcessAssets,
    renderer: &crate::app::renderer_state::RendererState,
    index: i32,
    pause_simulation: bool,
) {
    if match_state
        .sim_runtime
        .runtime()
        .is_none_or(|rt| !rt.simulation.session().uses_campaign_world())
    {
        return;
    }
    let Some(name) = process_assets
        .native_rules()
        .and_then(|rules| rules.movies().name(index))
        .map(str::to_owned)
    else {
        return;
    };
    let stem = crate::app::frontend::fullscreen_movie::movie_stem(&name);
    settings.note_movie_played(
        crate::ui::movies_credits_shell::MovieCatalog::for_launch(),
        stem,
    );
    enqueue_file(
        &mut match_state.match_presentation,
        process_assets,
        renderer,
        stem,
        pause_simulation,
    );
}

/// The tail of [`enqueue`], for a caller that already knows the clip's file
/// name: append to the FIFO and open its head. Everything
/// after admission — the IncomingTransmission prelude, the housing, the movie
/// audio, the HUD cue rows and the closing — is [`service`]'s, so a clip added
/// here plays exactly the way a campaign transmission does.
///
/// The first clip must open immediately so commander feedback can skip a
/// broken clip before announcing it. Later clips only need a catalog entry.
pub(crate) fn enqueue_file(
    presentation: &mut MatchPresentationState,
    process_assets: &ProcessAssets,
    renderer: &crate::app::renderer_state::RendererState,
    stem: &str,
    pause_simulation: bool,
) -> bool {
    let movies = presentation.radar_mut().radar_movies_mut();
    if movies.has_pending()
        && !process_assets
            .manager()
            .is_some_and(|assets| movie_media::movie_installed(assets, &format!("{stem}.BIK")))
    {
        log::info!("Radar movie {stem}.BIK is not installed");
        return false;
    }
    movies.enqueue(stem, pause_simulation, |stem, pause| {
        open_head(process_assets, renderer, stem, pause)
    })
}

fn open_head(
    process_assets: &ProcessAssets,
    renderer: &RendererState,
    stem: &str,
    pause_simulation: bool,
) -> Option<MovieHead> {
    let file_name = format!("{stem}.BIK");
    // Prefer WebM, then MP4, when playable (docs/en/webm-movies.md).
    let Some(media) = process_assets
        .manager()
        .and_then(|assets| movie_media::open_movie(assets, &file_name))
    else {
        log::info!("Radar movie {file_name} is not installed");
        return None;
    };
    match media.and_then(|(media, source)| {
        BinkMovieSurface::from_media(
            &renderer.gpu,
            &renderer.batch_renderer,
            media,
            source,
            false,
            wgpu::FilterMode::Nearest,
        )
    }) {
        Ok(surface) => {
            // BinkMovie_Open 0x00432750 resolves cues when the clip is admitted.
            let subtitles = SubtitleTrack::for_movie(
                process_assets.manager(),
                stem,
                surface.media().extension(),
                surface.fps_num(),
                surface.fps_den(),
            );
            log::info!(
                "Radar movie admitted: {file_name}, source={}, pause={pause_simulation}",
                surface.source_archive()
            );
            Some(MovieHead {
                surface: Some(surface),
                playing: None,
                subtitles,
                pause_simulation,
            })
        }
        Err(error) => {
            log::warn!("Radar movie {file_name} decode unavailable: {error}");
            None
        }
    }
}

/// Whether the retail aperture still owes the player a clip: one is queued or
/// running. A caller that adds its own clips waits for this to clear so it
/// never stacks behind a transmission.
pub fn has_pending(presentation: &MatchPresentationState) -> bool {
    presentation.radar().radar_movies().has_pending()
}

/// Reconcile117's pause with an open modal. The existing clock is idempotent;
/// movie removal never rearms time while another offline pause still exists.
fn reconcile_pause_clock(
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    wall_ms: u64,
) {
    if match_state.elapsed_clock_paused(screen) {
        match_state.scenario_elapsed_clock.pause(wall_ms);
    } else {
        match_state.scenario_elapsed_clock.resume(wall_ms);
    }
}

/// Service outside the simulation gate. Only actual sidebar draws advance the
/// housing timer; media and its pause must remain live when117 stops simulation.
pub fn service(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    wall_ms: u64,
) {
    if *frontend.screen != crate::ui::game_screen::GameScreen::InGame {
        return;
    }
    if ai_runs(match_state.as_view()) {
        radar_ai(
            audio,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            wall_ms,
        );
    }
    if !has_pending(match_state.match_presentation) {
        wind_down_retired(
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
            wall_ms,
        );
        return;
    }
    let completed = play_head(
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
        wall_ms,
    );
    if !completed {
        return;
    }
    let movies = match_state.match_presentation.radar_mut().radar_movies_mut();
    if let Some((has_next, service)) =
        movies.finish_playing(|stem, pause| open_head(process_assets, renderer, stem, pause))
    {
        match_state
            .match_presentation
            .radar_mut()
            .radar_anim_mut()
            .expect("radar retirement")
            .finish_movie(has_next);
        if has_next {
            //657BB9..657BE1: EndLooping, MovieOn, phase4 frame25.
            play_radar_sound_loop(
                audio,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets,
                true,
            );
        }
        if let Some(input) = service {
            match_state.apply_pause_service(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
                input,
            );
        }
        if !has_next {
            //657C2C..657C5B: ResumeAfterMovie, EndLooping, MovieOff.
            audio.retire_movie_audio(wall_ms);
            play_radar_sound_loop(
                audio,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets,
                false,
            );
            set_detail_floor(
                match_state.as_view(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                false,
            );
            reconcile_pause_clock(frontend.screen, match_state, wall_ms);
        }
    }
}

/// Whether `RadarClass::AI @ 0x00653850` (vt+0x28) runs this pass. It runs
/// on Main_Tick's input path (`0x0055D8AB`), which needs `g_GameState`
/// `0x00A8EDA0` zero (`0x0055D883`). Every in-game menu runs inside
/// State_Machine `0x0048C8B0` with it 1..9, so even the network modes' modal
/// pump (`0x00623120` -> Main_Tick) skips the radar. Main_Tick's offline
/// scenario-pause path (`0x0055D82E..0x0055D877`: audio pump, ChronoScreen,
/// `GScreenClass::Render @ 0x004F4480`, throttle, return) skips it too, and
/// still draws the housing and a playing clip.
fn radar_ai_runs(
    menu_open: bool,
    mode: crate::app::match_runtime::session::SessionMode,
    scenario_paused: bool,
) -> bool {
    !menu_open
        && !crate::app::match_runtime::scenario_pause::blocks_main_tick(mode, scenario_paused)
}

fn ai_runs(match_state: PresentationMatch<'_>) -> bool {
    radar_ai_runs(
        match_state.menu_open(),
        match_state.session_mode(),
        match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.session().scenario_paused()),
    )
}

/// The radar's own passes over a clip `retire_for_load` took from the queue
/// (`RadarPresentation::wind_down_retired`). Stage 2 resumes EVA
/// (`0x0065792B`) and plays MovieOn; the movie-done arm then plays MovieOff
/// (`0x00657C2C..0x00657C5B`), restores the Normal floor (`0x00657C71`) and
/// drops the movie's pause (`0x00657C85..0x00657CD4`).
fn wind_down_retired(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    wall_ms: u64,
) {
    if !match_state
        .match_presentation
        .radar().radar_anim()
        .is_some_and(|radar| radar.has_movie())
    {
        return;
    }
    let ai_runs = ai_runs(match_state.as_view());
    let eva = process_assets.audio_catalog().map(|catalog| catalog.eva());
    let (selected_done, _) = prelude_inputs(audio, eva);
    let Some(movie_on) = match_state
        .match_presentation
        .radar_mut().radar_anim_mut()
        .and_then(|radar| radar.wind_down_retired_movie(ai_runs, selected_done))
    else {
        return;
    };
    let pause = match_state
        .match_presentation
        .radar_mut().radar_movies_mut()
        .set_scenario_pause(false);
    if movie_on {
        if let Some(sfx) = audio.sfx_player.as_mut() {
            sfx.resume_eva(); //65792B/753580
        }
        play_radar_sound_loop(
            audio,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            true,
        );
    }
    play_radar_sound_loop(
        audio,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        false,
    );
    set_detail_floor(
        match_state.as_view(),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        false,
    );
    if let Some(input) = pause {
        match_state.apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            input,
        );
    }
    reconcile_pause_clock(frontend.screen, match_state, wall_ms);
}

/// The movie half of `RadarClass::AI`: admission (`0x00653963`) and, in mode
/// 4, the prelude (`0x006539A2` -> `0x006578F0`). Every other pass resumes
/// EVA unless ChronoScreen holds the screen (`0x006539AE..0x006539B7`), so
/// a prelude's suspend, or one a retired movie left, lifts on the next pass.
fn radar_ai(
    audio: &mut AppAudioRuntime,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    wall_ms: u64,
) {
    let queued = has_pending(match_state.match_presentation);
    let prelude = match_state
        .match_presentation
        .radar_mut().radar_anim_mut()
        .is_some_and(|radar| {
            if queued {
                radar.admit_movie();
            }
            radar.movie_prelude()
        });
    if !prelude {
        resume_eva_outside_prelude(audio);
        return;
    }
    if !queued {
        // A stage `retire_for_load` left: `wind_down_retired` steps it.
        return;
    }
    let catalog = process_assets.audio_catalog();
    let eva = catalog.map(|catalog| catalog.eva());
    let (selected_done, streams_ready) = prelude_inputs(audio, eva);
    let Some(radar) = match_state.match_presentation.radar_mut().radar_anim_mut() else {
        return;
    };
    let command = radar.movie_command(selected_done, streams_ready);
    apply_prelude_audio(
        command,
        audio,
        eva,
        catalog.and_then(|catalog| catalog.index()),
        process_assets.manager(),
        wall_ms,
    );
    if command == RadarMovieCommand::StartPlayback {
        //6578F0 stage2: SetRadarMode(3), EndLooping, then MovieOn.
        play_radar_sound_loop(
            audio,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            true,
        );
        set_detail_floor(
            match_state.as_view(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            true,
        );
    }
}

fn incoming_index(eva: Option<&EvaRegistry>) -> i32 {
    eva.and_then(|registry| registry.index_of(INCOMING))
        .unwrap_or(-1)
}

/// What `0x006578F0` reads before it steps the prelude: whether the selected
/// IncomingTransmission entry is done, and whether the streams settled
/// (`0x00408410`).
pub(super) fn prelude_inputs(audio: &AppAudioRuntime, eva: Option<&EvaRegistry>) -> (bool, bool) {
    let selected_done = match (audio.sfx_player.as_ref(), eva) {
        (Some(sfx), Some(registry)) => sfx.eva_entry_done(incoming_index(eva), registry),
        // Native admission needs its stream/device. VERA's no-device route
        // leaves the initially-done entry alone, so it does not guess a delay.
        _ => true,
    };
    (selected_done, audio.movie_streams_ready())
}

/// The EVA and stream edges of one prelude step (`0x006578F0`); the caller
/// plays the radar's MovieOn loop after StartPlayback.
pub(super) fn apply_prelude_audio(
    command: RadarMovieCommand,
    audio: &mut AppAudioRuntime,
    eva: Option<&EvaRegistry>,
    audio_index: Option<&AudioIndex>,
    assets: Option<&AssetManager>,
    wall_ms: u64,
) {
    match command {
        RadarMovieCommand::Announce => {
            if let Some(sfx) = audio.sfx_player.as_mut() {
                sfx.clear_eva_queues();
                if let (Some(registry), Some(assets)) = (eva, assets) {
                    sfx.queue_eva(
                        incoming_index(eva),
                        Some(EvaType::Standard),
                        Some(EvaPriority::Critical),
                        registry,
                        assets,
                        audio_index,
                    );
                }
                sfx.suspend_eva(); //6579C0/753570
            }
        }
        RadarMovieCommand::PrepareStreams => audio.prepare_movie_streams(wall_ms),
        RadarMovieCommand::StartPlayback => {
            if let Some(sfx) = audio.sfx_player.as_mut() {
                sfx.resume_eva(); //65792B/753580
            }
            audio.set_movie_audio_held(true, wall_ms);
        }
        RadarMovieCommand::None => {}
    }
}

/// `RadarClass::AI`'s pass outside mode 4.
pub fn resume_eva_outside_prelude(audio: &mut AppAudioRuntime) {
    if let Some(sfx) = audio.sfx_player.as_mut() {
        sfx.resume_eva_unless_chrono_screen();
    }
}

/// Draw and step the FIFO head once Radar has opened for it. Return true
/// when the FIFO can attempt its next clip.
fn play_head(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    wall_ms: u64,
) -> bool {
    let radar = match_state.match_presentation.radar();
    if !radar
        .radar_anim()
        .is_some_and(|radar| radar.movie_ready_to_draw())
    {
        return false;
    }
    platform.window.request_redraw();
    let Some(head) = radar.radar_movies().head.as_ref() else {
        // A failed open left more requests for this pass.
        return true;
    };
    let pause = head.pause_simulation;
    match_state
        .match_presentation
        .radar_mut().radar_anim_mut()
        .expect("radar admission")
        .set_movie_pause(pause);
    if let Some(input) = match_state
        .match_presentation
        .radar_mut().radar_movies_mut()
        .set_scenario_pause(pause)
    {
        match_state.apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            input,
        );
    }
    reconcile_pause_clock(frontend.screen, match_state, wall_ms);
    let voice_volume = settings.voice_volume().clamp(0.0, 1.0);
    let activity = activity(
        platform,
        match_state.session_mode(),
        match_state.flags.menu_open,
    );
    let movie_origin = match_state
        .match_presentation
        .sidebar_layout_spec()
        .radar_movie_origin();
    let (radar_movies, radar_anim) = match_state
        .match_presentation
        .radar_mut()
        .paint_radar_movie_parts_mut();
    let head = radar_movies.head.as_deref_mut().expect("FIFO head");
    let playback = head.playing.get_or_insert_with(|| {
        let surface = head.surface.take().expect("unstarted head owns video");
        // Radar's 0x005BF360 callback posts HUD rows instead of a movie overlay.
        // Its cue cursor stays with the FIFO head and advances only while active.
        MoviePlayback::new(surface, audio.movie_mixer(), voice_volume, None, activity)
    });
    // Both pauses are separate from scenario pause and the audio service gate.
    playback.set_activity(activity);
    playback.set_voice_volume(voice_volume);
    let completed = match playback.step(&renderer.gpu) {
        Ok(completed) => completed,
        Err(error) => {
            log::warn!("Radar movie playback failed: {error}");
            true
        }
    };
    let surface = playback.surface();
    let movie_frame = surface.next_frame() as u32;
    radar_anim
        .expect("radar draw owner")
        .paint_movie(
            surface.batch_texture(),
            [surface.width(), surface.height()],
            movie_origin,
        );
    let mut due = Vec::new();
    if activity.runs()
        && let Some(subtitles) = head.subtitles.as_mut()
    {
        subtitles.advance_with(movie_frame, |cue| {
            if let Some(text) = cue.text.as_ref() {
                due.push((text.clone(), cue.duration));
            }
        });
    }
    for (text, duration) in due {
        let mut sounds = UiSounds::default();
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            shell_rules,
            settings,
        );
        crate::app::input::messages::post_movie_subtitle(&mut ctx, &mut sounds, &text, duration);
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
    }
    completed
}

/// The detail floor a radar movie sets: `PlayRadarMovie` stage 2 calls
/// `Game__SetMinFrameRate` with DetailMinFrameRateMovie (`0x0065797E`) and
/// `PerFrameMovieUpdate`'s last clip with DetailMinFrameRateNormal
/// (`0x00657C71`). Retirement (`0x005BF450`) leaves it for the next
/// scenario's `Fill_In_Data`, or for a failed load's wind-down.
fn set_detail_floor(
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    playing: bool,
) {
    if let Some(rules) = rules {
        apply_detail_floor(
            &mut match_state.match_presentation.detail_mut(),
            &rules.general.detail,
            playing,
        );
    }
}

fn apply_detail_floor(
    detail: &mut crate::app::presentation::detail::DetailState,
    rules: &crate::rules::ruleset::DetailRules,
    playing: bool,
) {
    detail.set_min_frame_rate(if playing {
        rules.min_frame_rate_movie
    } else {
        rules.min_frame_rate_normal
    });
}

/// `Audio__ResumeAfterMovieAndCleanup @ 0x005BF450` alone, before a load's
/// preparation: it deletes the queued clips and releases the movie audio,
/// and leaves the radar's Mode, MovieStage, EVA suspend and movie pause. A
/// load that fails keeps the match, and the radar winds down on its own
/// passes (`wind_down_retired`); one that succeeds retires the rest.
pub fn retire_for_load(
    presentation: &mut MatchPresentationState,
    audio: &mut AppAudioRuntime,
    wall_ms: u64,
) {
    presentation.radar_mut().radar_movies_mut().clear_for_load();
    audio.retire_movie_audio(wall_ms);
}

///5BF450 runs before abort/victory/defeat fades, scene replacement and a
///load's world replacement; no radar pass follows it there, so the radar's
///own wind-down runs here too. Repeated callers must be harmless.
pub fn retire(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    wall_ms: u64,
) {
    let held = match_state.match_presentation.radar_mut().radar_movies_mut().scenario_hold;
    // Clear Radar's own movie flag before its shared684180 output is applied.
    // 5BF450 leaves a prelude's EVA suspend to RadarClass::AI's next resume.
    let presentation = &mut match_state.match_presentation;
    presentation.radar_mut().reset_radar_movies();
    if let Some(radar) = presentation.radar_mut().radar_anim_mut() {
        radar.retire_movies();
    }
    if held {
        match_state.apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            ScenarioPauseInput::Resume,
        );
    }
    audio.retire_movie_audio(wall_ms);
    if *frontend.screen == crate::ui::game_screen::GameScreen::InGame {
        reconcile_pause_clock(frontend.screen, match_state, wall_ms);
    }
}

/// A loaded world retains Scenario62C but not the physical video FIFO. This
/// releases only the FIFO's recorded credit through684180.
/// Deliberate difference, the maintainer's choice: native keeps the radar's
/// `MoviePausedGame` with the rest of its body, and
/// `RadarClass::Init @ 0x00655B20` ends a playing clip without the movie-done
/// arm's `ScenarioPause__ExitOneLevel` (`0x00657CC8`), so a game saved under
/// a pausing clip (action 117) loads paused and nothing in the match lifts
/// it. A stage still waiting for its clip ends through that arm a few passes
/// after the load, which lifts it in native too; VERA lifts it at the load.
pub fn release_saved_scenario_hold(
    sim: &mut crate::sim::world::Simulation,
    held: bool,
) -> Vec<crate::sim::trigger_runtime::TriggerEffect> {
    if held {
        sim.resume_scenario().into()
    } else {
        Vec::new()
    }
}

#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
mod tests {
    use super::*;
    use crate::sim::replay::{ReplayHeader, ReplayLog};
    use crate::sim::trigger_runtime::TriggerEffect;
    use crate::sim::world::Simulation;

    /// Rules+6F8/+6FC (`0x0066AB5F..0x0066ABC7`) name the static that
    /// `PlayRadarMovie 0x006578F0` and `PerFrameMovieUpdate 0x006579E0` play.
    #[test]
    fn retail_rules_name_the_transmission_static() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let general = &retail.rules.general;
        assert_eq!(
            (general.movie_on.as_deref(), general.movie_off.as_deref()),
            (Some("MovieOn"), Some("MovieOff"))
        );
    }

    /// Retail DetailMinFrameRateMovie=20 (`0x0065797E`) cuts effects at 18
    /// Logic frames a second during a movie; after the last clip's Normal=15
    /// (`0x00657C71`) they come back once the rate reaches 15 plus the
    /// buffer of 5 (`0x0055AF60`).
    #[test]
    fn radar_movie_raises_the_detail_floor_while_it_plays() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules.general.detail;
        let mut detail = crate::app::presentation::detail::DetailState::default();
        detail.configure_normal(rules);
        for _ in 0..18 {
            detail.record_logic_visit();
        }
        detail.throttle_tail(0);
        assert_eq!(detail.frame_rate(), 18);
        assert_eq!(detail.minimum_frame_rate(), 15);
        apply_detail_floor(&mut detail, rules, true);
        assert_eq!(detail.minimum_frame_rate(), 25);
        apply_detail_floor(&mut detail, rules, false);
        assert_eq!(detail.minimum_frame_rate(), 20);
    }

    /// A time jump's scenario pause (`0x0055D82E..0x0055D877`) returns before
    /// `GScreenClass::Input`, so a clip queued meanwhile is not admitted until
    /// the pause lifts; network modes never take that path.
    #[test]
    fn offline_scenario_pause_holds_radar_admission() {
        use crate::app::match_runtime::session::SessionMode;
        assert!(radar_ai_runs(false, SessionMode::Campaign, false));
        assert!(!radar_ai_runs(false, SessionMode::Campaign, true));
        assert!(radar_ai_runs(false, SessionMode::Lan, true));
    }

    /// The prelude (`0x006578F0`) suspends EVA right after it queues
    /// IncomingTransmission, so `QueueVoice @ 0x00752480` refuses a line
    /// asked for then (`0x00B1D3D8`). StartPlayback's resume (`0x0065792B`)
    /// lifts that under the clip's PauseEVA (`0x005BF580`): a line asked for
    /// during the clip waits, and starts once the hold lifts (`0x005BF530`).
    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_transmission_refuses_eva_in_its_prelude_and_holds_it_through_the_clip() {
        let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let Some(mut audio) = AppAudioRuntime::with_sfx_output_for_test() else {
            return;
        };
        let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
            .expect("retail audio definitions");
        let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
        let index = loaded_index.map(|loaded| &loaded.index);
        let eva = Some(&**definitions.eva());
        let started = crate::util::time::Instant::now();
        let now = || 1_000 + u64::try_from(started.elapsed().as_millis()).unwrap();
        let step = |audio: &mut AppAudioRuntime, command| {
            apply_prelude_audio(command, audio, eva, index, Some(&assets), now());
        };
        let pump = |audio: &mut AppAudioRuntime| {
            let sfx = audio.sfx_player.as_mut().unwrap();
            sfx.set_paused(false, now());
            sfx.advance_voice_queue(definitions.eva(), &assets, index);
        };
        audio.sfx_player.as_mut().unwrap().set_volume(0.0);
        pump(&mut audio);

        step(&mut audio, RadarMovieCommand::Announce);
        let sfx = audio.sfx_player.as_mut().unwrap();
        assert_eq!(sfx.current_eva_event(), Some("EVA_INCOMINGTRANSMISSION"));
        assert!(!sfx.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
        while !prelude_inputs(&audio, eva).0 {
            assert!(
                started.elapsed().as_secs() < 15,
                "IncomingTransmission ends"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
            pump(&mut audio);
        }
        step(&mut audio, RadarMovieCommand::PrepareStreams);
        step(&mut audio, RadarMovieCommand::StartPlayback);
        let sfx = audio.sfx_player.as_mut().unwrap();
        assert!(sfx.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
        pump(&mut audio);
        assert_eq!(audio.sfx_player.as_ref().unwrap().current_eva_event(), None);

        audio.retire_movie_audio(now());
        pump(&mut audio);
        let sfx = audio.sfx_player.as_mut().unwrap();
        assert_eq!(sfx.current_eva_event(), Some("EVA_UNITREADY"));
        sfx.stop_all();
    }

    fn test_head(stem: &str, pause_simulation: bool) -> Option<MovieHead> {
        (stem != "broken").then_some(MovieHead {
            surface: None,
            playing: None,
            subtitles: None,
            pause_simulation,
        })
    }

    #[test]
    fn only_the_head_opens_and_broken_clips_never_take_a_pause() {
        let mut movies = RadarMovies::default();
        assert!(!movies.enqueue("broken", true, test_head));
        assert!(movies.head.is_none());
        assert!(movies.enqueue("first", true, test_head));
        for stem in ["broken", "next", "broken"] {
            assert!(movies.enqueue(stem, stem == "next", |_, _| panic!("opened a waiting clip")));
        }
        assert_eq!(
            movies.set_scenario_pause(true),
            Some(ScenarioPauseInput::Pause)
        );
        assert_eq!(movies.finish_playing(test_head), None);
        assert!(movies.has_pending());
        assert!(movies.head.is_none());
        assert!(movies.scenario_hold());
        assert_eq!(movies.finish_playing(test_head), Some((true, None)));
        assert!(movies.scenario_hold());
        assert!(movies.head.as_ref().unwrap().pause_simulation);
        assert_eq!(movies.set_scenario_pause(true), None);
        assert_eq!(
            movies.finish_playing(test_head),
            Some((false, Some(ScenarioPauseInput::Resume)))
        );
        assert!(movies.head.is_none());
        assert!(!movies.scenario_hold());
    }

    #[test]
    fn cancelling_for_load_discards_waiting_clips_and_preserves_the_hold_for_wind_down() {
        let mut movies = RadarMovies::default();
        assert!(movies.enqueue("first", true, test_head));
        assert_eq!(
            movies.set_scenario_pause(true),
            Some(ScenarioPauseInput::Pause)
        );
        for _ in 0..100 {
            assert!(movies.enqueue("repeat", false, |_, _| panic!("opened a waiting clip")));
        }
        movies.clear_for_load();
        movies.clear_for_load();
        assert!(movies.head.is_none());
        assert!(movies.waiting.is_empty());
        assert!(movies.scenario_hold());
        assert_eq!(
            movies.set_scenario_pause(false),
            Some(ScenarioPauseInput::Resume)
        );
        assert_eq!(movies.set_scenario_pause(false), None);
    }

    #[test]
    fn pause_holds_follow_native_queued_movie_transitions() {
        let controls = crate::test_fixture::json("tools/scenario_pause.json");
        for row in controls["radar_controls"].as_array().unwrap() {
            let mut sim = Simulation::with_seed(0);
            sim.session_mut_for_test().set_input_locked_for_test(true);
            if row["initial_hold"].as_bool().unwrap() {
                sim.pause_scenario_for_test(0);
            }
            let mut log = ReplayLog::new(ReplayHeader {
                pixel_conversion_bounds: Default::default(),
                version: 2,
                tick_hz: 15,
                seed: 0,
                map_name: String::new(),
                rules_hash: 0,
            });
            let mut movies = RadarMovies::default();
            for pause in row["clips"].as_array().unwrap() {
                assert!(movies.enqueue("clip", pause.as_bool().unwrap(), test_head));
            }
            for step in row["steps"].as_array().unwrap() {
                let input = match step["operation"].as_str().unwrap() {
                    "draw" => {
                        movies.set_scenario_pause(movies.head.as_ref().unwrap().pause_simulation)
                    }
                    "finish" => movies.finish_playing(test_head).unwrap().1,
                    _ => unreachable!(),
                };
                let effects: Vec<TriggerEffect> = input.map_or_else(Vec::new, |input| {
                    log.apply_scenario_pause(&mut sim, input).into()
                });
                let events: Vec<_> = effects
                    .iter()
                    .filter_map(|effect| match effect {
                        TriggerEffect::ScenarioPause {
                            outermost: true, ..
                        } => Some("enter_audio"),
                        TriggerEffect::ScenarioResume => Some("exit_audio"),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    movies.scenario_hold(),
                    step["held"].as_bool().unwrap(),
                    "{step}"
                );
                assert_eq!(
                    serde_json::to_value(sim.session()).unwrap()["scenario_pause"]["depth"],
                    step["depth"],
                    "{step}"
                );
                assert_eq!(serde_json::json!(events), step["events"], "{step}");
            }
            assert_eq!(
                sim.session().scenario_paused(),
                row["initial_hold"].as_bool().unwrap()
            );
        }
    }
}
