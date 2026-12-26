//! Autonomous search control for local skirmish radar. All decisions use
//! the player's prior reports, the vehicle's orders and allied assignments.

use super::{
    Emitter, MAX_AIR_TRACKS, ObjectRecord,
    ground::{Cover, arc_reach},
    sweep,
};
use crate::sim::intern::InternedId;
use crate::util::direction_tables::{facing16_from_delta, step32_from_facing16};
use std::collections::BTreeMap;

const STEP: u16 = 2048; // 32 voxel bearings.
const TURN: u32 = 512;
const SWEEP: u32 = 256; // Air search and single surveys take 256 ticks per turn.
const SPIN_TICKS: u64 = 384;
const REVIEW: u32 = 20;
const WIDTH_STEP: u32 = 3;
const GUARD: u32 = 90;
const FIRST_PASS: u32 = 180;
const REST: u32 = 540;
const LOCAL: f32 = 12.0;
pub(in crate::app::presentation) const MAX_TILT: u8 = 60;
const REST_TILT: u8 = 12;

/// Last reported position, in cells for XY and leptons for altitude.
/// Reports already went through the player's visibility and radar filters.
#[derive(Clone, Copy)]
pub(super) struct AirReport {
    pub id: u64,
    pub at: [f32; 3],
}

#[derive(Clone, Copy)]
struct AirAim {
    aircraft: [Option<u64>; MAX_AIR_TRACKS],
    bearing: u16,
    elevation: u8,
    degrees: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sector {
    pub bearing: u16,
    pub degrees: u16,
}

pub(in crate::app::presentation) fn bearing_axis(bearing: u16) -> [f32; 2] {
    let unit = crate::util::native_trig::facing_step_world_xy([0, 0], bearing, 32768);
    unit.map(|n| n as f32 / 32768.)
}

impl Sector {
    pub fn axis(self) -> [f32; 2] {
        bearing_axis(self.bearing)
    }

    pub fn half_angle(self) -> f32 {
        f32::from(self.degrees).to_radians() * 0.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::presentation) enum Mode {
    Auto,
    Spin,
    AirTrack,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::presentation) enum Order {
    Mode(Mode),
    Point(u16),
    Scan,
    Width(Option<u16>),
    Tilt(Option<u8>),
}

struct Pass {
    /// Angular travel is kept separately so a full revolution cannot be
    /// shortened to the zero-length arc between two equal headings.
    remaining: u32,
    /// Only the last published estimate per contact in this revolution.
    /// Discarded at the end of the turn, never used as a detection.
    reports: BTreeMap<u64, [f32; 2]>,
    manual: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Assignment<'a> {
    pub emitter: Emitter,
    pub terrain: Option<&'a Cover>,
    pub sector: Sector,
    pub scanning: bool,
    pub continuous: bool,
    pub aircraft: [Option<u64>; MAX_AIR_TRACKS],
}

pub(super) struct Situation<'a> {
    pub frame: u32,
    pub now: f64,
    pub online: bool,
    pub route: Option<u16>,
    pub base: Option<[f32; 2]>,
    pub emitter: Emitter,
    pub neighbours: &'a [Assignment<'a>],
    pub terrain: Option<&'a Cover>,
    pub relief: Option<&'a super::Relief>,
    pub altitude: f32,
    pub air: &'a [AirReport],
}

impl Situation<'_> {
    fn nearby(&self) -> Vec<Assignment<'_>> {
        self.neighbours
            .iter()
            .filter(|other| other.emitter.distance(self.emitter.center) <= LOCAL)
            .copied()
            .collect()
    }
}

pub(in crate::app::presentation) struct Tracker {
    pub owner: InternedId,
    pub seen: u64,
    pub bearing: u16,
    /// Retain the same endpoints across redraws of a single tick. Only the
    /// mesh and the ground projection use the intermediate heading.
    previous_bearing: Option<u16>,
    drawn_bearing: Option<u16>,
    /// Clockwise arc travelled by a survey since the last picture, in
    /// direction units. A full turn needs one more bit than a bearing.
    pub swept: u32,
    pub mode: Mode,
    pub width: Option<u16>,
    /// Manual elevation belongs to the group. Actual pitch and target do not.
    pub tilt: Option<u8>,
    pub elevation: u8,
    target_elevation: u8,
    aircraft: [Option<u64>; MAX_AIR_TRACKS],
    pub degrees: u16,
    maximum: u16,
    /// Width of the assigned post, independent of a survey or the motor's travel.
    watch_width: u16,
    /// Allow a real radar pulse to reach the chosen post after a survey.
    reacquire_until: f64,
    desired: u16,
    last: u32,
    reviewed: u32,
    guarded: u32,
    due: u32,
    pass: Option<Pass>,
    online: bool,
    moving: bool,
    tracking: bool,
}

