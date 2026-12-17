//! State that `world::world_spawn::construction` owns.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;

fn default_true() -> bool {
    true
}

/// `Crushable=` and `DeployedCrushable=`, copied when the object is built for
/// the crush passes (natively read through the type pointer). Only the
/// shared type projection writes them.
///
/// Nothing reads the `DeployedCrushable=` copy: the deploy completion
/// re-reads the type's key (`0x00520B3B`, `0x00520B9A`) and stamps the
/// object's crush immunity byte instead. The copy stays because saves carry
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrushableFacts {
    /// `Crushable=`: a crusher may crush the object.
    crushable: bool,
    /// `DeployedCrushable=`: a deployed infantryman stays crushable by a
    /// regular crusher; `no` (low-silhouette infantry) blocks it. Unread
    /// (see the type doc).
    #[serde(default = "default_true")]
    deployed_crushable: bool,
}

impl Default for CrushableFacts {
    /// The object before the stamp: not crushable, crushable when deployed.
    fn default() -> Self {
        Self {
            crushable: false,
            deployed_crushable: true,
        }
    }
}

impl CrushableFacts {
    /// Copy the type's facts.
    pub fn stamp(obj: &ObjectType) -> Self {
        Self {
            crushable: obj.crushable,
            deployed_crushable: obj.deployed_crushable,
        }
    }

    /// `Crushable=`.
    pub const fn crushable(self) -> bool {
        self.crushable
    }

    /// Install a fixture's `Crushable=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_crushable_for_test(&mut self, value: bool) {
        self.crushable = value;
    }
}

/// Building-only type facts, nested at the old TypeFacts wire position so
/// existing saves keep the same field order and bytes.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BuildingTypeFacts {
    /// A building's hidden-object counter inputs.
    #[serde(default)]
    building_hidden_occupancy:
        Option<Box<crate::rules::object_type::BuildingHiddenOccupancyProfile>>,
    /// `[AI] AIBaseSpacing=` for a building that runs the House base
    /// reservation writer; `None` is the native BuildingType gate.
    #[serde(default)]
    base_reservation_spacing: Option<i32>,
    /// Membership in the resolved `[AI] BuildConst=` vector.
    #[serde(default)]
    build_const_eligible: bool,
    /// The BuildingType registry index ordered House BasePlan nodes use.
    #[serde(default = "default_base_plan_type_index")]
    base_plan_type_index: i32,
    /// `IsBaseDefense=`.
    #[serde(default)]
    base_plan_is_defense: bool,
    /// `UndeploysInto=` resolved to a type.
    #[serde(default)]
    base_plan_has_undeploy_target: bool,
}

impl Default for BuildingTypeFacts {
    fn default() -> Self {
        Self {
            building_hidden_occupancy: None,
            base_reservation_spacing: None,
            build_const_eligible: false,
            base_plan_type_index: default_base_plan_type_index(),
            base_plan_is_defense: false,
            base_plan_has_undeploy_target: false,
        }
    }
}

impl crate::util::sparse::SparseDefault for BuildingTypeFacts {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<BuildingTypeFacts> =
            std::sync::LazyLock::new(BuildingTypeFacts::default);
        &DEFAULT
    }
}

/// Facts the object's type fixes, copied when the object is built. The
/// cell-list exits of UnInit and Limbo, the House base lists, BasePlan and
/// owner transfer read the copies. Natively a building
/// reads each through its type pointer (`BuildingClass+0x520`); the rules
/// reader owns the native reads (the matching `ObjectType` fields). Only the
/// construction stamp writes them.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TypeFacts {
    /// Aircraft `Spawned=yes` and `MissileSpawn=no`, read by Techno6FCE05
    /// before its mid-attack retarget rejection. Independent of SpawnOwner.
    #[serde(default)]
    spawned_non_missile_aircraft: bool,
    /// `Foundation=`, as its rules string: the structure footprint the cell
    /// lists cover; `1x1` for a type without one.
    #[serde(default = "default_foundation")]
    foundation: crate::rules::foundation::Foundation,
    /// The six fields only a Building stamps, absent from nonstructure storage.
    #[serde(default)]
    building: crate::util::sparse::Sparse<BuildingTypeFacts>,
}

impl TypeFacts {
    /// `building`.
    pub fn building(&self) -> &crate::util::sparse::Sparse<BuildingTypeFacts> {
        &self.building
    }

