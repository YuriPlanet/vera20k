//! The GameEntity methods of `game_entity::emp`.

use super::GameEntity;
use crate::sim::game_entity::emp_state::DEFAULT_EMP_STATE;
use std::hash::{Hash, Hasher};

impl GameEntity {
    /// Techno+504, the signed EMP counter (positive while under EMP).
    pub fn emp_remaining(&self) -> i32 {
        self.attachments().emp.remaining()
    }
    /// vt+0x37C IsUnderEMP: Techno `0x0070EFD0` reads `+0x504 > 0`, and the
    /// Unit override `0x00746C90` also answers yes while the Unit's death
    /// counter (`+0x6D8`) runs.
    pub fn is_under_emp(
        &self,
        unit_death_counter: crate::sim::animation_state::UnitDeathCounter,
    ) -> bool {
        Self::under_emp(
            self.attachments().emp.remaining(),
            (self.category() == crate::map::entities::EntityCategory::Unit)
                .then_some(unit_death_counter.get()),
        )
    }
    /// Firestorm 2.0 `Is_Immobilized` (vt+0x2A4), the ancestor of vt+0x37C:
    /// the Infantry override `0x004D5B10` answers yes while the web timer
    /// (`+0x370`) runs, else the Techno body `0x006321A0` (EMP). Only the
    /// Firestorm consumers read it: Can_Fire, Can_Player_Move/Fire, the
    /// deploy admissions, Walk's step, recloaking and the lead-object ranker.
    pub fn is_immobilized(
        &self,
        frame: i32,
        unit_death_counter: crate::sim::animation_state::UnitDeathCounter,
    ) -> bool {
        self.is_under_emp(unit_death_counter) || self.is_webbed(frame)
    }
    /// [`Self::is_under_emp`] from the raw counters: `+0x504` and, for a
    /// Unit, `+0x6D8`.
    pub fn under_emp(emp_remaining: i32, unit_death_counter: Option<i32>) -> bool {
        emp_remaining > 0 || unit_death_counter.is_some_and(|counter| counter != -1)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_emp_remaining_for_test(&mut self, remaining: i32) {
        if self.attachments().emp.remaining() != remaining {
            self.attachments_mut().emp.run_for(remaining);
        }
    }
    /// Kratos `ImmuneEffect::ImmuneLogic`: `Immune.EMP=yes` writes the
    /// Techno EMP lock counter to zero on every active frame.
    pub fn clear_kratos_ae_emp_lock(&mut self) {
        if self.attachments().emp.remaining() != 0 {
            self.attachments_mut().emp.run_for(0);
        }
    }
    pub fn emp_sparkle(&self) -> Option<u64> {
        self.attachments().emp.sparkle()
    }
    /// UpdateSparkle10062FE0 holds its new sparkle, through
    /// [`EntityStore::hold_emp_sparkle`](crate::sim::entity_store::EntityStore::hold_emp_sparkle).
    pub fn hold_emp_sparkle(
        &mut self,
        anim: u64,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) {
        self.attachments_mut().emp.hold_sparkle(anim);
    }
    pub fn emp_anim_pointer_expired(&mut self, expired: u64) {
        if self.attachments().emp.sparkle() == Some(expired) {
            self.attachments_mut().emp.clear_sparkle();
        }
    }
    /// Ares TechnoExt+14 EMPLastMission, which EnableEMPEffect2 (10062980,
    /// `sim::powered_by`) also writes and DisableEMPEffect2 reads.
    pub fn emp_last_mission(&self) -> i32 {
        self.attachments().emp.last_mission()
    }
    /// EnableEMPEffect2 saves the mission DisableEMPEffect2 restores.
    pub fn remember_emp_last_mission(&mut self, raw: i32) {
        if self.attachments().emp.last_mission() != raw {
            self.attachments_mut().emp.save_last_mission(raw);
        }
    }
    /// Installed IsDeactivationAdvisable10062D60, shared by the EMP and
    /// PoweredBy (`sim::powered_by`) deactivations.
    pub fn ares_deactivation_advisable(&self, mission: crate::sim::mission::MissionCom) -> bool {
        crate::sim::game_entity::emp_state::advisable(mission)
    }
    pub fn hash_emp_state<H: Hasher>(&self, hasher: &mut H) {
        if self.attachments().emp.is_stored() && *self.attachments().emp != DEFAULT_EMP_STATE {
            b"techno-emp-v1".hash(hasher);
            self.attachments().emp.hash(hasher);
        }
    }

    /// isEMPImmune10062D90's type and rank terms: the type's
    /// `ImmuneToEMP=`, else IsTypeEMPProne's default, or the rank's
    /// `EMPIMMUNE`. A type without EMP rules is immune.
    pub fn ares_emp_immune(
        &self,
        object: &crate::rules::object_type::ObjectType,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        let Some(kind) = object.emp_rules() else {
            return true;
        };
        use crate::map::entities::EntityCategory;
        let default_immune = match self.category() {
            EntityCategory::Infantry => !object.cyborg,
            // IsTypeEMPProne: every other Foot type is prone unless Organic.
            EntityCategory::Unit | EntityCategory::Aircraft => object.organic,
            EntityCategory::Structure => {
                !crate::sim::game_entity::emp_state::building_emp_prone(object, rules)
            }
        };
        kind.immune().unwrap_or(default_immune)
            || object
                .promotion_abilities()
                .is_some_and(|abilities| abilities.emp_immune(self.veterancy.rank()))
    }
}
