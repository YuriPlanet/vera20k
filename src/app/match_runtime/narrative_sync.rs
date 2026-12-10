//! The admitted playing sources release each authored presentation boundary.
//! Media readiness is local. Simulation receives only ordered scenario
//! services at the completed tick, so playback needs neither peers nor media.
//!
//! Pure `Layer::Match` state machine; the `Layer::Entry` frame driver lives in
//! `super::narrative_driver`.

use std::collections::{BTreeMap, VecDeque};

use crate::map::basic::BasicSection;
use crate::net::global::GlobalBatch;
use crate::net::lan_messages::extended_setup::campaign::Signal;
use crate::rules::process_owner::NativeRulesProcessOwner;

/// A disconnected or stuck clip cannot keep a match in this service forever.
pub(crate) const HOLD_TIMEOUT_MS: u64 = 180_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Point {
    pub(crate) boundary: u64,
    pub(crate) tick: u64,
}

pub(crate) struct Barrier {
    pub(crate) point: Point,
    pub(crate) playing_sources: Vec<usize>,
    pub(crate) deadline_ms: u64,
    pub(crate) movie_pause: bool,
    pub(crate) timed: bool,
    pub(crate) sent_ready: bool,
    pub(crate) release_batch: Option<GlobalBatch>,
}

pub(crate) enum HostRelease {
    Wait,
    Send,
    Complete,
}

#[derive(Clone, Copy)]
pub(crate) enum Clip {
    Fullscreen(i32),
    Radar(i32),
}

#[derive(Default)]
pub(crate) struct NarrativeSync {
    clips: VecDeque<Clip>,
    radar_playing: bool,
    barrier: Option<Barrier>,
    completed: u64,
    ready: BTreeMap<usize, Point>,
    release: Option<Point>,
    aborted: Option<Point>,
    last_chrono_step: Option<u32>,
    opening_queued: bool,
}

impl NarrativeSync {
    pub(crate) fn owns_fullscreen(&self, returning_to_scenario: bool) -> bool {
        self.barrier.is_some() && returning_to_scenario
    }

    pub(crate) fn record_ready(&mut self, source: usize, point: Point, playing_sources: &[usize]) {
        if point.boundary == self.completed.saturating_add(1) && playing_sources.contains(&source) {
            self.ready.insert(source, point);
        }
    }

    pub(crate) fn all_ready(&self, barrier: &Barrier) -> bool {
        barrier
            .playing_sources
            .iter()
            .all(|source| self.ready.get(source) == Some(&barrier.point))
    }

    pub(crate) fn host_release(&self, delivered: bool) -> HostRelease {
        let Some(barrier) = self.barrier.as_ref() else {
            return HostRelease::Wait;
        };
        if barrier.release_batch.is_some() {
            if delivered {
                HostRelease::Complete
            } else {
                HostRelease::Wait
            }
        } else if self.all_ready(barrier) {
            HostRelease::Send
        } else {
            HostRelease::Wait
        }
    }

    pub(crate) fn pending(&self) -> bool {
        self.barrier.is_some() || !self.clips.is_empty()
    }

    pub(crate) fn push_clip(&mut self, clip: Clip) {
        self.clips.push_back(clip);
    }

    pub(crate) fn pop_clip(&mut self) -> Option<Clip> {
        self.clips.pop_front()
    }

    pub(crate) fn has_clips(&self) -> bool {
        !self.clips.is_empty()
    }

    pub(crate) fn radar_playing(&self) -> bool {
        self.radar_playing
    }

    pub(crate) fn set_radar_playing(&mut self, playing: bool) {
        self.radar_playing = playing;
    }

    pub(crate) fn barrier(&self) -> Option<&Barrier> {
        self.barrier.as_ref()
    }

    pub(crate) fn barrier_mut(&mut self) -> Option<&mut Barrier> {
        self.barrier.as_mut()
    }

    pub(crate) fn start_barrier(
        &mut self,
        tick: u64,
        playing_sources: Vec<usize>,
        wall_ms: u64,
        timed: bool,
    ) -> bool {
        let movie_pause = !self.clips.is_empty();
        self.barrier = Some(Barrier {
            point: Point {
                boundary: self.completed.saturating_add(1),
                tick,
            },
            playing_sources,
            deadline_ms: wall_ms.saturating_add(HOLD_TIMEOUT_MS),
            movie_pause,
            timed,
            sent_ready: false,
            release_batch: None,
        });
        movie_pause
    }

    pub(crate) fn take_barrier_for_release(&mut self) -> Option<Barrier> {
        let barrier = self.barrier.take()?;
        self.completed = barrier.point.boundary;
        self.ready.clear();
        self.release = None;
        self.aborted = None;
        self.clips.clear();
        self.last_chrono_step = None;
        Some(barrier)
    }

