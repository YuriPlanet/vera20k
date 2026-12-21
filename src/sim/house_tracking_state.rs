//! State that `house_tracking` owns.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::{HouseCostFactors, RuleSet};
use serde::{Deserialize, Serialize};

/// The two object-owned latches that gate an Infantry's `HouseClass+0x2F4`
/// total. Add_Tracking sets `counted_infantry_total` only when both bytes are
/// clear; Remove_Tracking tests and clears it. InfantryAbsorb entry can clear
/// the count latch while the passenger remains in its per-type `+0x5528`
/// count; any successful reveal from an absorber, SpawnSurvivors or Selling
/// may restore it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InfantryTrackingLatches {
    /// Techno `+0x438`: Add/Remove_Tracking's once-counted total latch.
    counted_infantry_total: bool,
    /// Techno `+0x439`: Add_Tracking skips the total arm while set.
    skip_infantry_total_on_add: bool,
}

impl InfantryTrackingLatches {
    /// Add_Tracking `0x004FF81A..0x004FF83B` increments the house total and
    /// sets `+0x438` only when both latches are clear.
    pub fn add_total(&mut self) -> bool {
        if self.counted_infantry_total || self.skip_infantry_total_on_add {
            return false;
        }
        self.counted_infantry_total = true;
        true
    }

    /// Remove_Tracking `0x004FF636..0x004FF64D` subtracts only when `+0x438`
    /// is set, then clears it.
    pub fn remove_total(&mut self) -> bool {
        let counted = self.counted_infantry_total;
        self.counted_infantry_total = false;
        counted
    }

    /// Infantry::PerCellProcess stores `+0x439` immediately before the
    /// absorber's Limbo (`0x0051A2ED..0x0051A316`).
    pub fn enter_absorber(&mut self, absorbed: bool) {
        self.skip_infantry_total_on_add = absorbed;
    }

    pub fn restore_absorbed(&mut self) -> bool {
        self.skip_infantry_total_on_add = false;
        if self.counted_infantry_total {
            false
        } else {
            self.counted_infantry_total = true;
            true
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_counted(&self) -> bool {
        self.counted_infantry_total
    }

    /// Techno `+0x439`: `Add_Tracking` skips the total arm while set.
    pub fn is_absorbed(&self) -> bool {
        self.skip_infantry_total_on_add
    }
}

/// The type facts the counters test, fixed when the Techno is constructed
/// ([`TrackingFacts::of`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackingFacts {
    /// `DontScore=`: the score bookkeeping and the house counts skip the
    /// object. Persisted, so a count removed after a reload skips it as its
    /// addition did.
    #[serde(default)]
    dont_score: bool,
    /// `ObjectType+0x232` Insignificant.
    insignificant: bool,
    /// A building tracked with the units: a 1x1 undeployer, or one that
    /// undeploys into a `ResourceGatherer=` (a deployed Slave Miner).
    unit_like_building: bool,
    /// Unit RTTI, `Naval=` nonzero and signed `Passengers=` exactly zero:
    /// the native Add/Remove_Tracking navy arm (`4FF8C0` / `4FF6C8`).
    #[serde(default)]
    naval_combatant: bool,
    /// `TechnoType+0x5EC`, `ResourceGatherer=` (ReadINI `0x007143DF`).
    resource_gatherer: bool,
    /// `TechnoType+0x5ED`, `ResourceDestination=` (ReadINI `0x007143FE`).
    #[serde(default)]
    resource_destination: bool,
    /// A building whose type is a `WeaponsFactory=` and not `Naval=`.
    #[serde(default)]
    war_factory: bool,
    /// The value arm of the on-map writers; none for a building.
    #[serde(default)]
    force_value: Option<ForceValueFacts>,
    /// A building's factory counter, from its type's `Factory=` and
    /// `Naval=`.
    #[serde(default)]
    factory: Option<FactorySlot>,
    /// Phobos `ExcludeFromMultipleFactoryBonus=`: a `Factory=` building whose
    /// count is removed from `GetFactoryCount` for the MultipleFactory bonus,
    /// while the raw House counters keep it.
    #[serde(default)]
    exclude_from_multiple_factory_bonus: bool,
    /// Live BuildingType+800 (`Storage=`); other classes' cargo capacity
    /// does not join House+310. Production types are immutable for this object;
    /// deploy/undeploy constructs a replacement with its own type facts.
    #[serde(default)]
    storage_capacity: i32,
    /// Ares10021F70 resolves TypeExt.KeepAlive before the original score
    /// exclusions. Retained with the other constructor-bound type facts,
    /// and set only for facts built from Rules read the Ares way
    /// (`RuleSet::ares_form`), so the counters need no other answer.
    keep_alive: bool,
}

/// The stock facts hash as the derived hash did, in declaration order; an
/// object Ares keeps its House alive for adds its own fold, so a game
/// without Ares hashes as before.
impl std::hash::Hash for TrackingFacts {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.dont_score.hash(state);
        self.insignificant.hash(state);
        self.unit_like_building.hash(state);
        self.naval_combatant.hash(state);
        self.resource_gatherer.hash(state);
        self.resource_destination.hash(state);
        self.war_factory.hash(state);
        self.force_value.hash(state);
        self.factory.hash(state);
        if self.exclude_from_multiple_factory_bonus {
            b"phobos-exclude-from-multiple-factory-bonus-v1".hash(state);
        }
        self.storage_capacity.hash(state);
        if self.keep_alive {
            b"ares-keep-alive-fact-v1".hash(state);
        }
    }
}

