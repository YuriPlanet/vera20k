//! Optional rodio music output.
//!
//! Theme catalog and lifecycle ownership live in `audio::theme`. This module
//! owns only the physical device/player, the source the device pulls each song
//! through (decoding it as it plays), and independent gain projections.

use std::num::NonZero;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Duration;

#[cfg(any(
    test,
    feature = "test-support",
    feature = "video",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
use rodio::{DeviceSinkBuilder, MixerDeviceSink};
use rodio::{Player, Source};

use crate::audio::arbiter::{VolumeInterp, combine_linear};
use crate::audio::sfx::native_volume_amplitude;
use crate::audio::theme::{MusicOutputState, PreparedTrack};
use crate::rules::sound_ini::VOLUME_SCALE;
use crate::util::native_x87::X87Chop53;

/// The output's score volume before startup applies the Options profile
/// (`apply_startup_audio_profile`). It mirrors `OptionsClass__SetDefaults
/// @ 0x005FA350`'s 0.4; the profile is the persisted authority.
pub const DEFAULT_SCORE_VOLUME: f64 = 0.4;

/// The Theme stream's DirectSound amplitude.
///
/// gamemd-derived: the Theme stream is a channel of the shared pool
/// (`StreamPlayer` ctor `0x00407860` -> `0x004036C0`), so
/// `DSoundBuffer::CombineInterps @ 0x00402220` multiplies its linears as
/// `(a * b) >> 14` and `DSoundBuffer__ApplyVolumePanFrequency @ 0x0040A6D0`
/// converts the product once through the DirectSound table, exactly as for
/// effects. The ctor clears groups `+0x90..+0x9C` (`0x004078D1..0x004078F3`);
/// `ThemeClass__ReadINI` links only `+0x94` = Score `[0x0087E744]`
/// (`0x00720743`) and `+0x9C` = `[0x0087E754]` (`0x00720751`), which only
/// `AudioSystem__Init` writes (`0x00406B92`), so it is unity here. The
/// effects master `[0x0087E758]` never reaches this stream.
///
/// `own_linear` is the stream's own `+0x10` interp (see `MusicPlayer::own`).
///
/// Score: `OptionsClass::Set_Score_Volume @ 0x005FA4A0` targets
/// `ftol(volume * 16384.0)` (`0x005FA4C3..0x005FA4D6`).
fn effective_music_volume(score_volume: f64, own_linear: i32, focus_output_scale: f64) -> f32 {
    let score = X87Chop53::ftol_f64_low_masked(score_volume * f64::from(VOLUME_SCALE));
    native_volume_amplitude(combine_linear(own_linear, score)) * focus_output_scale as f32
}

/// Samples per span the Theme stream reports. rodio 0.22.2
/// `UniformSourceIterator::bootstrap` cuts the device mixer's input into spans
/// of at most 32768 samples, as it cut the whole-song buffer this stream
/// replaced, so its rate converter restarts at the same points and
/// `Player::get_pos` stays exact. VERA-owned, not native.
const SPAN_SAMPLES: usize = 32_768;

const STEREO: NonZero<u16> = NonZero::new(2).unwrap();

#[cfg(not(any(
    test,
    feature = "test-support",
    feature = "video",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
)))]
type MusicOutput = crate::audio::tap_output::SharedOutput;
/// Shares the SFX player's browser output; see [`crate::audio::web_output`].
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
type MusicOutput = crate::audio::web_output::WebAudioSink;

// Control-state regressions use rodio's offline mixer. Opening devices from
// short-lived Windows test threads can outlive CPAL's cached COM apartment:
// https://github.com/RustAudio/cpal/issues/1302.
#[cfg(all(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    any(test, feature = "test-support", feature = "video")
))]
enum MusicOutput {
    Device(MixerDeviceSink),
    Offline(rodio::mixer::Mixer),
}

#[cfg(all(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    any(test, feature = "test-support", feature = "video")
))]
impl MusicOutput {
    fn newer_generation(&self) -> Option<u64> {
        None
    }

    fn uses_tapped_output(&self) -> bool {
        false
    }

