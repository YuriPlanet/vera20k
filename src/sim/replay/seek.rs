//! Viewer-only rewind. A minute means 60 seconds of the recorded simulation.
//! A journal can have an optional indexed archive. A plain recording
//! acquires its local points as playback proceeds.

use super::{RecordingPlayback, ReplayNetworkBoundary, ReplayPlayback};
use crate::sim::runtime::SimRuntime;
use crate::sim::snapshot_restore::ReplayPoint;
use crate::sim::world::FrameEffects;
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CACHE: usize = 128 << 20;

struct Anchor {
    point: ReplayPoint,
    network: ReplayNetworkBoundary,
    /// Where a CnCNet client's recording stood.
    recording: Option<RecordingPlayback>,
}

impl Anchor {
    fn storage(&self) -> usize {
        let recording = self
            .recording
            .as_ref()
            .map_or(0, RecordingPlayback::storage);
        self.point.storage().saturating_add(recording)
    }
}

struct Chase {
    origin: usize,
    playback: ReplayPlayback,
    runtime: SimRuntime,
}

#[derive(Clone, Copy, Debug)]
pub struct ReplaySeekProgress {
    pub target: usize,
    pub current: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ReplayCacheStats {
    pub interval: usize,
    pub points: usize,
    pub storage: usize,
    pub rejected: usize,
    pub skipped: usize,
    pub steps: usize,
    pub restores: usize,
    pub indexed: usize,
    pub disk_restores: usize,
}

pub(super) struct ViewerCache {
    points: BTreeMap<usize, Anchor>,
    indexed: BTreeSet<usize>,
    stats: ReplayCacheStats,
    target: Option<usize>,
    chase: Option<Box<Chase>>,
    minutes: Option<Box<dyn super::ReplayMinutes>>,
}

impl ViewerCache {
    fn nearest(&self, target: usize) -> usize {
        let hot = self
            .points
            .range(..=target)
            .next_back()
            .map_or(0, |(&k, _)| k);
        let disk = self
            .indexed
            .range(..=target)
            .next_back()
            .copied()
            .unwrap_or(0);
        hot.max(disk)
    }

    fn discard(&mut self, index: usize) {
        if self.indexed.remove(&index) {
            self.stats.indexed -= 1;
        }
        if let Some(anchor) = self.points.remove(&index) {
            self.stats.storage -= anchor.storage();
            self.stats.points -= 1;
        }
    }

    fn insert(
        &mut self,
        index: usize,
        point: ReplayPoint,
        network: &ReplayNetworkBoundary,
        recording: Option<&RecordingPlayback>,
    ) {
        let anchor = Anchor {
            point,
            network: network.clone(),
            recording: recording.cloned(),
        };
        let bytes = anchor.storage();
        if bytes > MAX_CACHE {
            self.stats.skipped += 1;
            return;
        }
        while self.stats.storage + bytes > MAX_CACHE {
            // Preserve the origin. Thin the densest part first, keeping a
            // small gap around the current playback position.
            let evict = self
                .points
                .keys()
                .copied()
                .filter(|&i| i != 0)
                .min_by_key(|&i| {
                    (
                        (i / self.stats.interval).trailing_zeros(),
                        std::cmp::Reverse(i.abs_diff(index)),
                    )
                });
            let Some(evict) = evict else {
                self.stats.skipped += 1;
                return;
            };
            self.discard(evict);
        }
        self.stats.storage += bytes;
        self.stats.points += 1;
        self.points.insert(index, anchor);
    }

    pub(super) fn remember(
        &mut self,
        runtime: &mut SimRuntime,
        index: usize,
        network: &ReplayNetworkBoundary,
        recording: Option<&RecordingPlayback>,
    ) {
        if !index.is_multiple_of(self.stats.interval)
            || self.points.contains_key(&index)
            || self.indexed.contains(&index)
        {
            return;
        }
        match runtime.simulation.replay_point() {
            Ok(point) => self.insert(index, point, network, recording),
            Err(error) => {
                self.stats.skipped += 1;
                log::warn!("Skipping replay cache at {index}: {error:#}");
            }
        }
    }
}

impl ReplayPlayback {
    /// Call after prepare, before the first advance. Failure leaves all
    /// ordinary forward playback and its validation intact.
    pub fn enable_seeking(&mut self, runtime: &mut SimRuntime) -> Result<()> {
        ensure!(
            self.index == 0 && self.failure.is_none(),
            "replay has already advanced"
        );
        let hz = self.replay.header.tick_hz.clamp(1, 1000) as usize;
        let minutes = match self.replay.archive.as_ref().map(|file| file.open_minutes()) {
            Some(Ok(minutes)) => Some(minutes),
            Some(Err(error)) => {
                log::warn!("Playing the recording without its stored minutes: {error:#}");
                None
            }
            None => None,
        };
        let stored = minutes
            .as_ref()
            .map_or_else(Vec::new, |minutes| minutes.stored());
        let mut cache = Box::new(ViewerCache {
            points: BTreeMap::new(),
            indexed: stored.iter().map(|n| n * hz * 60).collect(),
            stats: ReplayCacheStats {
                interval: hz * 60,
                indexed: stored.len(),
                ..Default::default()
            },
            target: None,
            chase: None,
            minutes,
        });
        cache.insert(
            0,
            runtime.simulation.replay_point()?,
            &self.network,
            self.recording.as_ref(),
        );
        ensure!(
            cache.points.contains_key(&0),
            "replay origin exceeds cache budget"
        );
        self.seek = Some(cache);
        Ok(())
    }

