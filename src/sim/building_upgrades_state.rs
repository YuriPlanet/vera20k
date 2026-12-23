//! State that `building_upgrades` owns.

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::{InternedId, StringInterner};

/// Building+702 and the three Building+5EC type pointers. Installed upgrades
/// are consumed temporary Buildings, not independently live child entities.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BuildingUpgrades {
    count: i8,
    types: [Option<InternedId>; 3],
}

impl BuildingUpgrades {
    pub fn count(&self) -> i8 {
        self.count
    }

    pub fn types(&self) -> &[Option<InternedId>; 3] {
        &self.types
    }

    /// BuildingClass::HasTurret (gamemd.exe 0x004527D0): the host flag,
    /// then any turret in the signed positive installed prefix, skipping holes.
    /// Weapon availability is independent; retained types outlive temporaries.
    pub fn has_turret(
        &self,
        host: &ObjectType,
        rules: &RuleSet,
        interner: &StringInterner,
    ) -> bool {
        host.has_turret
            || self
                .types
                .iter()
                .take(usize::try_from(self.count).unwrap_or(0))
                .flatten()
                .filter_map(|&id| {
                    interner.object_type_in_category(id, ObjectCategory::Building, rules)
                })
                .any(|upgrade| upgrade.has_turret)
    }

    /// Native4515E9 checks ordinary capacity equality;4515D1 increments a
    /// WallTower without that gate. The caller has already admitted a
    /// three-slot host. Reject unsafe
    /// configurations instead of emulating native out-of-array writes.
    pub fn power_up(&mut self, capacity: i32, wall_tower: bool) -> bool {
        if (!wall_tower && i32::from(self.count) == capacity) || !(0..3).contains(&self.count) {
            return false;
        }
        self.count += 1;
        true
    }

    /// The install caller writes only the final level, even when PowerUp ran
    /// repeatedly. Explicit-level holes remain holes; native does not compact.
    pub fn commit_type(&mut self, type_id: InternedId) {
        if let Ok(slot) = usize::try_from(i32::from(self.count) - 1)
            && let Some(entry) = self.types.get_mut(slot)
        {
            *entry = Some(type_id);
        }
    }

    pub fn power_down(&mut self, removed_turret: bool) -> Option<usize> {
        if !(1..=3).contains(&self.count) {
            return None;
        }
        let slot = (self.count - 1) as usize;
        if removed_turret {
            // Building4516DC..4516E7 clears only the live top pointer. Earlier
            // types remain retained even though the counted prefix is empty.
            self.types[slot] = None;
            self.count = 0;
        } else {
            self.count -= 1;
            self.types[slot] = None;
        }
        Some(slot)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(count: i8, types: [Option<InternedId>; 3]) -> Self {
        Self { count, types }
    }
}
