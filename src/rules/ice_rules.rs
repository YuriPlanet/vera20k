//! The Rules keys of the Firestorm ice chain (docs/en/ts-ice.md). gamemd still
//! constructs and reads all five, though nothing in it uses them.

use crate::rules::ini_parser::IniSection;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::object_type::ObjectType;
use crate::rules::terrain_rules::TerrainRules;
use crate::util::fixed_math::SimFixed;

#[derive(Debug, Clone, PartialEq)]
pub struct IceRules {
    /// `[AudioVisual] IceGrowthRate=`, minutes between growth passes, Rules+0x1650
    /// double: constructor 0x667420 1.0, ReadAudioVisual 0x66b523 (Firestorm 2.0
    /// Rules+0xDF0). Zero turns growth off.
    pub growth_rate: f64,
    /// `[AudioVisual] IceSolidifyFrameTime=`, frames before cracked ice
    /// freezes over, Rules+0x1660 int: constructor 0x667438 500, ReadAudioVisual
    /// 0x66b543 (Firestorm 2.0 Rules+0xE00).
    pub solidify_frame_time: i32,
    /// Optional final part of a broken tile's recovery, in simulation
    /// frames. Requires VeraIceRisk. Zero keeps single-stage recovery.
    pub thin_ice_frames: i32,
    /// `[General] IceCrackingWeight=`, Rules+0x638 double: constructor
    /// 0x665ef8 2.0, ReadGeneral 0x66f192 (Firestorm 2.0 Rules+0x368). Kept
    /// as `Weight=` is, so the two compare alike.
    pub cracking_weight: SimFixed,
    /// `[General] IceBreakingWeight=`, Rules+0x640 double: constructor
    /// 0x665f09 4.0, ReadGeneral 0x66f1b8 (Firestorm 2.0 Rules+0x370).
    pub breaking_weight: SimFixed,
    /// Opt-in, seeded patches of weak ice and a per-entry collapse roll.
    pub variable_strength: bool,
    /// The ruleset has a dedicated movement column for icebreaking ships.
    pub ship_channels: bool,
    /// `[AudioVisual] IceCrackSounds=`, the Voc list at Rules+0x648
    /// (ReadAudioVisual 0x66b550..0x66b596; Firestorm 2.0 Rules+0x378), bound
    /// with the other Rules sounds once the sound registry is loaded.
    pub crack_sounds: Vec<String>,
}

/// Constructor 0x665ef8/0x665f09 weights.
const CRACKING_WEIGHT: f64 = 2.0;
const BREAKING_WEIGHT: f64 = 4.0;

impl Default for IceRules {
    fn default() -> Self {
        Self {
            growth_rate: 1.0,
            solidify_frame_time: 500,
            thin_ice_frames: 0,
            cracking_weight: weight(CRACKING_WEIGHT),
            breaking_weight: weight(BREAKING_WEIGHT),
            variable_strength: false,
            ship_channels: false,
            crack_sounds: Vec::new(),
        }
    }
}

/// A double weight as `Weight=` keeps it (`object_type::reader`).
fn weight(value: f64) -> SimFixed {
    SimFixed::saturating_from_num(value as f32)
}

impl IceRules {
    /// The timing keys apply whether or not the map supplies `[General]`.
    pub(crate) fn read_audio_visual(&mut self, audio_visual: &IniSection) {
        self.growth_rate = audio_visual.read_double("IceGrowthRate", self.growth_rate);
        self.solidify_frame_time =
            audio_visual.read_int("IceSolidifyFrameTime", self.solidify_frame_time);
        // Keep at least one frame of open water even on very short timers.
        let limit = if self.growth_rate.is_finite() && self.growth_rate > 0.0 {
            crate::rules::ruleset::native_minutes_to_frames(self.growth_rate).max(0)
        } else {
            0
        };
        self.thin_ice_frames = audio_visual
            .read_int("VeraThinIceFrames", self.thin_ice_frames)
            .clamp(0, limit);
    }

