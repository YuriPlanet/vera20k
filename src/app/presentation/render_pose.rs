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
    /// Pitch and bank from an active player-controlled flight manoeuvre.
    pub flight_tilt: Option<[f32; 2]>,
    pub angles: [f32; 2],
    pub rocket_pitch: f32,
    /// Kratos `AircraftAttitude.PitchAngle` for voxel Fly aircraft.
    pub aircraft_pitch: f32,
    pub visual_lift: f32,
    pub recoil: ([f32; 2], bool),
    /// The Drive/Ship hull's slope phase. Its ramp blend (`0x004AF9B0`)
    /// reads the slope timer at the global frame of the draw. MainTick
    /// draws (`0x004F4480`) before Logic (`0x0055DC9E`) and counts the
    /// frame after it (`0x0055DE7E`), so the picture of logic frame N
    /// reads frame N + 1, the committed one.
    pub slope: Option<crate::sim::movement::slope_transition::SlopeRenderPhase>,
    /// Whether a voxel Jumpjet is landed, when Phobos' matrix draws it.
    pub phobos_jumpjet: Option<bool>,
}

impl RenderPose {
    /// `entity`'s pose at binary `frame`, its buildings on high terrain
    /// placed as `high_terrain` says. `recoil` is the frozen
    /// turret/barrel fact (`([f32; 2], bool)` travel and moving) for
    /// `entity`'s stable id, read from the live `EntityStore` column by
    /// the caller at capture; recoil lives in the store, not on the
    /// `GameEntity`. `rocking_angles` is likewise the frozen
    /// `[f32; 2]` rocking fact for `entity`'s stable id, read from the
    /// live store by the caller at capture. `aircraft_pitch` is the
    /// frozen Kratos pitch for `entity`'s stable id, captured by the
    /// caller through `EntityStore::kratos_aircraft_pitch` when Kratos
    /// is enabled and `0.0` otherwise.
    pub fn read(
        entity: &GameEntity,
        primary: u16,
        on_bridge: bool,
        ion_blast_lift: i8,
        frame: u32,
        high_terrain: crate::render::locomotor_visual::HighTerrainLift,
        aircraft_pitch: f32,
        recoil: ([f32; 2], bool),
        rocking_angles: [f32; 2],
    ) -> Self {
        let (x, y) = crate::render::locomotor_visual::screen_position(entity, high_terrain);
        let secondary = entity.barrel_facing.as_ref();
        let turret = secondary.map_or(primary, |f| f.current(frame));
        // A plane banks and draws its body and shadow with the secondary facing.
        let fly = entity
            .locomotor
            .as_ref()
            .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Fly);
        Self {
            screen: [x, y],
            body: if fly { turret } else { primary },
            turret,
            barrel: entity.barrel_elevation().current(frame),
            fly_bank_direction: secondary
                .filter(|_| fly)
                .and_then(|f| f.rotation_direction_at(frame)),
            flight_tilt: None,
            angles: rocking_angles,
            rocket_pitch: entity
                .locomotor
                .as_ref()
                .and_then(|l| l.rocket_runtime())
                .map_or(0., |r| r.draw_pitch()),
            aircraft_pitch,
            visual_lift: f32::from(ion_blast_lift),
            recoil,
            slope: crate::sim::movement::slope_transition::phase_for_entity(
                entity, on_bridge, frame,
            ),
            phobos_jumpjet: None,
        }
    }

    /// Lean a voxel Jumpjet as Phobos' Draw_Matrix does. `body` stays the
    /// hull's facing, where Phobos draws the locomotor's.
    pub(crate) fn stand_jumpjet(
        &mut self,
        stance: crate::sim::movement::jumpjet_movement::JumpjetStance,
    ) {
        use crate::sim::movement::slope_transition::SlopeRenderPhase;
        self.slope = Some(SlopeRenderPhase::Stable(stance.slope));
        self.phobos_jumpjet = Some(stance.landed);
    }
}
