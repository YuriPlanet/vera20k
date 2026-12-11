//! Production system types, constants, and state containers.
//!
//! Shared types used across production sub-modules: queue items, build options,
//! placement previews and sidebar projections.
//!
//! Compiled in `vera20k-sim-base`, below the simulation, so the client's
//! interface reads these records without depending on the simulation crate;
//! `vera20k-sim` re-exports them as `sim::production::*`.

use serde::{Deserialize, Serialize};

use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::{InternKey, InternedId};

/// A test house's opening balance.
#[cfg(any(test, feature = "test-support"))]
pub const STARTING_CREDITS: i32 = 5000;

/// A borrowed local strip entry's foreign Factory identity. Sidebar LinkFactory
/// 6A6140 retains this association independently of the Factory's current head;
/// Strip AI6A8DC6 visits entries in their retained order. The registry remains
/// the sole owner of the referenced Factory and validates its lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionFactoryVisit {
    pub type_id: InternedId,
    pub category: ProductionCategory,
    pub construction_order: u64,
}

/// Where a [`QueueItemView`] comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueItemSource {
    /// A House or computer factory (stock production).
    House,
    /// A `PerFactoryQueues=yes` factory slot: its building.
    Factory(u64),
    /// A waiting `PerFactoryQueues=yes` order: the factories it is bound to
    /// (empty for ALL).
    Demand(Vec<u64>),
}

impl QueueItemSource {
    /// Whether a view of the selected factories `scope` (sorted; empty for
    /// ALL) shows the item: stock items always, a slot's when its factory is
    /// selected, a waiting order when it is bound to a selected factory
    /// (`Demand::visible_in`).
    pub fn shown_in(&self, scope: &[u64]) -> bool {
        match self {
            Self::House => true,
            Self::Factory(building) => scope.is_empty() || scope.binary_search(building).is_ok(),
            Self::Demand(bound) => {
                scope.is_empty() || bound.iter().any(|id| scope.binary_search(id).is_ok())
            }
        }
    }
}

/// One queued item formatted for UI rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueItemView {
    pub type_id: InternedId,
    pub display_name: String,
    pub queue_category: ProductionCategory,
    pub state: BuildQueueState,
    pub source: QueueItemSource,
    /// Factory progress in steps (`0..=PRODUCTION_STEPS`, Factory `+0x24`, read by
    /// the sidebar through `0x004CA120`); `0` for a queued item.
    #[cfg(any(test, feature = "test-support"))]
    pub progress: u16,
}

impl QueueItemView {
    /// One queued item. `progress` is kept only where `progress` exists, in
    /// test builds: the field's gate is this crate's, so the simulation above
    /// builds the view here instead of naming the field under its own gate.
    pub fn new(
        type_id: InternedId,
        display_name: String,
        queue_category: ProductionCategory,
        state: BuildQueueState,
        source: QueueItemSource,
        progress: u16,
    ) -> Self {
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = progress;
        Self {
            type_id,
            display_name,
            queue_category,
            state,
            source,
            #[cfg(any(test, feature = "test-support"))]
            progress,
        }
    }
}

/// One completed building waiting for placement.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyBuildingView {
    pub type_id: InternedId,
    pub display_name: String,
    pub queue_category: ProductionCategory,
}

/// Placement preview/evaluation for a ready building.
#[derive(Debug, Clone)]
pub struct BuildingPlacementPreview {
    pub rx: u16,
    pub ry: u16,
    pub width: u16,
    pub height: u16,
    pub valid: bool,
    /// Independent native Display+1180 and +1181 gates. LeftUp checks these
    /// before emitting PLACE; a red terrain cell is refused by queued Unlimbo.
    pub in_build_area: bool,
    pub foundation_visible: bool,
    pub reason: Option<BuildingPlacementError>,
    /// Current ground fields and admission in foundation row order. Rebuilt by
    /// the production preview owner each frame; never an independent terrain or
    /// placement authority. Empty when there is no installed terrain.
    pub cells: Vec<BuildingPlacementCell>,
    /// Sim-owned regular-wall filler cells in native N/E/S/W, nearest-first order.
    pub wall_autofill_cells: Vec<BuildingPlacementCell>,
}