impl TrackingFacts {
    /// `unit_like_building`.
    pub fn unit_like_building(&self) -> bool {
        self.unit_like_building
    }

    /// `force_value`.
    pub fn force_value(&self) -> Option<ForceValueFacts> {
        self.force_value
    }

    /// `storage_capacity`.
    pub fn storage_capacity(&self) -> i32 {
        self.storage_capacity
    }

    /// `war_factory`.
    pub fn war_factory(&self) -> bool {
        self.war_factory
    }

    /// `resource_destination`.
    pub fn resource_destination(&self) -> bool {
        self.resource_destination
    }

    /// `resource_gatherer`.
    pub fn resource_gatherer(&self) -> bool {
        self.resource_gatherer
    }

    /// `exclude_from_multiple_factory_bonus`.
    pub fn exclude_from_multiple_factory_bonus(&self) -> bool {
        self.exclude_from_multiple_factory_bonus
    }

    /// `factory`.
    pub fn factory(&self) -> Option<FactorySlot> {
        self.factory
    }

    /// `keep_alive`.
    pub fn keep_alive(&self) -> bool {
        self.keep_alive
    }

    /// `insignificant`.
    pub fn insignificant(&self) -> bool {
        self.insignificant
    }

    /// The facts of an object of class `category` and type `ty`. A building
    /// is tracked with the units (Add_Tracking's building arm
    /// `0x004FF761..0x004FF791`) when its vtable `+0x80` answers (a 1x1
    /// undeployer) or it undeploys (`+0x408`) into a `ResourceGatherer=`
    /// (`+0x5EC`).
    pub fn of(category: EntityCategory, ty: &ObjectType, rules: &RuleSet) -> Self {
        let ares = rules.ares_form();
        let unit_like_building = category == EntityCategory::Structure
            && (ty.is_1x1_with_undeploy()
                || ty
                    .undeploys_into
                    .as_deref()
                    // TechnoType7132B2's UndeploysInto reader retains a UnitType.
                    .and_then(|undeploys| {
                        rules.object_in_category(
                            crate::rules::object_type::ObjectCategory::Vehicle,
                            undeploys,
                        )
                    })
                    .is_some_and(|undeploys| undeploys.resource_gatherer));
        Self {
            dont_score: ty.dont_score,
            insignificant: ty.insignificant,
            unit_like_building,
            naval_combatant: category == EntityCategory::Unit && ty.naval && ty.passengers == 0,
            resource_gatherer: ty.resource_gatherer,
            resource_destination: ty.resource_destination,
            war_factory: category == EntityCategory::Structure && ty.weapons_factory && !ty.naval,
            force_value: ForceValueFacts::of(category, ty, ares),
            factory: (category == EntityCategory::Structure)
                .then(|| {
                    FactoryType::for_production_rtti(ty.factory_rtti())
                        .map(|factory| FactorySlot::of(factory, ty.naval))
                })
                .flatten(),
            exclude_from_multiple_factory_bonus: category == EntityCategory::Structure
                && rules.phobos()
                && ty.exclude_from_multiple_factory_bonus(),
            storage_capacity: if category == EntityCategory::Structure {
                ty.storage
            } else {
                0
            },
            keep_alive: ares
                && ty.keep_alive().unwrap_or(
                    category == EntityCategory::Structure && !ty.insignificant && !ty.dont_score,
                ),
        }
    }

    /// Retained inputs affect later tracking removal even while in limbo.
    pub fn hash_retained_inputs(self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.storage_capacity != 0 {
            b"building-storage-capacity-input-v1".hash(hasher);
            self.storage_capacity.hash(hasher);
        }
        if self.keep_alive {
            b"ares-keep-alive-input-v1".hash(hasher);
        }
    }

    /// `DontScore=`.
    pub const fn dont_score(self) -> bool {
        self.dont_score
    }

    /// The `!Insignificant && !DontScore` gate Phobos' limbo tracking shares
    /// with the native tracking writers (`AddToLimboTracking` /
    /// `RemoveFromLimboTracking`, `Ext/House/Body.cpp`).
    pub const fn counts_toward_limbo_tracking(self) -> bool {
        !self.insignificant && !self.dont_score
    }

    /// Does this structure keep a Short Game player in the match?
    pub const fn sustains_base(self, ares: bool) -> bool {
        if ares {
            self.keep_alive
        } else {
            self.counts_toward_limbo_tracking() && !self.unit_like_building
        }
    }

    /// The retained type admission used by both tracking writers and hashing.
    pub const fn naval_combatant(self) -> bool {
        self.naval_combatant
    }

    /// Install a fixture's `DontScore=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_dont_score_for_test(&mut self, value: bool) {
        self.dont_score = value;
    }
}

