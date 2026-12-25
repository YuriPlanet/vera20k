//! Screen-space transport for an installed replay. Drag only previews a
//! position. The release submits one seek against the immutable input log.

use super::{MatchDiagnosticsState, ReplayPlaybackState};
use crate::sim::runtime::SimRuntime;

#[derive(Default)]
pub(super) struct Controls {
    pub(super) controllers: Vec<(String, String)>,
    pub(super) paused: bool,
    pub(super) drag: Option<usize>,
    /// The bar took the left button's press, so its release belongs here too.
    pub(super) held: bool,
    pub(super) error: Option<String>,
}

/// What the bar does with one pointer event.
#[derive(Debug, PartialEq, Eq)]
enum BarInput {
    /// Not the bar's: the battlefield gets it.
    Pass,
    Take,
    Press,
    Seek,
}

impl Controls {
    /// `press` is the left button's edge, or `None` for a move.
    fn route(&mut self, inside: bool, index: usize, press: Option<bool>) -> BarInput {
        match press {
            // A press on the battlefield can end over the bar; its release
            // must still reach the battlefield.
            Some(false) => match (std::mem::take(&mut self.held), self.drag.take()) {
                (_, Some(_)) => BarInput::Seek,
                (true, None) => BarInput::Take,
                (false, None) => BarInput::Pass,
            },
            _ if self.drag.is_some() => {
                self.drag = Some(index);
                BarInput::Take
            }
            _ if !inside => {
                // A press here means that the bar's release got lost.
                if press.is_some() {
                    self.held = false;
                }
                BarInput::Pass
            }
            Some(true) => {
                self.held = true;
                BarInput::Press
            }
            None => BarInput::Take,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReplayTime {
    pub position: usize,
    pub shown: usize,
    pub total: usize,
    pub rate: usize,
    pub paused: bool,
    pub seeking: bool,
    pub dragging: bool,
    pub can_seek: bool,
    pub failed: bool,
}

impl ReplayTime {
    pub fn clock(&self, index: usize) -> String {
        let seconds = index / self.rate.max(1);
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayButton {
    PlayPause,
    Back,
    Forward,
    Start,
    End,
    Previous,
    Next,
    Seek(usize),
}

#[derive(Clone, Copy)]
pub struct ReplayBar {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl ReplayBar {
    pub fn new((x, y, width, height): (u32, u32, u32, u32), font_height: i32) -> Option<Self> {
        let width = i32::try_from(width).ok()?;
        let height = i32::try_from(height).ok()?;
        let w = (width - 36).min(820);
        let h = (font_height + 12).max(26) + 18;
        if w < 292 || height < h + 42 {
            return None;
        }
        Some(Self {
            left: x as i32 + (width - w) / 2,
            top: y as i32 + height - h - 21,
            width: w,
            height: h,
        })
    }

    pub fn x_at(self, index: usize, total: usize) -> i32 {
        self.left
            + 10
            + ((self.width - 20) as u64 * index.min(total) as u64 / total.max(1) as u64) as i32
    }

    fn index(self, x: i32, total: usize) -> usize {
        let span = (self.width - 20) as u64;
        let offset = x.saturating_sub(self.left + 10).clamp(0, self.width - 20) as u64;
        ((offset * total as u64 + span / 2) / span) as usize
    }

    /// Round the minute marker back to its exact recording boundary.
    /// Otherwise pixel quantization can land just before the marker and
    /// force a needless minute of simulation.
    fn pointer_index(self, x: i32, time: ReplayTime) -> usize {
        let record = self.index(x, time.total);
        let interval = time.rate.max(1) * 60;
        let minute = (record + interval / 2) / interval * interval;
        if minute > 0
            && minute < time.total
            && record < time.total
            && self.x_at(minute, time.total).abs_diff(x) <= 1
            && self.x_at(interval, time.total) - self.left - 10 >= 6
        {
            minute
        } else {
            record
        }
    }

    fn contains(self, x: i32, y: i32) -> bool {
        (self.left..self.left + self.width).contains(&x)
            && (self.top..self.top + self.height).contains(&y)
    }

    pub fn buttons(self) -> [(i32, i32, ReplayButton); 3] {
        [
            (self.left + 5, 62, ReplayButton::PlayPause),
            (self.left + 70, 43, ReplayButton::Back),
            (self.left + 116, 43, ReplayButton::Forward),
        ]
    }
}

impl MatchDiagnosticsState {
    pub fn controller_label(&self, house: &str) -> Option<&str> {
        self.controls
            .controllers
            .iter()
            .find(|(name, _)| name == house)
            .map(|(_, label)| label.as_str())
    }

    pub fn controller_names(&self) -> &[(String, String)] {
        &self.controls.controllers
    }

    pub fn replay_time(&self) -> Option<ReplayTime> {
        let Some(ReplayPlaybackState::Playing(playback)) = &self.replay_playback else {
            return None;
        };
        if self.replay_capture_output.is_some() || playback.failure().is_some() {
            return None;
        }
        let pending = playback.seek_progress();
        let position = pending.map_or(playback.position(), |p| p.current);
        Some(ReplayTime {
            position,
            shown: self
                .controls
                .drag
                .or_else(|| pending.map(|p| p.target))
                .unwrap_or(position),
            total: playback.duration_frames(),
            rate: playback.tick_hz() as usize,
            paused: self.controls.paused || playback.is_finished() && pending.is_none(),
            seeking: pending.is_some(),
            dragging: self.controls.drag.is_some(),
            can_seek: playback.cache_stats().is_some(),
            failed: self.controls.error.is_some(),
        })
    }

    pub fn replay_button(&mut self, button: ReplayButton) -> bool {
        let Some(time) = self.replay_time() else {
            return false;
        };
        let Some(ReplayPlaybackState::Playing(playback)) = &mut self.replay_playback else {
            return false;
        };
        if !time.can_seek && (button != ReplayButton::PlayPause || playback.is_finished()) {
            return true;
        }
        self.controls.error = None;
        self.controls.drag = None;
        let goal = match button {
            ReplayButton::PlayPause if playback.is_finished() && !time.seeking => {
                self.controls.paused = false;
                0
            }
            ReplayButton::PlayPause => {
                self.controls.paused = !self.controls.paused;
                return true;
            }
            ReplayButton::Back => time.shown.saturating_sub(time.rate * 60),
            ReplayButton::Forward => time.shown.saturating_add(time.rate * 60),
            ReplayButton::Start => 0,
            ReplayButton::End => time.total,
            ReplayButton::Previous => {
                self.controls.paused = true;
                time.shown.saturating_sub(1)
            }
            ReplayButton::Next => {
                self.controls.paused = true;
                time.shown.saturating_add(1)
            }
            ReplayButton::Seek(target) => target,
        };
        if let Err(error) = playback.request_seek(goal) {
            self.controls.error = Some(error.to_string());
        }
        true
    }

    pub fn replay_pointer(&mut self, bar: ReplayBar, pos: (f32, f32), press: Option<bool>) -> bool {
        let Some(time) = self.replay_time() else {
            return false;
        };
        let (x, y) = (pos.0 as i32, pos.1 as i32);
        let index = bar.pointer_index(x, time);
        match self.controls.route(bar.contains(x, y), index, press) {
            BarInput::Pass => false,
            BarInput::Take => true,
            BarInput::Seek => self.replay_button(ReplayButton::Seek(index)),
            BarInput::Press => {
                if y >= bar.top + bar.height - 19 && time.can_seek {
                    self.controls.drag = Some(index);
                } else if let Some((_, _, button)) = bar
                    .buttons()
                    .into_iter()
                    .find(|&(left, width, _)| (left..left + width).contains(&x))
                {
                    return self.replay_button(button);
                }
                true
            }
        }
    }

    pub fn cancel_replay_drag(&mut self) {
        self.controls.drag = None;
        self.controls.held = false;
    }

    pub fn pump_replay_seek(&mut self, now: &SimRuntime) -> Option<SimRuntime> {
        let Some(ReplayPlaybackState::Playing(playback)) = &mut self.replay_playback else {
            return None;
        };
        if self.controls.drag.is_some() || playback.seek_progress().is_none() {
            return None;
        }
        // A cold seek should use the available simulation time even at
        // low display refresh rates, without starving redraws and input.
        let start = crate::util::time::Instant::now();
        for _ in 0..32 {
            match playback.pump_seek(now, 4) {
                Ok(Some(runtime)) => return Some(runtime),
                Ok(None) if start.elapsed().as_millis() < 14 => {}
                Ok(None) => break,
                Err(error) => {
                    playback.cancel_seek();
                    self.controls.paused = true;
                    self.controls.error = Some(format!("{error:#}"));
                    log::warn!("Replay seek cancelled: {error:#}");
                    break;
                }
            }
        }
        None
    }
}

#[cfg(all(test, tests_app_match))]
#[test]
fn timeline_minute_ticks_are_inverse_even_for_fractional_pixels() {
    let bar = ReplayBar::new((0, 0, 856, 740), 12).unwrap();
    let time = ReplayTime {
        position: 0,
        shown: 0,
        total: 56_571,
        rate: 15,
        paused: true,
        seeking: false,
        dragging: false,
        can_seek: true,
        failed: false,
    };
    for index in (0..time.total).step_by(900) {
        assert_eq!(bar.pointer_index(bar.x_at(index, time.total), time), index);
    }
    assert_eq!(
        bar.pointer_index(bar.x_at(time.total, time.total), time),
        time.total
    );
}

#[cfg(all(test, tests_app_match))]
#[test]
fn the_bar_takes_only_the_releases_of_its_own_presses() {
    let mut controls = Controls::default();
    // A band box begun on the battlefield ends over the bar.
    assert_eq!(controls.route(false, 0, Some(true)), BarInput::Pass);
    assert_eq!(controls.route(true, 0, Some(false)), BarInput::Pass);
    // A button of the bar, released beside it.
    assert_eq!(controls.route(true, 0, Some(true)), BarInput::Press);
    assert_eq!(controls.route(false, 0, Some(false)), BarInput::Take);
    assert_eq!(controls.route(true, 0, Some(false)), BarInput::Pass);
    // A drag follows the pointer anywhere and seeks once.
    assert_eq!(controls.route(true, 3, Some(true)), BarInput::Press);
    controls.drag = Some(3);
    assert_eq!(controls.route(false, 7, None), BarInput::Take);
    assert_eq!(controls.drag, Some(7));
    assert_eq!(controls.route(false, 7, Some(false)), BarInput::Seek);
    // A key ended the drag: the button is still the bar's.
    assert_eq!(controls.route(true, 3, Some(true)), BarInput::Press);
    controls.drag = None;
    assert_eq!(controls.route(true, 3, Some(false)), BarInput::Take);
    // A lost release does not take the battlefield's next one.
    assert_eq!(controls.route(true, 0, Some(true)), BarInput::Press);
    assert_eq!(controls.route(false, 0, Some(true)), BarInput::Pass);
    assert_eq!(controls.route(false, 0, Some(false)), BarInput::Pass);
}
