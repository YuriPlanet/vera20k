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
/// Fast missiles and cannon shells can cover several cells per tick; larger
/// jumps are treated as placements rather than continuous flight.
const MAX_PROJECTILE_STEP_LEPTONS: u32 = 2048;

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

fn quantize_screen_axis(at: f64, camera_origin: f32, zoom: f32) -> f32 {
    if zoom > 1.0 && zoom.is_finite() {
        let cam = f64::from(camera_origin);
        let z = f64::from(zoom);
        let target_px = ((at - cam) * z + 0.5).floor();
        (cam + target_px / z) as f32
    } else {
        (at + 0.5).floor() as f32
    }
}

fn screen_axis(from: f32, to: f32, fraction: f32, camera_origin: f32, zoom: f32) -> f32 {
    let at = f64::from(from) + (f64::from(to) - f64::from(from)) * f64::from(fraction);
    quantize_screen_axis(at, camera_origin, zoom)
}

/// Quantize a 2D interpolated screen anchor onto physical target pixels.
///
/// - When stationary (`from == to`), returns the exact native `committed`
///   screen pixel so static units, subcells, negative Z, and pause/unpause
///   transitions never shift by a pixel.
/// - When moving, snaps the major motion axis first and evaluates the minor
///   axis on the motion line at that snapped coordinate before rounding. Across
///   all four 2:1 isometric diagonals, every fractional zoom, and any camera
///   origin, this bounds vertical deviation to `<= 0.5` physical pixels and
///   prevents vertical steps in place, while absorbing sub-half-pixel turn
///   overshoots on horizontal roads.
fn quantize_screen_point(
    from: [f32; 2],
    to: [f32; 2],
    fraction: f32,
    committed: [f32; 2],
    camera_origin: [f32; 2],
    zoom: f32,
) -> [f32; 2] {
    if from == to {
        return committed;
    }
    let f = f64::from(fraction.clamp(0.0, 1.0));
    let x = f64::from(from[0]) + (f64::from(to[0]) - f64::from(from[0])) * f;
    let y = f64::from(from[1]) + (f64::from(to[1]) - f64::from(from[1])) * f;
    let dx = f64::from(to[0]) - f64::from(from[0]);
    let dy = f64::from(to[1]) - f64::from(from[1]);
    let scale = if zoom > 1.0 && zoom.is_finite() {
        f64::from(zoom)
    } else {
        1.0
    };
    let cam_x = if scale > 1.0 {
        f64::from(camera_origin[0])
    } else {
        0.0
    };
    let cam_y = if scale > 1.0 {
        f64::from(camera_origin[1])
    } else {
        0.0
    };
    let px = (x - cam_x) * scale;
    let py = (y - cam_y) * scale;
    let (qx, qy) = if dx.abs() >= dy.abs() {
        let qx = (px + 0.5).floor();
        let line_y = if dx.abs() > 1e-6 {
            py + (dy / dx) * (qx - px)
        } else {
            py
        };
        (qx, (line_y + 0.5).floor())
    } else {
        let qy = (py + 0.5).floor();
        let line_x = if dy.abs() > 1e-6 {
            px + (dx / dy) * (qy - py)
        } else {
            px
        };
        ((line_x + 0.5).floor(), qy)
    };
    [(cam_x + qx / scale) as f32, (cam_y + qy / scale) as f32]
}

