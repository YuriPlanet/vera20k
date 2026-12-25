//! State that `attach_effect::update` owns.

/// The per-frame target facts `AttachEffectClass::ShouldBeDiscardedNow`
/// reads.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiscardFacts {
    pub is_foot: bool,
    pub is_building: bool,
    pub is_moving: bool,
    pub is_really_moving: bool,
    pub harvesting: bool,
    pub mission_harvest_on_tiberium: bool,
    pub selling: bool,
    pub undeploying: bool,
    pub draining: bool,
    pub ammo: i32,
    /// The target's current and type-maximum health, read by
    /// [`crate::sim::combat::health_in_threshold`].
    pub health: i32,
    pub strength: i32,
    pub land_type: Option<crate::rules::terrain_rules::LandType>,
    pub mission: Option<crate::rules::mission_data::MissionType>,
    pub sequence: Option<crate::rules::animation_sequence::SequenceKind>,
    /// The held target's 3-D distance and the selected weapon's effective
    /// range in leptons (`-1` without a weapon).
    pub target: Option<(i32, i32)>,
    pub owner_human: bool,
}
