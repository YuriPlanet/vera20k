//! Retained Drive/Ship track progress and one resumable Process_Track call.
//!
//! Native Drive4B150D/4B1596/4B1F48 and Ship6A0BD5/6A0C52/6A158B
//! pay the current cursor, run owner callbacks, then increment the retained
//! cursor. The call-local budget must survive those callbacks independently
//! of the residual stored on the locomotor. Executable evidence:
//! tools/spatial_oracle/locomotor_track_cursor.{py,json,meta.json}.
//! The paid loop caches its raw descriptor across callbacks, while coordinate
//! transformation and residual selection read live retained fields; see
//! tools/spatial_oracle/locomotor_track_callback.{py,json,meta.json}.
//! Post-placement descriptor gates additionally reload the cursor between
//! world effects: tools/spatial_oracle/locomotor_track_point_gates.{py,json,meta.json}.

use super::drive_track::{self, TrackPoint, TurnTrack};
use crate::sim::components::DriveCoord;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};

const POINT_COST: i32 = 7;

pub use vera20k_sim_world::sim::movement::track_state::{
    TrackFamily, TrackInvocation, TrackProgress, invocation_budget,
};

fn family_turn(family: TrackFamily, index: i32) -> Option<&'static TurnTrack> {
    let count = match family {
        TrackFamily::Drive => 72,
        TrackFamily::Ship => 64,
    };
    (0..count)
        .contains(&index)
        .then(|| drive_track::turn_track_at(index as usize))
        .flatten()
}

/// Candidate selection is observable during the following owner callback.
/// Only the surviving common tail advances entry-1 to entry.
pub(crate) fn accept_chain_progress(
    progress: &mut TrackProgress,
    family: TrackFamily,
    turn_index: i32,
) -> bool {
    let Some(turn) = family_turn(family, turn_index) else {
        return false;
    };
    if turn.normal_track == 0 {
        return false;
    }
    let Some(raw) = drive_track::raw_track_meta(turn.normal_track) else {
        return false;
    };
    if raw.entry_index == 0 {
        return false;
    }
    progress.install_chain_entry(turn_index, raw.entry_index);
    true
}

fn selected_raw(progress: &TrackProgress, family: TrackFamily) -> Option<(u8, &'static TurnTrack)> {
    let turn = family_turn(family, progress.turn_index())?;
    let raw = if progress.reversed() {
        turn.short_track
    } else {
        turn.normal_track
    };
    (raw != 0).then_some((raw, turn))
}

/// Compute the sub-step residual interpolation along the active track curve.
/// With no paid point the start remains the live owner coordinate, including
/// the previous residual step. Does not change facing, cursor, or retained budget.
pub(crate) fn residual_step(
    progress: &TrackProgress,
    family: TrackFamily,
    current: DriveCoord,
    head: DriveCoord,
) -> Option<ResidualStep> {
    if progress.residual() < 1 {
        return None;
    }
    let (raw, turn) = selected_raw(progress, family)?;
    let point = raw_point(raw, progress.cursor())?;
    if progress.cursor() != 0 && point.x == 0 && point.y == 0 {
        return None;
    }
    let (dx, dy, _) =
        drive_track::transform_track_point(point.x, point.y, point.facing, turn.flags);
    let full = DriveCoord {
        x: head.x.wrapping_add(i32::from(dx)),
        y: head.y.wrapping_add(i32::from(dy)),
        z: current.z,
    };
    let (_, delta) = residual_delta(
        [
            full.x.wrapping_sub(current.x),
            full.y.wrapping_sub(current.y),
            0,
        ],
        progress.residual(),
    );
    Some(ResidualStep {
        current,
        full,
        interpolated: DriveCoord {
            x: current.x.wrapping_add(delta[0]),
            y: current.y.wrapping_add(delta[1]),
            z: current.z,
        },
    })
}