pub(in crate::app::presentation) fn direction([dx, dy]: [f32; 2]) -> u16 {
    facing16_from_delta((dx * 256.).round() as i32, (dy * 256.).round() as i32)
}

fn difference(a: u16, b: u16) -> u16 {
    (a.wrapping_sub(b) as i16).unsigned_abs()
}

pub(super) fn course(unit: &ObjectRecord, center: [f32; 2]) -> Option<u16> {
    if !unit.has_destination {
        return None;
    }
    // Do not read the hidden position of a followed object.
    let Some((rx, ry)) = unit.radar_destination else {
        return Some(unit.primary_facing);
    };
    let dx = f32::from(rx) + 0.5 - center[0];
    let dy = f32::from(ry) + 0.5 - center[1];
    (dx * dx + dy * dy > 2.25).then(|| direction([dx, dy]))
}

impl Tracker {
    pub fn new(owner: InternedId, start: u16, frame: u32, maximum: u16) -> Self {
        Self {
            owner,
            seen: 0,
            bearing: start,
            previous_bearing: None,
            drawn_bearing: None,
            swept: 0,
            desired: start,
            mode: Mode::Auto,
            width: None,
            tilt: None,
            elevation: REST_TILT,
            target_elevation: REST_TILT,
            aircraft: [None; MAX_AIR_TRACKS],
            degrees: maximum,
            maximum,
            watch_width: maximum,
            reacquire_until: 0.,
            last: frame,
            reviewed: frame,
            guarded: frame,
            due: frame.saturating_add(FIRST_PASS),
            pass: None,
            online: false,
            moving: false,
            tracking: false,
        }
    }

    /// Only a held compass direction is an operator setting. Auto and
    /// Air Track derive bearings from each vehicle's own situation.
    pub fn steering_order(&self) -> Order {
        if self.mode == Mode::Hold {
            Order::Point(self.desired)
        } else {
            Order::Mode(self.mode)
        }
    }

    pub fn next_width(&self) -> Option<u16> {
        match self.width {
            None => Some(self.maximum),
            Some(n) if n > 90 => Some(90),
            Some(n) if n > 60 => Some(60),
            Some(_) => None,
        }
    }

    /// Ordered from widest to longest reach. A fixed operator setting
    /// removes the trade-off, even when direction is automatic.
    fn widths(&self) -> [u16; 3] {
        match self.width {
            Some(fixed) => [fixed; 3],
            None => [self.maximum, self.maximum.min(90), self.maximum.min(60)],
        }
    }

    fn target_width(&self) -> u16 {
        if let Some(fixed) = self.width {
            fixed
        } else if self.searching_air() || self.pass.as_ref().is_some_and(|pass| !pass.manual) {
            self.maximum.min(60)
        } else if self.scanning() {
            self.maximum.min(90)
        } else {
            self.watch_width
        }
    }

    pub fn linked(&self) -> bool {
        self.online
    }

    /// A passenger has no active return or reserved target. The operator's
    /// mode, held bearing, width and tilt still belong to this vehicle.
    pub fn stow(&mut self, frame: u32) {
        self.last = frame;
        self.previous_bearing = None;
        self.drawn_bearing = None;
        self.online = false;
        self.swept = 0;
        self.pass = None;
        self.aircraft = [None; MAX_AIR_TRACKS];
        self.tracking = false;
        self.moving = false;
        self.elevation = 0;
        self.target_elevation = 0;
    }

    pub(super) fn present_turn(&mut self, fraction: Option<f32>) -> Option<u16> {
        self.drawn_bearing = self
            .previous_bearing
            .zip(fraction)
            .map(|(from, phase)| {
                super::super::unit_motion::facing_between(from, self.bearing, phase)
            })
            .filter(|&bearing| bearing != self.bearing);
        self.drawn_bearing
    }

    pub(super) fn displayed_bearing(&self) -> u16 {
        self.drawn_bearing.unwrap_or(self.bearing)
    }

