//! Per-match audio state (F11 `MatchAudioState`): the app-side sound event
//! queue.
//!
//! Everything here is scoped to one match and must reset when a new match
//! installs. The EVA state predicates (funds nag, low power, unit lost,
//! under-attack cadence) are sim-owned (`sim::house_eva`, the combat death
//! and damage sites); this owner only carries their events to the player.
//! Process/device-wide audio (players, registries, volumes) stays outside
//! this owner, in `AppAudioRuntime`. `match_runtime::sound_dispatch` interprets
//! ordered simulation events into this queue for the local listener.

use std::collections::VecDeque;

use crate::audio::events::SoundEventQueue;
use crate::sim::intern::InternedId;
use crate::sim::world::SimSoundEvent;
use crate::util::fixed_math::SimFixed;

/// Rolling window for EVA Notification Compensation audio throttling.
pub const EVA_NOTIFICATION_WINDOW_MS: u64 = 10_000;
/// Short burst window within [`EVA_NOTIFICATION_WINDOW_MS`].
pub const EVA_NOTIFICATION_BURST_WINDOW_MS: u64 = 1_000;

/// Per-match audio-only throttle for EVA Notification Compensation.
///
/// Presentation-only: drops excess EVA audio events without queuing or
/// delaying them, while radar pings and text rows stay untouched.
#[derive(Debug, Default)]
pub struct EvaNotificationThrottle {
    setting: u8,
    admitted: VecDeque<u64>,
}

impl EvaNotificationThrottle {
    pub fn reset(&mut self) {
        self.admitted.clear();
    }

    pub fn set_setting(&mut self, setting: u8) {
        let clamped = setting.min(3);
        if self.setting != clamped {
            self.setting = clamped;
            self.admitted.clear();
        }
    }

    /// Admit one EVA audio notification group at `now_ms`, or drop it when
    /// the rolling 10 s budget or 1 s burst cap is exhausted.
    pub fn admit(&mut self, now_ms: u64) -> bool {
        let (budget, burst) = match self.setting {
            0 => return true,
            1 => (4, 2),
            2 => (2, 2),
            _ => (1, 1),
        };
        self.admitted
            .retain(|&t| now_ms.saturating_sub(t) < EVA_NOTIFICATION_WINDOW_MS);
        if self.admitted.len() >= budget {
            return false;
        }
        let recent = self
            .admitted
            .iter()
            .filter(|&&t| now_ms.saturating_sub(t) < EVA_NOTIFICATION_BURST_WINDOW_MS)
            .count();
        if recent >= burst {
            return false;
        }
        self.admitted.push_back(now_ms);
        true
    }
}

#[derive(Default)]
pub struct MatchAudioState {
    /// Sim/app sound events queued for playback this frame.
    sound_events: SoundEventQueue,
    /// Sounds the player's own automatic orders cause and this game skips.
    quiet: QuietSounds,
    /// Per-match EVA audio notification throttle.
    eva_throttle: EvaNotificationThrottle,
    /// Presentation wall clock for the current frame.
    eva_now_ms: u64,
}

impl MatchAudioState {
    /// Reset every per-match latch and drop queued events. Called when a new
    /// match installs and when the player leaves a match for the shell.
    pub fn reset_for_new_match(&mut self) {
        *self = Self::default();
    }

    pub fn sound_events(&self) -> &SoundEventQueue {
        &self.sound_events
    }

    pub fn sound_events_mut(&mut self) -> &mut SoundEventQueue {
        &mut self.sound_events
    }

    pub fn quiet(&self) -> &QuietSounds {
        &self.quiet
    }

    pub fn quiet_mut(&mut self) -> &mut QuietSounds {
        &mut self.quiet
    }

    pub fn parts_mut(&mut self) -> (&mut SoundEventQueue, &mut QuietSounds) {
        (&mut self.sound_events, &mut self.quiet)
    }