    /// A new object's facts before the construction stamp: a building's
    /// empty hidden-occupancy profile, no other type's.
    pub fn new(category: EntityCategory) -> Self {
        let mut building = crate::util::sparse::Sparse::default();
        if category == EntityCategory::Structure {
            *building = BuildingTypeFacts {
                building_hidden_occupancy: Some(Box::default()),
                ..BuildingTypeFacts::default()
            };
        }
        Self {
            spawned_non_missile_aircraft: false,
            foundation: default_foundation(),
            building,
        }
    }

    /// Copy the type's facts: the foundation for every object, the rest for
    /// a building.
    pub fn stamp(&mut self, category: EntityCategory, obj: &ObjectType) {
        self.spawned_non_missile_aircraft =
            category == EntityCategory::Aircraft && obj.spawned && !obj.missile_spawn;
        self.foundation = obj.foundation.clone();
        if category == EntityCategory::Structure {
            let building = &mut *self.building;
            building.building_hidden_occupancy = Some(Box::new(obj.hidden_occupancy));
            building.base_reservation_spacing = obj.base_reservation_spacing;
            building.build_const_eligible = obj.build_const_eligible();
            building.base_plan_type_index = obj.base_plan_type_index;
            building.base_plan_is_defense = obj.is_base_defense;
            building.base_plan_has_undeploy_target = obj.undeploys_into.is_some();
        }
    }

    /// The resolved type foundation, including Ares cells and ordered exits.
    pub fn foundation(&self) -> &crate::rules::foundation::Foundation {
        &self.foundation
    }

    pub fn spawned_non_missile_aircraft(&self) -> bool {
        self.spawned_non_missile_aircraft
    }

    /// A building's hidden-object counter inputs.
    pub fn building_hidden_occupancy(
        &self,
    ) -> Option<crate::rules::object_type::BuildingHiddenOccupancyProfile> {
        self.building.building_hidden_occupancy.as_deref().copied()
    }

    /// `[AI] AIBaseSpacing=` for a base-reserving building.
    pub fn base_reservation_spacing(&self) -> Option<i32> {
        self.building.base_reservation_spacing
    }

    /// In `[AI] BuildConst=`.
    pub fn build_const_eligible(&self) -> bool {
        self.building.build_const_eligible
    }

    /// The BuildingType registry index, `-1` for any other type.
    pub fn base_plan_type_index(&self) -> i32 {
        self.building.base_plan_type_index
    }

    /// `IsBaseDefense=`.
    pub fn base_plan_is_defense(&self) -> bool {
        self.building.base_plan_is_defense
    }

    /// `UndeploysInto=` names a type.
    pub fn base_plan_has_undeploy_target(&self) -> bool {
        self.building.base_plan_has_undeploy_target
    }

    /// Install a fixture's `foundation`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_foundation_for_test(&mut self, value: crate::rules::foundation::Foundation) {
        self.foundation = value;
    }

    /// Install a fixture's `building_hidden_occupancy`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_hidden_occupancy_for_test(
        &mut self,
        value: Option<crate::rules::object_type::BuildingHiddenOccupancyProfile>,
    ) {
        self.building.building_hidden_occupancy = value.map(Box::new);
    }

    /// Install a fixture's `base_reservation_spacing`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_base_reservation_spacing_for_test(&mut self, value: Option<i32>) {
        self.building.base_reservation_spacing = value;
    }

    /// Install a fixture's `build_const_eligible`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_build_const_eligible_for_test(&mut self, value: bool) {
        self.building.build_const_eligible = value;
    }

    /// Install a fixture's `base_plan_type_index`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_base_plan_type_index_for_test(&mut self, value: i32) {
        self.building.base_plan_type_index = value;
    }

    /// Install a fixture's `base_plan_is_defense`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_base_plan_is_defense_for_test(&mut self, value: bool) {
        self.building.base_plan_is_defense = value;
    }

    /// Install a fixture's `base_plan_has_undeploy_target`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_base_plan_has_undeploy_target_for_test(&mut self, value: bool) {
        self.building.base_plan_has_undeploy_target = value;
    }
}

pub fn default_foundation() -> crate::rules::foundation::Foundation {
    crate::rules::foundation::Foundation::default()
}

pub fn default_base_plan_type_index() -> i32 {
    -1
}
