//! Presentation history for visible ground and flying units. A tick supplies
//! the endpoints. A successful present supplies the picker's geometry. SHP
//! infantry keep the committed DoType, stage and facing on each extra draw.

use std::cell::RefCell;

use super::frame::ObjectRecord;
use super::instances::EntityDrawBand;
use super::render_pose::RenderPose;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::movement::slope_transition::SlopeRenderPhase;
use crate::util::lookup_hash::LookupMap;

/// The previous interpolation setting treated a step larger than a cell and
/// a half on any world axis as a placement, even without a teleport flag.
const MAX_STEP_LEPTONS: u32 = 384;

/// The hull offset, tilt and ground projection the locomotor's draw
/// resolved at this tick. A hovering hull can rock or climb without
/// changing the ground point beneath it.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct AirPose {
    pub(crate) body_offset_y: f32,
    pub(crate) tilt: [f32; 2],
    /// Projected XY at world Z zero. A climb alone leaves this row still.
    pub(crate) ground_y: f32,
}

fn screen_axis(from: f32, to: f32, fraction: f32, pixel_aligned: bool) -> f32 {
    let at = from + (to - from) * fraction;
    if pixel_aligned {
        (at + 0.5).floor()
    } else {
        at
    }
}

/// The slope phase of a hull drawn `fraction` of the way from one picture to
/// the next. Drive/Ship's ramp blend (`0x004AF9B0`) eases a hull onto its
/// cell's slope over three frames; between pictures its weight moves with
/// the body, on a finer denominator (the blend reads only the ratio). A hull
/// retargeted part way starts from its new transition's first slope, where
/// the native picture after the retarget has turned. Neither endpoint on
/// the same transition (a snap) keeps the newer one.
fn slope_between(
    from: Option<SlopeRenderPhase>,
    to: Option<SlopeRenderPhase>,
    fraction: f32,
) -> Option<SlopeRenderPhase> {
    use SlopeRenderPhase::{Stable, Transition};
    let (Some(from), Some(to)) = (from, to) else {
        return to;
    };
    let (from_slope, to_slope, start, end, den) = match (from, to) {
        _ if from == to => return Some(to),
        (
            Transition {
                from_slope,
                to_slope,
                phase_num,
                phase_den,
            },
            Stable(slope),
        ) if slope == to_slope => (
            from_slope,
            to_slope,
            phase_num,
            i32::from(phase_den),
            phase_den,
        ),
        (_, Stable(_)) => return Some(to),
        (
            Transition {
                from_slope: was_from,
                to_slope: was_to,
                phase_num: start,
                phase_den: was_den,
            },
            Transition {
                from_slope,
                to_slope,
                phase_num,
                phase_den,
            },
        ) if (was_from, was_to, was_den) == (from_slope, to_slope, phase_den) => {
            (from_slope, to_slope, start, phase_num, phase_den)
        }
        (
            _,
            Transition {
                from_slope,
                to_slope,
                phase_num,
                phase_den,
            },
        ) => (from_slope, to_slope, 0, phase_num, phase_den),
    };
    let den = den.max(1);
    let scale = u8::MAX / den;
    let [start, end] = [start, end].map(f64::from);
    let phase = start + (end - start) * f64::from(fraction);
    Some(Transition {
        from_slope,
        to_slope,
        phase_num: (phase * f64::from(scale)).round() as i32,
        phase_den: den * scale,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Transform {
    anchor: [f32; 2],
    body: u16,
    turret: u16,
    barrel: u16,
    /// The Drive/Ship hull's slope phase ([`RenderPose::slope`]).
    slope: Option<SlopeRenderPhase>,
}

/// The short way around a full turn, including a crossing of north.
pub(super) fn facing_between(from: u16, to: u16, fraction: f32) -> u16 {
    let delta = to.wrapping_sub(from) as i16;
    (i32::from(from) + (f32::from(delta) * fraction).round() as i32) as u16
}

impl Transform {
    fn of(pose: RenderPose) -> Self {
        Self {
            anchor: pose.screen,
            body: pose.body,
            turret: pose.turret,
            barrel: pose.barrel,
            slope: pose.slope,
        }
    }

    fn between(self, to: Self, fraction: f32, pixel_aligned: bool) -> Self {
        if fraction == 0.0 {
            return self;
        }
        if fraction >= 1.0 || self == to {
            return to;
        }
        let facing = |from, to| facing_between(from, to, fraction);
        Self {
            // At native zoom the voxel shader places geometry on whole pixels.
            // Round the common anchor once so all its pieces share the depth
            // row. Other zooms draw the fractional world point.
            anchor: std::array::from_fn(|axis| {
                screen_axis(self.anchor[axis], to.anchor[axis], fraction, pixel_aligned)
            }),
            body: facing(self.body, to.body),
            turret: facing(self.turret, to.turret),
            barrel: facing(self.barrel, to.barrel),
            slope: slope_between(self.slope, to.slope, fraction),
        }
    }
}

/// Only the transform and its continuity guards survive a picture. A full
/// ObjectRecord includes status, drawing and sidebar facts we never need here.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UnitSample {
    previous: Transform,
    current: Transform,
    air_previous: AirPose,
    air_current: AirPose,
    location: DriveCoord,
    /// Previous confirmed XYZ minus current, in world leptons. Sampling the
    /// same displacement at a shadow's own world point keeps its terrain
    /// and bridge queries in step with the visible vehicle.
    previous_delta: [i32; 3],
    type_id: InternedId,
    locomotor: LocomotorKind,
    /// SHP infantry's current action. A change of action starts a fresh
    /// segment; successive animation stages of its walk use the same pair.
    infantry_doing: Option<i32>,
    shp: bool,
    band: EntityDrawBand,
    on_bridge: bool,
    hover_slope: u8,
    parasite_infested: bool,
    last_fire: i64,
    /// Independent hull and turret choices. Keep the transforms above raw.
    voxel: [VoxelFacing; 2],
}

/// A tiny heading correction across a sector edge can flip a voxel 11.25°
/// back and forth. Show the first crossing on time. Near that same edge,
/// ignore a brief reversal, including its return leg between ticks.
#[derive(Debug, Clone, Copy, Default)]
struct VoxelFacing {
    step: u8,
    recent: u8,
    reversed: u8,
    hold: bool,
    // A committed crossing can reverse before an interpolated picture
    // reaches it. A hold must never cause the switch it tries to avoid.
    waiting: bool,
}

impl VoxelFacing {
    const STEP: u16 = (65536 / crate::render::vxl_raster::VOXEL_FACING_STEPS) as u16;
    const MARGIN: u16 = Self::STEP / 8; // 1.40625 degrees
    const RECENT_TICKS: u8 = 32;
    const MAX_REVERSAL_TICKS: u8 = 2;

    /// Advance once per simulation tick, never per redraw. Small corrections
    /// can recur many ticks apart. Only guard a larger crossing against
    /// an immediate bounce if it was part of an ongoing turn. A single
    /// course change from steady flight can settle on either side.
    fn advance(self, prior: u16, from: u16, to: u16, moving: bool) -> Self {
        use crate::render::vxl_raster::voxel_facing_step_u16 as step;
        if from == to && (!moving || self.recent == 0) {
            return Self::default();
        }
        let delta = to.wrapping_sub(from) as i16;
        let small = delta.unsigned_abs() < Self::MARGIN;
        let target = step(to);
        let crossed = step(from) != target;
        let mut next = Self {
            step: target,
            ..Self::default()
        };
        if crossed {
            next.recent = if small {
                Self::RECENT_TICKS
            } else {
                u8::from((from.wrapping_sub(prior) as i16).signum() == delta.signum())
            };
        }
        if self.recent == 0 || !small {
            return next;
        }

        let center = u16::from(self.step) * Self::STEP;
        let distance = (to.wrapping_sub(center) as i16).unsigned_abs();
        if distance.abs_diff(Self::STEP / 2) > Self::MARGIN {
            return next;
        }
        if !crossed {
            next.recent = self.recent - 1;
        }
        if target == self.step {
            next.hold = self.reversed != 0;
        } else if self.reversed < Self::MAX_REVERSAL_TICKS {
            next.step = self.step;
            next.reversed = self.reversed + 1;
            next.hold = true;
        }
        next
    }

    fn facing(self, sampled: u16) -> u16 {
        if !self.hold || self.waiting {
            return sampled;
        }
        // Move only as far as the nearest edge of the held picture. Its
        // center can change the draw order of a turret and barrel.
        let center = u16::from(self.step) * Self::STEP;
        let half = (Self::STEP / 2) as i16;
        let offset = sampled.wrapping_sub(center) as i16;
        center.wrapping_add_signed(offset.clamp(-half, half - 1))
    }
}

impl UnitSample {
    fn continuous_with(&self, next: &Self) -> bool {
        let (a, b) = (self.location, next.location);
        self.type_id == next.type_id
            && self.locomotor == next.locomotor
            && self.infantry_doing == next.infantry_doing
            && self.shp == next.shp
            && self.on_bridge == next.on_bridge
            // A disabled hover settling onto a ramp takes a different native
            // draw matrix. A squid attaching/releasing its host changes the
            // grapple relation at the confirmed point.
            && self.hover_slope == next.hover_slope
            && self.parasite_infested == next.parasite_infested
            // The flash and projectile start at the authoritative muzzle on
            // this frame. Its vehicle must be at the same endpoint.
            && self.last_fire == next.last_fire
            && a.x.abs_diff(b.x) <= MAX_STEP_LEPTONS
            && a.y.abs_diff(b.y) <= MAX_STEP_LEPTONS
            && a.z.abs_diff(b.z) <= MAX_STEP_LEPTONS
    }

    fn moved(&self) -> bool {
        self.previous != self.current
            || self.air_previous != self.air_current
            // A climb can move the ground shadow even when the airframe's
            // projected anchor and tilt happen to stay on the same pixel.
            || (matches!(self.locomotor, LocomotorKind::Jumpjet | LocomotorKind::Fly | LocomotorKind::Hover)
                && self.previous_delta != [0; 3])
    }

    fn planar_sort_delta(&self) -> i32 {
        self.previous_delta[0] + self.previous_delta[1]
    }
}

#[derive(Debug, Default)]
struct Picture {
    units: LookupMap<u64, UnitSample>,
    frame: u32,
    fraction: Option<f32>,
    pixel_aligned: bool,
    moving: usize,
    /// Even an airborne mover can supply the sort adjustment for a Ground
    /// attachment. Only movement along X+Y changes those native keys.
    planar_moves: usize,
}

impl Picture {
    fn begin(&mut self, frame: u32, fraction: Option<f32>, zoom: f32) {
        self.units.clear();
        self.moving = 0;
        self.planar_moves = 0;
        self.frame = frame;
        self.pixel_aligned = (zoom - 1.0).abs() < 0.001;
        self.fraction = fraction
            .filter(|f| f.is_finite())
            .map(|f| f.clamp(0.0, 1.0));
    }

    fn transform(&self, sample: UnitSample) -> Transform {
        sample.previous.between(
            sample.current,
            self.fraction.unwrap_or(1.0),
            self.pixel_aligned,
        )
    }

    /// Aircraft's doubled Fly Draw_Point is added before the sprite rounds
    /// to a screen pixel. Its hit test uses that same final row.
    fn fly_body_y(&self, sample: UnitSample) -> f32 {
        let from = sample.previous.anchor[1] + sample.air_previous.body_offset_y;
        let to = sample.current.anchor[1] + sample.air_current.body_offset_y;
        let fraction = self.fraction.unwrap_or(1.);
        if fraction == 0. {
            from
        } else if fraction == 1. || from == to {
            to
        } else {
            screen_axis(from, to, fraction, self.pixel_aligned)
        }
    }
}

#[derive(Debug, Default)]
pub struct UnitMotion {
    presented: Picture,
    /// Last presented anchors by stable id, rebuilt on `commit_presented` /
    /// `clear` so `Layer::Input` pickers read plain coordinates without naming
    /// `UnitMotion`.
    painted_anchors: crate::app::types::PaintedAnchors,
    /// Object visitors share the match while constructing a candidate draw.
    /// Readers outside that draw only ever see the last published picture.
    drawing: RefCell<Picture>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct IntermediateKinds {
    pub jumpjet: bool,
    pub fly: bool,
    pub infantry: bool,
    pub ship: bool,
    pub hover: bool,
    pub shp_drive: bool,
}

impl UnitMotion {
    pub(crate) fn clear(&mut self) {
        self.presented.begin(0, None, 1.0);
        self.painted_anchors.units.clear();
        self.painted_anchors.radar_contacts.clear();
        self.drawing.get_mut().begin(0, None, 1.0);
    }

    pub fn begin_draw(&mut self, frame: u32, fraction: Option<f32>, zoom: f32) {
        self.drawing.get_mut().begin(frame, fraction, zoom);
    }

    pub(super) fn draw_fraction(&self) -> Option<f32> {
        self.drawing.borrow().fraction
    }

    pub(super) fn sampling(&self) -> bool {
        self.draw_fraction().is_some()
    }

    pub fn commit_presented(&mut self) {
        std::mem::swap(&mut self.presented, self.drawing.get_mut());
        self.painted_anchors.units.clear();
        self.painted_anchors
            .units
            .reserve(self.presented.units.len());
        for (&id, &row) in &self.presented.units {
            let mut anchor = self.presented.transform(row).anchor;
            if row.locomotor == LocomotorKind::Fly {
                anchor[1] = self.presented.fly_body_y(row);
            }
            self.painted_anchors.units.insert(id, anchor);
        }
    }

    pub fn needs_redraw(&self, frame: u32, fraction: Option<f32>) -> bool {
        let fraction = fraction
            .filter(|f| f.is_finite())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        self.presented.frame == frame
            && self.presented.moving != 0
            && self
                .presented
                .fraction
                .is_some_and(|shown| shown != fraction)
    }

    /// Visible units with distinct endpoints on the last intermediate
    /// present, including independent voxel hull and turret turns.
    pub fn intermediate_units(&self) -> usize {
        if self.presented.fraction.is_some_and(|f| f > 0.0 && f < 1.0) {
            self.presented.moving
        } else {
            0
        }
    }

    /// For the spawn benchmark. Translation witnesses require a displayed
    /// anchor distinct from both endpoints: a 1 px step at native zoom
    /// often leaves no in-between pixel.
    pub fn intermediate_kinds(&self) -> IntermediateKinds {
        let mut kinds = IntermediateKinds::default();
        if self.intermediate_units() != 0 {
            for row in self.presented.units.values() {
                let translation = match (row.infantry_doing, row.locomotor) {
                    (Some(_), _) => Some(&mut kinds.infantry),
                    (None, LocomotorKind::Ship) => Some(&mut kinds.ship),
                    (None, LocomotorKind::Hover) => Some(&mut kinds.hover),
                    (None, LocomotorKind::Drive) if row.shp => Some(&mut kinds.shp_drive),
                    (None, LocomotorKind::Jumpjet) => {
                        kinds.jumpjet |= row.moved();
                        None
                    }
                    (None, LocomotorKind::Fly) => {
                        kinds.fly |= row.moved();
                        None
                    }
                    _ => None,
                };
                if let Some(seen) = translation
                    && !*seen
                    && row.previous.anchor != row.current.anchor
                {
                    let shown = self.presented.transform(*row).anchor;
                    *seen = shown != row.previous.anchor && shown != row.current.anchor;
                }
                if kinds.jumpjet
                    && kinds.fly
                    && kinds.infantry
                    && kinds.ship
                    && kinds.hover
                    && kinds.shp_drive
                {
                    break;
                }
            }
        }
        kinds
    }

    /// Drive, Ship, Hover and Walk belong to Ground. Flyers follow their registered
    /// Display band. A new layer or infantry action starts a fresh pair.
    /// Teleport infantry stay at their confirmed placement, even for a warp
    /// shorter than a cell. Carry, crash, paradrop and weapon lifts have
    /// their own draw paths.
    pub(crate) fn sample(
        &self,
        entity: &ObjectRecord,
        band: EntityDrawBand,
        air: AirPose,
    ) -> Option<UnitSample> {
        let drawing = self.drawing.borrow();
        drawing.fraction?;
        let locomotor = entity.locomotor?;
        let infantry_doing = match (entity.category(), entity.is_voxel(), locomotor, band) {
            (EntityCategory::Infantry, false, LocomotorKind::Walk, EntityDrawBand::Ground)
            | (EntityCategory::Infantry, false, LocomotorKind::Jumpjet, _) => {
                Some(entity.infantry_sprite_pose()?.0)
            }
            (
                EntityCategory::Unit,
                _,
                LocomotorKind::Drive | LocomotorKind::Ship,
                EntityDrawBand::Ground,
            )
            | (EntityCategory::Unit, true, LocomotorKind::Hover, EntityDrawBand::Ground)
            | (EntityCategory::Unit, true, LocomotorKind::Jumpjet, _)
            | (EntityCategory::Aircraft, true, LocomotorKind::Fly, _) => None,
            _ => return None,
        };
        if !entity.is_object_alive()
            // A corpse can still be displayed as IsAlive at zero health.
            || entity.health.current() <= 0
            || entity.inside_transport
            || entity.in_limbo()
            || entity.in_tube
            || entity.on_carryall
            || entity.is_falling_down()
            || entity.sinking
            || entity.crashing
            || entity.is_warped_out()
            || entity.is_warping_in()
            || entity.pose.visual_lift != 0.0
        {
            return None;
        }
        let current = Transform::of(entity.pose);
        let mut next = UnitSample {
            previous: current,
            current,
            air_previous: air,
            air_current: air,
            location: entity.hud.location,
            previous_delta: [0; 3],
            type_id: entity.type_ref(),
            locomotor,
            infantry_doing,
            shp: !entity.is_voxel(),
            band,
            on_bridge: entity.on_bridge(),
            hover_slope: if locomotor == LocomotorKind::Hover {
                entity.place.hover_draw_slope
            } else {
                0
            },
            parasite_infested: entity.parasite_infested,
            last_fire: entity.last_fire_frame.frame(),
            voxel: [VoxelFacing::default(); 2],
        };
        if let Some(old) = self.presented.units.get(&entity.stable_id())
            && old.continuous_with(&next)
        {
            if self.presented.frame.wrapping_add(1) == drawing.frame {
                // Reaching cruise altitude can switch a Jumpjet between
                // Air and Top in mid-flight. Start a new position segment
                // as usual, but keep its heading across that handoff.
                let same_band = old.band == next.band;
                if same_band {
                    next.previous = old.current;
                    next.air_previous = old.air_current;
                    next.previous_delta = [
                        old.location.x - next.location.x,
                        old.location.y - next.location.y,
                        old.location.z - next.location.z,
                    ];
                }
                if !next.shp
                    && entity.pose.flight_tilt.is_none()
                    && (same_band
                        || (old.band != EntityDrawBand::Ground
                            && next.band != EntityDrawBand::Ground))
                {
                    let moving =
                        old.location.x != next.location.x || old.location.y != next.location.y;
                    next.voxel = [
                        old.voxel[0].advance(
                            old.previous.body,
                            old.current.body,
                            current.body,
                            moving,
                        ),
                        old.voxel[1].advance(
                            old.previous.turret,
                            old.current.turret,
                            current.turret,
                            moving,
                        ),
                    ];
                }
            } else if self.presented.frame == drawing.frame
                && old.band == next.band
                && old.current == current
                && old.air_current == air
                && old.location == next.location
            {
                next.previous = old.previous;
                next.voxel = old.voxel;
                next.air_previous = old.air_previous;
                next.previous_delta = old.previous_delta;
            }
            // Check the actual last picture on each redraw. A crossing
            // missed by the previous draw can still appear part way
            // through this tick, at the ordinary interpolation time.
            if next.voxel.iter().any(|face| face.hold) {
                let shown = self.presented.transform(*old);
                for (i, raw) in [shown.body, shown.turret].into_iter().enumerate() {
                    let last = old.voxel[i].facing(raw);
                    let face = &mut next.voxel[i];
                    face.waiting = face.hold
                        && crate::render::vxl_raster::voxel_facing_step_u16(last) != face.step;
                }
            }
        }
        if next.shp {
            // Infantry's 0x00518D80 and Unit's SHP selectors choose the
            // current authored facing and animation stage. Only move the
            // origin; a stationary SHP turn uses the new image at once.
            next.previous = Transform {
                anchor: next.previous.anchor,
                ..current
            };
        }
        Some(next)
    }

    /// The pose drawn this picture. Its hull's ramp tilt moves with its body
    /// (`slope_between`).
    pub(super) fn pose(&self, sample: UnitSample, committed: RenderPose) -> RenderPose {
        let pose = self.drawing.borrow().transform(sample);
        RenderPose {
            screen: pose.anchor,
            body: sample.voxel[0].facing(pose.body),
            turret: sample.voxel[1].facing(pose.turret),
            barrel: pose.barrel,
            slope: pose.slope,
            ..committed
        }
    }

    /// Height for Foot's depth seed, using the same fraction as the body.
    pub(super) fn depth_height(&self, sample: UnitSample, current: i32) -> i32 {
        current.saturating_add(
            (sample.previous_delta[2] as f32
                * (1.0 - self.drawing.borrow().fraction.unwrap_or(1.0)))
            .round() as i32,
        )
    }

    pub(super) fn air_pose(&self, sample: UnitSample) -> AirPose {
        let drawing = self.drawing.borrow();
        let fraction = drawing.fraction.unwrap_or(1.);
        let (from, to) = (sample.air_previous, sample.air_current);
        if fraction == 0. {
            return from;
        }
        if fraction >= 1.0 || (from == to && sample.previous == sample.current) {
            return to;
        }
        AirPose {
            body_offset_y: if sample.locomotor == LocomotorKind::Fly {
                drawing.fly_body_y(sample) - drawing.transform(sample).anchor[1]
            } else {
                0.
            },
            tilt: std::array::from_fn(|i| from.tilt[i] + (to.tilt[i] - from.tilt[i]) * fraction),
            ground_y: screen_axis(from.ground_y, to.ground_y, fraction, drawing.pixel_aligned),
        }
    }

    pub(super) fn world_coord(&self, sample: UnitSample, committed: [i32; 3]) -> [i32; 3] {
        let remaining = 1.0 - self.drawing.borrow().fraction.unwrap_or(1.0);
        std::array::from_fn(|axis| {
            committed[axis]
                .saturating_add((sample.previous_delta[axis] as f32 * remaining).round() as i32)
        })
    }

    /// Native Ground order uses world X+Y. The native key of this draw is
    /// already known; move it by the two endpoints' planar displacement.
    pub(super) fn sort_delta(&self, id: u64) -> i32 {
        let drawing = self.drawing.borrow();
        drawing.units.get(&id).map_or(0, |row| {
            (row.planar_sort_delta() as f32 * (1.0 - drawing.fraction.unwrap_or(1.0))).round()
                as i32
        })
    }

    pub(super) fn ground_order_changed(&self) -> bool {
        let drawing = self.drawing.borrow();
        drawing.planar_moves != 0 && drawing.fraction.is_some_and(|phase| phase < 1.0)
    }

    /// Record a body only once the plan has admitted visible pieces. Removing
    /// a body later (for fog) also removes its reason for an extra redraw.
    pub(crate) fn drawn(&self, id: u64, sample: UnitSample) {
        let mut drawing = self.drawing.borrow_mut();
        let old = drawing.units.insert(id, sample);
        drawing.moving += usize::from(sample.moved());
        drawing.moving -= usize::from(old.is_some_and(|row| row.moved()));
        drawing.planar_moves += usize::from(sample.planar_sort_delta() != 0);
        drawing.planar_moves -= usize::from(old.is_some_and(|row| row.planar_sort_delta() != 0));
    }

    pub(super) fn conceal(&self, id: u64) {
        let mut drawing = self.drawing.borrow_mut();
        if let Some(old) = drawing.units.remove(&id) {
            drawing.moving -= usize::from(old.moved());
            drawing.planar_moves -= usize::from(old.planar_sort_delta() != 0);
        }
    }

    /// Added to an attached graphic's native screen point in the current draw.
    pub(crate) fn offset(&self, id: u64) -> [f32; 2] {
        let drawing = self.drawing.borrow();
        if drawing.moving == 0 {
            return [0.0; 2];
        }
        drawing.units.get(&id).map_or([0.; 2], |&row| {
            let anchor = drawing.transform(row).anchor;
            [
                anchor[0] - row.current.anchor[0],
                anchor[1] - row.current.anchor[1],
            ]
        })
    }

    pub(crate) fn painted_anchor(&self, id: u64) -> Option<[f32; 2]> {
        self.painted_anchors.units.get(&id).copied()
    }

    pub fn painted_anchors(&self) -> &crate::app::types::PaintedAnchors {
        &self.painted_anchors
    }

    /// Where this picture's radar contacts show, for the same pickers, and how
    /// far from one the pointer still picks it.
    pub(crate) fn set_radar_contacts(
        &mut self,
        contacts: impl Iterator<Item = (u64, [f32; 2], [f32; 2])>,
        reach: f32,
    ) {
        self.painted_anchors.radar_contacts = contacts
            .map(|(id, world, map)| (id, crate::app::types::PaintedContact { world, map }))
            .collect();
        self.painted_anchors.radar_contact_reach = reach;
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;

    fn placed_status() -> crate::sim::entity_store::HotStatus {
        let mut status = crate::sim::entity_store::HotStatus::default();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status
    }

    fn record_of(entity: &GameEntity) -> ObjectRecord {
        record_of_with_body_facing(entity, crate::sim::movement::FacingClass::default())
    }

    fn record_of_with_body_facing(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
    ) -> ObjectRecord {
        ObjectRecord::of_test_in_with_hot(
            entity,
            body_facing,
            placed_status(),
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
    }

    fn record_of_with_stage_and_body_facing(
        entity: &GameEntity,
        stage_value: i32,
        body_facing: crate::sim::movement::FacingClass,
    ) -> ObjectRecord {
        let mut sim = crate::sim::world::Simulation::new();
        *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
        let needed = entity.type_ref().index().max(entity.owner().index()) as usize + 1;
        let interner = sim.interner_mut_for_test();
        while interner.len() < needed {
            let filler = interner.len();
            interner.intern(&format!("TEST-FILLER-{filler}"));
        }
        sim.entities_mut_for_test().insert(entity.clone());
        *sim.entities_mut_for_test()
            .body_facing_mut_for_test(entity.stable_id())
            .unwrap() = body_facing;
        *sim.entities_mut_for_test()
            .status_mut_for_test(entity.stable_id())
            .unwrap() = placed_status();
        sim.entities_mut_for_test()
            .set_native_stage_value_for_test(entity.stable_id(), stage_value);
        crate::app::presentation::frame::PresentationFrame::of_test(
            &sim,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .object(entity.stable_id())
        .cloned()
        .expect("the inserted entity has a record")
    }

    fn placed_unit(
        name: &str,
        category: EntityCategory,
        kind: LocomotorKind,
        z: i32,
    ) -> GameEntity {
        let mut vehicle =
            GameEntity::test_default_of_category(7, name, "Americans", 10, 10, category);
        vehicle.locomotor = Some(LocomotorState::for_test_kind(kind));
        vehicle.position.put_location(DriveCoord::cell(10, 10, z));
        vehicle
    }

    #[test]
    fn voxel_hysteresis_keeps_every_original_facing_and_wraps_at_north() {
        use crate::render::vxl_raster::voxel_facing_step_u16 as step;
        for n in 0..32u16 {
            let center = n << 11;
            for sign in [-1i16, 1] {
                let near = center.wrapping_add_signed(sign * 930);
                let over = center.wrapping_add_signed(sign * 1100);
                let crossing = VoxelFacing::default().advance(near, near, over, true);
                // The first crossing keeps the original subframe timing.
                for fraction in [0., 0.25, 0.5, 0.75, 1.] {
                    let raw = facing_between(near, over, fraction);
                    assert_eq!(crossing.facing(raw), raw);
                }
                let once = crossing.advance(near, over, near, true);
                let twice = once.advance(over, near, near, true);
                for shown in [once, twice, twice.advance(near, near, over, true)] {
                    let held = shown.facing(near);
                    assert_eq!(step(held), step(over));
                    assert_eq!(step(held.wrapping_add_signed(-sign)), step(near));
                    assert_eq!(shown.facing(over), over);
                }
                // Reversing for longer, stopping or resuming a real turn all release it.
                assert_eq!(twice.advance(near, near, near, true).facing(near), near);
                assert_eq!(once.advance(over, near, near, false).facing(near), near);
                assert_eq!(once.advance(over, near, center, true).facing(near), near);
                for i in 0..32u16 {
                    let exact = i << 11;
                    assert_eq!(once.advance(over, near, exact, true).facing(exact), exact);
                }
                let mut steady = crossing;
                for _ in 0..40 {
                    steady = steady.advance(over, over, over, true);
                }
                assert_eq!(steady.advance(over, over, near, true).facing(near), near);
            }
        }
    }

    #[test]
    fn a_missed_heading_never_appears_just_because_the_course_reverses() {
        use crate::render::vxl_raster::voxel_facing_step_u16 as step;
        let airship = placed_unit("ZEP", EntityCategory::Unit, LocomotorKind::Jumpjet, 500);
        let mut record = record_of(&airship);
        let mut motion = UnitMotion::default();
        let mut show = |tick, fraction, heading| {
            record.pose.body = heading;
            record.hud.location.x = 1000 + tick as i32 * 3;
            motion.begin_draw(tick, Some(fraction), 2.);
            let sample = motion
                .sample(&record, EntityDrawBand::Top, AirPose::default())
                .unwrap();
            let drawn = motion.pose(sample, record.pose).body;
            motion.drawn(airship.stable_id(), sample);
            motion.commit_presented();
            step(drawn)
        };
        // The Kirov receives a new order during steady flight. At 60 Hz
        // neither interpolated draw crosses the edge at 23552.
        assert_eq!(show(1, 1., 23300), 11);
        assert_eq!(show(2, 0.75, 23609), 11);
        assert_eq!(show(3, 0.5, 23456), 11);
        assert_eq!(show(4, 1., 23456), 11);
        // A smaller excursion can also stay between display frames.
        assert_eq!(show(6, 1., 23456), 11);
        assert_eq!(show(7, 0.5, 23600), 11);
        assert_eq!(show(8, 0.5, 23456), 11);
        // If the extra draw reaches the next picture, a reversal on
        // a later draw of that tick should retain it.
        assert_eq!(show(10, 1., 23456), 11);
        assert_eq!(show(11, 0.5, 23600), 11);
        assert_eq!(show(12, 0.25, 23456), 12);
        assert_eq!(show(12, 1., 23456), 12);
        assert_eq!(show(13, 1., 23456), 12);
        assert_eq!(show(14, 1., 23456), 11);
        // When the order's temporary crossing really was visible, let
        // it settle on its next tick instead of prolonging the overshoot.
        assert_eq!(show(16, 1., 23300), 11);
        assert_eq!(show(17, 1., 23609), 12);
        assert_eq!(show(18, 1., 23456), 11);
        // At the end of a sustained turn the Nighthawk bounces straight
        // back across the edge. Keep that final picture on the bounce.
        assert_eq!(show(20, 1., 54508), 27);
        assert_eq!(show(21, 1., 53433), 26);
        assert_eq!(show(22, 1., 52125), 25);
        assert_eq!(show(23, 1., 52358), 25);
        assert_eq!(show(24, 1., 52125), 25);
    }

    #[test]
    fn repeated_displays_keep_the_last_presented_gun_and_hull_independent() {
        let tank = placed_unit("MTNK", EntityCategory::Unit, LocomotorKind::Drive, 0);
        let mut record = record_of(&tank);
        let band = EntityDrawBand::Ground;
        let mut motion = UnitMotion::default();
        let id = tank.stable_id();
        let mut show = |tick, fraction, body, turret, visible: bool| {
            record.pose.body = body;
            record.pose.turret = turret;
            motion.begin_draw(tick, Some(fraction), 1.);
            let sample = motion.sample(&record, band, AirPose::default()).unwrap();
            let pose = motion.pose(sample, record.pose);
            motion.drawn(id, sample);
            if !visible {
                motion.conceal(id);
            }
            motion.commit_presented();
            assert_eq!((record.pose.body, record.pose.turret), (body, turret));
            [pose.body, pose.turret].map(crate::render::vxl_raster::voxel_facing_step_u16)
        };
        assert_eq!(show(7, 1., 15116, 19588, true), [7, 10]);
        assert_eq!(show(8, 1., 15368, 19355, true), [8, 9]);
        for fraction in [0.25, 0.5, 0.75, 1.] {
            assert_eq!(show(9, fraction, 15116, 22400, true)[0], 8);
        }
        assert_eq!(show(9, 1., 15116, 22400, true), [8, 11]);
        assert_eq!(show(10, 1., 15368, 22400, false), [8, 11]);
        // An object hidden for a frame is seen afresh.
        assert_eq!(show(11, 1., 15116, 19355, true), [7, 9]);
    }

    #[test]
    fn climbing_fly_uses_one_body_row_and_the_same_ground_point() {
        let mut jet = placed_unit("ORCA", EntityCategory::Aircraft, LocomotorKind::Fly, 128);
        let mut motion = UnitMotion::default();
        let lower = record_of(&jet);
        let level = AirPose {
            body_offset_y: 4.,
            ground_y: 200.,
            ..Default::default()
        };
        let band = EntityDrawBand::Top;
        motion.begin_draw(4, Some(1.), 1.);
        motion.drawn(jet.stable_id(), motion.sample(&lower, band, level).unwrap());
        motion.commit_presented();
        let [x, y] = lower.pose.screen;
        assert_eq!(motion.painted_anchor(jet.stable_id()), Some([x, y + 4.]));

        jet.position.put_location(DriveCoord::cell(10, 10, 256));
        let upper = record_of(&jet);
        let climb = AirPose {
            body_offset_y: 6.,
            tilt: [0.5, -1.],
            ..level
        };
        motion.begin_draw(5, Some(0.25), 1.);
        let sample = motion.sample(&upper, band, climb).unwrap();
        let physical_y = motion.pose(sample, upper.pose).screen[1];
        let air = motion.air_pose(sample);
        assert!(upper.pose.screen[1] < physical_y && physical_y < lower.pose.screen[1]);
        let body_y = (3. * (y + 4.) + upper.pose.screen[1] + 6.) / 4.;
        assert_eq!(physical_y + air.body_offset_y, (body_y + 0.5).floor());
        assert_eq!(air.ground_y, level.ground_y);
        assert_eq!(air.tilt, [0.125, -0.25]);
        assert_eq!(motion.world_coord(sample, [12, 15, 256]), [12, 15, 160]);
        motion.drawn(jet.stable_id(), sample);
        assert!(!motion.ground_order_changed());
        assert_eq!(
            upper.pose.screen[1] + motion.offset(jet.stable_id())[1],
            physical_y
        );
        motion.commit_presented();
        assert_ne!(air.body_offset_y, 0.);
        assert_eq!(
            motion.painted_anchor(jet.stable_id()),
            Some([x, physical_y + air.body_offset_y])
        );
        assert_eq!(
            motion.intermediate_kinds(),
            IntermediateKinds {
                fly: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn descending_jumpjet_samples_its_height_until_the_ground_band_takes_it() {
        let mut heli = placed_unit("SHAD", EntityCategory::Unit, LocomotorKind::Jumpjet, 232);
        let mut motion = UnitMotion::default();
        let air = AirPose::default();
        let id = heli.stable_id();
        let top = record_of(&heli);
        motion.begin_draw(6, Some(1.), 1.);
        motion.drawn(id, motion.sample(&top, EntityDrawBand::Air, air).unwrap());
        motion.commit_presented();

        let mut descending = DriveCoord::cell(10, 10, 216);
        descending.x += 8;
        heli.position.put_location(descending);
        let low = record_of(&heli);
        motion.begin_draw(7, Some(0.5), 1.);
        let halfway = motion.sample(&low, EntityDrawBand::Air, air).unwrap();
        assert_eq!(motion.depth_height(halfway, 216), 224);
        motion.drawn(id, halfway);
        // A Ground attachment can inherit its airborne parent's sort key.
        assert!(motion.ground_order_changed());
        motion.commit_presented();
        assert_eq!(
            motion.intermediate_kinds(),
            IntermediateKinds {
                jumpjet: true,
                ..Default::default()
            }
        );

        // Jumpjet In_Which_Layer (0x0054B8D0) returns Ground below two
        // levels while this helicopter is still descending.
        heli.position.put_location(DriveCoord::cell(10, 10, 200));
        let landing = record_of(&heli);
        motion.begin_draw(8, Some(0.25), 1.);
        let ground = motion
            .sample(&landing, EntityDrawBand::Ground, air)
            .unwrap();
        assert_eq!(motion.pose(ground, landing.pose), landing.pose);
        assert_eq!(motion.depth_height(ground, 200), 200);
        motion.drawn(id, ground);
        assert!(!motion.ground_order_changed());
        motion.commit_presented();
        assert!(!motion.needs_redraw(8, Some(0.75)));
    }

    #[test]
    fn walking_infantry_uses_the_current_facing_and_stage_at_its_sampled_position() {
        let mut gi = placed_unit("E1", EntityCategory::Infantry, LocomotorKind::Walk, 0);
        gi.set_is_voxel_for_test(false);
        gi.mission_leaf.set_infantry_doing_verified(3).unwrap(); // Walk
        let id = gi.stable_id();
        let band = EntityDrawBand::Ground;
        let air = AirPose::default();
        let mut motion = UnitMotion::default();
        let old = record_of(&gi);
        motion.begin_draw(2, Some(1.), 1.);
        motion.drawn(id, motion.sample(&old, band, air).unwrap());
        motion.commit_presented();

        let mut to = old.hud.location;
        to.x += 128;
        gi.position.put_location(to);
        let mut body_facing = crate::sim::movement::FacingClass::default();
        body_facing.snap(0x4000, 3);
        let next = record_of_with_stage_and_body_facing(&gi, 2, body_facing);
        motion.begin_draw(3, Some(0.5), 1.);
        let sample = motion.sample(&next, band, air).unwrap();
        let pose = motion.pose(sample, next.pose);
        assert!(old.pose.screen[0] < pose.screen[0] && pose.screen[0] < next.pose.screen[0]);
        assert_eq!(pose.body, 0x4000);
        assert_eq!(next.infantry_sprite_pose(), Some((3, 2)));
        motion.drawn(id, sample);
        motion.commit_presented();
        assert_eq!(motion.painted_anchor(id), Some(pose.screen));
        assert!(motion.intermediate_kinds().infantry);

        to.x += 32;
        gi.position.put_location(to);
        gi.mission_leaf.set_infantry_doing_verified(4).unwrap(); // FireUp
        let shooting = record_of_with_body_facing(&gi, body_facing);
        motion.begin_draw(4, Some(0.), 1.);
        let sample = motion.sample(&shooting, band, air).unwrap();
        assert_eq!(motion.pose(sample, shooting.pose), shooting.pose);
    }

    #[test]
    fn a_rocketeer_counts_only_when_its_translation_has_an_in_between_pixel() {
        let mut trooper = placed_unit(
            "JUMPJET",
            EntityCategory::Infantry,
            LocomotorKind::Jumpjet,
            500,
        );
        trooper.set_is_voxel_for_test(false);
        let band = EntityDrawBand::Top;
        let air = AirPose::default();
        let mut motion = UnitMotion::default();
        let id = trooper.stable_id();
        let old = record_of(&trooper);
        motion.begin_draw(9, Some(1.), 1.);
        motion.drawn(id, motion.sample(&old, band, air).unwrap());
        motion.commit_presented();

        let mut step = old.hud.location;
        step.x += 9;
        trooper.position.put_location(step);
        let new = record_of(&trooper);
        assert_eq!(
            new.pose.screen,
            [old.pose.screen[0] + 1., old.pose.screen[1]]
        );
        motion.begin_draw(10, Some(0.5), 1.);
        motion.drawn(id, motion.sample(&new, band, air).unwrap());
        motion.commit_presented();
        assert_eq!(motion.intermediate_kinds(), IntermediateKinds::default());

        // At wheel zoom the sampler submits a fractional world position. The
        // world zoom pass can still round it while composing the native texture.
        motion.begin_draw(10, Some(0.5), 2.);
        motion.drawn(id, motion.sample(&new, band, air).unwrap());
        motion.commit_presented();
        assert_eq!(
            motion.intermediate_kinds(),
            IntermediateKinds {
                infantry: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn a_hull_between_pictures_eases_along_one_transition_or_keeps_the_newer_phase() {
        use SlopeRenderPhase::{Stable, Transition};
        let blend = |from_slope, to_slope, phase_num, phase_den| Transition {
            from_slope,
            to_slope,
            phase_num,
            phase_den,
        };
        // Retargeted part way: from the new transition's first slope.
        assert_eq!(
            slope_between(Some(blend(0, 2, 2, 3)), Some(blend(2, 5, 1, 3)), 0.5),
            Some(blend(2, 5, 43, 255))
        );
        // A snap, or a transition left for another slope, takes the newer.
        assert_eq!(
            slope_between(Some(Stable(0)), Some(Stable(4)), 0.5),
            Some(Stable(4))
        );
        assert_eq!(
            slope_between(Some(blend(0, 2, 2, 3)), Some(Stable(4)), 0.5),
            Some(Stable(4))
        );
        // Without a Drive/Ship slope on both sides, the newer picture's.
        assert_eq!(slope_between(None, Some(Stable(2)), 0.5), Some(Stable(2)));
        assert_eq!(slope_between(Some(Stable(2)), None, 0.5), None);
        // A signed phase from before the timer's start carries through.
        assert_eq!(
            slope_between(Some(blend(4, 9, -1, 3)), Some(blend(4, 9, 0, 3)), 0.5),
            Some(blend(4, 9, -43, 255))
        );
    }

    #[test]
    fn a_parked_hull_easing_onto_a_ramp_asks_for_its_in_between_pictures() {
        let tank = placed_unit("MTNK", EntityCategory::Unit, LocomotorKind::Drive, 0);
        let id = tank.stable_id();
        let band = EntityDrawBand::Ground;
        let air = AirPose::default();
        let mut motion = UnitMotion::default();
        let mut parked = record_of(&tank);
        parked.pose.slope = Some(SlopeRenderPhase::Stable(0));
        motion.begin_draw(3, Some(1.), 1.);
        motion.drawn(id, motion.sample(&parked, band, air).unwrap());
        motion.commit_presented();

        parked.pose.slope = Some(SlopeRenderPhase::Transition {
            from_slope: 0,
            to_slope: 2,
            phase_num: 1,
            phase_den: 3,
        });
        motion.begin_draw(4, Some(0.5), 1.);
        let sample = motion.sample(&parked, band, air).unwrap();
        let pose = motion.pose(sample, parked.pose);
        assert_eq!(pose.screen, parked.pose.screen);
        assert_eq!(
            pose.slope,
            Some(SlopeRenderPhase::Transition {
                from_slope: 0,
                to_slope: 2,
                phase_num: 43,
                phase_den: 255,
            })
        );
        motion.drawn(id, sample);
        motion.commit_presented();
        assert!(motion.needs_redraw(4, Some(0.75)));
    }

    #[test]
    fn repeated_draws_move_the_body_and_its_attachments_together_only_on_present() {
        let mut tank = GameEntity::test_default(8, "MTNK", "Americans", 10, 10);
        tank.position.put_location(DriveCoord::cell(10, 10, 0));
        tank.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
        let mut body_facing = crate::sim::movement::FacingClass::default();
        body_facing.snap(0xf000, 0);
        let motion = &mut UnitMotion::default();
        let old = record_of_with_body_facing(&tank, body_facing);
        let id = tank.stable_id();
        motion.begin_draw(10, Some(1.0), 1.0);
        motion.drawn(
            id,
            motion
                .sample(&old, EntityDrawBand::Ground, AirPose::default())
                .unwrap(),
        );
        motion.commit_presented();

        let mut to = old.hud.location;
        to.x += 256;
        tank.position.put_location(to);
        body_facing.snap(0x1000, 1);
        let new = record_of_with_body_facing(&tank, body_facing);
        motion.begin_draw(11, Some(0.5), 1.0);
        let half = motion
            .sample(&new, EntityDrawBand::Ground, AirPose::default())
            .unwrap();
        let pose = motion.pose(half, new.pose);
        let [x, y] = old.pose.screen;
        assert_eq!(pose.screen, [x + 15.0, y + 8.0]);
        assert_eq!(pose.body, 0);
        motion.drawn(id, half);
        assert!(motion.ground_order_changed());
        motion.drawn(id, half);
        motion.conceal(id);
        assert!(!motion.ground_order_changed());
        motion.drawn(id, half);
        let [dx, dy] = motion.offset(id);
        assert_eq!(
            [new.pose.screen[0] + dx, new.pose.screen[1] + dy],
            pose.screen
        );
        assert_eq!(motion.painted_anchor(id), Some(old.pose.screen));
        motion.commit_presented();
        assert_eq!(motion.painted_anchor(id), Some(pose.screen));
        assert!(motion.needs_redraw(11, Some(1.0)));

        motion.begin_draw(11, Some(1.0), 1.0);
        let end = motion
            .sample(&new, EntityDrawBand::Ground, AirPose::default())
            .unwrap();
        assert_eq!(motion.pose(end, new.pose), new.pose);
        motion.drawn(id, end);
        motion.commit_presented();
        assert!(!motion.needs_redraw(11, None));
    }
}
