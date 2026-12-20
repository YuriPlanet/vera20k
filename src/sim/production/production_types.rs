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

/// The issuing player's frame snapshot. Unlinked and offscreen buttons keep
/// their place in the order. Only links visit a factory for completion.
#[derive(Debug, Clone)]
pub struct ProductionSidebar {
    pub owner: InternedId,
    pub order: std::sync::Arc<[BuildTypeId]>,
    pub links: Vec<ProductionFactoryVisit>,
}

/// Insertion keys shared by the sidebar and a local player without a display.
#[derive(Debug, Clone, PartialEq)]
pub enum CameoKey {
    SuperWeapon {
        recharge_frames: i32,
        name: String,
    },
    Techno {
        own_side: bool,
        /// These flags apply only to UnitType/AircraftType (RTTI 40/3).
        considered_aircraft: bool,
        naval: bool,
        tech_level: i32,
        cost: i32,
        name: String,
    },
}

impl CameoKey {
    pub fn name(&self) -> &str {
        match self {
            Self::SuperWeapon { name, .. } | Self::Techno { name, .. } => name,
        }
    }

    /// Native returns true on an equal name, so this is an insertion
    /// predicate. Both vehicle flags being
    /// set also makes the relation non-strict before the numeric keys.
    pub fn inserts_before(&self, other: &Self) -> bool {
        let (left_name, right_name) = match (self, other) {
            (
                Self::SuperWeapon {
                    recharge_frames: a,
                    name: an,
                },
                Self::SuperWeapon {
                    recharge_frames: b,
                    name: bn,
                },
            ) => {
                if a != b {
                    return a < b;
                }
                (an, bn)
            }
            (Self::SuperWeapon { .. }, Self::Techno { .. }) => return true,
            (Self::Techno { .. }, Self::SuperWeapon { .. }) => return false,
            (
                Self::Techno {
                    own_side: a_side,
                    considered_aircraft: a_air,
                    naval: a_naval,
                    tech_level: a_level,
                    cost: a_cost,
                    name: an,
                },
                Self::Techno {
                    own_side: b_side,
                    considered_aircraft: b_air,
                    naval: b_naval,
                    tech_level: b_level,
                    cost: b_cost,
                    name: bn,
                },
            ) => {
                if a_side != b_side {
                    return *a_side;
                }
                let a_ground = !a_air && !a_naval;
                let b_ground = !b_air && !b_naval;
                if a_ground {
                    if *b_air {
                        return true;
                    }
                } else if *a_air {
                    if b_ground {
                        return false;
                    }
                } else if *a_naval && (b_ground || *b_air) {
                    return false;
                }
                if (a_ground || *a_air) && *b_naval {
                    return true;
                }
                if a_level != b_level {
                    return a_level < b_level;
                }
                if a_cost != b_cost {
                    return a_cost < b_cost;
                }
                (an, bn)
            }
        };
        // Compare Windows UTF-16 code units, stopping at
        // the first NUL. Unicode scalar-value / UTF-8 order differs for
        // supplementary characters versus BMP characters above D7FF.
        left_name
            .encode_utf16()
            .take_while(|unit| *unit != 0)
            .cmp(right_name.encode_utf16().take_while(|unit| *unit != 0))
            != std::cmp::Ordering::Greater
    }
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
    pub fn build_type(&self) -> BuildTypeId {
        BuildTypeId::new(self.type_id, self.object_category)
    }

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

#[cfg(all(test, tests_sim_base))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::intern::StringInterner;

    #[test]
    fn queue_item_source_shown_in_matches_empty_and_sorted_scopes() {
        assert!(QueueItemSource::House.shown_in(&[]));
        assert!(QueueItemSource::House.shown_in(&[10, 20]));

        assert!(QueueItemSource::Factory(10).shown_in(&[]));
        assert!(QueueItemSource::Factory(10).shown_in(&[5, 10, 20]));
        assert!(!QueueItemSource::Factory(15).shown_in(&[5, 10, 20]));

        let bound = QueueItemSource::Demand(vec![7, 20]);
        assert!(bound.shown_in(&[]));
        assert!(bound.shown_in(&[1, 7, 9]));
        assert!(bound.shown_in(&[20, 30]));
        assert!(!bound.shown_in(&[1, 8, 19]));
        assert!(QueueItemSource::Demand(Vec::new()).shown_in(&[]));
        assert!(!QueueItemSource::Demand(Vec::new()).shown_in(&[7]));
    }

