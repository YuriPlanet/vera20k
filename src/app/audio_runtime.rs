//! Process-wide audio output and Theme runtime. Immutable SFX/EVA definitions
//! and the selected sample index belong to `ProcessAssets`; match event queues
//! belong to `MatchAudioState`. Output state survives scenario transitions.

use crate::assets::asset_manager::AssetManager;
use crate::audio::arbiter::{AudioServiceClock, VolumeInterp};
use crate::audio::music::MusicPlayer;
use crate::audio::sfx::SfxPlayer;
use crate::audio::theme::{
    MusicOutputState, PreparedTrack, ThemeAction, ThemeAllowContext, ThemeGates, ThemeRuntime,
};
use crate::sim::trigger_runtime::ThemeRequest;

trait ThemeMusicOutput {
    fn fade_stream_out(&mut self, wall_ms: u64);
    fn stop(&mut self);
    fn submit(&mut self, prepared: PreparedTrack) -> bool;
}

impl ThemeMusicOutput for MusicPlayer {
    fn fade_stream_out(&mut self, wall_ms: u64) {
        MusicPlayer::fade_stream_out(self, wall_ms);
    }

    fn stop(&mut self) {
        MusicPlayer::stop(self);
    }

    fn submit(&mut self, prepared: PreparedTrack) -> bool {
        MusicPlayer::submit(self, prepared)
    }
}

/// Whether the score should sound. When the music player rides the shared
/// tapped output, it follows the speaker gate and stops while a dashboard plays
/// this mix so retail's soundtrack never rides the broadcast. An untapped
/// fallback sink (or browser build) cannot feed the dashboard, so it follows
/// window focus directly.
fn score_output_active(
    uses_tap: bool,
    window_active: bool,
    speaker_audible: bool,
    browser_listening: bool,
) -> bool {
    if uses_tap {
        speaker_audible && !browser_listening
    } else {
        window_active
    }
}

/// Whether SFX and EVA players should keep mixing at full focus scale: active
/// window, or the shared tapped output is live (in which case `speaker_gate`
/// mutes the speakers while keeping the dashboard mix live).
fn sfx_output_active(window_active: bool, tap_live: bool) -> bool {
    window_active || tap_live
}

/// Native order: a completed fade's Stop, PlayFile, then the new fade's
/// SetTarget, which acts on the stream just started.
fn apply_theme_action_to_output(
    mut output: Option<&mut impl ThemeMusicOutput>,
    action: ThemeAction,
    wall_ms: u64,
) {
    if action.stop_output
        && let Some(output) = output.as_deref_mut()
    {
        output.stop();
    }
    if let Some(prepared) = action.start
        && let Some(output) = output.as_deref_mut()
        && !output.submit(prepared)
    {
        // gamemd ignores PlayFile's return and still writes logical active.
        log::warn!("Physical music submission failed after Theme admission");
    }
    if action.fade_out
        && let Some(output) = output
    {
        output.fade_stream_out(wall_ms);
    }
}

pub struct AppAudioRuntime {
    master_groups: AudioMasterGroups,
    /// `mute_for_restore`'s current state.
    restore_muted: bool,
    /// Always-present device-independent Theme owner.
    pub theme: ThemeRuntime,
    /// One process cadence for Sound, Vox and Theme; device callbacks run
    /// independently of this gate.
    pub service_clock: AudioServiceClock,
    /// Background music player (rodio). `None` when audio output is disabled
    /// or initialization failed.
    pub music_player: Option<MusicPlayer>,
    /// Sound effect player (rodio) — one-shot SFX (weapons, voices, UI).
    pub sfx_player: Option<SfxPlayer>,
    /// Rust-native substitute for native's one shared DirectSound-device gate.
    /// Frozen after both process-start output constructor attempts.
    launcher_audio_available: bool,
    /// `-X…Q` (`Parse_Command_Line` writes `0x00A8ED64` at `0x0052FB0A`):
    /// every Theme entry point and Vox's dequeue refuse to run.
    theme_startup_suppressed: bool,
}

/// The process volume groups that only lifecycle code writes, with the
/// movie hold flag `0x00ABF35C`.
///
/// gamemd-derived (`VolumeInterp` objects created by `AudioSystem__Init`,
/// `0x00406B92..0x00406BB7`):
/// - `sound_master` is `[0x0087E758]`, `ch+0x9C` of every Voc channel only
///   (`0x0040571E`, `0x00405B9C`). The movie hold targets `0x2000`
///   (`0x005BF598`, full-screen `0x005BEE17`) and its release `0x4000`
///   (`0x005BF548`); `GameExit__Victory 0x00685670`, `GameExit__Defeat
///   0x00685DC0` and `0x00686570` glide it to zero (`0x00407070` at
///   `0x00685715`) and restore it immediately (`0x006857A9`), as
///   `Clear_Scene` does (`0x0068521F`).
/// - `eva_master` is `[0x0087E750]`, `ch+0x9C` of the EVA stream only
///   (`VoxClass::Init 0x00752327`); only the movie hold and its release
///   write it (`0x005BF5A8`, `0x005BF558`, full-screen `0x005BEE27`).
///
/// Each stream player keeps its own `+0x10` interp (`MusicPlayer`, and the
/// EVA and taunt streams in `SfxPlayer`); the radar-movie pre-fade
/// `0x00408390` (called only at `0x0065799B`) and every hold release
/// (`StreamPlayers__RestoreVolumeTargets 0x004083D0`) walk them all.
///
/// Neither master reaches the Theme stream, whose groups are Score and
/// `[0x0087E754]` (`0x00720743..0x0072075A`).
pub struct AudioMasterGroups {
    held: bool,
    /// `[0x0083D834]`: the effects-master target an in-game modal saved.
    modal_saved_target: i32,
    /// Full-screen `Play_Movie` also suspended the sound events
    /// (`0x00406EA0`).
    sounds_suspended: bool,
    sound_master: VolumeInterp,
    eva_master: VolumeInterp,
}
impl Default for AudioMasterGroups {
    fn default() -> Self {
        Self {
            held: false,
            modal_saved_target: 0x4000,
            sounds_suspended: false,
            sound_master: VolumeInterp::new(0x4000, 0),
            eva_master: VolumeInterp::new(0x4000, 0),
        }
    }
}

