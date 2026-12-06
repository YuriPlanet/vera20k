//! Shared Options audio setters: native5FA4A0/5FA510/5FA590.
//! D5 previews and active B8 use profile -> output -> optional beep ordering.

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::ui_sound::{UiSound, UiSounds};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioVolume {
    Score,
    Sound,
    Voice,
}

/// A live volume event requires the common audio gate; the Sound and Voice
/// previews then put their GenericBeep in `sounds`, for the caller to play
/// right after. Accepted Back setters are [`set_volume`]: unconditional and
/// cue-silent (55FAA0 and6B68C3..6B69B5).
pub(crate) fn apply_volume(
    audio: &mut AppAudioRuntime,
    sounds: &mut UiSounds,
    settings: &mut RetailOptionsProfile,
    channel: AudioVolume,
    volume: f32,
) {
    if !audio.launcher_audio_available() {
        return;
    }
    set_volume(audio, settings, channel, volume);
    let beep = match channel {
        AudioVolume::Score => None,
        AudioVolume::Sound => Some(1.0),
        AudioVolume::Voice => Some(volume),
    };
    if let Some(local_multiplier) = beep {
        sounds.push(UiSound::GenericBeep(local_multiplier));
    }
}

/// Store a channel's volume in the profile, then set its output from it.
pub(crate) fn set_volume(
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
    channel: AudioVolume,
    volume: f32,
) {
    let stored = settings.store_volume(channel, volume);
    match channel {
        // The preceding store owns the upper-only clamp for both consumers.
        AudioVolume::Score => audio.set_score_volume(stored),
        AudioVolume::Sound => audio.set_sound_volume(f64::from(stored)),
        AudioVolume::Voice => audio.set_voice_volume(f64::from(stored)),
    }
}