    pub fn cache_stats(&self) -> Option<ReplayCacheStats> {
        self.seek.as_ref().map(|s| s.stats)
    }

    pub fn position(&self) -> usize {
        self.index
    }

    pub fn duration_frames(&self) -> usize {
        match &self.recording {
            Some(recording) => recording.frames(),
            None => self.replay.ticks.len(),
        }
    }

    pub fn tick_hz(&self) -> u32 {
        self.replay.header.tick_hz.max(1)
    }

    pub fn seek_progress(&self) -> Option<ReplaySeekProgress> {
        let cache = self.seek.as_ref()?;
        let target = cache.target?;
        let current = cache
            .chase
            .as_ref()
            .map_or_else(|| cache.nearest(target), |chase| chase.playback.index);
        Some(ReplaySeekProgress { target, current })
    }

    /// Multiple drag events collapse to one target. No world is restored
    /// until the next pump. Keep useful forward work when the target moves.
    pub fn request_seek(&mut self, target: usize) -> Result<()> {
        ensure!(self.failure.is_none(), "cannot seek a failed replay");
        let target = target.min(self.duration_frames());
        let cache = self.seek.as_mut().context("no viewer cache")?;
        if target == self.index {
            cache.target = None;
            cache.chase = None;
            return Ok(());
        }
        if let Some(chase) = &cache.chase {
            let newest = cache.nearest(target);
            if target < chase.playback.index || newest > chase.playback.index {
                cache.chase = None;
            }
        }
        cache.target = Some(target);
        Ok(())
    }

    pub fn cancel_seek(&mut self) {
        if let Some(cache) = &mut self.seek {
            cache.target = None;
            cache.chase = None;
        }
    }

    /// Keep the visible world intact until the requested record is reached.
    /// If a restored point disagrees with a later hash, retry from an earlier
    /// one. A failed origin ends only this seek, never the live game.
    pub fn pump_seek(
        &mut self,
        current: &SimRuntime,
        max_steps: usize,
    ) -> Result<Option<SimRuntime>> {
        let Some(cache) = &mut self.seek else {
            return Ok(None);
        };
        let Some(target) = cache.target else {
            return Ok(None);
        };
        if cache.chase.is_none() {
            let origin = cache.nearest(target);
            let disk = cache.indexed.contains(&origin);
            let result = if disk {
                let minutes = cache.minutes.as_mut().context("missing replay index")?;
                minutes
                    .restore(current, origin, &self.replay.ticks[origin - 1])
                    .map(|(runtime, checksum)| {
                        (
                            runtime,
                            ReplayNetworkBoundary {
                                checksum,
                                every_frame_network: self.network.every_frame_network,
                            },
                            None,
                        )
                    })
            } else {
                let anchor = cache
                    .points
                    .get(&origin)
                    .context("no usable replay origin")?;
                current
                    .restore_replay_point(&anchor.point)
                    .map(|runtime| (runtime, anchor.network.clone(), anchor.recording.clone()))
            };
            let (runtime, network, recording) = match result {
                Ok(position) => position,
                Err(error) => {
                    cache.stats.rejected += 1;
                    if origin == 0 {
                        cache.target = None;
                        return Err(error.context("cannot restore replay origin"));
                    }
                    log::warn!("Discarding replay cache at {origin}: {error:#}");
                    cache.discard(origin);
                    return Ok(None);
                }
            };
            cache.stats.restores += 1;
            cache.stats.disk_restores += usize::from(disk);
            cache.chase = Some(Box::new(Chase {
                origin,
                runtime,
                playback: Self {
                    seek: None,
                    index: origin,
                    replay: self.replay.clone(),
                    recording,
                    tick_ms: self.tick_ms,
                    network,
                    initial_effects: Vec::new(),
                    failure: None,
                },
            }));
        }
        let mut chase = cache.chase.take().context("missing replay seek")?;
        for _ in 0..max_steps.max(1) {
            if chase.playback.index >= target {
                break;
            }
            let result = chase
                .playback
                .advance(&mut chase.runtime, &mut FrameEffects::empty());
            if let Err(error) = result.and_then(|frame| frame.context("replay stopped during seek"))
            {
                cache.stats.rejected += 1;
                if chase.origin == 0 {
                    cache.target = None;
                    return Err(error.context("replay seek failed at origin"));
                }
                log::warn!("Retrying seek from before {}: {error:#}", chase.origin);
                let rejected: Vec<_> = cache
                    .points
                    .range(chase.origin..=chase.playback.index)
                    .map(|(&key, _)| key)
                    .collect();
                for i in rejected {
                    cache.discard(i);
                }
                cache.discard(chase.origin);
                return Ok(None);
            }
            cache.stats.steps += 1;
            if !chase.playback.is_finished() {
                cache.remember(
                    &mut chase.runtime,
                    chase.playback.index,
                    &chase.playback.network,
                    chase.playback.recording.as_ref(),
                );
            }
        }
        if chase.playback.index != target {
            cache.chase = Some(chase);
            return Ok(None);
        }
        cache.target = None;
        self.index = target;
        self.network = chase.playback.network;
        self.recording = chase.playback.recording;
        self.initial_effects.clear();
        Ok(Some(chase.runtime))
    }
}
