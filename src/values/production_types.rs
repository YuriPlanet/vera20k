//! Production sidebar and build-target vocabulary shared by command records,
//! the simulation and the client's interface.
//!
//! These plain values live in `vera20k-values` so command records, rules, map
//! and the simulation share one definition without depending on one another.
//! The rules, simulation and command crates re-export them at their old paths.

use serde::{Deserialize, Serialize};

use super::intern_id::InternedId;

/// Which type registry an object belongs to.
///
/// Determines which `[XxxTypes]` section listed this object and affects
/// which game behaviors apply (e.g., only buildings have power, only
/// infantry can garrison).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ObjectCategory {
    Infantry,
    Vehicle,
    Aircraft,
    Building,
}

/// Sidebar queue/category for build options.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum ProductionCategory {
    /// Default variant so the `Factory`/`FactoryRegistry` value-types can derive
    /// `Default`. Serde/hash-neutral: adds a `::default()` ctor, changes no value.
    #[default]
    Building,
    Defense,
    Infantry,
    Vehicle,
    Aircraft,
    /// HouseClass Primary_ForShips (+0x53B8), independent of the land-vehicle
    /// Primary_ForVehicles (+0x53B4) slot. Appended to preserve existing serde
    /// variant indices for saved production categories.
    Ship,
}

impl ProductionCategory {
    /// The type family retained by this Factory slot. Naval and BuildCat
    /// still select independent slots within that family (House4FA350).
    pub fn object_category(self) -> ObjectCategory {
        match self {
            Self::Building | Self::Defense => ObjectCategory::Building,
            Self::Infantry => ObjectCategory::Infantry,
            Self::Vehicle | Self::Ship => ObjectCategory::Vehicle,
            Self::Aircraft => ObjectCategory::Aircraft,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Building => "Building",
            Self::Defense => "Defense",
            Self::Infantry => "Infantry",
            Self::Vehicle => "Vehicle",
            Self::Aircraft => "Aircraft",
            Self::Ship => "Ship",
        }
    }
}

/// The same section name can be registered independently in several
/// object arrays. Retain the array across the whole sidebar transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BuildTypeId {
    pub id: InternedId,
    pub category: ObjectCategory,
}

impl BuildTypeId {
    pub const fn new(id: InternedId, category: ObjectCategory) -> Self {
        Self { id, category }
    }
}

impl ProductionCategory {
    pub fn build_type(self, id: InternedId) -> BuildTypeId {
        BuildTypeId::new(id, self.object_category())
    }
}