/// Untruncated world-pixel screen anchor for a mobile unit, matching
/// `locomotor_visual::screen_position` without per-tick integer pixel rounding.
pub(crate) fn continuous_entity_screen(entity: &ObjectRecord) -> [f32; 2] {
    let pos = &entity.position;
    let world_z = pos.exact_z_leptons().unwrap_or_else(|| {
        i32::from(pos.z() as i8) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
    });
    let (sx, sy) = crate::util::lepton::lepton_to_screen_exact_z_continuous(
        pos.rx(),
        pos.ry(),
        pos.sub_x(),
        pos.sub_y(),
        world_z,
    );
    [sx, sy]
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
    fn of_entity(entity: &ObjectRecord) -> Self {
        let pose = entity.pose;
        Self {
            anchor: continuous_entity_screen(entity),
            body: pose.body,
            turret: pose.turret,
            barrel: pose.barrel,
            slope: pose.slope,
        }
    }

    fn between(
        self,
        to: Self,
        fraction: f32,
        committed: [f32; 2],
        camera_origin: [f32; 2],
        zoom: f32,
    ) -> Self {
        let anchor = quantize_screen_point(
            self.anchor,
            to.anchor,
            fraction,
            committed,
            camera_origin,
            zoom,
        );
        if fraction <= 0.0 {
            return Self { anchor, ..self };
        }
        if fraction >= 1.0 || self == to {
            return Self { anchor, ..to };
        }
        let facing = |from, to| facing_between(from, to, fraction);
        Self {
            anchor,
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
    /// Native integer-projected `entity.pose.screen` of the committed tick, so
    /// overlays anchored to `entity.pose.screen` shift onto the smoothed point.
    committed_screen: [f32; 2],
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
    /// Independent hull and turret choices. Keep the transforms above raw.
    voxel: [VoxelFacing; 2],
    /// Last actually presented voxel facing steps (`[body, turret]`), preserved
    /// untouched across skipped-tick bridges so reversal hysteresis never
    /// mistakes an unpresented tick for a displayed heading.
    displayed_voxel: [Option<u8>; 2],
}

#[derive(Debug, Clone, Copy)]
struct ProjectileSample {
    previous: [i32; 3],
    current: [i32; 3],
    previous_screen: [f32; 2],
    current_screen: [f32; 2],
}

/// Read-only interpolated pose for a projectile candidate prior to admission
/// and viewport-visibility confirmation (`UnitMotion::drawn_projectile`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProjectilePreview {
    sample: ProjectileSample,
    pub(crate) point: [f32; 2],
    pub(crate) coord: [i32; 3],
    pub(crate) subpixel: bool,
}

impl ProjectileSample {
    fn moved(self) -> bool {
        self.previous != self.current
    }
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
            && a.x.abs_diff(b.x) <= MAX_STEP_LEPTONS
            && a.y.abs_diff(b.y) <= MAX_STEP_LEPTONS
            && a.z.abs_diff(b.z) <= MAX_STEP_LEPTONS
    }

    pub(crate) fn is_translating(&self) -> bool {
        self.previous.anchor != self.current.anchor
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

#[derive(Debug)]
struct Picture {
    units: LookupMap<u64, UnitSample>,
    projectiles: LookupMap<u64, ProjectileSample>,
    frame: u32,
    fraction: Option<f32>,
    camera_origin: [f32; 2],
    zoom: f32,
    moving: usize,
    /// Even an airborne mover can supply the sort adjustment for a Ground
    /// attachment. Only movement along X+Y changes those native keys.
    planar_moves: usize,
}

impl Default for Picture {
    fn default() -> Self {
        Self {
            units: LookupMap::default(),
            projectiles: LookupMap::default(),
            frame: 0,
            fraction: None,
            camera_origin: [0.0; 2],
            zoom: 1.0,
            moving: 0,
            planar_moves: 0,
        }
    }
}

impl Picture {
    fn begin(&mut self, frame: u32, fraction: Option<f32>, zoom: f32) {
        self.units.clear();
        self.projectiles.clear();
        self.moving = 0;
        self.planar_moves = 0;
        self.frame = frame;
        self.camera_origin = [0.0; 2];
        self.zoom = if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        };
        self.fraction = fraction
            .filter(|f| f.is_finite())
            .map(|f| f.clamp(0.0, 1.0));
    }

    fn subpixel(&self) -> bool {
        self.fraction.is_some() && self.zoom > 1.0
    }

    fn transform_at(&self, sample: UnitSample, fraction: f32) -> Transform {
        sample.previous.between(
            sample.current,
            fraction,
            sample.committed_screen,
            self.camera_origin,
            self.zoom,
        )
    }

    fn transform(&self, sample: UnitSample) -> Transform {
        self.transform_at(sample, self.fraction.unwrap_or(1.0))
    }

    /// Aircraft's doubled Fly Draw_Point is added before the sprite rounds
    /// to a screen pixel. Its hit test uses that same final row.
    fn fly_body_y(&self, sample: UnitSample) -> f32 {
        let from = sample.previous.anchor[1] + sample.air_previous.body_offset_y;
        let to = sample.current.anchor[1] + sample.air_current.body_offset_y;
        if from == to {
            return sample.committed_screen[1] + sample.air_current.body_offset_y;
        }
        let fraction = self.fraction.unwrap_or(1.);
        if fraction <= 0. {
            quantize_screen_axis(f64::from(from), self.camera_origin[1], self.zoom)
        } else if fraction >= 1. {
            quantize_screen_axis(f64::from(to), self.camera_origin[1], self.zoom)
        } else {
            screen_axis(from, to, fraction, self.camera_origin[1], self.zoom)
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

    /// Match the world camera's rounded origin and effective zoom (wheel zoom
    /// times Options scale) before building unit instances for this draw.
    pub fn set_draw_camera(&mut self, camera_pos: [f32; 2], zoom: f32) {
        let drawing = self.drawing.get_mut();
        drawing.camera_origin = camera_pos;
        if zoom.is_finite() && zoom > 0.0 {
            drawing.zoom = zoom;
        }
    }

    pub(super) fn draw_fraction(&self) -> Option<f32> {
        self.drawing.borrow().fraction
    }

    pub(super) fn sampling(&self) -> bool {
        self.draw_fraction().is_some()
    }

    /// Whether smoothed units on this draw place anchors on the target-pixel
    /// grid (`FX_SUBPIXEL`) instead of whole world pixels.
    pub(crate) fn uses_subpixel(&self) -> bool {
        self.drawing.borrow().subpixel()
    }

    /// Whether `id` was recorded on this draw as a translating unit with
    /// subpixel placement active.
    pub(crate) fn has_subpixel(&self, id: u64) -> bool {
        let drawing = self.drawing.borrow();
        drawing.subpixel()
            && drawing
                .units
                .get(&id)
                .is_some_and(UnitSample::is_translating)
    }

    pub fn commit_presented(&mut self) {
        std::mem::swap(&mut self.presented, self.drawing.get_mut());
        self.painted_anchors.units.clear();
        self.painted_anchors
            .units
            .reserve(self.presented.units.len());
        let fraction = self.presented.fraction.unwrap_or(1.0);
        let camera_origin = self.presented.camera_origin;
        let zoom = self.presented.zoom;
        for (&id, row) in &mut self.presented.units {
            let shown = row.previous.between(
                row.current,
                fraction,
                row.committed_screen,
                camera_origin,
                zoom,
            );
            if !row.shp {
                row.displayed_voxel = [
                    Some(crate::render::vxl_raster::voxel_facing_step_u16(
                        row.voxel[0].facing(shown.body),
                    )),
                    Some(crate::render::vxl_raster::voxel_facing_step_u16(
                        row.voxel[1].facing(shown.turret),
                    )),
                ];
            }
            let mut anchor = shown.anchor;
            if row.locomotor == LocomotorKind::Fly {
                let from = row.previous.anchor[1] + row.air_previous.body_offset_y;
                let to = row.current.anchor[1] + row.air_current.body_offset_y;
                anchor[1] = if from == to {
                    row.committed_screen[1] + row.air_current.body_offset_y
                } else if fraction <= 0. {
                    quantize_screen_axis(f64::from(from), camera_origin[1], zoom)
                } else if fraction >= 1. {
                    quantize_screen_axis(f64::from(to), camera_origin[1], zoom)
                } else {
                    screen_axis(from, to, fraction, camera_origin[1], zoom)
                };
            }
            self.painted_anchors.units.insert(id, anchor);
        }
    }

    /// Whether `committed_frame` is one tick past the last presented picture
    /// and has visible tracked units or projectiles whose poses should be
    /// bridged before the simulation advances another tick without drawing.
    pub fn needs_unpresented_bridge(&self, committed_frame: u32) -> bool {
        self.presented.frame.wrapping_add(1) == committed_frame
            && (!self.presented.units.is_empty() || !self.presented.projectiles.is_empty())
    }

    /// Advance already-tracked visible unit poses across an unpresented tick
    /// (`committed_frame`), so when two simulation ticks complete between
    /// presents (e.g. 62.5 TPS or 90 TPS on a 60 Hz display) the next draw
    /// still interpolates across the latest single-tick step instead of
    /// snapping forward two ticks.
    pub fn advance_unpresented_frame(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        committed_frame: u32,
    ) {
        if !self.needs_unpresented_bridge(committed_frame) {
            return;
        }
        let terrain = sim.resolved_terrain();
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        let mut moving = 0usize;
        let mut planar_moves = 0usize;
        self.presented.units.retain(|&id, old| {
            let Some((entity, hot)) = sim.entities().get_with_hot(id) else {
                return false;
            };
            let status = hot.status();
            let lifecycle = status.lifecycle();
            let Some(locomotor) = entity.locomotor.as_ref().map(|l| l.active_kind()) else {
                return false;
            };
            // Fly and Jumpjet units can change DisplayLayer, Fly wobble
            // offset, or flight tilt on an unpresented tick; drop them from
            // the bridge so their next draw starts cleanly from their live
            // band and air pose rather than reusing stale airborne state.
            if matches!(locomotor, LocomotorKind::Fly | LocomotorKind::Jumpjet)
                || !lifecycle.object_alive()
                || hot.health().current() <= 0
                || entity.passenger_role().is_inside_transport()
                || lifecycle.in_limbo()
                || sim.entities().low_bridge_tube_state(id).is_some()
                || entity.is_on_carryall()
                || entity.is_falling_down()
                || entity.sinking().is_active()
                || entity.crash.is_crashing()
                || status.is_warped_out()
                || entity.is_warping_in()
                || hot.ion_blast_lift_pixels() != 0
            {
                return false;
            }
            let pos = &entity.position;
            let world_z = pos.exact_z_leptons().unwrap_or_else(|| {
                i32::from(pos.z() as i8) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
            });
            let (sx, sy) = crate::util::lepton::lepton_to_screen_exact_z_continuous(
                pos.rx(),
                pos.ry(),
                pos.sub_x(),
                pos.sub_y(),
                world_z,
            );
            let primary = hot.body_facing().current(committed_frame);
            let secondary = entity.barrel_facing.as_ref();
            let turret = secondary.map_or(primary, |f| f.current(committed_frame));
            let body = primary;
            let barrel = entity.barrel_elevation().current(committed_frame);
            let on_bridge = status.on_bridge();
            let slope = crate::sim::movement::slope_transition::phase_for_entity(
                entity,
                on_bridge,
                committed_frame,
            );
            let location =
                crate::sim::movement::ground_pose::object_location(entity, on_bridge, terrain);
            let infantry_doing = old.infantry_doing.and_then(|_| {
                entity
                    .infantry_sprite_pose(hot.stage())
                    .map(|(doing, _)| doing)
            });
            let hover_slope = if locomotor == LocomotorKind::Hover {
                crate::sim::movement::hover::hover_draw_slope(
                    entity,
                    on_bridge,
                    cells.as_ref(),
                    sim.entities().rocking_angles_native(id),
                )
            } else {
                0
            };
            let current = Transform {
                anchor: [sx, sy],
                body,
                turret,
                barrel,
                slope,
            };
            let mut air_current = old.air_current;
            if matches!(locomotor, LocomotorKind::Hover | LocomotorKind::Ship)
                || old.infantry_doing.is_some()
            {
                air_current.ground_y = crate::util::lepton::absolute_leptons_to_screen_continuous(
                    location.x, location.y, 0,
                )
                .1;
            }
            if matches!(locomotor, LocomotorKind::Hover | LocomotorKind::Ship) {
                air_current.tilt = sim.entities().rocking_angles_native(id);
            }
            let (committed_x, committed_y) = crate::render::locomotor_visual::screen_position(
                entity,
                crate::render::locomotor_visual::HighTerrainLift::Native,
            );
            let mut next = UnitSample {
                previous: current,
                current,
                committed_screen: [committed_x, committed_y],
                air_previous: air_current,
                air_current,
                location,
                previous_delta: [0; 3],
                type_id: entity.type_ref(),
                locomotor,
                infantry_doing,
                shp: !entity.is_voxel(),
                band: old.band,
                on_bridge,
                hover_slope,
                parasite_infested: sim.entities().parasite(id).is_infested(),
                voxel: [VoxelFacing::default(); 2],
                // Preserve the last actually displayed voxel steps untouched so
                // an unpresented tick is never mistaken for a shown heading.
                displayed_voxel: old.displayed_voxel,
            };
            if old.continuous_with(&next) {
                next.previous = old.current;
                next.air_previous = old.air_current;
                next.previous_delta = [
                    old.location.x - next.location.x,
                    old.location.y - next.location.y,
                    old.location.z - next.location.z,
                ];
                if !next.shp {
                    let is_moving =
                        old.location.x != next.location.x || old.location.y != next.location.y;
                    next.voxel = [
                        old.voxel[0].advance(
                            old.previous.body,
                            old.current.body,
                            current.body,
                            is_moving,
                        ),
                        old.voxel[1].advance(
                            old.previous.turret,
                            old.current.turret,
                            current.turret,
                            is_moving,
                        ),
                    ];
                }
            }
            if next.shp {
                next.previous = Transform {
                    anchor: next.previous.anchor,
                    ..current
                };
            }
            moving += usize::from(next.moved());
            planar_moves += usize::from(next.planar_sort_delta() != 0);
            *old = next;
            true
        });
        let _ = rules;
        self.presented.projectiles.retain(|&id, old| {
            let Some(proj) = sim.projectiles().get(id) else {
                return false;
            };
            let pos = proj.position();
            let coord = [pos.x, pos.y, pos.z];
            let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen_continuous(
                coord[0], coord[1], coord[2],
            );
            let continuous = old.current[0].abs_diff(coord[0]) <= MAX_PROJECTILE_STEP_LEPTONS
                && old.current[1].abs_diff(coord[1]) <= MAX_PROJECTILE_STEP_LEPTONS
                && old.current[2].abs_diff(coord[2]) <= MAX_PROJECTILE_STEP_LEPTONS;
            let next = ProjectileSample {
                previous: if continuous { old.current } else { coord },
                current: coord,
                previous_screen: if continuous {
                    old.current_screen
                } else {
                    [sx, sy]
                },
                current_screen: [sx, sy],
            };
            moving += usize::from(next.moved());
            *old = next;
            true
        });
        self.presented.frame = committed_frame;
        self.presented.moving = moving;
        self.presented.planar_moves = planar_moves;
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
                    let start = self.presented.transform_at(*row, 0.0).anchor;
                    let end = self.presented.transform_at(*row, 1.0).anchor;
                    *seen = shown != start && shown != end;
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
        let current = Transform::of_entity(entity);
        let mut next = UnitSample {
            previous: current,
            current,
            committed_screen: entity.pose.screen,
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
            voxel: [VoxelFacing::default(); 2],
            displayed_voxel: [None; 2],
        };
        if let Some(old) = self.presented.units.get(&entity.stable_id())
            && old.continuous_with(&next)
        {
            if self.presented.frame.wrapping_add(1) == drawing.frame {
                // Reaching cruise altitude can switch a Jumpjet between
                // Air and Top in mid-flight; both bands share airborne shadow
                // and depth rules so position stays continuous across them,
                // while Ground <-> Air handoffs still start a fresh segment.
                let same_band = old.band == next.band
                    || (old.band != EntityDrawBand::Ground
                        && next.band != EntityDrawBand::Ground);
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
            // Check the actual last presented picture on each redraw (never a
            // skipped unpresented bridge tick). A crossing missed by the
            // previous draw can still appear part way through this tick.
            if next.voxel.iter().any(|face| face.hold) {
                let fallback_shown = old
                    .displayed_voxel
                    .iter()
                    .any(Option::is_none)
                    .then(|| self.presented.transform(*old));
                for i in 0..2 {
                    let face = &mut next.voxel[i];
                    let last_step = old.displayed_voxel[i].unwrap_or_else(|| {
                        let shown = fallback_shown.expect("fallback computed");
                        let raw = if i == 0 { shown.body } else { shown.turret };
                        crate::render::vxl_raster::voxel_facing_step_u16(old.voxel[i].facing(raw))
                    });
                    face.waiting = face.hold && last_step != face.step;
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
        let ground_y = if from.ground_y == to.ground_y {
            (to.ground_y + 0.5).floor() as f32
        } else if fraction <= 0. {
            quantize_screen_axis(f64::from(from.ground_y), drawing.camera_origin[1], drawing.zoom)
        } else if fraction >= 1.0 {
            quantize_screen_axis(f64::from(to.ground_y), drawing.camera_origin[1], drawing.zoom)
        } else {
            screen_axis(
                from.ground_y,
                to.ground_y,
                fraction,
                drawing.camera_origin[1],
                drawing.zoom,
            )
        };
        let body_offset_y = if sample.locomotor == LocomotorKind::Fly {
            drawing.fly_body_y(sample) - drawing.transform(sample).anchor[1]
        } else {
            0.
        };
        if fraction <= 0. {
            return AirPose {
                body_offset_y,
                ground_y,
                ..from
            };
        }
        if fraction >= 1.0 || (from == to && sample.previous == sample.current) {
            return AirPose {
                body_offset_y,
                ground_y,
                ..to
            };
        }
        AirPose {
            body_offset_y,
            tilt: std::array::from_fn(|i| from.tilt[i] + (to.tilt[i] - from.tilt[i]) * fraction),
            ground_y,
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

    /// Interpolated world-pixel screen anchor for the Follow-Camera target on
    /// this draw (before camera quantization), so Follow Camera glides smoothly
    /// with the followed unit instead of snapping once per simulation tick.
    pub(crate) fn follow_world_point(&self, entity: &ObjectRecord) -> Option<[f32; 2]> {
        let drawing = self.drawing.borrow();
        let fraction = drawing.fraction?;
        let current = continuous_entity_screen(entity);
        if fraction >= 1.0 {
            return Some(current);
        }
        let old = self.presented.units.get(&entity.stable_id())?;
        let (a, b) = (old.location, entity.hud.location);
        if old.type_id != entity.type_ref()
            || a.x.abs_diff(b.x) > MAX_STEP_LEPTONS
            || a.y.abs_diff(b.y) > MAX_STEP_LEPTONS
            || a.z.abs_diff(b.z) > MAX_STEP_LEPTONS
        {
            return Some(current);
        }
        let prev_anchor = if self.presented.frame.wrapping_add(1) == drawing.frame {
            old.current.anchor
        } else if self.presented.frame == drawing.frame && old.location == b {
            old.previous.anchor
        } else {
            return Some(current);
        };
        let f = f64::from(fraction);
        Some([
            (f64::from(prev_anchor[0]) + (f64::from(current[0]) - f64::from(prev_anchor[0])) * f)
                as f32,
            (f64::from(prev_anchor[1]) + (f64::from(current[1]) - f64::from(prev_anchor[1])) * f)
                as f32,
        ])
    }

    /// Read-only interpolated pose for a projectile candidate on this draw.
    /// Does not record motion until the caller confirms piece admission and
    /// viewport visibility via [`Self::drawn_projectile`].
    pub(crate) fn preview_projectile(
        &self,
        id: u64,
        coord: [i32; 3],
    ) -> Option<ProjectilePreview> {
        let drawing = self.drawing.borrow();
        let fraction = drawing.fraction?;
        let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen_continuous(
            coord[0], coord[1], coord[2],
        );
        let (nx, ny) =
            crate::util::lepton::absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        let current_screen = [sx, sy];
        let mut sample = ProjectileSample {
            previous: coord,
            current: coord,
            previous_screen: current_screen,
            current_screen,
        };
        if let Some(&old) = self.presented.projectiles.get(&id) {
            if self.presented.frame.wrapping_add(1) == drawing.frame
                && old.current[0].abs_diff(coord[0]) <= MAX_PROJECTILE_STEP_LEPTONS
                && old.current[1].abs_diff(coord[1]) <= MAX_PROJECTILE_STEP_LEPTONS
                && old.current[2].abs_diff(coord[2]) <= MAX_PROJECTILE_STEP_LEPTONS
            {
                sample.previous = old.current;
                sample.previous_screen = old.current_screen;
            } else if self.presented.frame == drawing.frame && old.current == coord {
                sample.previous = old.previous;
                sample.previous_screen = old.previous_screen;
            }
        }
        let point = quantize_screen_point(
            sample.previous_screen,
            sample.current_screen,
            fraction,
            [nx, ny],
            drawing.camera_origin,
            drawing.zoom,
        );
        let interp_coord = if fraction >= 1.0 || sample.previous == sample.current {
            coord
        } else {
            let f = f64::from(fraction);
            std::array::from_fn(|axis| {
                sample.previous[axis].saturating_add(
                    ((i64::from(sample.current[axis]) - i64::from(sample.previous[axis])) as f64
                        * f)
                        .round() as i32,
                )
            })
        };
        let subpixel = drawing.subpixel() && sample.moved();
        Some(ProjectilePreview {
            sample,
            point,
            coord: interp_coord,
            subpixel,
        })
    }

    /// Project a projectile's ground shadow directly from its interpolated
    /// planar position and sampled `surface_z`, avoiding discrete height-lift
    /// rounding jumps during continuous climbs.
    pub(crate) fn projectile_shadow_point(
        &self,
        preview: &ProjectilePreview,
        surface_z: i32,
    ) -> [f32; 2] {
        let drawing = self.drawing.borrow();
        let (_, sy) = crate::util::lepton::absolute_leptons_to_screen_continuous(
            preview.coord[0],
            preview.coord[1],
            surface_z,
        );
        let shadow_y = if preview.sample.moved() {
            quantize_screen_axis(f64::from(sy), drawing.camera_origin[1], drawing.zoom)
        } else {
            let height = preview.coord[2].wrapping_sub(surface_z);
            preview.point[1] + crate::util::native_x87::adjust_for_z_standard(height) as f32
        };
        [preview.point[0], shadow_y]
    }

    /// Record a visible, submitted projectile so the next frame interpolates
    /// from it and requests redraws while it moves.
    pub(crate) fn drawn_projectile(&self, id: u64, preview: &ProjectilePreview) {
        let mut drawing = self.drawing.borrow_mut();
        let old = drawing.projectiles.insert(id, preview.sample);
        drawing.moving += usize::from(preview.sample.moved());
        drawing.moving -= usize::from(old.is_some_and(ProjectileSample::moved));
    }

    /// Added to an attached graphic's native screen point in the current draw.
    pub(crate) fn offset(&self, id: u64) -> [f32; 2] {
        let drawing = self.drawing.borrow();
        drawing.units.get(&id).map_or([0.; 2], |&row| {
            let anchor = drawing.transform(row).anchor;
            [
                anchor[0] - row.committed_screen[0],
                anchor[1] - row.committed_screen[1],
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
        let lower_y = continuous_entity_screen(&lower)[1];
        let upper_y = continuous_entity_screen(&upper)[1];
        let body_y = (3. * (lower_y + 4.) + upper_y + 6.) / 4.;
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

    #[test]
    fn diagonal_quantization_steps_in_phase_and_absorbs_horizontal_turn_overshoot() {
        // All four 2:1 isometric diagonals at zoom 1.0 and fractional zooms
        // with shifted camera origins stay within 0.5 physical pixels of the
        // diagonal evaluated at snapped X (never stepping vertically in place).
        for (zoom, cam) in [
            (1.0_f32, [0.0_f32, 0.0_f32]),
            (1.5, [1.0, 200.0]),
            (1.25, [3.0, 17.0]),
            (2.0, [5.0, 11.0]),
        ] {
            let scale = f64::from(zoom);
            for sign in [-1.0_f64, 1.0] {
                let from = [10.0_f32, (sign * 0.5 * 10.0 + 200.0) as f32];
                let to = [20.0_f32, (sign * 0.5 * 20.0 + 200.0) as f32];
                let mut prev_qx = None;
                let mut prev_qy = None;
                for step in 0..=40 {
                    let frac = step as f32 / 40.0;
                    let q = quantize_screen_point(from, to, frac, to, cam, zoom);
                    let qx = (f64::from(q[0]) - f64::from(cam[0])) * scale;
                    let qy = (f64::from(q[1]) - f64::from(cam[1])) * scale;
                    let ideal_y = (sign * 0.5 * f64::from(q[0]) + 200.0 - f64::from(cam[1])) * scale;
                    assert!(
                        (qy - ideal_y).abs() <= 0.5 + 1e-4,
                        "zoom={zoom} cam={cam:?} sign={sign} frac={frac} -> ({qx},{qy}) vs ideal={ideal_y}"
                    );
                    if prev_qx == Some(qx.round() as i64) {
                        assert_eq!(prev_qy, Some(qy.round() as i64), "no vertical step in place");
                    }
                    prev_qx = Some(qx.round() as i64);
                    prev_qy = Some(qy.round() as i64);
                }
            }
        }
        // Stationary subcells preserve exact native integer placement (no 1 px shift).
        let mut gi = placed_unit("E1", EntityCategory::Infantry, LocomotorKind::Walk, 0);
        gi.set_is_voxel_for_test(false);
        gi.mission_leaf.set_infantry_doing_verified(3).unwrap();
        gi.position.put_location(DriveCoord {
            x: 2624,
            y: 2624,
            z: 0,
        });
        let parked = record_of(&gi);
        let mut motion = UnitMotion::default();
        motion.begin_draw(1, Some(1.0), 1.0);
        let sample = motion
            .sample(&parked, EntityDrawBand::Ground, AirPose::default())
            .unwrap();
        assert_eq!(motion.pose(sample, parked.pose).screen, parked.pose.screen);
        assert!(!sample.is_translating());
        // A ±0.18 px turn overshoot on a flat horizontal road stays flat.
        for dy in [-0.18_f32, 0.0, 0.18] {
            let q = quantize_screen_point(
                [100.0, 200.0],
                [104.0, 200.0 + dy],
                0.5,
                [104.0, 200.0],
                [0.0, 0.0],
                1.0,
            );
            assert_eq!(q[1], 200.0);
        }
    }

    #[test]
    fn air_to_top_handoff_and_firing_while_moving_stay_continuous() {
        let mut heli = placed_unit("SHAD", EntityCategory::Unit, LocomotorKind::Jumpjet, 350);
        let id = heli.stable_id();
        let air = AirPose::default();
        let mut motion = UnitMotion::default();
        let first = record_of(&heli);
        motion.begin_draw(10, Some(1.0), 2.0);
        motion.set_draw_camera([0.0, 0.0], 2.0);
        motion.drawn(id, motion.sample(&first, EntityDrawBand::Air, air).unwrap());
        motion.commit_presented();

        let mut next_loc = first.hud.location;
        next_loc.x += 64;
        next_loc.z = 420;
        heli.position.put_location(next_loc);
        let mut second = record_of(&heli);
        second.last_fire_frame.record(11);
        motion.begin_draw(11, Some(0.5), 2.0);
        motion.set_draw_camera([0.0, 0.0], 2.0);
        let sample = motion.sample(&second, EntityDrawBand::Top, air).unwrap();
        let mid = motion.pose(sample, second.pose).screen;
        assert!(mid[0] > first.pose.screen[0] && mid[0] < second.pose.screen[0]);
        let follow = motion.follow_world_point(&second).unwrap();
        assert!(follow[0] > first.pose.screen[0] && follow[0] < second.pose.screen[0]);
    }

    #[test]
    fn projectile_motion_interpolates_with_steady_climb_shadow_and_visibility_gating() {
        let mut motion = UnitMotion::default();
        motion.begin_draw(20, Some(1.0), 2.0);
        motion.set_draw_camera([0.0, 0.0], 2.0);
        let p0 = motion.preview_projectile(99, [2560, 2560, 720]).unwrap();
        assert_eq!(p0.coord, [2560, 2560, 720]);
        assert!(!p0.subpixel, "spawn tick without prior sample uses native placement");
        // Previewing without drawn_projectile must not request redraws.
        motion.commit_presented();
        assert!(!motion.needs_redraw(20, Some(0.5)));

        // Re-draw and confirm submission so the next tick interpolates.
        motion.begin_draw(20, Some(1.0), 2.0);
        motion.set_draw_camera([0.0, 0.0], 2.0);
        let p0 = motion.preview_projectile(99, [2560, 2560, 720]).unwrap();
        motion.drawn_projectile(99, &p0);
        motion.commit_presented();

        motion.begin_draw(21, Some(0.5), 2.0);
        motion.set_draw_camera([0.0, 0.0], 2.0);
        let p_mid = motion.preview_projectile(99, [2560, 2560, 736]).unwrap();
        assert!(p_mid.subpixel);
        assert_eq!(p_mid.coord, [2560, 2560, 728]);
        // Pure climb over level ground leaves the ground shadow stationary across Z=727..729.
        let s0 = motion.projectile_shadow_point(&p_mid, 0);
        let mut p_hi = p_mid;
        p_hi.coord[2] = 729;
        let s1 = motion.projectile_shadow_point(&p_hi, 0);
        assert_eq!(s0[1], s1[1]);
        motion.drawn_projectile(99, &p_mid);
        motion.commit_presented();
        assert!(motion.needs_redraw(21, Some(0.75)));
    }

    #[test]
    fn unpresented_bridge_preserves_displayed_voxel_step_against_flicker() {
        use crate::render::vxl_raster::voxel_facing_step_u16 as step;
        let tank = placed_unit("MTNK", EntityCategory::Unit, LocomotorKind::Drive, 0);
        let id = tank.stable_id();
        let mut sim = crate::sim::world::Simulation::new();
        *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
        let needed = tank.type_ref().index().max(tank.owner().index()) as usize + 1;
        while sim.interner_mut_for_test().len() < needed {
            let filler = sim.interner_mut_for_test().len();
            sim.interner_mut_for_test()
                .intern(&format!("BRIDGE-FILLER-{filler}"));
        }
        sim.entities_mut_for_test().insert(tank.clone());
        *sim.entities_mut_for_test()
            .status_mut_for_test(id)
            .unwrap() = placed_status();
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        let mut motion = UnitMotion::default();

        // Tick 1: display heading 23456 (sector 11).
        let mut f1 = crate::sim::movement::FacingClass::default();
        f1.snap(23456, 1);
        *sim.entities_mut_for_test()
            .body_facing_mut_for_test(id)
            .unwrap() = f1;
        let rec1 = record_of_with_body_facing(&tank, f1);
        motion.begin_draw(1, Some(1.0), 1.0);
        let s1 = motion
            .sample(&rec1, EntityDrawBand::Ground, AirPose::default())
            .unwrap();
        assert_eq!(step(motion.pose(s1, rec1.pose).body), 11);
        motion.drawn(id, s1);
        motion.commit_presented();

        // Tick 2 (skipped / never displayed): heading briefly crosses to 23600 (sector 12).
        let mut f2 = crate::sim::movement::FacingClass::default();
        f2.snap(23600, 2);
        *sim.entities_mut_for_test()
            .body_facing_mut_for_test(id)
            .unwrap() = f2;
        assert!(motion.needs_unpresented_bridge(2));
        motion.advance_unpresented_frame(&sim, &rules, 2);

        // Tick 3: heading returns to 23456 (sector 11). Must NOT flicker to sector 12.
        let rec3 = record_of_with_body_facing(&tank, f1);
        motion.begin_draw(3, Some(1.0), 1.0);
        let s3 = motion
            .sample(&rec3, EntityDrawBand::Ground, AirPose::default())
            .unwrap();
        assert_eq!(step(motion.pose(s3, rec3.pose).body), 11);
    }
}
