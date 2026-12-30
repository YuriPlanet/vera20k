//! A local two-seat audience match. Chat selects a seat, gifts use the
//! selection at receipt, and the regular waves are identical for both sides.
use super::{CheatPanelAction, CheatPanelState, Effect, Mode, Spawn, Streamer, feed};
use crate::i18n::{tr, tr_fill};
use std::collections::HashMap;

const MAX_VIEWERS: usize = 8192;
const WAVE_TICKS: u64 = 450;

#[derive(Default)]
pub(in crate::app::cheat_panel) struct Audience {
    seats: HashMap<u64, u8>,
    counts: [usize; 2],
    tiebreak: u8,
    next_wave: Option<u64>,
    wave: usize,
    pub wins: [u32; 2],
}

impl Audience {
    /// Return true only on the first choice in the series. Switching teams is
    /// free but cannot mint extra join rewards.
    pub(super) fn choose(&mut self, viewer: u64, seat: u8) -> bool {
        if let Some(previous) = self.seats.get_mut(&viewer) {
            if *previous != seat {
                self.counts[*previous as usize] -= 1;
                self.counts[seat as usize] += 1;
                *previous = seat;
            }
            return false;
        }
        if self.seats.len() == MAX_VIEWERS {
            return false;
        }
        self.seats.insert(viewer, seat);
        self.counts[seat as usize] += 1;
        true
    }

    pub(super) fn seat(&mut self, viewer: Option<u64>) -> usize {
        if let Some(id) = viewer
            && let Some(&seat) = self.seats.get(&id)
        {
            return seat as usize;
        }
        let seat = if self.counts[0] == self.counts[1] || viewer.is_none() {
            let seat = self.tiebreak;
            self.tiebreak ^= 1;
            seat
        } else {
            u8::from(self.counts[0] > self.counts[1])
        };
        if let Some(id) = viewer {
            self.choose(id, seat);
        }
        seat as usize
    }

    fn wave_due(&mut self, tick: u64) -> bool {
        // No catching up a backlog after loading or resuming.
        if tick < *self.next_wave.get_or_insert(tick.saturating_add(45)) {
            return false;
        }
        self.next_wave = Some(tick.saturating_add(WAVE_TICKS));
        self.wave += 1;
        true
    }

    pub fn score(&self) -> String {
        tr_fill(
            "VERA:StreamScore",
            &[
                (
                    "round",
                    &(self.wins[0].saturating_add(self.wins[1]).saturating_add(1)),
                ),
                ("a", &self.wins[0]),
                ("b", &self.wins[1]),
                ("one", &self.counts[0]),
                ("two", &self.counts[1]),
            ],
        )
    }
}

impl Streamer {
    pub fn rival(&self) -> Option<&str> {
        self.players.first().map(String::as_str)
    }

    fn audience_order(&self, seat: usize, unit: &str, count: u16, wave: bool) -> Option<Spawn> {
        let rival = self.rival()?.to_owned();
        Some(Spawn {
            gift: if wave {
                String::new()
            } else {
                tr("VERA:StreamJoined")
            },
            effect: Effect::Units,
            player: seat,
            target_house: (seat == 1).then(|| rival.clone()),
            rival: Some(rival),
            waypoint: None,
            unit: unit.to_owned(),
            count,
            wave,
            test: false,
        })
    }

    pub(super) fn join(&mut self, viewer: u64, seat: u8) -> Option<Spawn> {
        if self.mode != Mode::Audience || !self.audience.choose(viewer, seat) {
            return None;
        }
        self.audience_order(seat as usize, "E1", 1, false)
    }

    pub(super) fn team_order(&mut self, spawn: &mut Spawn, viewer: Option<u64>) {
        let seat = self.audience.seat(viewer);
        spawn.player = seat;
        spawn.rival = self.rival().map(str::to_owned);
        spawn.target_house = if seat == 1 { spawn.rival.clone() } else { None };
    }
}

/// The sole state allowed to cross a natural round boundary. A pending
/// rematch never carries a pending order or an alternate socket address.
pub struct Rematch {
    feed: feed::Feed,
    audience: Audience,
    hidden: bool,
    show_window: bool,
}

impl Rematch {
    pub fn connected(&self) -> bool {
        self.feed
            .lock()
            .is_ok_and(|inbox| inbox.connected && !inbox.closed)
    }

    pub fn record_win(&mut self, local_won: bool) {
        let wins = &mut self.audience.wins[usize::from(!local_won)];
        *wins = wins.saturating_add(1);
        self.audience.next_wave = None;
        self.audience.wave = 0;
    }
}

impl CheatPanelState {
    pub fn set_audience_match(&mut self, fresh: bool, enemies: impl FnOnce(&str) -> bool) {
        let stream = &mut self.data.streamer;
        let allowed = fresh && stream.players.len() == 1 && stream.rival().is_some_and(enemies);
        if stream.duel != allowed {
            stream.duel = allowed;
            stream.guide_dirty = true;
            self.data.touch();
        }
    }

    pub fn audience_waves(&mut self, tick: u64) {
        let s = &mut self.data.streamer;
        if !s.live
            || s.mode != Mode::Audience
            || !s.connected
            || s.game_paused
            || s.paused
            || !s.opponent_ready
            || !s.audience.wave_due(tick)
        {
            return;
        }
        // Equal pressure even on a quiet stream. An occasional air wave
        // can cross water, and the normal unit rules still own pathfinding.
        let (unit, count) = if s.audience.wave.is_multiple_of(3)
            && self
                .data
                .catalog
                .iter()
                .any(|u| u.id.eq_ignore_ascii_case("ZEP"))
        {
            ("ZEP", 1)
        } else if self
            .data
            .catalog
            .iter()
            .any(|u| u.id.eq_ignore_ascii_case("HTNK"))
        {
            ("HTNK", 2)
        } else {
            ("E1", 4)
        };
        for seat in [0, 1] {
            if let Some(order) = s.audience_order(seat, unit, count, true) {
                self.data
                    .pending_actions
                    .push(CheatPanelAction::StreamSpawn(order));
            }
        }
    }

    /// The final frame may already have invalidated the local trainer seat
    /// before the victory banner is ready. Freeze the socket in that case.
    pub fn freeze_audience(&mut self) {
        let s = &mut self.data.streamer;
        if s.mode != Mode::Audience || !s.live || !s.connected || s.paused || !s.duel {
            return;
        }
        let audience = std::mem::take(&mut s.audience);
        s.stop();
        if let Some(feed) = s.feed.take() {
            self.ending_audience = Some(Rematch {
                feed,
                audience,
                hidden: s.guide.hidden,
                show_window: s.dashboard.open,
            });
        }
    }

    pub fn take_audience(&mut self) -> Option<Rematch> {
        self.freeze_audience();
        self.ending_audience.take().filter(Rematch::connected)
    }

    pub fn resume_audience(&mut self, continuation: Rematch) {
        if !self.gifts_enabled() || !continuation.connected() {
            return;
        }
        let s = &mut self.data.streamer;
        if !s.initialized || !s.duel {
            return;
        }
        s.select_mode(Mode::Audience);
        self.data.update_guide();
        let s = &mut self.data.streamer;
        if s.guide.lines.is_empty() || !s.opponent_ready {
            return;
        }
        s.feed = Some(continuation.feed);
        s.connected = true;
        s.audience = continuation.audience;
        s.guide.hidden = continuation.hidden;
        s.dashboard.request_open = continuation.show_window;
        s.live = true;
        s.flush(s.game_paused);
        self.data.touch();
    }
}