    /// Refresh the per-match EVA audio compensation level and frame clock.
    pub fn begin_frame_eva_audio(&mut self, setting: u8, now_ms: u64) {
        self.eva_now_ms = now_ms;
        self.eva_throttle.set_setting(setting);
    }

    pub fn dispatch_parts_mut(
        &mut self,
    ) -> (
        &mut SoundEventQueue,
        &mut QuietSounds,
        Option<(&mut EvaNotificationThrottle, u64)>,
    ) {
        (
            &mut self.sound_events,
            &mut self.quiet,
            Some((&mut self.eva_throttle, self.eva_now_ms)),
        )
    }

    /// Queue a local client EVA announcement for this match.
    pub fn push_local_eva(&mut self, event: &str) {
        if !self.eva_throttle.admit(self.eva_now_ms) {
            return;
        }
        self.sound_events
            .push(crate::audio::events::GameSoundEvent::Eva {
                event: event.to_string(),
                type_override: None,
            });
    }
}

/// One simulation sound fact this game expects and skips.
#[derive(Debug, Clone, PartialEq)]
pub enum QuietSound {
    /// [`SimSoundEvent::Repairing`] of this House and building type.
    Repairing {
        owner: InternedId,
        type_id: InternedId,
    },
    /// [`SimSoundEvent::VocAt`] of this sound at this spot.
    VocAt {
        sound_id: crate::rules::ruleset::SoundName,
        rx: u16,
        ry: u16,
        sub_x: SimFixed,
        sub_y: SimFixed,
    },
    /// [`SimSoundEvent::HouseEva`] of this line for this House.
    HouseEva {
        owner: InternedId,
        event: &'static str,
    },
}

impl QuietSound {
    fn matches(&self, event: &SimSoundEvent) -> bool {
        match (self, event) {
            (
                Self::Repairing { owner, type_id },
                SimSoundEvent::Repairing {
                    owner: event_owner,
                    type_id: event_type,
                },
            ) => owner == event_owner && type_id == event_type,
            (
                Self::VocAt {
                    sound_id,
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                },
                SimSoundEvent::VocAt {
                    sound_id: event_sound,
                    rx: event_rx,
                    ry: event_ry,
                    sub_x: event_sub_x,
                    sub_y: event_sub_y,
                    ..
                },
            ) => {
                sound_id == event_sound
                    && (rx, ry, sub_x, sub_y) == (event_rx, event_ry, event_sub_x, event_sub_y)
            }
            (
                Self::HouseEva { owner, event },
                SimSoundEvent::HouseEva {
                    owner: event_owner,
                    event: event_line,
                },
            ) => owner == event_owner && event == event_line,
            _ => false,
        }
    }
}

/// The sounds the player's own automatic orders will cause and this game
/// skips: VERA Auto Repair's starts (`app::input::auto_repair`), which play
/// like a wrench click otherwise, and primary rotation's turns
/// (`app::input::primary_rotation`), which would each say "Primary building
/// selected". Each entry keeps one matching fact out of
/// `match_runtime::sound_dispatch` and lapses after its last frame if none
/// came. Presentation only: the simulation, replays and other players' games
/// still have every fact.
#[derive(Debug, Default)]
pub struct QuietSounds {
    /// Each expected fact and the last frame it may come in.
    expected: Vec<(QuietSound, u64)>,
}

impl QuietSounds {
    /// Skip the next `sound` that comes by frame `until`; `now` is the
    /// current frame, before which lapsed entries are dropped.
    pub fn expect(&mut self, sound: QuietSound, now: u64, until: u64) {
        self.expected.retain(|&(_, last)| last >= now);
        self.expected.push((sound, until));
    }