    pub(crate) fn should_step_chrono(&mut self, bucket: u32) -> bool {
        self.last_chrono_step.replace(bucket) != Some(bucket)
    }

    pub(crate) fn is_aborted(&self, point: Point) -> bool {
        self.aborted == Some(point)
    }

    pub(crate) fn is_released(&self, point: Point) -> bool {
        self.release == Some(point)
    }

    pub(crate) fn queue_opening_clips(
        &mut self,
        basic: &BasicSection,
        rules: Option<&NativeRulesProcessOwner>,
    ) {
        if std::mem::replace(&mut self.opening_queued, true) {
            return;
        }
        // StartScenario683AB0 falls back to Brief if Intro is unresolved.
        // Basic.Action follows the scenario read (683D9C).
        if let Some(rules) = rules {
            let index = |name: Option<&str>| name.map_or(-1, |name| rules.movies().find_index(name));
            let intro = index(basic.intro.as_deref());
            let first = if intro < 0 {
                index(basic.briefing.as_deref())
            } else {
                intro
            };
            for index in [first, index(basic.action.as_deref())] {
                if index >= 0 {
                    self.clips.push_back(Clip::Fullscreen(index));
                }
            }
        }
    }

    pub(crate) fn receive_signal(
        &mut self,
        is_host: bool,
        from_host: bool,
        playing_sources: &[usize],
        source: usize,
        signal: Signal,
    ) {
        match signal {
            Signal::NarrativeReady { boundary, tick } if is_host => {
                self.record_ready(source, Point { boundary, tick }, playing_sources);
            }
            Signal::NarrativeRelease { boundary, tick }
                if !is_host && from_host && boundary == self.completed.saturating_add(1) =>
            {
                self.release = Some(Point { boundary, tick });
            }
            Signal::NarrativeAbort { boundary, tick }
                if !is_host && from_host && boundary == self.completed.saturating_add(1) =>
            {
                self.aborted = Some(Point { boundary, tick });
            }
            _ => {}
        }
    }
}

pub(crate) fn enabled(
    session: &super::session::MatchSession,
    has_live_network: bool,
    is_replay_playback: bool,
) -> bool {
    session.network_authored_start().is_some() && has_live_network && !is_replay_playback
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    #[test]
    fn a_running_scenario_movie_preserves_only_its_active_narrative_service() {
        let mut sync = NarrativeSync::default();
        sync.clips.push_back(Clip::Fullscreen(0));
        assert!(
            sync.pending(),
            "routing the stage result must wait for a queued clip"
        );
        assert!(!sync.owns_fullscreen(true));
        sync.barrier = Some(Barrier {
            point: Point {
                boundary: 1,
                tick: 2,
            },
            playing_sources: vec![0],
            deadline_ms: HOLD_TIMEOUT_MS,
            movie_pause: true,
            timed: false,
            sent_ready: false,
            release_batch: None,
        });
        assert!(sync.owns_fullscreen(true));
        assert!(!sync.owns_fullscreen(false));
    }

    #[test]
    fn a_watcher_and_a_receipt_from_the_wrong_tick_cannot_release_the_players() {
        let point = Point {
            boundary: 1,
            tick: 31,
        };
        let barrier = Barrier {
            point,
            playing_sources: vec![0, 1],
            deadline_ms: HOLD_TIMEOUT_MS,
            movie_pause: true,
            timed: false,
            sent_ready: false,
            release_batch: None,
        };
        let mut sync = NarrativeSync::default();
        sync.record_ready(0, point, &barrier.playing_sources);
        sync.record_ready(1, Point { tick: 32, ..point }, &barrier.playing_sources);
        sync.record_ready(2, point, &barrier.playing_sources);
        assert!(!sync.ready.contains_key(&2));
        assert!(!sync.all_ready(&barrier));
        sync.record_ready(1, point, &barrier.playing_sources);
        assert!(sync.all_ready(&barrier));
        sync.barrier = Some(barrier);
        assert!(matches!(sync.host_release(true), HostRelease::Send));
        let release = crate::net::global::GlobalChannel::new(
            Default::default(),
            crate::net::reliable::RetryTiming::LAN_GUEST_COMPLETED_GLOBAL,
        )
        .send_reliable_batch(b"", &[])
        .unwrap();
        sync.barrier.as_mut().unwrap().release_batch = Some(release);
        assert!(matches!(sync.host_release(false), HostRelease::Wait));
        assert!(matches!(sync.host_release(true), HostRelease::Complete));
    }
}