    /// ReadGeneral's two weights, over the constructor's.
    pub(crate) fn read_general(&mut self, general: &IniSection) {
        self.cracking_weight = weight(general.read_double("IceCrackingWeight", CRACKING_WEIGHT));
        self.breaking_weight = weight(general.read_double("IceBreakingWeight", BREAKING_WEIGHT));
        self.variable_strength = general.read_bool("VeraIceRisk", false);
    }

    pub fn strength_pattern(&self, seed: u32) -> Option<IceStrength> {
        self.variable_strength.then_some(IceStrength {
            seed,
            staged_regrowth: self.thin_ice_frames > 0,
        })
    }

    pub fn is_icebreaker(&self, ship: &ObjectType) -> bool {
        self.ship_channels
            && ship.naval
            && ship.locomotor == LocomotorKind::Ship
            && ship.speed_type == SpeedType::FloatBeach
            && ship.movement_zone == MovementZone::Amphibious
    }

    /// Icebreaking is a movement ability. The shipyard must still find
    /// water for the hull and treat it like any other ship it can produce.
    pub fn naval_production_speed(&self, ship: &ObjectType) -> SpeedType {
        if self.is_icebreaker(ship) {
            SpeedType::Float
        } else {
            ship.speed_type
        }
    }

    /// Large ships need connectivity across water and solid ice. Use a
    /// separate speed column so the actual cell checks still reject land
    /// and light boats can only follow channels that are already open.
    pub(crate) fn prepare_ship_routes(
        &mut self,
        objects: &mut [ObjectType],
        terrain: &mut TerrainRules,
    ) {
        // Some mods give FloatBeach its own units. Keep their costs and
        // routes intact instead of silently turning them into icebreakers.
        if !self.variable_strength
            || objects
                .iter()
                .any(|ty| ty.speed_type == SpeedType::FloatBeach)
        {
            return;
        }
        let mut has_breaker = false;
        for ship in objects {
            if ship.naval
                && ship.locomotor == LocomotorKind::Ship
                && ship.movement_zone == MovementZone::Water
                && ship.speed_type == SpeedType::Float
                && ship.weight >= SimFixed::from_num(3)
            {
                ship.movement_zone = MovementZone::Amphibious;
                ship.speed_type = SpeedType::FloatBeach;
                has_breaker = true;
            }
        }
        if has_breaker {
            terrain.prepare_icebreaker_speeds();
            self.ship_channels = true;
        }
    }
}

/// A match-stable field shared by movement and terrain shading. Reading
/// the field never advances the simulation's random stream.
#[derive(Debug, Clone, Copy)]
pub struct IceStrength {
    seed: u32,
    pub staged_regrowth: bool,
}

impl IceStrength {
    fn sample(self, x: u32, y: u32) -> u32 {
        let n = self.seed ^ x.wrapping_mul(1_597_334_677) ^ y.wrapping_mul(3_812_015_801);
        let n = (n ^ (n >> 16)).wrapping_mul(2_246_822_519);
        (n ^ (n >> 13)).wrapping_mul(3_266_489_917) >> 24
    }

    /// Interpolate four coarse samples to the corners of this cell using
    /// integers. Adjacent cells agree exactly at their shared corners.
    pub fn weak_corners(self, rx: u16, ry: u16) -> u8 {
        const STEP: u32 = 6;
        let (x, y) = (u32::from(rx), u32::from(ry));
        let (i, j) = (x / STEP, y / STEP);
        let (u, v) = (x % STEP, y % STEP);
        let (a, b) = (self.sample(i, j), self.sample(i + 1, j));
        let (c, d) = (self.sample(i, j + 1), self.sample(i + 1, j + 1));
        let weak = |s: u32, t: u32| {
            let top = a * (STEP - s) + b * s;
            let bottom = c * (STEP - s) + d * s;
            u8::from(top * (STEP - t) + bottom * t >= 165 * STEP * STEP)
        };
        weak(u, v) | (weak(u + 1, v) << 1) | (weak(u, v + 1) << 2) | (weak(u + 1, v + 1) << 3)
    }

    pub fn is_weak(self, rx: u16, ry: u16) -> bool {
        self.weak_corners(rx, ry).count_ones() >= 2
    }
}
