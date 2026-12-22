// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Fixed vehicle turn geometry. Angles in a point are byte facings.
//! The selector takes two compass octants. A paid loop can keep its
//! selected curve while an intervening callback edits the live cursor.

#[path = "curves.rs"]
mod curves;

use super::progress::TrackProgress;
pub use curves::{RAW_TRACKS, TURN_TRACKS};

pub const TURN_TRACK_TURNS_FLAG: u8 = 0x08;
const DIRECTIONS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TrackPoint {
    pub x: i16,
    pub y: i16,
    pub facing: u8,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct RawTrack {
    pub points_start: u16,
    pub points_count: u16,
    /// A positive index permits a chain into this curve.
    pub entry_index: u16,
    /// The cursor where the next turn can start, or -1.
    pub chain_index: i16,
    /// The occupation callback is separate from changing cells.
    pub occupation_handoff_point_index: i16,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct TurnTrack {
    pub normal_track: u8,
    pub short_track: u8,
    pub target_facing: u8,
    pub flags: u8,
}

impl TurnTrack {
    /// Index zero represents a turn with no curve.
    pub fn raw_index(&self, short: bool) -> Option<u8> {
        let index = if short {
            self.short_track
        } else {
            self.normal_track
        };
        (index != 0).then_some(index)
    }

    pub fn chain_entry(&self) -> Option<u16> {
        let entry = raw_track_meta(self.raw_index(false)?)?.entry_index;
        (entry != 0).then_some(entry)
    }
}

pub fn turn_track_at(index: usize) -> Option<&'static TurnTrack> {
    TURN_TRACKS.get(index)
}

pub fn raw_track_meta(index: u8) -> Option<&'static RawTrack> {
    RAW_TRACKS.get(usize::from(index))
}

/// Moving points only. A caller that pays for a step uses `raw_point`
/// to include the final zero-offset point.
pub fn raw_track_points(index: u8) -> &'static [TrackPoint] {
    let Some(raw) = raw_track_meta(index) else {
        return &[];
    };
    let start = usize::from(raw.points_start);
    &curves::POINTS[start..start + usize::from(raw.points_count)]
}

pub fn raw_point(index: u8, cursor: i32) -> Option<TrackPoint> {
    let points = raw_track_points(index);
    let at = usize::try_from(cursor).ok()?;
    if at == points.len() && !points.is_empty() {
        return Some(TrackPoint {
            x: 0,
            y: 0,
            facing: curves::TERMINAL_FACING[usize::from(index)],
        });
    }
    points.get(at).copied()
}

/// Apply the orientation flags in order, updating facing with each reflection.
pub fn transform_track_point(mut x: i16, mut y: i16, mut facing: u8, flags: u8) -> (i16, i16, u8) {
    if flags & 1 != 0 {
        std::mem::swap(&mut x, &mut y);
        facing = facing.wrapping_neg().wrapping_sub(64);
    }
    if flags & 2 != 0 {
        x = x.wrapping_neg();
        facing = facing.wrapping_neg();
    }
    if flags & 4 != 0 {
        y = y.wrapping_neg();
        facing = facing.wrapping_neg().wrapping_sub(128);
    }
    (x, y, facing)
}

#[derive(Debug, Clone, Copy)]
pub struct DriveTrackSelection {
    pub turn_track_index: usize,
    pub entry_index: u16,
}

pub fn select_turn(from: u8, to: u8, short: bool) -> Option<DriveTrackSelection> {
    if from >= 8 || to >= 8 {
        return None;
    }
    let turn_track_index = usize::from(from) * DIRECTIONS + usize::from(to);
    let raw = TURN_TRACKS[turn_track_index].raw_index(short)?;
    Some(DriveTrackSelection {
        turn_track_index,
        entry_index: raw_track_meta(raw)?.entry_index,
    })
}

/// Fresh path directions can request a turn with no curve. Continue
/// straight along the first direction in that case.
pub fn fresh_turn_index(from: u8, to: u8) -> usize {
    let from = usize::from(from & 7);
    let turn = from * DIRECTIONS + usize::from(to & 7);
    if TURN_TRACKS[turn].normal_track == 0 {
        from * DIRECTIONS + from
    } else {
        turn
    }
}

