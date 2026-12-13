//! An object's draw transform at a committed simulation frame. Visible moving units
//! can sample it between ticks through `unit_motion`.

use crate::sim::game_entity::GameEntity;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderPose {
    pub screen: [f32; 2],
    pub body: u16,
    pub turret: u16,
    pub barrel: u16,
    /// Bank direction read from the native SecondaryFacing owner at this
    /// binary frame, without advancing or duplicating its timer.
    pub fly_bank_direction: Option<crate::sim::movement::facing_class::RotationDirection>,
    pub angles: [f32; 2],
    pub rocket_pitch: f32,
    pub visual_lift: f32,
    pub recoil: ([f32; 2], bool),
    /// The Drive/Ship hull's slope phase. Its ramp blend (`0x004AF9B0`)
    /// reads the slope timer at the global frame of the draw. MainTick
    /// draws (`0x004F4480`) before Logic (`0x0055DC9E`) and counts the
    /// frame after it (`0x0055DE7E`), so the picture of logic frame N
    /// reads frame N + 1, the committed one.
    pub slope: Option<crate::sim::movement::slope_transition::SlopeRenderPhase>,
}

/// Fly DrawMatrix4CF632/4CF659 reads SecondaryFacing for both its cache key
/// and rotation, like its separate ShadowMatrix. PrimaryFacing may already
/// point elsewhere while the plane turns. Other locomotors keep their owner.
pub(crate) fn body_draw_facing(
    entity: &GameEntity,
    body_facing: crate::sim::movement::FacingClass,
    binary_frame: u32,
) -> u16 {
    draw_facing(
        entity.locomotor.as_ref(),
        entity.barrel_facing.as_ref(),
        &body_facing,
        binary_frame,
    )
}

fn draw_facing(
    locomotor: Option<&crate::sim::movement::locomotor::LocomotorState>,
    barrel: Option<&crate::sim::movement::FacingClass>,
    body: &crate::sim::movement::FacingClass,
    binary_frame: u32,
) -> u16 {
    if locomotor
        .is_some_and(|loco| loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Fly)
    {
        barrel.map_or_else(
            || body.current(binary_frame),
            |facing| facing.current(binary_frame),
        )
    } else {
        body.current(binary_frame)
    }
}

fn fly_bank_direction(
    entity: &GameEntity,
    binary_frame: u32,
) -> Option<crate::sim::movement::facing_class::RotationDirection> {
    entity
        .locomotor
        .as_ref()
        .filter(|loco| loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Fly)
        .and_then(|_| entity.barrel_facing.as_ref())
        .and_then(|facing| facing.rotation_direction_at(binary_frame))
}

impl RenderPose {
    /// `entity`'s pose at binary `frame`, its buildings on high terrain
    /// placed as `high_terrain` says.
    pub fn read(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        on_bridge: bool,
        ion_blast_lift: i8,
        frame: u32,
        high_terrain: crate::render::locomotor_visual::HighTerrainLift,
    ) -> Self {
        let (x, y) = crate::render::locomotor_visual::screen_position(entity, high_terrain);
        let body = body_draw_facing(entity, body_facing, frame);
        Self {
            screen: [x, y],
            body,
            barrel: entity.barrel_elevation().current(frame),
            fly_bank_direction: fly_bank_direction(entity, frame),
            angles: entity
                .rocking
                .as_ref()
                .map_or([0.; 2], |r| r.angles_native()),
            rocket_pitch: entity
                .locomotor
                .as_ref()
                .and_then(|l| l.rocket_runtime())
                .map_or(0., |r| r.draw_pitch()),
            visual_lift: f32::from(ion_blast_lift),
            recoil: entity.voxel_recoil(),
            slope: crate::sim::movement::slope_transition::phase_for_entity(
                entity, on_bridge, frame,
            ),
            turret: entity
                .barrel_facing
                .as_ref()
                .map_or(body, |f| f.current(frame)),
        }
    }
}