/// One read-only current Cell snapshot used by the placement drawing consumer.
/// Cell47EC90 reads signed +11B and unsigned slope +11C independently of its
/// IsClearToBuild47C620 result. No renderer-local height/admission cache applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildingPlacementCell {
    pub coord: (u16, u16),
    pub valid: bool,
    pub level: i8,
    pub slope: u8,
}

/// Why the player cannot build an item now
/// (`production_tech::build_option_for_owner`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildDisabledReason {
    /// No building of the house could build it (`FindFactory(1, 0, 0)`):
    /// rejected by the next strip membership pass.
    NoFactory,
    /// `HouseClass::CanBuild(type, 0, 1)` refuses it on a membership pass.
    CannotBuild,
    /// Unlinked cameo is darkened: no online factory may build it now
    /// (`FindFactory(1, 1, 1)`).
    NoReadyFactory,
    /// Unlinked cameo is darkened: at its build limit.
    AtBuildLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildingPlacementError {
    NotReady,
    NotBuilding,
    BlockedTerrain,
    OverlapsStructure,
    OutOfBuildArea,
}

/// Arguments consumed by the one HouseClass::Place_Production4FB0E0 owner.
/// Buildings carry the clicked type/cell; automatic mobile PLACE resolves the
/// current complete Factory head, including a head replaced before dispatch.
#[derive(Debug, Clone, Copy)]
pub enum ProductionPlacement<'a> {
    Building {
        type_id: InternKey<'a>,
        cell: (u16, u16),
    },
    Mobile {
        category: ProductionCategory,
    },
    /// Event4C70E1 passes the three selector fields independently of Cell.
    Selected {
        selection: ProductionSelection,
        cell: (u16, u16),
    },
}

/// Ephemeral House production selection, never a second Factory identity.
/// House4FA350/4FA910/4FAA10/4FB0E0 select their slot from raw RTTI,
/// requested Building BuildCat, and the independent Naval argument. Positive
/// indices resolve through48DCD0; a negative index skips the BuildCat read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductionSelection {
    pub rtti: i32,
    pub type_index: i32,
    pub naval: bool,
}

impl ProductionSelection {
    /// Cameo Add7/16/40/3 and type::GetArrayIndex supply the native fields;
    /// the registered family array is distinct from the string interner.
    pub fn for_type(rules: &RuleSet, object: &ObjectType) -> Option<Self> {
        let rtti = match object.category {
            ObjectCategory::Building => 7,
            ObjectCategory::Infantry => 16,
            ObjectCategory::Vehicle => 40,
            ObjectCategory::Aircraft => 3,
        };
        Some(Self {
            rtti,
            type_index: rules.type_array_index(object.category, &object.id)?,
            naval: object.naval,
        })
    }

    /// Completed object WhatAmI, as used by4ABB41 and6A8EB6.
    pub fn object_rtti(self) -> i32 {
        match self.rtti {
            7 => 6,
            16 => 15,
            40 => 1,
            3 => 2,
            other => other,
        }
    }

    pub fn object_type(self, rules: &RuleSet) -> Option<&ObjectType> {
        let category = match FactoryType::for_production_rtti(self.rtti)? {
            FactoryType::BuildingType => ObjectCategory::Building,
            FactoryType::InfantryType => ObjectCategory::Infantry,
            FactoryType::UnitType => ObjectCategory::Vehicle,
            FactoryType::AircraftType => ObjectCategory::Aircraft,
        };
        rules.type_array_at(category, self.type_index)
    }