/// gamemd-derived: Theme admission and logical/physical command ordering come
/// from `ThemeClass` AI `0x007209D0`, Next `0x00720A80`, Queue `0x00720B20`,
/// Play `0x00720BB0`, and Stop `0x00720EA0`. Their shared device gate calls
/// `FUN_00407000` (`DAT_0087E728 != 0`) alongside Theme initialization
/// `DAT_00A8EC74 != 0` and startup suppression `DAT_00A8ED64 == 0`.
impl AppAudioRuntime {
    /// Process start, after both output constructor attempts: the device gate
    /// opens when the player asked for audio and either output opened, and
    /// `-X…Q` quiets Theme and EVA. Both stay as they start.
    pub fn new(
        theme: ThemeRuntime,
        music_player: Option<MusicPlayer>,
        sfx_player: Option<SfxPlayer>,
        audio_requested: bool,
        theme_and_eva_quiet: bool,
    ) -> Self {
        let launcher_audio_available =
            audio_requested && (music_player.is_some() || sfx_player.is_some());
        let mut runtime = Self {
            master_groups: AudioMasterGroups::default(),
            restore_muted: false,
            theme,
            service_clock: AudioServiceClock::default(),
            music_player,
            sfx_player,
            launcher_audio_available,
            theme_startup_suppressed: theme_and_eva_quiet,
        };
        if let Some(sfx) = runtime.sfx_player.as_mut() {
            sfx.set_eva_quiet(theme_and_eva_quiet);
        }
        crate::util::observability::set_audio_state(if !audio_requested {
            crate::util::observability::AudioState::Disabled
        } else if launcher_audio_available {
            crate::util::observability::AudioState::Active
        } else {
            crate::util::observability::AudioState::Failed
        });
        runtime
    }

    /// Whether the shared device gate opened at process start; the Options
    /// audio controls and the Sound page work only behind it.
    pub fn launcher_audio_available(&self) -> bool {
        self.launcher_audio_available
    }

    /// Replay-video-only: move both live players onto offline mixers and hand
    /// their pull sides to the frame recorder. The game keeps dispatching the
    /// very same sounds; only their destination changes. `None` means no
    /// output existed at startup, and the video stays silent.
    #[cfg(feature = "video")]
    pub fn capture_for_video(
        &mut self,
        channels: std::num::NonZero<u16>,
        rate: std::num::NonZero<u32>,
    ) -> Option<crate::app::replay_audio::ReplayAudioCapture> {
        let sfx = self
            .sfx_player
            .as_mut()
            .map(|player| player.switch_to_offline(channels, rate));
        let music = self
            .music_player
            .as_mut()
            .map(|player| player.switch_to_offline(channels, rate));
        if sfx.is_none() && music.is_none() {
            return None;
        }
        Some(crate::app::replay_audio::ReplayAudioCapture::new(
            sfx,
            music,
            channels.get(),
            rate.get(),
        ))
    }

    pub fn movie_mixer(&self) -> Option<&rodio::mixer::Mixer> {
        self.music_player
            .as_ref()
            .map(MusicPlayer::mixer)
            .or_else(|| self.sfx_player.as_ref().map(SfxPlayer::mixer))
    }
    /// `0x00408390`: glide every stream player's own interp to silence
    /// before the radar movie is admitted.
    pub fn prepare_movie_streams(&mut self, wall_ms: u64) {
        if let Some(music) = self.music_player.as_mut() {
            music.fade_stream_out(wall_ms);
        }
        if let Some(sfx) = self.sfx_player.as_mut() {
            sfx.fade_streams_out(wall_ms);
        }
    }
    /// `0x00408410`: every playing stream's own interp has reached its
    /// target.
    pub fn movie_streams_ready(&self) -> bool {
        self.music_player
            .as_ref()
            .is_none_or(|music| music.state() != MusicOutputState::Ramping)
            && self
                .sfx_player
                .as_ref()
                .is_none_or(SfxPlayer::streams_settled)
    }
    /// `Audio__PauseForMovie @ 0x005BF580` / `Audio__ResumeAfterMovie @
    /// 0x005BF530`: pause EVA and every stream player and glide both masters
    /// to half (`0x2000`) and back. Voc sounds keep playing. Only a release
    /// of a taken hold restores the stream interps (`0x004083D0`).
    pub fn set_movie_audio_held(&mut self, held: bool, wall_ms: u64) {
        if held == self.master_groups.held {
            return;
        }
        self.master_groups.held = held;
        let target = if held { 0x2000 } else { 0x4000 };
        self.master_groups.sound_master.set_target(target, wall_ms);
        self.master_groups.eva_master.set_target(target, wall_ms);
        if let Some(sfx) = self.sfx_player.as_mut() {
            sfx.set_movie_held(held, wall_ms);
        }
        if let Some(music) = self.music_player.as_mut() {
            music.set_movie_hold(held);
            if !held {
                music.restore_stream_volume(wall_ms);
            }
        }
        if !held && let Some(sfx) = self.sfx_player.as_mut() {
            sfx.restore_stream_volumes(wall_ms);
        }
    }
    /// Full-screen `Play_Movie` alone also suspends the sound events
    /// (`0x00406EA0` at `0x005BEE3E` after the hold; `0x00406EC0` at
    /// `0x005BEE62` before its release).
    pub fn set_movie_sounds_suspended(&mut self, suspended: bool, wall_ms: u64) {
        self.master_groups.sounds_suspended = suspended;
        if let Some(sfx) = self.sfx_player.as_mut() {
            sfx.set_movie_sounds_suspended(suspended, wall_ms);
        }
    }
    /// `Audio__ResumeAfterMovieAndCleanup @ 0x005BF450` restores only inside
    /// its hold-flag branch, so a pre-fade that never took the hold leaves
    /// the streams silent until their next `PlayFile`.
    pub fn retire_movie_audio(&mut self, wall_ms: u64) {
        if self.master_groups.sounds_suspended {
            self.set_movie_sounds_suspended(false, wall_ms);
        }
        self.set_movie_audio_held(false, wall_ms);
    }

