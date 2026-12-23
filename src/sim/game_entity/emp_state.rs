//! State that `game_entity::emp` owns.

use std::hash::Hash;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct EmpState {
    remaining: i32,
    sparkle: Option<u64>,
    last_mission: i32,
}

pub const DEFAULT_EMP_STATE: EmpState = EmpState {
    remaining: 0,
    sparkle: None,
    last_mission: -1,
};

impl Default for EmpState {
    fn default() -> Self {
        // Installed TechnoExt constructor10042D20/10042D27.
        DEFAULT_EMP_STATE
    }
}

impl crate::util::sparse::SparseDefault for EmpState {
    fn sparse_default() -> &'static Self {
        &DEFAULT_EMP_STATE
    }
}

impl EmpState {
    /// The EMP frames left (Techno+504).
    pub fn remaining(&self) -> i32 {
        self.remaining
    }

    /// Ares' held sparkle animation.
    pub fn sparkle(&self) -> Option<u64> {
        self.sparkle
    }

    /// Ares TechnoExt+14 EMPLastMission.
    pub fn last_mission(&self) -> i32 {
        self.last_mission
    }

    /// The EMP holds the object `remaining` more frames.
    pub fn run_for(&mut self, remaining: i32) {
        self.remaining = remaining;
    }

    /// UpdateSparkle10062FE0 holds its new sparkle.
    pub fn hold_sparkle(&mut self, anim: u64) {
        self.sparkle = Some(anim);
    }

    /// The held sparkle expired.
    pub fn clear_sparkle(&mut self) {
        self.sparkle = None;
    }

    /// The held sparkle leaves the object.
    pub fn take_sparkle(&mut self) -> Option<u64> {
        self.sparkle.take()
    }

    /// EnableEMPEffect2 saves the mission DisableEMPEffect2 restores.
    pub fn save_last_mission(&mut self, raw: i32) {
        self.last_mission = raw;
    }
}

/// Whether the mission lets Ares deactivate the object now: not while it
/// unloads, sells or is under construction (Installed10062D60).
pub fn advisable(mission: crate::sim::mission::MissionCom) -> bool {
    use crate::sim::mission::MissionType;
    // Installed10062D60 calls vt184: original5B3040 returns current+AC,
    // or queued+B4 when current is NONE. LastMission separately saves rawAC.
    !matches!(
        mission.effective().known(),
        Some(MissionType::Unload | MissionType::Selling | MissionType::Construction)
    )
}

/// IsTypeEMPProne for a BuildingType, inlined in isEMPImmune10062D90
/// (10062DC0..10062E32): an InvisibleInGame (+0x1701) type never is; a
/// Powered (+0x1573) type with a positive drain (+0xEE4) is, and so is a
/// Radar (+0x16A4) type, one whose SuperWeapon (+0x16F0) or SuperWeapon2
/// (+0x16F4) index is not negative, an UndeploysInto (+0x408), PowersUnit
/// (+0x40C), Sensors (+0xC9D), LaserFencePost (+0x16BE) or GapGenerator
/// (+0xCD1) one. Each kind's effect is its existing owner's: the shared
/// Deactivate/Reactivate (factory queues, Ares1004CCB0/1004CDC0), the
/// operational edge4549B0 (gap, PowersUnit, sensors, Prism network,
/// captives) and Is_Operational4555D0 (clones, fire), the House tech and
/// Super passes, and Mission_Selling's hook44A04C for an undeployer.
pub fn building_emp_prone(
    object: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let super_weapon = |name: Option<&str>| {
        name.and_then(|name| rules.super_weapon_index(name))
            .is_some()
    };
    !object.invisible_in_game
        && ((object.powered && object.power_drain() > 0)
            || object.radar
            || super_weapon(object.super_weapon.as_deref())
            || super_weapon(object.super_weapon2.as_deref())
            || object.undeploys_into.is_some()
            || object.powers_unit.is_some()
            || object.sensors
            || object.laser_fence_post
            || object.gap_generator)
}
