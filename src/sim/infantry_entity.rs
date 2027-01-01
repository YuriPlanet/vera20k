//! The GameEntity methods of `infantry`.

use super::GameEntity;
use crate::sim::infantry_state::WebTimer;

impl GameEntity {
    /// The web timer's remainder at `frame`, the value Firestorm 2.0 inlines
    /// at every reader of InfantryClass `+0x370`; 0 for a man never webbed
    /// and for every other object.
    pub fn web_remaining(&self, frame: i32) -> i32 {
        if !self
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.webbed())
        {
            return 0;
        }
        self.seldom.web.expires().wrapping_sub(frame).max(0)
    }

    /// Whether an infantryman's web timer still runs at `frame`.
    pub fn is_webbed(&self, frame: i32) -> bool {
        self.web_remaining(frame) > 0
    }

    /// Firestorm 2.0's fresh-web test, inlined in `Evaluate_Object`
    /// (`0x0062D583..0x0062D5B6`) and `UnitClass::Firing_AI`
    /// (`0x0064E81D..0x0064E851`): more is left of the web than a quarter of
    /// the attacker's warhead `WebDuration=` (signed, toward zero).
    pub fn web_outlasts_quarter(&self, frame: i32, web_duration: i32) -> bool {
        self.web_remaining(frame) > web_duration / 4
    }

    /// The frame the web runs out (0 before any web), for the world hash.
    pub fn web_end(&self) -> i32 {
        self.seldom.web.expires()
    }

    /// Firestorm 2.0 `InfantryClass::Take_Damage` `0x004D2420..0x004D2476`:
    /// a new web of `duration` frames restarts an infantryman's timer only
    /// when the current remainder is not longer (`rem <= new`); otherwise
    /// the old one is kept.
    pub fn renew_web(&mut self, frame: i32, duration: i32) {
        if self.infantry.is_none() || self.web_remaining(frame) > duration {
            return;
        }
        self.seldom.web = WebTimer::until(frame.wrapping_add(duration));
        if let Some(infantry) = self.infantry.as_mut() {
            infantry.web();
        }
    }
}