    #[test]
    fn queue_item_view_new_preserves_fields_and_test_progress() {
        let mut interner = StringInterner::new();
        let type_id = interner.intern("MTNK");
        let view = QueueItemView::new(
            type_id,
            "Grizzly Tank".to_string(),
            ProductionCategory::Vehicle,
            BuildQueueState::Building,
            QueueItemSource::Factory(42),
            27,
        );
        assert_eq!(view.type_id, type_id);
        assert_eq!(view.display_name, "Grizzly Tank");
        assert_eq!(view.queue_category, ProductionCategory::Vehicle);
        assert_eq!(view.state, BuildQueueState::Building);
        assert_eq!(view.source, QueueItemSource::Factory(42));
        assert_eq!(view.progress, 27);
    }

    #[test]
    fn build_option_visible_in_sidebar_hides_only_no_factory_and_cannot_build() {
        let mut interner = StringInterner::new();
        let type_id = interner.intern("E1");
        let make = |reason: Option<BuildDisabledReason>| BuildOption {
            type_id,
            cost: 200,
            object_category: ObjectCategory::Infantry,
            queue_category: ProductionCategory::Infantry,
            enabled: reason.is_none(),
            at_build_limit: matches!(reason, Some(BuildDisabledReason::AtBuildLimit)),
            reason,
        };
        assert!(make(None).visible_in_sidebar());
        assert!(make(Some(BuildDisabledReason::NoReadyFactory)).visible_in_sidebar());
        assert!(make(Some(BuildDisabledReason::AtBuildLimit)).visible_in_sidebar());
        assert!(!make(Some(BuildDisabledReason::NoFactory)).visible_in_sidebar());
        assert!(!make(Some(BuildDisabledReason::CannotBuild)).visible_in_sidebar());
    }

    #[test]
    fn production_selection_maps_rtti_category_and_object_type() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            r#"
[BuildingTypes]
0=GAPOWR
1=GAPILL

[InfantryTypes]
0=E1

[VehicleTypes]
0=MTNK
1=DEST

[AircraftTypes]
0=ORCA

[GAPOWR]
Name=Power Plant
BuildCat=Power

[GAPILL]
Name=Pillbox
BuildCat=Combat

[E1]
Name=GI

[MTNK]
Name=Grizzly

[DEST]
Name=Destroyer
Naval=yes

[ORCA]
Name=Harrier
"#,
        ))
        .expect("parse rules");

        let cases = [
            (
                "GAPOWR",
                7,
                6,
                ProductionCategory::Building,
                ObjectCategory::Building,
            ),
            (
                "GAPILL",
                7,
                6,
                ProductionCategory::Defense,
                ObjectCategory::Building,
            ),
            (
                "E1",
                16,
                15,
                ProductionCategory::Infantry,
                ObjectCategory::Infantry,
            ),
            (
                "MTNK",
                40,
                1,
                ProductionCategory::Vehicle,
                ObjectCategory::Vehicle,
            ),
            (
                "DEST",
                40,
                1,
                ProductionCategory::Ship,
                ObjectCategory::Vehicle,
            ),
            (
                "ORCA",
                3,
                2,
                ProductionCategory::Aircraft,
                ObjectCategory::Aircraft,
            ),
        ];

        for (id, expected_rtti, expected_obj_rtti, expected_cat, expected_obj_cat) in cases {
            let obj = rules.object(id).expect("registered object");
            let sel = ProductionSelection::for_type(&rules, obj).expect("selection");
            assert_eq!(sel.rtti, expected_rtti);
            assert_eq!(sel.object_rtti(), expected_obj_rtti);
            assert_eq!(sel.object_type(&rules).map(|o| o.id.as_str()), Some(id));
            assert_eq!(sel.category(&rules), Some(expected_cat));
            assert_eq!(expected_cat.object_category(), expected_obj_cat);
        }

        // Negative building index skips the BuildCat read and stays in Building.
        let neg_building = ProductionSelection {
            rtti: 7,
            type_index: -1,
            naval: false,
        };
        assert!(neg_building.object_type(&rules).is_none());
        assert_eq!(
            neg_building.category(&rules),
            Some(ProductionCategory::Building)
        );

        // Out-of-bounds positive building index fails lookup and returns None.
        let oob_building = ProductionSelection {
            rtti: 7,
            type_index: 99,
            naval: false,
        };
        assert!(oob_building.object_type(&rules).is_none());
        assert_eq!(oob_building.category(&rules), None);

        let mut unregistered = rules.object("E1").expect("registered object").clone();
        unregistered.id = "UNREGISTERED".to_string();
        assert_eq!(ProductionSelection::for_type(&rules, &unregistered), None);

        let unknown = ProductionSelection {
            rtti: 99,
            type_index: 0,
            naval: false,
        };
        assert_eq!(unknown.object_rtti(), 99);
        assert!(unknown.object_type(&rules).is_none());
        assert_eq!(unknown.category(&rules), None);
    }
}