    fn mixer(&self) -> &rodio::mixer::Mixer {
        match self {
            Self::Device(device) => device.mixer(),
            Self::Offline(mixer) => mixer,
        }
    }
}

/// The device-thread end of the Theme stream: rodio pulls the song from it,
/// decoding it as it plays (see [`PreparedTrack`]).
struct MusicStream {
    track: PreparedTrack,
    sample_rate: NonZero<u32>,
    /// Gives the rest of the song back when the stream is dropped before its
    /// end, so a device move carries it over ([`MusicPlayer::move_to`]). A
    /// stopped or replaced song's receiver is already gone and the send fails.
    handback: SyncSender<PreparedTrack>,
}

impl Drop for MusicStream {
    fn drop(&mut self) {
        if self.track.exhausted() {
            return;
        }
        // An empty stand-in allocates nothing.
        let rest = std::mem::replace(
            &mut self.track,
            PreparedTrack::decoded(String::new(), Vec::new(), self.sample_rate.get()),
        );
        let _ = self.handback.try_send(rest);
    }
}

impl Iterator for MusicStream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        self.track.next()
    }
}

impl Source for MusicStream {
    fn current_span_len(&self) -> Option<usize> {
        // rodio 0.22.2 `Source::current_span_len`: `Some(0)` only once no
        // sample remains.
        Some(if self.track.exhausted() {
            0
        } else {
            SPAN_SAMPLES
        })
    }

    fn channels(&self) -> NonZero<u16> {
        STEREO
    }

    fn sample_rate(&self) -> NonZero<u32> {
        self.sample_rate
    }

    /// Unknown before the last block decodes; nothing reads it. The Theme
    /// list shows the WAV header length (`ThemeEntry::duration_seconds`).
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub struct MusicPlayer {
    /// rodio mixer device sink — must be kept alive or all audio stops.
    _device: MusicOutput,
    /// Set by the stream's error callback when the device goes away.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    health: crate::audio::output_health::OutputHealth,
    /// The track was playing on a device that went away and could not be
    /// carried over: it reads as finished.
    track_cut: bool,
    current_player: Option<Player>,
    /// Where the playing song's stream hands back what it has not played.
    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        allow(dead_code, reason = "the browser output never moves")
    )]
    carried: Option<Receiver<PreparedTrack>>,
    volume: f64,
    /// The Theme stream's own `+0x10` interp (`stream+0x14 -> +0x10`), built
    /// by the stream constructor at rate `0x10624D` (1000 ms from full to
    /// silence, `FUN_00407100`, `FUN_004071A0`). One interp carries every
    /// writer: `StreamPlayer__PlayFile` snaps it to full for each new file
    /// (`0x00407E7D`), Theme's fades (`0x004080C0`) and the radar-movie
    /// pre-fade (`0x00408390`) glide it to zero, and hold releases glide it
    /// back (`0x004083D0`). Theme's fade ends when it stops moving
    /// (`0x00720FE1` -> `0x004080D0`).
    own: VolumeInterp,
    focus_output_scale: f64,
    /// The movie hold on this stream: `Audio__HoldAllStreamPlayersAgainstStop
    /// @ 0x00408200` (`+0x88`) with `Audio__PauseAllStreamPlayers @
    /// 0x00408270` (`+0x80`), released by `0x00408230`/`0x004082F0`. Only
    /// the hold pauses the Theme stream, so one flag carries both counts.
    held: bool,
}

/// The client opens the shared tapped output, so the dashboard streams the
/// same mix the player hears (`audio::tap_output`).
#[cfg(all(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    not(any(test, feature = "test-support", feature = "video"))
))]
fn open_music_sink(
    mut health: crate::audio::output_health::OutputHealth,
    device: Option<rodio::cpal::Device>,
    allow_other_device_fallback: bool,
) -> Result<(MusicOutput, crate::audio::output_health::OutputHealth), String> {
    let output = crate::audio::tap_output::SharedOutput::open(
        &mut health,
        device,
        "Music",
        allow_other_device_fallback,
    )
    .ok_or_else(|| "no audio output".to_owned())?;
    Ok((output, health))
}