/// Original helper75F540 receives an actual chopped f32 argument. Replacing
/// its computation with integer delta*residual/7 changes even delta7,budget1.
fn residual_delta(delta: [i32; 3], residual: i32) -> (NativeF32Bits, [i32; 3]) {
    let reciprocal = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3fc2_4924_9249_2492))
        .expect("original finite reciprocal");
    let factor_bits =
        X87Chop53::store_f32(X87Chop53::mul(X87Chop53::load_i32(residual), reciprocal))
            .expect("signed residual produces a finite f32 factor");
    let factor = X87Chop53::load_f32(factor_bits).expect("stored finite factor");
    let scaled = crate::util::native_coord::interpolate([0; 3], delta, factor);
    (factor_bits, scaled)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResidualStep {
    pub current: DriveCoord,
    pub full: DriveCoord,
    pub interpolated: DriveCoord,
}

impl ResidualStep {
    /// Drive4B2452..24AD / Ship6A1AA3..1AFE compare actual Cell identities.
    /// The host supplies those comparisons, preserving shared dummy-cell
    /// identity. Signed coordinate-cell comparison is a later, separate gate.
    pub fn choose(
        self,
        matches_current_cell: bool,
        matches_full_cell: bool,
        residual: i32,
    ) -> DriveCoord {
        if matches_current_cell || matches_full_cell {
            self.interpolated
        } else if residual > 3 {
            self.full
        } else {
            self.current
        }
    }
}