    /// Whether the shared movie lifecycle has released both of its credits.
    pub fn movie_audio_released(&self) -> bool {
        !self.master_groups.held && !self.master_groups.sounds_suspended
    }
    /// `StateMachine__EnterPause @ 0x00683EB0`: an in-game modal saves the
    /// effects master's target (`0x00683EBC` -> `0x004072B0`) and snaps it
    /// to full (`0x00683ED1` -> `0x00407150`), so its sounds play at full
    /// volume even under a radar transmission's half-volume hold.
    pub fn enter_state_machine_pause(&mut self) {
        let groups = &mut self.master_groups;
        groups.modal_saved_target = groups.sound_master.target_value();
        groups.sound_master.set_target_immediate(0x4000);
    }
    /// `StateMachine__ExitPause @ 0x00683FB0` snaps the master back to the
    /// saved target and resets the save (`0x0068402B..0x00684037`).
    pub fn exit_state_machine_pause(&mut self) {
        let groups = &mut self.master_groups;
        let saved = std::mem::replace(&mut groups.modal_saved_target, 0x4000);
        groups.sound_master.set_target_immediate(saved);
    }
    fn service_master_groups(&mut self, wall_ms: u64) {
        if let Some(music) = self.music_player.as_mut() {
            music.tick_stream_volume(wall_ms);
        }
        self.master_groups.sound_master.tick(wall_ms);
        self.master_groups.eva_master.tick(wall_ms);
        self.apply_output_scales();
    }
    fn apply_output_scales(&mut self) {
        let groups = &self.master_groups;
        if let Some(player) = self.sfx_player.as_mut() {
            player.set_master_groups(groups.sound_master.value(), groups.eva_master.value());
        }
    }
    /// `OptionsClass::Set_Sound_Volume @ 0x005FA510`'s output: the effects
    /// volume every SFX channel scales by. The profile write is the caller's.
    pub fn set_sound_volume(&mut self, volume: f64) {
        if self.restore_muted {
            return;
        }
        if let Some(player) = self.sfx_player.as_mut() {
            player.set_sound_volume(volume);
        }
    }

    /// `OptionsClass::Set_Voice_Volume @ 0x005FA590`'s output: unit voices and
    /// EVA. The profile write is the caller's.
    pub fn set_voice_volume(&mut self, volume: f64) {
        if self.restore_muted {
            return;
        }
        if let Some(player) = self.sfx_player.as_mut() {
            player.set_voice_volume(volume);
        }
    }

    /// Whether effects and voices are currently muted for fast-forward restore
    /// or watcher catch-up.
    pub fn is_restore_muted(&self) -> bool {
        self.restore_muted
    }

    /// A rejoining process replays the past at speed: VERA adaptation, its
    /// effects and voices stay silent until the world reaches the present.
    /// The profile's volumes come back unchanged.
    pub fn mute_for_restore(&mut self, muted: bool, sound_volume: f64, voice_volume: f64) {
        if std::mem::replace(&mut self.restore_muted, muted) == muted {
            return;
        }
        if let Some(player) = self.sfx_player.as_mut() {
            player.clear_transient_events_for_restore();
            player.set_sound_volume(if muted { 0.0 } else { sound_volume });
            player.set_voice_volume(if muted { 0.0 } else { voice_volume });
        }
    }

    /// `OptionsClass::Set_Score_Volume` at `0x005FA4A0` publishes the stored
    /// Options f32 to the stream first, then Theme's `+0xC` gate. Theme owns its
    /// native quantization; the player's safe 0..1 gain never feeds back into
    /// that logical state or the persisted preference.
    pub fn set_score_volume(&mut self, value: f32) {
        if let Some(player) = self.music_player.as_mut() {
            player.set_volume(f64::from(value));
        }
        self.theme.set_score_volume(value);
    }

    /// VERA's Options pick (`[VERA] AudioOutput=`, blank for the system
    /// default): both outputs move to it at their next service pass. The
    /// browser build plays on the browser's own output.
    pub fn set_output_device(&mut self, saved: &str) {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            let choice = crate::audio::output_health::parse_choice(saved);
            if let Some(player) = self.music_player.as_mut() {
                player.set_output_choice(choice.clone());
            }
            if let Some(player) = self.sfx_player.as_mut() {
                player.set_output_choice(choice);
            }
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let _ = saved;
    }
    fn theme_gates(&self) -> ThemeGates {
        ThemeGates {
            launcher_audio_available: self.launcher_audio_available,
            startup_suppressed: self.theme_startup_suppressed,
        }
    }

    fn music_output_state(&self) -> MusicOutputState {
        self.music_player
            .as_ref()
            .map_or(MusicOutputState::Unavailable, MusicPlayer::state)
    }

    fn apply_theme_action(&mut self, action: ThemeAction, wall_ms: u64) {
        apply_theme_action_to_output(self.music_player.as_mut(), action, wall_ms);
    }

    pub fn initialize_theme(&mut self, assets: &AssetManager) {
        let gates = self.theme_gates();
        self.theme.initialize_catalog(assets, gates);
    }