/// Tests and a capture (`--features video`) keep rodio's own sink.
#[cfg(all(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    any(test, feature = "test-support", feature = "video")
))]
fn open_music_sink(
    health: crate::audio::output_health::OutputHealth,
    device: Option<rodio::cpal::Device>,
    _allow_other_device_fallback: bool,
) -> Result<(MusicOutput, crate::audio::output_health::OutputHealth), rodio::DeviceSinkError> {
    let choice = health.choice();
    let opened_on = health.opened_on().cloned();
    // With no usable device, rodio's own opener tries every other.
    let (mut sink, health) = device
        .ok_or(rodio::DeviceSinkError::NoDevice)
        .and_then(|device| {
            crate::audio::tap_output::open_sink_on_device(
                device,
                choice.clone(),
                opened_on,
                "Music",
            )
        })
        .or_else(|_| {
            DeviceSinkBuilder::open_default_sink().map(|sink| {
                (
                    sink,
                    crate::audio::output_health::OutputHealth::for_opened(choice, None),
                )
            })
        })?;
    // Rodio's drop message can panic when stderr is a closed pipe.
    sink.log_on_drop(false);
    Ok((MusicOutput::Device(sink), health))
}

impl MusicPlayer {
    /// VERA-only: when the device went away, the system default is now
    /// another device or the player picked one, open the device the output
    /// should be on and carry the song over.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn reopen_lost_output(&mut self, now_ms: u64) -> bool {
        #[cfg(any(test, feature = "test-support", feature = "video"))]
        if matches!(self._device, MusicOutput::Offline(_)) {
            return false;
        }
        let choice = self.health.choice();
        let newer = self._device.newer_generation();
        self.reopen_lost_output_with(
            now_ms,
            newer,
            || crate::audio::output_health::target_id(choice.as_ref()),
            |choice, allow_other| {
                let (health, target) =
                    crate::audio::output_health::OutputHealth::for_choice(choice);
                open_music_sink(health, target, allow_other)
            },
        )
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn reopen_lost_output_with<E>(
        &mut self,
        now_ms: u64,
        newer_generation: Option<u64>,
        target_id: impl FnOnce() -> Option<rodio::cpal::DeviceId>,
        open: impl FnOnce(
            Option<rodio::cpal::DeviceId>,
            bool,
        )
            -> Result<(MusicOutput, crate::audio::output_health::OutputHealth), E>,
    ) -> bool {
        if !self
            .health
            .reopen_due_with(now_ms, newer_generation, target_id)
        {
            return false;
        }
        let allow_other = self.health.is_lost();
        let choice = self.health.choice();
        let Ok((device, mut health)) = open(choice, allow_other) else {
            return false;
        };
        health.carry_schedule_from(&self.health, now_ms);
        log::info!("Music output reopened");
        self.move_to(device);
        self.health = health;
        true
    }

    /// Follow a newer live shared output generation installed later in the same
    /// service pass (or a retired shared output) so music does not spend a
    /// frame on a dead mixer. Returns `true` when music reopened.
    pub fn follow_shared_output(&mut self, now_ms: u64) -> bool {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            if self._device.newer_generation().is_some() {
                return self.reopen_lost_output(now_ms);
            }
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let _ = now_ms;
        false
    }

    #[cfg(all(test, tests_audio))]
    fn follow_shared_output_with<E>(
        &mut self,
        now_ms: u64,
        newer_generation: Option<u64>,
        target_id: impl FnOnce() -> Option<rodio::cpal::DeviceId>,
        open: impl FnOnce(
            Option<rodio::cpal::DeviceId>,
            bool,
        )
            -> Result<(MusicOutput, crate::audio::output_health::OutputHealth), E>,
    ) -> bool {
        if newer_generation.is_some() {
            return self.reopen_lost_output_with(now_ms, newer_generation, target_id, open);
        }
        false
    }