/// Original arrays have a separately paid zero-XY terminator. The existing
/// geometry catalog omits it; retain its actual facing too (raw15 ends at192,
/// while the last real point faces188). All25 family/raw arrays are compared
/// with original retail bytes by the accompanying corpus test.
fn raw_point(raw: u8, cursor: i32) -> Option<TrackPoint> {
    let points = drive_track::raw_track_points(raw);
    let index = usize::try_from(cursor).ok()?;
    if let Some(point) = points.get(index) {
        return Some(*point);
    }
    const TERMINAL_FACING: [u8; 16] = [
        0, 0, 32, 32, 64, 96, 64, 32, 64, 64, 96, 160, 160, 64, 32, 192,
    ];
    if points.is_empty() || index != points.len() {
        return None;
    }
    Some(TrackPoint {
        x: 0,
        y: 0,
        facing: *TERMINAL_FACING.get(usize::from(raw))?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PaidSample {
    pub raw_index: u8,
    pub cursor: i32,
    pub xy: [i32; 2],
    pub facing: u8,
    pub terminal: bool,
}

impl PaidSample {
    /// Transform_Track_Coords4B4780/6A3DB0 reads the LIVE selector and head,
    /// even when this point came from the invocation's cached older raw array.
    /// Call at the placement boundary, after preceding owner callbacks; do not
    /// snapshot flags when paying for the point. The native helper writes XY
    /// and facing only; height belongs to the subsequent placement work.
    pub fn transform(
        self,
        family: TrackFamily,
        progress: &TrackProgress,
        head: DriveCoord,
    ) -> Option<([i32; 2], u8)> {
        let turn = family_turn(family, progress.turn_index())?;
        let (x, y, facing) = drive_track::transform_track_point(
            i16::try_from(self.xy[0]).ok()?,
            i16::try_from(self.xy[1]).ok()?,
            self.facing,
            turn.flags,
        );
        Some((
            [
                head.x.wrapping_add(i32::from(x)),
                head.y.wrapping_add(i32::from(y)),
            ],
            facing,
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrackPayment {
    Exhausted,
    Sample(PaidSample),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcessPhase {
    Ready,
    PointCallbacks,
    TerminalCallbacks,
}

/// Original immutable TurnTrack/RawTrack data retained by one paid loop.
/// The selected target facing is used by chain-direction calculations; it is
/// not the authority for a later coordinate transform's flags.
#[derive(Debug, Clone, Copy)]
struct PaidTrackSelection {
    raw_index: u8,
    target_facing: u8,
}

impl PaidTrackSelection {
    fn from_progress(family: TrackFamily, progress: &TrackProgress) -> Option<Self> {
        let (raw_index, turn) = selected_raw(progress, family)?;
        Some(Self {
            raw_index,
            target_facing: turn.target_facing,
        })
    }
}

/// A call-local continuation, never serialized and never holding an entity
/// borrow. After a callback the host resumes the INVOKED instance, which is
/// not necessarily the owner's current active slot. Native owner alive/limbo/
/// falling gates can end this call without residual writeback.
#[derive(Debug)]
pub(crate) struct TrackProcess {
    family: TrackFamily,
    budget: i32,
    phase: ProcessPhase,
    selection: Option<PaidTrackSelection>,
}

impl TrackProcess {
    /// Previous point comes from the same cached array as payment, but the
    /// transform reads the live selector/head (Drive4B164D..16BA).
    pub fn previous_sample(&self, cursor: i32) -> Option<PaidSample> {
        let raw_index = self.selection?.raw_index;
        let point = raw_point(raw_index, cursor.checked_sub(1)?)?;
        Some(PaidSample {
            raw_index,
            cursor: cursor - 1,
            xy: [i32::from(point.x), i32::from(point.y)],
            facing: point.facing,
            terminal: false,
        })
    }

    /// Facing reloads the live cursor in the cached raw BEFORE placement. The
    /// host retains its transformed result across later Mark callbacks.
    pub fn live_facing_sample(&self, cursor: i32) -> Option<PaidSample> {
        let raw_index = self.selection?.raw_index;
        let point = raw_point(raw_index, cursor)?;
        Some(PaidSample {
            raw_index,
            cursor,
            xy: [i32::from(point.x), i32::from(point.y)],
            facing: point.facing,
            terminal: false,
        })
    }
    /// Drive4B127A / Ship6A0942: the paid budget is the retained residual
    /// plus this call's speed, which the byte argument (`retry`) masks.
    pub fn begin(
        family: TrackFamily,
        progress: &TrackProgress,
        fresh_budget: i32,
        retry: bool,
    ) -> Self {
        let budget = invocation_budget(fresh_budget, progress.residual(), retry);
        Self {
            family,
            budget,
            phase: ProcessPhase::Ready,
            // Drive4B1519..154C / Ship6A0BE1..0C14 are reached only after the
            // strict paid gate. These locals survive the owner callbacks.
            selection: (budget > POINT_COST)
                .then(|| PaidTrackSelection::from_progress(family, progress))
                .flatten(),
        }
    }

    /// Current budget before the next point is paid. A worker can hand
    /// the unfinished part back to the world without paying that point.
    pub fn budget(&self) -> i32 {
        self.budget
    }

    /// Drive4B1B50 / Ship6A118C use the cached TurnTrack for chain direction.
    pub fn chain_target_facing(&self) -> Option<u8> {
        self.selection.map(|selection| selection.target_facing)
    }

    /// Drive4B1AC6..1AD7 / Ship6A1102..1113 run after coordinate, Mark and
    /// height effects. They compare the LIVE cursor with the call's CACHED
    /// raw descriptor, excluding cursor zero even when its metadata is zero.
    /// Do not capture this result in PaidSample before those world effects.
    pub fn is_at_occupation_handoff(&self, progress: &TrackProgress) -> bool {
        assert_eq!(self.phase, ProcessPhase::PointCallbacks);
        progress.cursor() != 0
            && self
                .selection
                .and_then(|selection| drive_track::raw_track_meta(selection.raw_index))
                .is_some_and(|raw| {
                    progress.cursor() == i32::from(raw.occupation_handoff_point_index)
                })
    }

    /// Cursor portion of the later chain gate, Drive4B1B35..1B4A and
    /// Ship6A1171..1186. Direction and mismatch admission belong to the host.
    /// A preceding handoff/world receiver may change the cursor again, so
    /// query this separately from the occupation-handoff gate above.
    pub fn is_at_chain_cursor(&self, progress: &TrackProgress) -> bool {
        assert_eq!(self.phase, ProcessPhase::PointCallbacks);
        progress.cursor() != 0
            && self
                .selection
                .and_then(|selection| drive_track::raw_track_meta(selection.raw_index))
                .is_some_and(|raw| progress.cursor() == i32::from(raw.chain_index))
    }

    /// Accepted chaining explicitly replaces both retained progress and the
    /// invocation's caches BEFORE PerCellProcess(2), unlike a selector change
    /// made by that callback. Head clearing/valid publication belong to the
    /// host. Drive4B1C78..1CF9 / Ship6A12C2..133C.
    pub fn accept_chain(&mut self, progress: &mut TrackProgress, turn_index: i32) -> bool {
        assert_eq!(self.phase, ProcessPhase::PointCallbacks);
        if !accept_chain_progress(progress, self.family, turn_index) {
            return false;
        }
        self.selection = PaidTrackSelection::from_progress(self.family, progress);
        true
    }

    /// None means the supplied selector/cursor has no readable catalog point;
    /// the host must establish native active-track admission before calling.
    /// A payment exposes a callback barrier, not an automatic cursor advance.
    pub fn pay_current(&mut self, progress: &TrackProgress) -> Option<TrackPayment> {
        assert_eq!(
            self.phase,
            ProcessPhase::Ready,
            "complete the paid point's callbacks before another payment"
        );
        if self.budget <= POINT_COST {
            return Some(TrackPayment::Exhausted);
        }
        // Drive4B158F/1596 and Ship6A0C52/0C55 reload only the retained cursor
        // and the cached raw pointer. Callback selector/short writes do not
        // reselect this paid loop; the later residual branch does reselect.
        let raw_index = self.selection?.raw_index;
        let point = raw_point(raw_index, progress.cursor())?;
        self.budget = self.budget.wrapping_sub(POINT_COST);
        let terminal = progress.cursor() != 0 && point.x == 0 && point.y == 0;
        self.phase = if terminal {
            ProcessPhase::TerminalCallbacks
        } else {
            ProcessPhase::PointCallbacks
        };
        Some(TrackPayment::Sample(PaidSample {
            raw_index,
            cursor: progress.cursor(),
            xy: [i32::from(point.x), i32::from(point.y)],
            facing: point.facing,
            terminal,
        }))
    }

    /// Increment the REFETCHED retained cursor. A chain may have replaced it
    /// with entry-1 while the paid point's callback was running.
    pub fn finish_surviving_point(&mut self, progress: &mut TrackProgress) -> bool {
        assert_eq!(self.phase, ProcessPhase::PointCallbacks);
        progress.advance_cursor();
        self.phase = ProcessPhase::Ready;
        self.budget > POINT_COST
    }

    /// Drive4B1F97..2006 / Ship6A15DA..1649, with original Math::ftol.
    /// The input is the actual Foot coordinate at the paid sentinel, not a
    /// reconstructed last-point coordinate. Head Z does not enter this refund.
    pub fn adjust_terminal_budget(&mut self, current: DriveCoord, head: DriveCoord) {
        assert_eq!(self.phase, ProcessPhase::TerminalCallbacks);
        let distance = head
            .x
            .wrapping_sub(current.x)
            .wrapping_abs()
            .wrapping_add(head.y.wrapping_sub(current.y).wrapping_abs());
        let reciprocal = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3fb7_45d1_745d_1746))
            .expect("original finite reciprocal");
        let fraction = X87Chop53::mul(X87Chop53::load_i32(distance), reciprocal);
        let adjustment = X87Chop53::mul(
            X87Chop53::sub(X87Chop53::load_i32(1), fraction),
            X87Chop53::load_i32(POINT_COST),
        );
        let amount =
            X87Chop53::ftol_i64(adjustment).expect("signed XY distance refund fits i64") as i32;
        self.budget = self.budget.wrapping_add(amount);
    }

    /// Explicit native writeback; do not put this in Drop or a callback finally
    /// path because early lifecycle exits deliberately retain the old residual.
    pub fn store_residual(&self, progress: &mut TrackProgress) {
        progress.store_residual(self.budget);
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_process_tests.rs"]
mod tests;