impl TurnTrack {
    /// Offset of the next occupation callback, if it is still ahead.
    pub fn handoff_offset(&self, cursor: i32) -> Option<(i16, i16)> {
        let raw = self.raw_index(false)?;
        let index = raw_track_meta(raw)?.occupation_handoff_point_index;
        if cursor >= i32::from(index) {
            return None;
        }
        let p = raw_track_points(raw).get(usize::try_from(index).ok()?)?;
        let (x, y, _) = transform_track_point(p.x, p.y, p.facing, self.flags);
        Some((x, y))
    }
}

impl TrackProgress {
    /// The retained cursor and the head of the path decide whether an
    /// occupant can leave its current curve to enter the next turn.
    pub fn can_chain_to(&self, head: u8) -> bool {
        if head >= 8 || self.cursor() == 0 {
            return false;
        }
        let Some(turn) = usize::try_from(self.turn_index())
            .ok()
            .and_then(turn_track_at)
        else {
            return false;
        };
        let Some(raw) = turn.raw_index(self.reversed()).and_then(raw_track_meta) else {
            return false;
        };
        // Every authored exit faces an exact compass direction.
        let exit = turn.target_facing >> 5;
        head != exit
            && self.cursor() == i32::from(raw.chain_index)
            && TURN_TRACKS[usize::from(exit) * DIRECTIONS + usize::from(head)]
                .chain_entry()
                .is_some()
    }
}

#[cfg(all(test, tests_sim_tracks))]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_has_contiguous_ranges_and_distinct_paid_endpoints() {
        let mut start = 0;
        for (i, meta) in RAW_TRACKS.iter().enumerate() {
            let raw = i as u8;
            assert_eq!(usize::from(meta.points_start), start);
            let points = raw_track_points(raw);
            assert_eq!(points.is_empty(), raw == 0);
            start += points.len();
            assert!(raw_point(raw, -1).is_none());
            let end = points.len() as i32;
            assert_eq!(
                raw_point(raw, end).map(|p| (p.x, p.y)),
                (raw != 0).then_some((0, 0))
            );
            assert!(raw_point(raw, end + 1).is_none());
            if raw != 0 {
                for index in [
                    meta.entry_index as i16,
                    meta.chain_index,
                    meta.occupation_handoff_point_index,
                ] {
                    assert!(index == -1 || (0..end).contains(&i32::from(index)));
                }
            }
        }
        assert_eq!(start, curves::POINTS.len());
        assert_eq!(raw_track_points(15).last().unwrap().facing, 188);
        assert_eq!(raw_point(15, 16).unwrap().facing, 192);
        assert!(raw_track_points(255).is_empty());
        assert_eq!(raw_point(255, 0), None);
    }

    #[test]
    fn selection_and_fallback_stay_in_the_ordinary_octants() {
        for (i, turn) in TURN_TRACKS.iter().enumerate() {
            assert_eq!(turn.target_facing % 32, 0);
            for raw in [turn.normal_track, turn.short_track] {
                assert!(raw == 0 || !raw_track_points(raw).is_empty());
            }
            if i >= 64 {
                continue;
            }
            let (from, to) = ((i / 8) as u8, (i % 8) as u8);
            for short in [false, true] {
                let index = if short {
                    turn.short_track
                } else {
                    turn.normal_track
                };
                let selected = select_turn(from, to, short);
                assert_eq!(
                    selected.map(|s| s.turn_track_index),
                    (index != 0).then_some(i)
                );
            }
            let chosen = fresh_turn_index(from, to);
            assert_eq!(
                chosen,
                if turn.normal_track == 0 {
                    usize::from(from) * 9
                } else {
                    i
                }
            );
        }
        assert!(select_turn(8, 0, false).is_none());
        assert!(select_turn(0, 8, false).is_none());
        assert!(turn_track_at(72).is_none());
    }
}