    /// The Options pick (`[VERA] AudioOutput=`, blank for the system
    /// default); the output moves at the next service pass.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn set_output_choice(&mut self, choice: Option<rodio::cpal::DeviceId>) {
        self.health.set_choice(choice);
    }
    /// Swap in `device` and go on with the song where it was, paused under a
    /// movie hold as before. Dropping the old stream drops the song's source,
    /// which hands back what it has not played (a few milliseconds the old
    /// device had buffered are skipped). A song that does not come back reads
    /// as finished, so Theme plays on with its next one.
    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        expect(dead_code, reason = "the browser output never moves")
    )]
    fn move_to(&mut self, device: MusicOutput) {
        let old_player = self.current_player.take();
        drop(std::mem::replace(&mut self._device, device));
        // A song the old device had not started pulling waits in this queue.
        let had_song = old_player.is_some();
        drop(old_player);
        if !had_song {
            return;
        }
        match self.carried.take().and_then(|rest| rest.try_recv().ok()) {
            Some(rest) => self.start(rest),
            None => {
                self.current_player = Some(Player::connect_new(self._device.mixer()));
                self.cut_track();
            }
        }
    }

    fn cut_track(&mut self) {
        if let Some(player) = self.current_player.as_ref() {
            player.stop();
            self.track_cut = true;
        }
    }

    /// Create a physical music output on the system default. Theme
    /// construction never depends on this succeeding.
    pub fn new() -> Option<Self> {
        Self::on_output("")
    }

    /// As [`Self::new`], on the device `saved` names (`[VERA] AudioOutput=`,
    /// blank for the system default; the browser build always uses its own).
    pub fn on_output(saved: &str) -> Option<Self> {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (health, target) = crate::audio::output_health::OutputHealth::for_choice(
            crate::audio::output_health::parse_choice(saved),
        );
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let _ = saved;
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (device, health) = open_music_sink(health, target, true)
            .map_err(|error| log::error!("Failed to initialize music audio: {error}"))
            .ok()?;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let device = crate::audio::web_output::WebAudioSink::open()
            .map_err(|error| log::error!("Failed to initialize music audio: {error:?}"))
            .ok()?;
        #[cfg_attr(
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
            expect(unused_mut, reason = "the browser build sets no output health")
        )]
        let mut player = Self::with_output(device);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            player.health = health;
        }
        Some(player)
    }

    fn with_output(device: MusicOutput) -> Self {
        Self {
            _device: device,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            health: Default::default(),
            track_cut: false,
            current_player: None,
            carried: None,
            volume: DEFAULT_SCORE_VOLUME,
            own: VolumeInterp::new(VOLUME_SCALE, 0),
            focus_output_scale: 1.0,
            held: false,
        }
    }

    #[cfg(all(
        any(test, feature = "test-support"),
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
    ))]
    pub fn offline_for_test() -> (Self, rodio::mixer::MixerSource) {
        let (mixer, source) = rodio::mixer::mixer(STEREO, NonZero::new(22_050).unwrap());
        (Self::with_output(MusicOutput::Offline(mixer)), source)
    }

    /// Move the Theme stream to an offline mixer for replay-video capture.
    /// Any song already queued is dropped so the match's own music starts
    /// from its beginning on the recorded timeline.
    #[cfg(all(
        feature = "video",
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
    ))]
    pub fn switch_to_offline(
        &mut self,
        channels: std::num::NonZero<u16>,
        rate: std::num::NonZero<u32>,
    ) -> rodio::mixer::MixerSource {
        let (mixer, source) = rodio::mixer::mixer(channels, rate);
        mixer.add(rodio::source::Zero::new(channels, rate));
        self.current_player = None;
        self.carried = None;
        drop(std::mem::replace(
            &mut self._device,
            MusicOutput::Offline(mixer),
        ));
        source
    }

    pub fn state(&self) -> MusicOutputState {
        if self.held {
            return MusicOutputState::Held;
        }
        match self.current_player.as_ref() {
            Some(player) if player.empty() || self.track_cut => MusicOutputState::Finished,
            Some(_) if self.own.moving() => MusicOutputState::Ramping,
            Some(_) => MusicOutputState::Playing,
            None => MusicOutputState::Idle,
        }
    }

    /// `StreamPlayer__PlayFile @ 0x00407B60`, which does nothing and fails
    /// while the stream is held against stops (`+0x88`).
    pub fn submit(&mut self, prepared: PreparedTrack) -> bool {
        if self.held {
            return false;
        }
        if NonZero::new(prepared.sample_rate).is_none() {
            return false;
        }
        if let Some(player) = self.current_player.take() {
            player.stop();
        }
        // `StreamPlayer__PlayFile`: `SetTargetImmediate(+0x10, 0x4000)`.
        self.own.set_target_immediate(VOLUME_SCALE);
        self.own.tick(0);
        log::info!("Playing prepared music track: {}", prepared.stem);
        self.start(prepared);
        true
    }

    /// Play `track` from where it stands on a fresh player of this output.
    /// When `self.held` is set (moving a held song across devices), pause the
    /// player before appending the source and connecting it to the mixer so no
    /// audio leaks during the swap.
    fn start(&mut self, track: PreparedTrack) {
        let Some(sample_rate) = NonZero::new(track.sample_rate) else {
            return;
        };
        self.track_cut = false;
        let (handback, carried) = std::sync::mpsc::sync_channel(1);
        let (player, output) = Player::new();
        if self.held {
            player.pause();
        }
        player.set_volume(self.effective_volume());
        player.append(MusicStream {
            track,
            sample_rate,
            handback,
        });
        self._device.mixer().add(output);
        self.current_player = Some(player);
        self.carried = Some(carried);
    }

    /// `StreamPlayer__Stop @ 0x00407F40`, a no-op while the stream is held
    /// against stops (`+0x88`).
    pub fn stop(&mut self) {
        if self.held {
            return;
        }
        if let Some(player) = self.current_player.take() {
            player.stop();
        }
        self.carried = None;
    }

    /// Every movie takes the hold (`0x005BF580`, full-screen `0x005BEE0D`)
    /// and its release resumes the paused song where it stopped
    /// (`0x004082F0`): Theme's Stops and PlayFiles in between do nothing.
    pub fn set_movie_hold(&mut self, held: bool) {
        self.held = held;
        if let Some(player) = self.current_player.as_ref() {
            if held {
                player.pause();
            } else {
                player.play();
            }
        }
    }

    /// The music device mixer, shared by streams that must play alongside
    /// the theme output (the shell movie soundtrack).
    pub fn mixer(&self) -> &rodio::mixer::Mixer {
        self._device.mixer()
    }

    pub fn discard_finished(&mut self) {
        if self.state() == MusicOutputState::Finished {
            self.current_player = None;
            self.carried = None;
        }
    }

    pub fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0.0, 1.0);
        self.apply_effective_volume();
    }

    /// Glide the stream's own interp to silence: Theme's fade
    /// (`0x004080C0`) and the radar-movie pre-fade (`0x00408390`).
    pub fn fade_stream_out(&mut self, now_ms: u64) {
        self.own.set_target(0, now_ms);
    }

    /// `StreamPlayers__RestoreVolumeTargets @ 0x004083D0`.
    pub fn restore_stream_volume(&mut self, now_ms: u64) {
        self.own.set_target(VOLUME_SCALE, now_ms);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn stream_volume_target(&self) -> i32 {
        self.own.target_value()
    }

    pub fn tick_stream_volume(&mut self, now_ms: u64) {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let _ = self.reopen_lost_output(now_ms);
        if self.own.tick(now_ms) {
            self.apply_effective_volume();
        }
    }

    /// Whether this player currently rides the shared tapped output rather
    /// than a standalone fallback sink, offline mixer, or browser output.
    pub fn uses_tapped_output(&self) -> bool {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            self._device.uses_tapped_output()
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            false
        }
    }

    /// Gate the primary music output on the application-activation edge.
    ///
    /// gamemd-derived: `WM_ACTIVATEAPP` at `0x007778AC` reaches primary
    /// Stop/restore through `0x00407020`/`0x00407040`; secondary cursors keep
    /// advancing.
    pub fn set_focus_output_active(&mut self, active: bool) {
        let scale = if active { 1.0 } else { 0.0 };
        if self.focus_output_scale == scale {
            return;
        }
        self.focus_output_scale = scale;
        self.apply_effective_volume();
    }

    fn effective_volume(&self) -> f32 {
        effective_music_volume(self.volume, self.own.value(), self.focus_output_scale)
    }

    fn apply_effective_volume(&self) {
        if let Some(player) = self.current_player.as_ref() {
            player.set_volume(self.effective_volume());
        }
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::assets::mix_archive::SharedBytes;

    fn db(amplitude: f32) -> f64 {
        20.0 * f64::from(amplitude).log10()
    }

    /// Default ScoreVolume 0.4 is index 39 of the table at `0x00816380`
    /// (-13.58 dB), not the linear 0.4 (-7.96 dB) of a plain gain.
    #[test]
    fn score_volume_goes_through_the_directsound_table() {
        let default = effective_music_volume(0.4, VOLUME_SCALE, 1.0);
        assert!((db(default) - -13.58).abs() < 0.01, "{}", db(default));
        assert_eq!(effective_music_volume(1.0, VOLUME_SCALE, 1.0), 1.0);
        // The stream's half-way fade joins the linear product before the table.
        let half = effective_music_volume(1.0, VOLUME_SCALE / 2, 1.0);
        assert!((db(half) - -10.0).abs() < 0.01, "{}", db(half));
        assert_eq!(effective_music_volume(0.4, VOLUME_SCALE, 0.0), 0.0);
    }

    /// One `+0x10` interp: a new file starts at full after a radar pre-fade
    /// (`0x00407E7D`), and a Theme fade on it reports `Ramping` until silent.
    #[test]
    fn a_new_file_resets_the_interp_every_fade_shares() {
        let (mut player, _output) = MusicPlayer::offline_for_test();
        player.fade_stream_out(0);
        player.tick_stream_volume(1_001);
        assert_eq!(player.own.value(), 0);
        assert!(player.submit(PreparedTrack::decoded(
            "Silence".into(),
            vec![0.0; 22_050 * 2 * 10],
            22_050,
        )));
        assert_eq!(player.own.value(), VOLUME_SCALE);
        assert_eq!(player.state(), MusicOutputState::Playing);
        player.fade_stream_out(1_001);
        assert_eq!(player.state(), MusicOutputState::Ramping);
        player.tick_stream_volume(1_501);
        assert_eq!(player.own.value(), VOLUME_SCALE / 2);
        player.tick_stream_volume(2_002);
        assert_eq!(player.state(), MusicOutputState::Playing);
    }

    /// A device move (another Windows default, or a lost device) carries the
    /// song over from the sample the old device stopped at, instead of
    /// cutting it and starting Theme's next one.
    #[test]
    fn a_moved_output_goes_on_with_the_song_where_it_was() {
        let (mut player, mut old_output) = MusicPlayer::offline_for_test();
        player.set_volume(1.0);
        let song: Vec<f32> = (1..=4_000).map(|i| i as f32 / 8_192.0).collect();
        assert!(player.submit(PreparedTrack::decoded("Song".into(), song.clone(), 22_050)));
        let heard = old_output
            .by_ref()
            .take(1_000)
            .filter(|sample| *sample != 0.0)
            .count();
        assert!(heard > 0);
        drop(old_output);
        let (mixer, mut new_output) = rodio::mixer::mixer(STEREO, NonZero::new(22_050).unwrap());
        player.move_to(MusicOutput::Offline(mixer));
        assert_eq!(player.state(), MusicOutputState::Playing);
        let resumed = new_output
            .by_ref()
            .take(1_000)
            .find(|sample| *sample != 0.0)
            .expect("the song plays on");
        // rodio's player pulls a few samples ahead of what reaches the mixer
        // output, so the song resumes just past what was heard, not at it.
        let at = song.iter().position(|sample| *sample == resumed);
        assert!(
            at.is_some_and(|at| (heard..heard + 64).contains(&at)),
            "resumed at {at:?}, heard {heard}"
        );
    }

    /// A dead stream never pulls the track's last sample, so the cut itself
    /// must read as the end for Theme to play its next track.
    #[test]
    fn a_track_cut_by_a_lost_device_reads_as_finished_until_the_next_one() {
        let (mut player, _output) = MusicPlayer::offline_for_test();
        let silence = || PreparedTrack::decoded("Silence".into(), vec![0.0; 44_100], 22_050);
        assert!(player.submit(silence()));
        player.cut_track();
        assert_eq!(player.state(), MusicOutputState::Finished);
        assert!(player.submit(silence()));
        assert_eq!(player.state(), MusicOutputState::Playing);
    }

    /// A movie holds the stream (`0x00408200`): Stop (`0x00407F40`) and
    /// PlayFile (`0x00407B60`) do nothing until the release resumes the song.
    #[test]
    fn a_held_stream_refuses_stop_and_play_until_released() {
        let (mut player, _output) = MusicPlayer::offline_for_test();
        let silence = || PreparedTrack::decoded("Silence".into(), vec![0.0; 44_100], 22_050);
        assert!(player.submit(silence()));
        player.set_movie_hold(true);
        assert_eq!(player.state(), MusicOutputState::Held);
        player.stop();
        assert!(!player.submit(silence()));
        player.set_movie_hold(false);
        assert_eq!(player.state(), MusicOutputState::Playing);
    }

    /// `state` reads `Finished` from `Player::empty`, which rodio's `Done`
    /// sets on the pull after a source's last sample. A streamed song must
    /// reach it then, not at a decode boundary before.
    #[test]
    fn a_streamed_song_empties_its_player_after_the_last_sample() {
        // 16-bit stereo PCM over two runs: 4096 bytes, then a two-frame tail.
        let pcm: Vec<u8> = (0..4_104u32).map(|i| (i % 251) as u8).collect();
        let mut file =
            b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x22\x56\0\0\0\0\0\0\x04\0\x10\0data"
                .to_vec();
        file.extend((pcm.len() as u32).to_le_bytes());
        file.extend(&pcm);
        let file = SharedBytes::from(Arc::<[u8]>::from(file));
        let track = PreparedTrack::streamed("Song", &file).expect("PCM song streams");
        let (player, mut output) = Player::new();
        player.append(MusicStream {
            track,
            sample_rate: NonZero::new(22_050).unwrap(),
            handback: std::sync::mpsc::sync_channel(1).0,
        });
        for _ in 0..pcm.len() / 2 {
            assert!(!player.empty());
            output.next();
        }
        assert!(
            !player.empty(),
            "the last sample is out, the end not yet read"
        );
        output.next();
        assert!(player.empty());
    }

    /// Moving a held song across outputs pauses the replacement player before
    /// attaching the stream to the mixer, so zero samples leak while held and
    /// playback resumes from the held spot when the hold releases.
    #[test]
    fn moving_a_held_song_keeps_it_paused_without_leaking_samples() {
        let (mut player, mut old_output) = MusicPlayer::offline_for_test();
        player.set_volume(1.0);
        let song: Vec<f32> = (1..=4_000).map(|i| i as f32 / 8_192.0).collect();
        assert!(player.submit(PreparedTrack::decoded("Song".into(), song.clone(), 22_050)));
        let heard = old_output
            .by_ref()
            .take(500)
            .filter(|sample| *sample != 0.0)
            .count();
        assert!(heard > 0);

        player.set_movie_hold(true);
        assert_eq!(player.state(), MusicOutputState::Held);
        drop(old_output);

        let (mixer, mut new_output) = rodio::mixer::mixer(STEREO, NonZero::new(22_050).unwrap());
        player.move_to(MusicOutput::Offline(mixer));
        assert_eq!(player.state(), MusicOutputState::Held);
        assert!(
            player
                .current_player
                .as_ref()
                .expect("held player preserved")
                .is_paused()
        );
        assert!(
            new_output.by_ref().take(1_000).all(|sample| sample == 0.0),
            "held song must emit only silence while paused after move_to"
        );

        player.set_movie_hold(false);
        assert_eq!(player.state(), MusicOutputState::Playing);
        let resumed = new_output
            .by_ref()
            .take(1_000)
            .find(|sample| *sample != 0.0)
            .expect("song resumes once hold releases");
        let at = song.iter().position(|sample| *sample == resumed);
        assert!(
            at.is_some_and(|at| (heard..heard + 64).contains(&at)),
            "resumed at {at:?}, heard {heard}"
        );
    }

    /// When SFX voluntarily retires the shared tap later in the same tick
    /// (publishing a retirement generation token while marking the old tap
    /// lost), `MusicPlayer` follows immediately even during active `RETRY_MS`
    /// backoff, carries the song over, and backs off cleanly if reopening fails.
    #[test]
    fn follow_shared_output_recovers_same_tick_on_sibling_retirement_and_backs_off_on_failure() {
        let host = rodio::cpal::default_host().id();
        let speakers = rodio::cpal::DeviceId(host, "speakers".into());
        let usb_dac = rodio::cpal::DeviceId(host, "usb-dac".into());

        let (mut player, mut old_output) = MusicPlayer::offline_for_test();
        player.set_volume(1.0);
        let song: Vec<f32> = (1..=4_000).map(|i| i as f32 / 8_192.0).collect();
        assert!(player.submit(PreparedTrack::decoded("Song".into(), song.clone(), 22_050)));
        assert!(old_output.by_ref().take(500).any(|sample| sample != 0.0));

        // Music reopened onto `speakers` at t = 1_000 (so RETRY_MS backoff runs until 3_000).
        let prior =
            crate::audio::output_health::OutputHealth::for_opened(None, Some(speakers.clone()));
        player.health = crate::audio::output_health::OutputHealth::for_opened(None, Some(speakers));
        player.health.carry_schedule_from(&prior, 1_000);

        // At t = 1_200 (inside RETRY_MS backoff), SFX retires the shared tap
        // onto `usb_dac`, marking the old shared stream lost and publishing
        // retirement token 2.
        player.health.mark_lost();
        drop(old_output);
        let (new_mixer, mut new_output) =
            rodio::mixer::mixer(STEREO, NonZero::new(22_050).unwrap());
        let mut opens = 0usize;
        let moved = player.follow_shared_output_with(
            1_200,
            Some(2),
            || Some(usb_dac.clone()),
            |choice, allow_other| {
                opens += 1;
                assert!(allow_other);
                Ok::<_, ()>((
                    MusicOutput::Offline(new_mixer),
                    crate::audio::output_health::OutputHealth::for_opened(
                        choice,
                        Some(usb_dac.clone()),
                    ),
                ))
            },
        );
        assert!(
            moved,
            "Music must follow a sibling tap retirement on the same tick"
        );
        assert_eq!(opens, 1);
        assert_eq!(player.state(), MusicOutputState::Playing);
        assert!(new_output.by_ref().take(1_000).any(|sample| sample != 0.0));

        // If a later retirement token fails to open, Music tries once and then
        // backs off instead of thrashing on the next tick.
        player.health.mark_lost();
        let mut failed_opens = 0usize;
        let retry1 = player.follow_shared_output_with(
            1_300,
            Some(3),
            || Some(usb_dac.clone()),
            |_, _| {
                failed_opens += 1;
                Err::<(MusicOutput, crate::audio::output_health::OutputHealth), _>("busy")
            },
        );
        assert!(!retry1);
        assert_eq!(failed_opens, 1);

        let retry2 = player.follow_shared_output_with(
            1_316,
            Some(3),
            || Some(usb_dac.clone()),
            |_, _| {
                failed_opens += 1;
                Err::<(MusicOutput, crate::audio::output_health::OutputHealth), _>("busy")
            },
        );
        assert!(!retry2);
        assert_eq!(
            failed_opens, 1,
            "failed follow must respect RETRY_MS backoff"
        );
    }
}