    fn searching_air(&self) -> bool {
        self.mode == Mode::AirTrack && !self.following_air() && self.pass.is_none()
    }

    fn rotating(&self) -> bool {
        self.mode == Mode::Spin || self.searching_air()
    }

    pub fn scanning(&self) -> bool {
        self.pass.is_some() || self.rotating()
    }

    pub fn turning(&self) -> bool {
        self.online && (self.scanning() || self.desired != self.bearing)
    }

    pub(super) fn tracked_aircraft(&self) -> [Option<u64>; MAX_AIR_TRACKS] {
        self.aircraft
    }

    /// Dedicated air search and established tracks use the full air range.
    /// A fixed aperture still determines the base range.
    pub fn air_reach(&self) -> f32 {
        1.5 * arc_reach(self.widths()[2])
    }

    /// Only a dedicated air search may initiate a distant radar return.
    /// Electronic steering keeps an established track when the panel lags.
    pub(super) fn receives_air(
        &self,
        emitter: Emitter,
        relief: &super::Relief,
        id: u64,
        at: [f32; 3],
    ) -> bool {
        if !self.online || self.pass.as_ref().is_some_and(|pass| pass.manual) {
            return false;
        }
        let [x, y, _] = at;
        let range = emitter.distance([x, y]);
        if range > self.air_reach() {
            return false;
        }
        if !self.aircraft.contains(&Some(id)) {
            if self.mode != Mode::AirTrack {
                return false;
            }
            // Include the angle swept since the last picture, even across
            // north. A fast jet can cross the beam between two frames.
            let bearing = direction([x - emitter.center[0], y - emitter.center[1]]);
            let half = (u32::from(self.degrees) * 65536 + 360) / 720;
            let behind = self.bearing.wrapping_add(half as u16).wrapping_sub(bearing);
            if range >= 0.85 && u32::from(behind) > 2 * half + self.swept {
                return false;
            }
        }
        emitter.clear_to_air(relief, at)
    }

    pub fn air_track_count(&self) -> usize {
        self.aircraft.iter().flatten().count()
    }

    pub fn following_air(&self) -> bool {
        self.air_track_count() != 0
    }

    /// Auto resumes ground coverage when the lock is lost. Dedicated
    /// Air Track keeps the ground clear even between aircraft.
    pub(super) fn air_only(&self) -> bool {
        self.mode == Mode::AirTrack || self.following_air()
    }

    pub fn tilting(&self) -> bool {
        self.elevation != self.target_elevation
    }