    pub fn category(self, rules: &RuleSet) -> Option<ProductionCategory> {
        Some(match FactoryType::for_production_rtti(self.rtti)? {
            FactoryType::BuildingType => {
                let combat = self.type_index >= 0
                    && self.object_type(rules)?.build_cat
                        == Some(crate::rules::object_type::BuildCategory::Combat);
                if combat {
                    ProductionCategory::Defense
                } else {
                    ProductionCategory::Building
                }
            }
            FactoryType::InfantryType => ProductionCategory::Infantry,
            FactoryType::UnitType if self.naval => ProductionCategory::Ship,
            FactoryType::UnitType => ProductionCategory::Vehicle,
            FactoryType::AircraftType => ProductionCategory::Aircraft,
        })
    }
}

impl BuildingPlacementError {
    pub fn label(&self) -> &'static str {
        match self {
            Self::NotReady => "Not ready for placement",
            Self::NotBuilding => "Not a building",
            Self::BlockedTerrain => "Blocked terrain",
            Self::OverlapsStructure => "Overlaps structure",
            Self::OutOfBuildArea => "Outside build radius",
        }
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuildQueueState {
    Queued,
    Building,
    Paused,
    Done,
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

/// One build option exposed to UI.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildOption {
    pub type_id: InternedId,
    /// The type's Cost_Of for the owner (TechnoType virtual `+0x84`).
    pub cost: i32,
    pub object_category: ObjectCategory,
    pub queue_category: ProductionCategory,
    pub enabled: bool,
    /// Select6AB656's independent CheckBuildLimit50B370 result. Unavailable
    /// painting (including NoFactory) does not itself reject a cameo press.
    pub at_build_limit: bool,
    pub reason: Option<BuildDisabledReason>,
}

impl BuildOption {
    /// Whether a membership pass keeps this option through
    /// `production_tech::strip_keeps`. The app's retained strip owns actual
    /// membership between House rechecks. Building4456D0 supplies separate
    /// adding-factory admission. Money never darkens a cameo:
    /// a build the house cannot pay for starts and stalls its paid steps.
    pub fn visible_in_sidebar(&self) -> bool {
        !matches!(
            self.reason,
            Some(BuildDisabledReason::NoFactory | BuildDisabledReason::CannotBuild)
        )
    }
}

/// Build completes at exactly this many progress steps (the engine's step count).
pub const PRODUCTION_STEPS: u16 = 54;

/// What `StripClass::Draw` reads for one retained cameo: the unavailable
/// overlay and the build-limit gate a press reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameoDrawState {
    /// The unlinked cameo keeps its normal brightness.
    pub enabled: bool,
    /// `check_build_limit`, the independent gate `Select6AB656` reads.
    pub at_build_limit: bool,
}

/// Read-only projection of one player factory building's queue slot for the
/// client's bottom production bar.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerFactorySlotView {
    pub building_id: u64,
    pub type_id: InternedId,
    pub display_name: String,
    /// Native factory category of the building (`Building`, `Infantry`, `Vehicle`, `Aircraft`, `Ship`).
    pub factory_category: ProductionCategory,
    /// Queue slot category: identical to `factory_category`, except each
    /// Construction Yard emits both a `Building` slot and a `Defense` slot.
    pub queue_category: ProductionCategory,
    pub is_primary: bool,
    pub active_type_id: Option<InternedId>,
    pub active_display_name: Option<String>,
    pub progress: f32,
    pub is_ready: bool,
    pub is_on_hold: bool,
    /// The product in this slot (if any) plus the waiting orders bound to
    /// this factory (its scope includes it).
    pub queued_count: usize,
    /// The types of the waiting orders bound to this factory, oldest first.
    pub bound_types: Vec<InternedId>,
    /// How many of them are bound to this factory alone (a group's orders
    /// belong to the group).
    pub own_waiting: usize,
    pub world_cell: (u16, u16),
    /// The building is online: not EMPed, powered off or cut from its
    /// `PoweredBy=` source, so it takes orders.
    pub online: bool,
    /// Frames left on a running build: the steps left times the current step
    /// rate. None when idle, held or finished.
    pub eta_frames: Option<u32>,
}