    /// Whether this game plays `event` at frame `now`: not when an entry
    /// expects it, and that entry is then spent.
    pub fn admit(&mut self, event: &SimSoundEvent, now: u64) -> bool {
        if self.expected.is_empty() {
            return true;
        }
        let Some(at) = self
            .expected
            .iter()
            .position(|(sound, last)| *last >= now && sound.matches(event))
        else {
            return true;
        };
        self.expected.remove(at);
        false
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::{EvaNotificationThrottle, MatchAudioState, QuietSound, QuietSounds};
    use crate::audio::events::GameSoundEvent;
    use crate::sim::intern::InternedId;
    use crate::sim::world::SimSoundEvent;

    /// F11: the new-match reset drops the queued sound events (previously
    /// surviving teardown undrained).
    #[test]
    fn new_match_reset_clears_queued_events() {
        let mut audio = MatchAudioState::default();
        audio
            .sound_events
            .push(crate::audio::events::GameSoundEvent::UiSound {
                sound_id: crate::rules::ruleset::SoundName::Unlisted("leftover".into()),
            });

        audio.reset_for_new_match();

        assert!(
            audio.sound_events.drain().is_empty(),
            "queued events dropped"
        );
    }

    /// An entry skips one matching fact; a second one, another building
    /// type and a fact after the entry's last frame are all heard.
    #[test]
    fn a_quiet_entry_skips_one_matching_sound_until_its_last_frame() {
        let (owner, power, barracks) = (
            InternedId::from_index(0),
            InternedId::from_index(1),
            InternedId::from_index(2),
        );
        let repairing = |type_id| SimSoundEvent::Repairing { owner, type_id };
        let mut quiet = QuietSounds::default();
        quiet.expect(
            QuietSound::Repairing {
                owner,
                type_id: power,
            },
            10,
            100,
        );
        assert!(quiet.admit(&repairing(barracks), 11));
        assert!(!quiet.admit(&repairing(power), 11));
        assert!(quiet.admit(&repairing(power), 11));

        quiet.expect(
            QuietSound::Repairing {
                owner,
                type_id: power,
            },
            20,
            100,
        );
        assert!(quiet.admit(&repairing(power), 101));
    }

    #[test]
    fn eva_throttle_levels_match_rolling_window_and_burst() {
        let mut off = EvaNotificationThrottle::default();
        for _ in 0..10 {
            assert!(off.admit(0), "Off always admits");
        }

        let mut low = EvaNotificationThrottle::default();
        low.set_setting(1);
        assert!(low.admit(0));
        assert!(low.admit(0));
        assert!(!low.admit(0), "Low burst cap is 2 per 1000 ms");
        assert!(low.admit(1_000));
        assert!(low.admit(1_000));
        assert!(!low.admit(1_000), "Low rolling budget is 4 per 10000 ms");
        assert!(!low.admit(9_999));
        assert!(low.admit(10_000), "window rolls forward at 10000 ms");

        let mut med = EvaNotificationThrottle::default();
        med.set_setting(2);
        assert!(med.admit(0));
        assert!(med.admit(0));
        assert!(!med.admit(0), "Medium budget is 2 per 10000 ms");
        assert!(!med.admit(5_000));
        assert!(med.admit(10_000));

        let mut high = EvaNotificationThrottle::default();
        high.set_setting(3);
        assert!(high.admit(0));
        assert!(!high.admit(0), "High budget is 1 per 10000 ms");
        assert!(!high.admit(9_999));
        assert!(high.admit(10_000));

        // Changing setting clears prior throttle history.
        high.set_setting(2);
        assert!(high.admit(10_000));
        assert!(high.admit(10_000));
        assert!(!high.admit(10_000));
    }

    #[test]
    fn local_eva_push_respects_compensation_and_new_match_reset() {
        let mut audio = MatchAudioState::default();
        audio.begin_frame_eva_audio(3, 0);
        audio.push_local_eva("EVA_Building");
        audio.push_local_eva("EVA_OnHold");
        let events = audio.sound_events_mut().drain();
        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0],
            GameSoundEvent::Eva { event, .. } if event == "EVA_Building"
        ));

        audio.reset_for_new_match();
        audio.push_local_eva("EVA_Building");
        audio.push_local_eva("EVA_OnHold");
        assert_eq!(audio.sound_events_mut().drain().len(), 2);
    }
}
