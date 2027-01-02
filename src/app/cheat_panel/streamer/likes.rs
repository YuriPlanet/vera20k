//! A single optional shared goal in the Custom pack. Likes never occupy
//! gift inbox slots, and only one earned reward can wait for its cooldown.
use super::{Duration, GAP, Instant, MAX_DELAY, Spawn, Streamer};
use crate::i18n::tr_fill;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::app::cheat_panel) struct LikeRule {
    pub every: u32,
    pub cooldown: u16,
}

impl LikeRule {
    pub fn valid(self) -> bool {
        (1..=999_999).contains(&self.every) && (1..=300).contains(&self.cooldown)
    }

    pub fn label(self) -> String {
        tr_fill("VERA:StreamLikes", &[("n", &self.every)])
    }
}

#[derive(Default)]
pub(super) struct Meter {
    progress: u32,
    earned: u32,
    next: Option<Instant>,
}

impl Streamer {
    pub(super) fn like_rule(&self) -> Option<(&super::Preset, LikeRule)> {
        self.active_rows().iter().find_map(|p| Some((p, p.likes?)))
    }

    pub fn like_progress(&self) -> Option<String> {
        let (_, rule) = self.like_rule()?;
        let n = if self.likes.earned > 0 {
            rule.every
        } else {
            self.likes.progress
        };
        Some(tr_fill(
            "VERA:StreamLikes",
            &[("n", &format!("{n}/{}", rule.every))],
        ))
    }

    pub(super) fn add_likes(&mut self, count: u32, received: Instant, now: Instant) {
        let Some((_, rule)) = self.like_rule() else {
            return;
        };
        if now.saturating_duration_since(received) > MAX_DELAY {
            return;
        }
        let total = u64::from(self.likes.progress) + u64::from(count);
        let every = u64::from(rule.every);
        self.likes.progress = (total % every) as u32;
        self.likes.earned = self.likes.earned.saturating_add((total / every) as u32);
    }

    // Process at most one reward after normal gifts have had first choice
    // of this slot. Only then apply the one-waiting-reward limit, so that a
    // batch spanning two goals can earn one now and one after the cooldown.
    pub(super) fn poll_likes(&mut self, now: Instant) -> Option<Spawn> {
        if self.likes.earned == 0 {
            return None;
        }
        let (preset, rule) = self.like_rule()?;
        let can_send = self.next_spawn.is_none_or(|t| t <= now)
            && self.likes.next.is_none_or(|t| t <= now)
            && !self.cooling(preset.effect, now);
        let order = can_send.then(|| self.order(preset, 1)).flatten();
        if can_send {
            self.likes.earned -= 1;
            self.likes.next = Some(now + Duration::from_secs(rule.cooldown.into()));
            if order.is_none() {
                self.notice(rule.label(), super::tr("VERA:StreamNoPlayer"), false);
            } else {
                self.next_spawn = Some(now + GAP);
            }
        }
        if self.likes.earned > 1 {
            self.dropped = self.dropped.saturating_add(self.likes.earned - 1);
            self.likes.earned = 1;
        }
        order
    }

    pub(super) fn clear_like_queue(&mut self) {
        self.likes.earned = 0;
    }

    pub(super) fn like_waiting(&self) -> bool {
        self.likes.earned > 0
    }
}