    pub fn status(&self) -> &'static str {
        if !self.online {
            "NO LINK"
        } else if self.searching_air() {
            "Air search"
        } else if self.scanning() {
            "SWEEP"
        } else if self.following_air() {
            "AIR"
        } else if self.turning() {
            "TURNING"
        } else if self.mode == Mode::Hold {
            "LOCKED"
        } else if self.moving {
            "EN ROUTE"
        } else if self.tracking {
            "TRACKING"
        } else {
            "WATCH"
        }
    }

    pub fn order(&mut self, order: Order) {
        match order {
            Order::Tilt(tilt) => {
                self.tilt = tilt.map(|angle| angle.min(MAX_TILT));
            }
            Order::Width(width) => {
                self.width = width.map(|n| n.clamp(1, self.maximum));
                self.reacquire_until = 0.;
            }
            Order::Scan => {
                if self.online && !self.scanning() {
                    self.begin_pass(true);
                }
            }
            Order::Point(_) | Order::Mode(_) => {
                self.pass = None;
                // A switch between automatic and dedicated air tracking
                // must not lose an aircraft beyond the initial search range.
                if !matches!(order, Order::Mode(Mode::Auto | Mode::AirTrack)) {
                    self.aircraft = [None; MAX_AIR_TRACKS];
                }
                self.tracking = false;
                self.moving = false;
                self.reacquire_until = 0.;
                self.watch_width = self.maximum;
                self.mode = if let Order::Mode(mode) = order {
                    mode
                } else {
                    Mode::Hold
                };
                self.desired = if let Order::Point(bearing) = order {
                    bearing
                } else {
                    self.bearing
                };
                self.guarded = self.last.saturating_sub(GUARD);
                self.reviewed = self.last.saturating_sub(REVIEW);
                self.due = self.last.saturating_add(FIRST_PASS);
            }
        }
    }

    fn begin_pass(&mut self, manual: bool) {
        self.pass = Some(Pass {
            remaining: 65536,
            reports: BTreeMap::new(),
            manual,
        });
        self.tracking = false;
        self.reacquire_until = 0.;
    }

    /// A neighbouring panel can reserve a direction without revealing any
    /// unobserved targets. A sweep temporarily leaves its old post reserved.
    pub(super) fn assignment<'a>(
        &self,
        emitter: Emitter,
        terrain: Option<&'a Cover>,
    ) -> Assignment<'a> {
        Assignment {
            emitter,
            terrain,
            sector: Sector {
                bearing: self.desired,
                degrees: self.width.unwrap_or(self.watch_width),
            },
            scanning: self.pass.is_some(),
            continuous: self.rotating(),
            aircraft: self.aircraft,
        }
    }

    // Keep the same beam on each aircraft through crossings. A free beam
    // picks up the nearest unassigned return, with stable ID breaking ties.
    fn air_aim(&self, here: &Situation<'_>) -> Option<AirAim> {
        if !here.online
            || !matches!(self.mode, Mode::Auto | Mode::AirTrack)
            || self.pass.as_ref().is_some_and(|p| p.manual)
        {
            return None;
        }
        let widths = self.widths();
        let mut tracks = [None; MAX_AIR_TRACKS];
        let mut nearest: [Option<(f32, AirReport)>; MAX_AIR_TRACKS] = [None; MAX_AIR_TRACKS];
        for &report in here.air {
            let [x, y, _] = report.at;
            let range = here.emitter.distance([x, y]);
            let slot = self.aircraft.iter().position(|&id| id == Some(report.id));
            if here
                .neighbours
                .iter()
                .any(|a| a.aircraft.contains(&Some(report.id)))
            {
                continue;
            }
            // Auto only gets extended range after acquiring a track.
            if self.mode == Mode::AirTrack || slot.is_some() {
                if range > self.air_reach()
                    || here
                        .relief
                        .is_some_and(|r| !here.emitter.clear_to_air(r, report.at))
                {
                    continue;
                }
            } else if range > arc_reach(widths[2])
                || here.terrain.is_some_and(|mask| !mask.sees([x, y]))
            {
                continue;
            }
            if let Some(index) = slot {
                tracks[index] = Some((range, report));
            } else if let Some(index) = nearest
                .iter()
                .position(|other| other.is_none_or(|(r, p)| (range, report.id) < (r, p.id)))
            {
                nearest[index..].rotate_right(1);
                nearest[index] = Some((range, report));
            }
        }
        let mut fresh = nearest.into_iter().flatten();
        for track in &mut tracks {
            if track.is_none() {
                *track = fresh.next();
            }
        }

        // Centre the physical face between the outermost tracks. Unwrap
        // bearings around the first track so crossing north stays smooth.
        let [x, y] = here.emitter.center;
        let mut anchor = None;
        let (mut left, mut right) = (0, 0);
        let mut tilt = 0.;
        let mut count = 0.;
        let mut farthest = 0_f32;
        for (range, report) in tracks.into_iter().flatten() {
            let [tx, ty, tz] = report.at;
            let bearing = if range < 0.85 {
                self.desired
            } else {
                direction([tx - x, ty - y])
            };
            let offset = i32::from(bearing.wrapping_sub(*anchor.get_or_insert(bearing)) as i16);
            left = left.min(offset);
            right = right.max(offset);
            let angle = ((tz - here.altitude) / 256.)
                .atan2(range.max(0.5))
                .to_degrees();
            tilt += (angle + 6.).clamp(21., f32::from(MAX_TILT));
            count += 1.;
            farthest = farthest.max(range);
        }
        Some(AirAim {
            aircraft: tracks.map(|track| track.map(|(_, report)| report.id)),
            bearing: anchor?.wrapping_add(((left + right) / 2) as u16),
            elevation: (tilt / count).round() as u8,
            degrees: widths
                .into_iter()
                .find(|&w| farthest <= self.safe_reach(w))
                .unwrap_or(widths[2]),
        })
    }

    // Leave room for measurement error and motion. Open up a little later
    // than we narrow so a drifting mark near 30 or 36 cells cannot chatter.
    fn safe_reach(&self, width: u16) -> f32 {
        arc_reach(width) - if width > self.watch_width { 3.0 } else { 2.0 }
    }

    pub(super) fn steer(
        &mut self,
        here: Situation<'_>,
        reports: impl Iterator<Item = (u64, [f32; 2])>,
    ) -> Sector {
        let frame = here.frame;
        let elapsed = frame.saturating_sub(self.last);
        self.last = frame;
        self.swept = 0;
        let first = here.online && !self.online;
        if elapsed != 0 || first || !here.online {
            self.previous_bearing =
                (elapsed == 1 && self.online && here.online).then_some(self.bearing);
        }
        self.drawn_bearing = None;
        self.online = here.online;
        let aim = self.air_aim(&here);
        let was_airborne = self.following_air();
        self.aircraft = aim.map(|p| p.aircraft).unwrap_or_default();
        self.target_elevation = if here.online {
            let search_tilt = if self.mode == Mode::AirTrack {
                21
            } else {
                REST_TILT
            };
            self.tilt
                .unwrap_or_else(|| aim.map_or(search_tilt, |p| p.elevation))
        } else {
            0
        };
        let step = elapsed.min(u32::from(MAX_TILT)) as u8;
        self.elevation = self.target_elevation.clamp(
            self.elevation.saturating_sub(step),
            self.elevation.saturating_add(step),
        );
        if !here.online {
            self.pass = None;
            self.moving = false;
            self.tracking = false;
            return Sector {
                bearing: self.bearing,
                degrees: self.degrees,
            };
        }
        let dt = if first { 0 } else { elapsed };
        if first || aim.is_some() || here.route.is_some() {
            self.reacquire_until = 0.;
        }
        if first {
            self.watch_width = self.maximum;
            self.due = frame.saturating_add(FIRST_PASS);
            self.guarded = frame;
        }

        if aim.is_some() {
            // Only an automatic survey can be interrupted. A requested
            // revolution, like the other manual modes, keeps its course.
            self.pass = None;
            self.due = frame.saturating_add(FIRST_PASS);
        } else if was_airborne {
            self.watch_width = self.maximum;
            self.guarded = frame.saturating_sub(GUARD);
            self.reviewed = frame.saturating_sub(REVIEW);
            self.tracking = false;
        }
        // A new drive order takes precedence over an automatic survey.
        if self.mode == Mode::Auto
            && here.route.is_some()
            && self.pass.as_ref().is_some_and(|p| !p.manual)
        {
            self.pass = None;
            self.moving = false;
        }
        if self.rotating() {
            let travel = if self.mode == Mode::Spin {
                // Subtract absolute phases so fractional steps add up to an
                // exact revolution even if the renderer skips some ticks.
                let phase = |tick: u32| u64::from(tick) * 65536 / SPIN_TICKS;
                phase(frame) - phase(frame - dt)
            } else {
                u64::from(dt) * u64::from(SWEEP)
            };
            self.swept = travel.min(65536) as u32;
            self.bearing = self.bearing.wrapping_add(travel as u16);
            self.desired = self.bearing;
        } else if let Some(pass) = self.pass.take() {
            self.advance_pass(pass, dt, &here, reports);
        } else {
            match self.mode {
                Mode::Auto | Mode::AirTrack => {
                    // Air Track searches continuously above when there is
                    // no fix, so only Auto can enter the ground survey.
                    self.automatic(&here, first, aim, reports.map(|(_, at)| at))
                }
                Mode::Hold => {}
                Mode::Spin => unreachable!(),
            }
            if self.seen == 0 {
                self.bearing = self.desired;
            } else if self.pass.is_none() {
                if self.bearing != self.desired && self.reacquire_until > 0. {
                    self.reacquire_until = here.now + sweep::PERIOD;
                }
                let limit = dt.saturating_mul(TURN).min(32768) as i32;
                let delta = i32::from(self.desired.wrapping_sub(self.bearing) as i16);
                self.bearing = self.bearing.wrapping_add(delta.clamp(-limit, limit) as u16);
            }
        }
        let target = self.target_width();
        let change = dt.saturating_mul(WIDTH_STEP).min(360) as u16;
        self.degrees = target.clamp(
            self.degrees.saturating_sub(change),
            self.degrees.saturating_add(change),
        );
        Sector {
            bearing: self.bearing,
            degrees: self.degrees,
        }
    }

    fn advance_pass(
        &mut self,
        mut pass: Pass,
        dt: u32,
        here: &Situation<'_>,
        reports: impl Iterator<Item = (u64, [f32; 2])>,
    ) {
        // Narrow before rotating so even the first bearing gets the full
        // survey range. A Scan once order keeps its original timing.
        let narrow = self.widths()[2];
        let prepare = if pass.manual {
            0
        } else {
            u32::from(self.degrees.saturating_sub(narrow)).div_ceil(WIDTH_STEP)
        };
        let completed = pass.remaining == 0;
        self.swept = dt
            .saturating_sub(prepare)
            .saturating_mul(SWEEP)
            .min(pass.remaining);
        self.bearing = self.bearing.wrapping_add(self.swept as u16);
        pass.remaining -= self.swept;

        // Reports across the starting bearing need not be on screen together.
        // Retain one fix per ID, even if several receivers or sweeps saw it.
        if self.mode == Mode::Auto
            && (pass.remaining == 0 || here.frame.saturating_sub(self.reviewed) >= REVIEW / 2)
        {
            self.reviewed = here.frame;
            let reach = arc_reach(narrow);
            for (id, at) in reports {
                if here.emitter.distance(at) <= reach {
                    pass.reports.insert(id, at);
                } else {
                    // A scout can report the same unit leaving our reach.
                    pass.reports.remove(&id);
                }
            }
        }
        // The return from the last bearing arrives after steering. Keep
        // that bearing at full range through the receiver update, then
        // include its report in the decision on the next simulation tick.
        if pass.remaining != 0 || (!pass.manual && (!completed || dt == 0)) {
            self.pass = Some(pass);
            return;
        }
        self.watch_width = self.maximum;
        if self.mode == Mode::Auto && !pass.reports.is_empty() {
            let best = self.watch(here, pass.reports.into_values(), &here.nearby());
            if best.score > 0 {
                self.desired = best.goal;
                self.watch_width = best.degrees;
                self.tracking = true;
                self.reacquire_until = here.now + sweep::PERIOD;
            }
        }
        self.due = here.frame.saturating_add(REST);
        self.guarded = here.frame;
        self.moving = false;
    }

    fn automatic(
        &mut self,
        here: &Situation<'_>,
        first: bool,
        aim: Option<AirAim>,
        reports: impl Iterator<Item = [f32; 2]>,
    ) {
        let frame = here.frame;
        let changed_course = !self.moving
            || here
                .route
                .is_some_and(|ahead| difference(ahead, self.desired) >= 2 * STEP);
        self.moving = here.route.is_some() && aim.is_none();
        if let Some(target) = aim {
            self.desired = target.bearing;
            self.watch_width = target.degrees;
            self.tracking = true;
            return;
        }
        if let Some(ahead) = here.route {
            if changed_course {
                self.desired = ahead;
            }
            // Keep looking along the route. Only the width responds to
            // reports ahead, so a contact behind us cannot turn the panel.
            if changed_course || frame.saturating_sub(self.reviewed) >= REVIEW {
                self.reviewed = frame;
                self.watch_width = self.watch(here, reports, &here.nearby()).degrees;
            }
            self.guarded = frame;
            self.tracking = false;
            return;
        }
        if first {
            let open = here
                .base
                .filter(|&at| here.emitter.distance(at) > 1.0)
                .map_or(self.bearing, |[x, y]| {
                    direction([here.emitter.center[0] - x, here.emitter.center[1] - y])
                });
            self.desired = clear_bearing(open, self.width.unwrap_or(self.maximum), &here.nearby());
            return;
        }
        if self.turning()
            || here.now < self.reacquire_until
            || frame.saturating_sub(self.guarded) < GUARD
            || frame.saturating_sub(self.reviewed) < REVIEW
        {
            return;
        }
        self.reacquire_until = 0.;
        self.reviewed = frame;
        let nearby = here.nearby();
        if frame >= self.due && !nearby.iter().any(|p| p.scanning) {
            self.begin_pass(false);
            return;
        }
        let chosen = self.watch(here, reports, &nearby);
        if self.tracking && chosen.score == 0 {
            // Recheck a lost group sooner than a quiet post.
            self.due = self.due.min(frame.saturating_add(FIRST_PASS));
        }
        self.tracking = chosen.score > 0;
        self.watch_width = chosen.degrees;
        let goal = if self.tracking {
            chosen.goal
        } else {
            clear_bearing(self.desired, self.width.unwrap_or(self.maximum), &nearby)
        };
        if difference(goal, self.desired) >= STEP {
            self.desired = goal;
            self.guarded = frame;
        }
    }
}