    pub fn maintain_main_menu_theme(&mut self, assets: &AssetManager, wall_ms: u64) {
        // The common audio service already consumed any physical completion.
        // INTRO maintenance takes the native same-track no-op when Theme AI
        // restarted the repeating menu theme on that service pass.
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.play_menu_theme(assets, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    /// `AudioSystem406F70`: service Sound4041D0, Vox752760, then Theme7209D0
    /// behind one process gate. Device completion/refill is serviced on every
    /// call. Each consumer retains draws on the same Main886B88 cell.
    /// `tick_ms` is the paced start of the Main_Tick whose pump this is
    /// (`sim_tick::pump_audio_service`); the gate measures it instead of
    /// `wall_ms`, which still times the service itself.
    pub fn service_audio(
        &mut self,
        wall_ms: u64,
        tick_ms: Option<u64>,
        paused: bool,
        assets: Option<&AssetManager>,
        catalog: Option<&crate::app::process_assets::ProcessAudioCatalog>,
        main: &mut crate::sim::rng::MainRngDraws,
    ) {
        self.service_audio_outputs(wall_ms, paused);
        let retained = main.clone();
        let mut draw_main =
            crate::audio::sfx::PlaybackDraws::new(move |low, high| retained.ranged(low, high));
        if !self.service_clock.admit(tick_ms.unwrap_or(wall_ms)) {
            return;
        }
        let Some(assets) = assets else {
            return;
        };
        if !self.restore_muted
            && let (Some(sfx), Some(catalog)) = (self.sfx_player.as_mut(), catalog)
        {
            sfx.service_events(
                wall_ms,
                catalog.sounds(),
                catalog.eva(),
                assets,
                catalog.index(),
                &mut draw_main,
            );
        }
        self.service_theme(assets, wall_ms, &mut |low, high| main.ranged(low, high));
    }

    /// The part of a service pass that is not the rated pump: master fades,
    /// the pause state and the device queues.
    pub fn service_audio_outputs(&mut self, wall_ms: u64, paused: bool) {
        self.service_master_groups(wall_ms);
        // Every pass re-answers both score edges, so the activation edge and a
        // dashboard's subscription share this owner.
        self.apply_score_output_gate();
        if let Some(sfx) = self.sfx_player.as_mut() {
            sfx.set_paused(paused, wall_ms);
            sfx.service_device_outputs(wall_ms);
        }
        // If SFX just installed a newer shared generation (or retired the
        // previous shared stream), let Music follow on the same tick instead of
        // waiting a frame on a dead mixer.
        if self
            .music_player
            .as_mut()
            .is_some_and(|music| music.follow_shared_output(wall_ms))
        {
            self.apply_score_output_gate();
        }
        // Re-sync after `service_device_outputs` so dynamic transitions
        // between the tapped output and a fallback sink while unfocused
        // immediately update the SFX focus gate too.
        self.apply_sfx_output_gate();
    }

    /// Apply the score's gate: when riding the shared tapped output, the
    /// soundtrack follows the speaker and stops while a dashboard plays this
    /// mix; on an untapped fallback sink or browser output it follows window
    /// focus directly. Called on the activation edge and every pass.
    pub fn apply_score_output_gate(&mut self) {
        let Some(music) = self.music_player.as_mut() else {
            return;
        };
        let audible = score_output_active(
            music.uses_tapped_output(),
            crate::audio::speaker_gate::window_active(),
            crate::audio::speaker_gate::speaker_audible(),
            crate::audio::speaker_gate::browser_listening(),
        );
        music.set_focus_output_active(audible);
    }

    /// Apply the SFX/EVA focus gate: active when the window owns focus, or
    /// while this player rides the shared tapped output (so the dashboard mix
    /// keeps running while `speaker_gate` silences the local speaker).
    pub fn apply_sfx_output_gate(&mut self) {
        let Some(player) = self.sfx_player.as_mut() else {
            return;
        };
        let audible = sfx_output_active(
            crate::audio::speaker_gate::window_active(),
            player.uses_tapped_output(),
        );
        player.set_focus_output_active(audible);
    }

    /// Theme AI is the last service in the shared AudioSystem pass. Callers
    /// request tracks separately; none run another independently gated AI.
    fn service_theme(
        &mut self,
        assets: &AssetManager,
        wall_ms: u64,
        draw_main: &mut impl FnMut(i32, i32) -> i32,
    ) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        if physical == MusicOutputState::Finished
            && let Some(output) = self.music_player.as_mut()
        {
            output.discard_finished();
        }
        let action = self.theme.update(assets, gates, physical, draw_main);
        self.apply_theme_action(action, wall_ms);
    }

    /// `Play_Song(From_Name(track))`.
    pub fn play_theme(&mut self, track: &str, assets: &AssetManager, wall_ms: u64) -> bool {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.play_track(track, assets, gates, physical);
        let logical_started = action.start.is_some();
        self.apply_theme_action(action, wall_ms);
        logical_started
    }

    /// Ares loading hook inputs use the existing Theme catalog/stream owner.
    pub fn play_ares_loading_theme<'a>(
        &mut self,
        names: impl IntoIterator<Item = Option<&'a str>>,
        assets: &AssetManager,
        wall_ms: u64,
    ) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self
            .theme
            .play_ares_loading_theme(names, assets, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    /// Start_Scenario tail after shared `bind_match_theme_context`: `Stop(1)` /
    /// `Queue_Song([Basic] Theme)`. Later AI borrows the installed Main stream.
    pub fn request_scenario_theme(
        &mut self,
        requested_section: Option<&str>,
        assets: &AssetManager,
        wall_ms: u64,
    ) {
        let gates = self.theme_gates();
        self.theme.initialize_catalog(assets, gates);
        let physical = self.music_output_state();
        let action = self
            .theme
            .request_scenario_theme(requested_section, assets, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub fn restore_saved_theme(
        &mut self,
        saved: [i32; 2],
        in_game_music: bool,
        assets: &AssetManager,
        wall_ms: u64,
    ) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let output = &mut self.music_player;
        self.theme
            .restore_saved_slots(saved, in_game_music, assets, gates, physical, |action| {
                apply_theme_action_to_output(output.as_mut(), action, wall_ms);
                output
                    .as_ref()
                    .map_or(MusicOutputState::Unavailable, MusicPlayer::state)
            });
    }

    /// `Main_Tick @ 0x0055D360` head rule while a scenario runs.
    pub fn main_tick_theme(&mut self, in_game_music: bool, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.main_tick(in_game_music, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub fn cancel_scenario_theme_request(&mut self) {
        self.theme.cancel_scenario_theme_request();
    }

    /// `Queue_Song @ 0x00720B20`; Theme AI starts it. Named callers use
    /// the same From_Name721210 owner as type8 map actions; Action20 can
    /// also supply the native signed index/sentinels directly.
    pub fn queue_theme(&mut self, request: &ThemeRequest, wall_ms: u64) {
        let index = match request {
            ThemeRequest::Name(track) => self.theme.from_name(track),
            ThemeRequest::Index(index) => *index,
        };
        self.queue_theme_index(index, wall_ms);
    }

    /// Queue the main menu's song (`ThemeRuntime::menu_theme`).
    pub fn queue_menu_theme(&mut self, wall_ms: u64) {
        self.queue_theme_index(self.theme.menu_theme(), wall_ms);
    }

    fn queue_theme_index(&mut self, index: i32, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.queue_song(index, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    /// `WOL_Main` entry: INTRO gives way to the shuffled lobby music
    /// (`ThemeRuntime::enter_wol_lobby`). Returns the shuffle flag to restore.
    pub fn enter_wol_lobby_music(&mut self, lobby_music: bool, wall_ms: u64) -> bool {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let (action, saved_shuffle) = self.theme.enter_wol_lobby(lobby_music, gates, physical);
        self.apply_theme_action(action, wall_ms);
        saved_shuffle
    }

    /// After a match, Main_Game re-enters PrepareSession (gamemd.exe
    /// `0x0048CFAA`), which plays INTRO (`0x0052D9AF..0x0052D9BF`) before
    /// WOL_Main (`0x0052E26A`); the lobby then applies the music rule at
    /// `0x0077E155..0x0077E1C7`.
    pub fn reenter_wol_lobby_music(
        &mut self,
        assets: Option<&AssetManager>,
        lobby_music: bool,
        wall_ms: u64,
    ) -> bool {
        if let Some(assets) = assets {
            self.maintain_main_menu_theme(assets, wall_ms);
        }
        self.enter_wol_lobby_music(lobby_music, wall_ms)
    }

    /// The lobby-music rule of `0x0077E110` on its own.
    pub fn apply_wol_lobby_music_rule(&mut self, lobby_music: bool, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self
            .theme
            .wol_lobby_music_rule(lobby_music, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    /// `WOL_Main` exit: the saved shuffle flag returns.
    pub fn leave_wol_lobby_music(&mut self, saved_shuffle: bool) {
        self.theme.leave_wol_lobby(saved_shuffle);
    }

    /// `ThemeClass::Stop(fade=0)`.
    pub fn stop_theme(&mut self) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.stop(gates, false, physical);
        // Stop(0) only ever stops the stream; no fade needs a time.
        debug_assert!(!action.fade_out && action.start.is_none());
        self.apply_theme_action(action, 0);
    }

    /// GameExit Victory685670/Defeat685DC0/Abort686570 clear speech and
    /// kind-1 sound channels (406E80), then restore master87E758. Theme streams
    /// are kind0x1000 (4078C1 -> 4036D8 -> 402449), so this cleanup preserves
    /// them. Abort already requested its own Theme fade; destination owners
    /// select SCORE, INTRO or the next scenario. Source: original instructions.
    pub fn apply_scenario_exit_tick(
        &mut self,
        step: &ExitAudioStep,
        assets: Option<&AssetManager>,
        wall_ms: u64,
    ) {
        if step.fade_sound_master {
            self.master_groups.sound_master.set_target(0, wall_ms);
            self.service_master_groups(wall_ms);
        }
        if step.clear_sounds {
            if let Some(player) = self.sfx_player.as_mut() {
                player.stop_all();
            }
            self.restore_sound_master();
        }
        // Score dialogs explicitly select their theme after the master is
        // restored: 5C9B10 (multiplayer), original gamemd.exe, or the side's
        // name under the hook at 0x5C9B75. Campaign WM_INIT selects its theme
        // after the Win movie in open_campaign_score_page.
        if let Some(theme) = step.play_theme.as_deref()
            && let Some(assets) = assets
        {
            let _ = self.play_theme(theme, assets, wall_ms);
        }
    }

    /// `ThemeClass::Stop(fade=1)`: Theme ramps its own stream to silence and
    /// Theme AI stops it when the ramp ends.
    pub fn fade_out_theme(&mut self, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.stop(gates, true, physical);
        self.apply_theme_action(action, wall_ms);
    }

    /// `ThemeClass::Still_Playing @ 0x00720FD0`, which the quit wait polls
    /// (`0x0052E79C`, `0x0052E7DD`): a fade whose ramp has ended stops the
    /// stream and reads as not playing.
    pub fn theme_still_playing(&mut self) -> bool {
        let (playing, action) = self.theme.still_playing(self.music_output_state());
        // Still_Playing only ever stops the stream; no start needs a time.
        self.apply_theme_action(action, 0);
        playing
    }

    /// Whether the effects master is still gliding; the scenario exits wait on
    /// it (`VolumeInterp__WaitUntilDone @ 0x004070B0`).
    pub fn sound_master_moving(&self) -> bool {
        self.master_groups.sound_master.moving()
    }

    /// `SetTargetImmediate([0x0087E758], 0x4000)`: the scenario exits after
    /// their cleanup (`0x006857A9`), `Clear_Scene` (`0x0068521F`) and the
    /// ordinary load cleanup (`0x0069BB40`).
    pub fn restore_sound_master(&mut self) {
        // Clear_Scene also resets the modal save first (`0x00685219`), so a
        // load from the in-game menu leaves the master full when it closes.
        self.master_groups.modal_saved_target = 0x4000;
        self.master_groups.sound_master.set_target_immediate(0x4000);
        self.master_groups.sound_master.tick(0);
        self.apply_output_scales();
    }

    /// B8 user commands preserve Theme fade/queue ordering and output ownership.
    pub fn play_sound_selection(&mut self, index: i32, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.play_selection(index, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }
    pub fn stop_sound_selection(&mut self, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.stop_selection(gates, physical);
        self.apply_theme_action(action, wall_ms);
    }
    /// Launcher ScoreVolume zero (`0x0055FAA0`): `Queue(cur)` then `Stop(0)`.
    pub fn queue_then_stop_score_zero(&mut self, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.queue_then_stop_score_zero(gates, physical);
        self.apply_theme_action(action, wall_ms);
    }
}

/// Audio teardown instructions emitted by a scenario exit tick.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExitAudioStep {
    pub fade_sound_master: bool,
    pub clear_sounds: bool,
    pub play_theme: Option<String>,
}

/// InitSideMixFiles534FAC / LoadContent67E761 bind saved Scenario.Side,
/// not the separately restored current House. Only successful adoption calls
/// here; reset retains the outgoing cache until this explicit replacement.
pub fn bind_match_eva_context(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    audio: &mut AppAudioRuntime,
) {
    if let (Some(runtime), Some(sfx)) = (runtime, audio.sfx_player.as_mut()) {
        sfx.set_eva_side(
            runtime.simulation.session().scenario_side(),
            &runtime.resources.rules,
        );
    }
}

/// Bind Theme's Is_Allowed context from the incoming world on either fresh
/// start or saved load. Native reads live House/Side state; the Rust projection
/// must not keep the previous map's local side or registry indices.
pub fn bind_match_theme_context(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    local_player_owner: Option<&str>,
    process_assets: &crate::app::process_assets::ProcessAssets,
    audio: &mut AppAudioRuntime,
) {
    if let Some(assets) = process_assets.manager() {
        audio.initialize_theme(assets);
    }
    let Some(runtime) = runtime else {
        return;
    };
    let simulation = &runtime.simulation;
    let local_side = local_player_owner.and_then(|owner| {
        crate::sim::house_state::house_state_for_owner(
            simulation.houses(),
            owner,
            simulation.interner(),
        )
        .map(|house| i32::from(house.side_index()))
    });
    audio.theme.begin_scenario(
        ThemeAllowContext {
            local_side,
            campaign_scenario: simulation.session().campaign_mission_counter(),
        },
        |name| {
            runtime
                .resources
                .rules
                .side_index(name)
                .map(|index| i32::from(index.0))
        },
    );
}

#[cfg(any(test, feature = "test-support"))]
impl AppAudioRuntime {
    /// A runtime with an EVA/SFX output and no music output, or `None` after
    /// a `SKIPPED` line when the machine has no output device.
    pub fn with_sfx_output_for_test() -> Option<Self> {
        let Some(sfx_player) = SfxPlayer::new() else {
            eprintln!("SKIPPED: no audio output device");
            return None;
        };
        Some(Self {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: Some(sfx_player),
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        })
    }

    /// A runtime with no output whose process-start gates are `gates`, so
    /// Theme admission runs without an audio device.
    pub fn without_outputs_for_test(theme: ThemeRuntime, gates: ThemeGates) -> Self {
        Self {
            launcher_audio_available: gates.launcher_audio_available,
            theme_startup_suppressed: gates.startup_suppressed,
            ..Self::new(theme, None, None, false, false)
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_for_test() -> Self {
        Self {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: None,
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn theme_mut_for_test(&mut self) -> &mut ThemeRuntime {
        &mut self.theme
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn theme_gates_for_test(&self) -> ThemeGates {
        self.theme_gates()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn sound_master_value_for_test(&self) -> i32 {
        self.master_groups.sound_master.value()
    }
}

#[cfg(all(test, tests_app_leaf))]
#[path = "audio_runtime_theme_tests.rs"]
mod theme_tests;

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum OutputCall {
        FadeOut(u64),
        Stop,
        Submit(String),
    }

    struct FakeOutput {
        calls: Vec<OutputCall>,
        submit_succeeds: bool,
    }

    impl ThemeMusicOutput for FakeOutput {
        fn fade_stream_out(&mut self, wall_ms: u64) {
            self.calls.push(OutputCall::FadeOut(wall_ms));
        }

        fn stop(&mut self) {
            self.calls.push(OutputCall::Stop);
        }

        fn submit(&mut self, prepared: PreparedTrack) -> bool {
            self.calls.push(OutputCall::Submit(prepared.stem));
            self.submit_succeeds
        }
    }

    fn empty_assets(label: &str) -> AssetManager {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-audio-runtime-{}-{label}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("test asset dir");
        AssetManager::from_loose_root_for_test(&dir)
    }

    /// The app setter must reach Theme even when the physical music device
    /// is absent. Expected slots come from the executed native Load/AI rows;
    /// no waveform decoding or hardware output is part of this check.
    #[test]
    fn score_volume_setter_controls_saved_theme_without_music_output() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/sound_theme_metadata.json",
        ))
        .unwrap();
        let root =
            std::env::temp_dir().join(format!("vera20k-app-score-volume-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut ini = String::from("[Themes]\n");
        for index in 0..8 {
            ini.push_str(&format!("{index}=Track{index}\n"));
        }
        for index in 0..8 {
            ini.push_str(&format!("[Track{index}]\nSound=Track{index}\n"));
        }
        std::fs::write(root.join("thememd.ini"), ini).unwrap();
        let assets = AssetManager::from_loose_root_for_test(&root);
        for volume in [0, 1, 255] {
            let native = corpus["ai_volume_cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["input"]["volume"] == volume)
                .unwrap();
            let options = corpus["score_volume_cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["theme_volume"] == volume)
                .unwrap();
            let mut runtime = AppAudioRuntime {
                theme: ThemeRuntime::default(),
                service_clock: AudioServiceClock::default(),
                music_player: None,
                sfx_player: None,
                launcher_audio_available: true,
                theme_startup_suppressed: false,
                master_groups: Default::default(),
                restore_muted: false,
            };
            runtime.initialize_theme(&assets);
            let stored = f32::from_bits(options["stored_f32_bits"].as_u64().unwrap() as u32);
            runtime.set_score_volume(stored);
            runtime.restore_saved_theme([6, 7], true, &assets, 2_000);
            let actual = runtime.theme.slots();
            assert_eq!(
                serde_json::json!([actual.active, actual.retained, actual.pending]),
                native["loaded_slots"],
                "volume {volume} loaded slots"
            );
            runtime.service_theme(&assets, 2_001, &mut |_, _| {
                panic!("native fixed-pending AI consumed no Main draws")
            });
            let actual = runtime.theme.slots();
            assert_eq!(
                serde_json::json!([actual.active, actual.retained, actual.pending]),
                native["after_ai"]["slots"],
                "volume {volume} AI slots"
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// `AudioSystem__Pump @ 0x00406F70` services `ThemeClass::AI` only when
    /// more than 0x21 ms passed; the owner carries that gate itself so the
    /// unconditional per-frame pump (`frame.rs`, outside every screen gate)
    /// reaches AI on the menu, loading and score screens alike.
    #[test]
    fn common_audio_service_owns_the_gate_without_an_output_device() {
        let assets = empty_assets("poll-gate");
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: None,
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        let frontend = crate::sim::rng::MainRng::new(1);
        let mut main = crate::app::process_random::process_main_draws(&frontend);
        runtime.service_audio(100, None, false, Some(&assets), None, &mut main);
        assert!(!runtime.service_clock.admit(100));
        runtime.service_audio(133, None, false, Some(&assets), None, &mut main);
        assert!(
            runtime.service_clock.admit(134),
            "the denied call did not reset the gate"
        );
    }

    /// Main_Tick's pump measures the gate at its tick's paced start, not at
    /// the pass that runs it (`sim_tick::pump_audio_service`): ticks 32 ms
    /// apart do not both pass, even when their passes ran 34 ms apart.
    #[test]
    fn main_tick_pump_measures_its_tick_start_not_its_pass() {
        let assets = empty_assets("tick-gate");
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: None,
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        let frontend = crate::sim::rng::MainRng::new(1);
        let mut main = crate::app::process_random::process_main_draws(&frontend);
        // Passes at 117, 151 and 184 run ticks that started at 100, 132, 164.
        for (pass_ms, tick_ms) in [(117, 100), (151, 132), (184, 164)] {
            runtime.service_audio(
                pass_ms,
                Some(tick_ms),
                false,
                Some(&assets),
                None,
                &mut main,
            );
        }
        // Only the ticks at 100 and 164 passed: the gate stands at 164.
        assert!(!runtime.service_clock.admit(197));
        assert!(runtime.service_clock.admit(198));
    }

    #[test]
    fn after_match_wol_lobby_music_replaces_score_or_fades_to_silence() {
        use crate::audio::theme::{THEME_AUTO, THEME_HOLD};

        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("thememd.ini"),
            "[Themes]\n0=INTRO\n1=SCORE\n[INTRO]\nSound=Intro\nNormal=no\nRepeat=yes\n[SCORE]\nSound=Score\nNormal=no\nRepeat=yes\n",
        )
        .unwrap();
        // One stereo PCM frame is enough to open an offline stream.
        let wav = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x22\x56\0\0\x88\x58\x01\0\x04\0\x10\0data\x04\0\0\0\0\0\0\0";
        for track in ["Intro.wav", "Score.wav"] {
            std::fs::write(root.path().join(track), wav).unwrap();
        }
        let assets = AssetManager::from_loose_root_for_test(root.path());

        for lobby_music in [true, false] {
            let (music, _output) = MusicPlayer::offline_for_test();
            let mut runtime =
                AppAudioRuntime::new(ThemeRuntime::default(), Some(music), None, true, false);
            assert!(runtime.play_theme("SCORE", &assets, 0));
            assert_eq!(runtime.music_output_state(), MusicOutputState::Playing);
            assert_eq!(
                runtime.theme.current_song(),
                runtime.theme.from_name("SCORE")
            );

            runtime.reenter_wol_lobby_music(Some(&assets), lobby_music, 10);

            if lobby_music {
                assert_eq!(runtime.music_output_state(), MusicOutputState::Idle);
                assert_eq!(runtime.theme.slots().pending, THEME_AUTO);
            } else {
                assert_eq!(runtime.music_output_state(), MusicOutputState::Ramping);
                assert_eq!(
                    runtime.theme.current_song(),
                    runtime.theme.from_name("INTRO")
                );
                assert_eq!(runtime.theme.slots().pending, THEME_HOLD);
                // The native volume ramp caps elapsed time at 1000 ms per tick.
                runtime.service_master_groups(510);
                runtime.service_master_groups(1_011);
                assert!(!runtime.theme_still_playing());
                assert_eq!(runtime.music_output_state(), MusicOutputState::Idle);
            }
        }
    }

    /// The quit wait (`0x0052E764..0x0052E7E4`) follows Theme's own 1000 ms
    /// stream fade, whatever the score volume, until the ended ramp stops it.
    #[test]
    fn the_quit_fade_lasts_the_theme_ramp_at_a_low_score_volume() {
        let (mut music, _output) = MusicPlayer::offline_for_test();
        assert!(music.submit(PreparedTrack::decoded(
            "Silence".into(),
            vec![0.0; 22_050 * 2 * 10],
            22_050,
        )));
        let root = std::env::temp_dir().join(format!("vera20k-quit-fade-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("thememd.ini"),
            "[Themes]\n0=Battle\n[Battle]\nSound=Battle\n",
        )
        .unwrap();
        // One stereo PCM frame is a transport fixture, not a retail sound.
        std::fs::write(
            root.join("Battle.wav"),
            b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x22\x56\0\0\x88\x58\x01\0\x04\0\x10\0data\x04\0\0\0\0\0\0\0",
        )
        .unwrap();
        let assets = AssetManager::from_loose_root_for_test(&root);
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: Some(music),
            sfx_player: None,
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        runtime.initialize_theme(&assets);
        let gates = runtime.theme_gates();
        runtime.theme.restore_saved_slots(
            [0, -1],
            true,
            &assets,
            gates,
            MusicOutputState::Idle,
            |_| MusicOutputState::Playing,
        );
        assert_eq!(runtime.theme.slots().active, 0);
        runtime.set_score_volume(0.4);
        runtime.fade_out_theme(0);
        runtime.service_master_groups(500);
        assert!(runtime.theme_still_playing(), "the ramp is half done");
        runtime.service_master_groups(1_001);
        assert!(!runtime.theme_still_playing());
        assert_eq!(runtime.music_output_state(), MusicOutputState::Idle);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// `0x005BF580` halves `[0x0087E758]` and `[0x0087E750]` and leaves the
    /// stream interps where the radar pre-fade (`0x00408390`) put them. Only a
    /// release of a taken hold glides them back (`0x005BF450` and `0x005BF530`
    /// call `0x004083D0` inside their hold-flag branch).
    #[test]
    fn movie_hold_halves_both_masters_and_only_a_taken_hold_restores_streams() {
        let (music, _output) = MusicPlayer::offline_for_test();
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: Some(music),
            sfx_player: None,
            launcher_audio_available: false,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        let stream_target = |runtime: &AppAudioRuntime| {
            runtime
                .music_player
                .as_ref()
                .expect("offline music output")
                .stream_volume_target()
        };
        runtime.prepare_movie_streams(0);
        assert!(runtime.movie_streams_ready(), "no stream is playing");
        runtime.retire_movie_audio(50);
        assert_eq!(stream_target(&runtime), 0);
        runtime.set_movie_audio_held(true, 100);
        let groups = &runtime.master_groups;
        assert_eq!(groups.sound_master.target_value(), 0x2000);
        assert_eq!(groups.eva_master.target_value(), 0x2000);
        assert_eq!(stream_target(&runtime), 0);
        runtime.retire_movie_audio(300);
        let groups = &runtime.master_groups;
        assert_eq!(groups.sound_master.target_value(), 0x4000);
        assert_eq!(groups.eva_master.target_value(), 0x4000);
        assert_eq!(stream_target(&runtime), 0x4000);
    }

    /// An in-game modal opened during a radar hold snaps the effects master to
    /// full and closing it snaps it back to half (`0x00683EB0`, `0x00683FB0`).
    #[test]
    fn in_game_modal_restores_full_effects_volume_until_it_closes() {
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: None,
            launcher_audio_available: false,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        runtime.set_movie_audio_held(true, 0);
        runtime.service_master_groups(100);
        assert!(runtime.sound_master_moving());
        runtime.enter_state_machine_pause();
        runtime.service_master_groups(110);
        assert_eq!(runtime.master_groups.sound_master.value(), 0x4000);
        runtime.exit_state_machine_pause();
        runtime.service_master_groups(120);
        assert_eq!(runtime.master_groups.sound_master.value(), 0x2000);
        assert_eq!(runtime.master_groups.modal_saved_target, 0x4000);

        // A load from the menu runs Clear_Scene (`0x00685219`) before the
        // menu closes; the master must come back full, not to the old save.
        runtime.enter_state_machine_pause();
        runtime.retire_movie_audio(130);
        runtime.restore_sound_master();
        runtime.exit_state_machine_pause();
        runtime.service_master_groups(140);
        assert_eq!(runtime.master_groups.sound_master.value(), 0x4000);
    }

    #[test]
    fn post_admission_output_failure_cannot_rewrite_theme_state() {
        let theme = ThemeRuntime::default();
        let before = format!("{:?}", theme);
        let action = ThemeAction {
            stop_output: true,
            fade_out: true,
            start: Some(PreparedTrack::decoded(
                "Drok".into(),
                vec![0.0, 0.0],
                22_050,
            )),
        };
        let mut output = FakeOutput {
            calls: Vec::new(),
            submit_succeeds: false,
        };

        apply_theme_action_to_output(Some(&mut output), action, 7);

        assert_eq!(
            output.calls,
            vec![
                OutputCall::Stop,
                OutputCall::Submit("Drok".into()),
                OutputCall::FadeOut(7),
            ]
        );
        assert_eq!(format!("{:?}", theme), before);
    }

    /// The dashboard's stream carries the match, never retail's soundtrack:
    /// a tapped output follows the speaker and drops out while a dashboard
    /// listens, whereas an untapped fallback sink follows window focus alone.
    #[test]
    fn the_score_follows_the_speaker_and_never_rides_a_dashboard_stream() {
        // Shared tapped output: follows speaker_audible && !browser_listening.
        assert!(score_output_active(true, true, true, false));
        assert!(!score_output_active(true, true, true, true));
        assert!(!score_output_active(true, true, false, true));
        // A deactivated window with nothing streaming: retail's primary output
        // is gone, so the score is too.
        assert!(!score_output_active(true, false, false, false));

        // Untapped fallback output: cannot feed the dashboard, so a listening
        // dashboard never mutes local music, while focus loss still mutes it.
        assert!(score_output_active(false, true, false, true));
        assert!(score_output_active(false, true, true, false));
        assert!(!score_output_active(false, false, false, true));
        assert!(!score_output_active(false, false, false, false));
    }

    /// SFX keeps mixing while the window is active or the tapped output is
    /// live, and mutes when unfocused on a fallback sink or with no tap.
    #[test]
    fn sfx_focus_gate_tracks_window_activity_and_tap_liveness() {
        assert!(sfx_output_active(true, true));
        assert!(sfx_output_active(true, false));
        assert!(sfx_output_active(false, true));
        assert!(!sfx_output_active(false, false));
    }

    #[test]
    fn restore_mute_blocks_volume_sliders_until_unmuted() {
        let Some(mut runtime) = AppAudioRuntime::with_sfx_output_for_test() else {
            return;
        };
        runtime.set_sound_volume(0.8);
        runtime.set_voice_volume(0.6);
        assert!(!runtime.is_restore_muted());

        runtime.mute_for_restore(true, 0.8, 0.6);
        assert!(runtime.is_restore_muted());
        assert_eq!(runtime.sfx_player.as_ref().unwrap().volume(), 0.0);
        assert_eq!(runtime.sfx_player.as_ref().unwrap().voice_volume(), 0.0);

        // Moving Options sliders during catch-up/restore must not unmute SFX.
        runtime.set_sound_volume(0.5);
        runtime.set_voice_volume(0.4);
        assert_eq!(runtime.sfx_player.as_ref().unwrap().volume(), 0.0);
        assert_eq!(runtime.sfx_player.as_ref().unwrap().voice_volume(), 0.0);

        runtime.mute_for_restore(false, 0.5, 0.4);
        assert!(!runtime.is_restore_muted());
        assert_eq!(runtime.sfx_player.as_ref().unwrap().volume(), 0.5);
        assert_eq!(runtime.sfx_player.as_ref().unwrap().voice_volume(), 0.4);
    }
}
