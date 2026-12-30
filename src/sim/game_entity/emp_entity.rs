// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The GameEntity methods of `game_entity::emp` that do not read the
//! emp column: the pure deactivation-advisability and immunity terms.
//! EMP state itself lives in the store's emp column
//! (`sim/entity_store/emp.rs`).

use super::GameEntity;

impl GameEntity {
    /// [`Self::is_under_emp`] from the raw counters: `+0x504` and, for a
    /// Unit, `+0x6D8`.
    pub fn under_emp(emp_remaining: i32, unit_death_counter: Option<i32>) -> bool {
        emp_remaining > 0 || unit_death_counter.is_some_and(|counter| counter != -1)
    }

    /// Installed IsDeactivationAdvisable10062D60, shared by the EMP and
    /// PoweredBy (`sim::powered_by`) deactivations.
    pub fn ares_deactivation_advisable(&self, mission: crate::sim::mission::MissionCom) -> bool {
        crate::sim::game_entity::emp_state::advisable(mission)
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