/// Prefer the nearest clear arc. If the circle is full, pick the bearing
/// with the least total overlap. Leave room for the other panel to reopen.
fn clear_bearing(request: u16, width: u16, neighbours: &[Assignment<'_>]) -> u16 {
    let cost = |aim| {
        neighbours
            .iter()
            .filter(|p| !p.continuous)
            .map(|p| {
                let spacing = u32::from(width + p.sector.degrees) * 32768 / 360;
                spacing.saturating_sub(u32::from(difference(aim, p.sector.bearing)))
            })
            .sum::<u32>()
    };
    if neighbours.is_empty() || cost(request) <= u32::from(STEP) {
        return request;
    }
    (0..32u16)
        .map(|i| request.wrapping_add(i * STEP))
        .min_by_key(|&aim| (cost(aim), difference(aim, request)))
        .unwrap_or(request)
}

#[derive(Clone, Copy)]
struct Watch {
    goal: u16,
    degrees: u16,
    score: u32,
}

impl Tracker {
    /// Score the same public reports at all usable ranges. A broad view
    /// wins ties, but a narrow view can bring a distant group into reach.
    fn watch(
        &self,
        here: &Situation<'_>,
        reports: impl Iterator<Item = [f32; 2]>,
        neighbours: &[Assignment<'_>],
    ) -> Watch {
        let widths = self.widths();
        let reach = widths.map(|w| arc_reach(w).powi(2));
        let safe = widths.map(|w| self.safe_reach(w).powi(2));
        let mut bins = [[0u32; 32]; 3];
        for [x, y] in reports {
            let dx = x - here.emitter.center[0];
            let dy = y - here.emitter.center[1];
            let range = dx * dx + dy * dy;
            if !(4.0..=reach[2]).contains(&range)
                || here.terrain.is_some_and(|mask| !mask.sees([x, y]))
            {
                continue;
            }
            if neighbours.iter().any(|peer| {
                if peer.continuous
                    || peer.emitter.distance([x, y]) > arc_reach(peer.sector.degrees)
                    || peer.terrain.is_some_and(|mask| !mask.sees([x, y]))
                {
                    return false;
                }
                let [a, b] = peer.emitter.center;
                let toward = direction([x - a, y - b]);
                u32::from(difference(toward, peer.sector.bearing))
                    <= u32::from(peer.sector.degrees) * 32768 / 360
            }) {
                continue;
            }
            let index = usize::from(step32_from_facing16(direction([dx, dy])));
            let weight = if range < 12. * 12. { 3 } else { 2 };
            for i in 0..3 {
                if range <= reach[i] {
                    bins[i][index] += weight * if range > safe[i] { 3 } else { 4 };
                }
            }
        }
        let mut best = Watch {
            goal: self.desired,
            degrees: widths[0],
            score: 0,
        };
        for (i, degrees) in widths.into_iter().enumerate() {
            if (i > 0 && degrees == widths[i - 1]) || bins[i] == [0; 32] {
                continue;
            }
            let candidate = Watch::aim(&bins[i], self.desired, degrees, here.route.is_some());
            if candidate.score > best.score {
                best = candidate;
            }
        }
        best
    }
}

impl Watch {
    fn aim(bins: &[u32; 32], bearing: u16, degrees: u16, on_course: bool) -> Self {
        let half = (u32::from(degrees) * 32768 / 360).max(1);
        let score = |aim: u16| {
            bins.iter()
                .enumerate()
                .map(|(i, &weight)| {
                    let separation = u32::from(difference(i as u16 * STEP, aim));
                    if separation > half {
                        0
                    } else {
                        weight * (20 - 8 * separation / half)
                    }
                })
                .sum::<u32>()
        };
        if on_course {
            return Self {
                goal: bearing,
                degrees,
                score: score(bearing),
            };
        }
        let best = (0u16..32)
            .map(|i| i * STEP)
            .max_by_key(|&at| (score(at), std::cmp::Reverse(difference(at, bearing))))
            .unwrap_or(bearing);
        let goal = if score(best) * 4 > score(bearing) * 5 {
            best
        } else {
            bearing
        };
        Self {
            goal,
            degrees,
            score: score(goal),
        }
    }
}

#[cfg(all(test, tests_app_presentation))]
#[path = "steering_tests.rs"]
mod tests;