/// One of a house's factory counters, in their order from `+0x5378`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FactorySlot {
    Aircraft,
    Infantry,
    Vehicle,
    Building,
    Naval,
}

impl FactorySlot {
    /// The counter of a building with `Factory=factory`: the switch on Type
    /// `+0xEB8` in IncrementFactoryCount and Recount, where a Unit/UnitType
    /// factory whose type is `Naval=` (`+0xCCE`) is a shipyard.
    pub const fn of(factory: FactoryType, naval: bool) -> Self {
        match factory {
            FactoryType::AircraftType => Self::Aircraft,
            FactoryType::InfantryType => Self::Infantry,
            FactoryType::UnitType if naval => Self::Naval,
            FactoryType::UnitType => Self::Vehicle,
            FactoryType::BuildingType => Self::Building,
        }
    }
}

/// The house total an object's value joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ForceKind {
    /// `HouseClass+0x160A8`.
    Infantry,
    /// `HouseClass+0x160AC`.
    Vehicles,
    /// `HouseClass+0x160B0`.
    Air,
}

/// What the on-map writers price: the total and the type's `Cost_Of` inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForceValueFacts {
    kind: ForceKind,
    /// `TechnoType+0x610`, the `Cost=` that `Cost_Of` scales (read through
    /// virtual `+0xAC`, `0x00711EB0`).
    cost: i32,
    /// [`ObjectType::factor_slot`].
    factor_slot: u8,
    /// Whether `Cost_Of` takes its Ares form for this object:
    /// `RuleSet::ares_form` of the Rules the facts were built from. Its
    /// `FactoryPlant.Multiplier` sits in the object's Ares part
    /// ([`retained_plant_multiplier`]), so the facts stay their stock size.
    #[serde(default)]
    ares_form: bool,
}

/// The stock inputs hash as the derived hash did, in declaration order; an
/// object priced the Ares way adds its own fold, so a game without Ares
/// hashes as before.
impl std::hash::Hash for ForceValueFacts {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.kind.hash(state);
        self.cost.hash(state);
        self.factor_slot.hash(state);
        if self.ares_form {
            b"ares-force-value-v1".hash(state);
        }
    }
}

impl ForceValueFacts {
    /// `kind`.
    pub fn kind(&self) -> ForceKind {
        self.kind
    }

    /// `Cost_Of` for this House's `factors`, in the form the facts were
    /// built for. `plant_multiplier` is the object's retained Ares
    /// `FactoryPlant.Multiplier` ([`retained_plant_multiplier`]), which
    /// `Cost_Of`'s plant factor reads (`HouseCostFactors::ares_factory_plant`).
    pub fn priced(
        self,
        factors: &HouseCostFactors,
        plant_multiplier: Option<crate::util::native_x87::NativeF64Bits>,
    ) -> i32 {
        if self.ares_form {
            factors.ares_adjust(
                self.cost,
                self.factor_slot.into(),
                plant_multiplier.unwrap_or(crate::util::native_x87::NativeF64Bits::ONE),
            )
        } else {
            factors.adjust(self.cost, self.factor_slot.into())
        }
    }
}

impl ForceValueFacts {
    /// The value arm an object of class `category` and type `ty` takes (see
    /// the module doc), priced the Ares way when `ares_form`.
    pub fn of(category: EntityCategory, ty: &ObjectType, ares_form: bool) -> Option<Self> {
        let kind = match category {
            EntityCategory::Aircraft => ForceKind::Air,
            EntityCategory::Infantry if ty.considered_aircraft => ForceKind::Air,
            EntityCategory::Infantry => ForceKind::Infantry,
            EntityCategory::Unit if ty.considered_aircraft || ty.spawns.is_some() => ForceKind::Air,
            EntityCategory::Unit => ForceKind::Vehicles,
            EntityCategory::Structure => return None,
        };
        Some(Self {
            kind,
            cost: ty.cost,
            factor_slot: ty.factor_slot() as u8,
            ares_form,
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl TrackingFacts {
    /// A fixture's facts with only `keep_alive` given.
    pub fn keep_alive_for_test(keep_alive: bool) -> Self {
        Self {
            keep_alive,
            ..Default::default()
        }
    }

    /// Install a fixture's storage capacity.
    pub fn set_storage_capacity_for_test(&mut self, capacity: i32) {
        self.storage_capacity = capacity;
    }
}

/// The Ares `FactoryPlant.Multiplier` an object of class `category` and type
/// `ty` retains beside its facts (`AresPart::factory_plant_multiplier`): the
/// type's, for a priced object in a game read the Ares way, unless it is the
/// neutral 1.0, which an unset one reads as.
pub fn retained_plant_multiplier(
    category: EntityCategory,
    ty: &ObjectType,
    rules: &RuleSet,
) -> Option<crate::util::native_x87::NativeF64Bits> {
    if !rules.ares_form() || category == EntityCategory::Structure {
        return None;
    }
    let multiplier = ty.ares_production().factory_plant_multiplier();
    (multiplier != crate::util::native_x87::NativeF64Bits::ONE).then_some(multiplier)
}
