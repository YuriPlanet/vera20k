//! Weapon selection — the native `TechnoClass::What_Weapon_Should_I_Use`
//! ladder, its Infantry/Unit class overrides, the `NavalTargeting=` selector
//! and `TechnoClass::GetWeapon` (elite tier), with a garrison's occupant
//! weapon.
//!
//! Shape: `what_weapon_should_i_use` reproduces the native predicate ladder in
//! native order as one function with the same early returns and returns a
//! weapon-slot INDEX (never "no weapon"). `resolve_selected_weapon` resolves
//! that index through `GetWeapon`; its `None` means the slot names no weapon.
//! Neither asks whether the shot is legal: that is GetFireError
//! ([`super::fire_error`]), which each caller asks where native asks it.
//!
//! gamemd-derived (all read live this session):
//! - `TechnoClass::What_Weapon_Should_I_Use @ 0x006F3330` (vtable `+0x2E4` in
//!   the Techno/Foot/Building/Aircraft tables; `0x007F4C44` read back).
//! - `InfantryClass` override `@ 0x005218E0` (`0x007EB33C`), `UnitClass`
//!   override `@ 0x00746CD0` (`0x007F5F54`).
//! - `TechnoClass::SelectNavalTargetingWeapon @ 0x006F3820` (vtable `+0x2E8`).
//! - `TechnoClass::GetWeapon @ 0x0070E140` (elite tier) and the occupied arm
//!   of `BuildingClass::GetWeapon @ 0x004526F0`, with `BuildingClass::IsOccupied
//!   @ 0x00458DD0` and the occupied reach (`HalfFoundation @ 0x00458E00` plus
//!   `OccupyWeaponRange=`) that InRange and `Greatest_Threat` measure with.
//!
//! Executed query goldens: `tools/garrison_oracle/weapon_range.json` and its
//! identity/coverage sidecar; occupied InRange: `tools/spatial_oracle/walk_cell_range.json`.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, map/ terrain facts, and sim entity state.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use super::TargetKind;
use super::veterancy::RANK_ELITE_U16;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::armor::ArmorId;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::{ObjectType, WEAPON_COUNT_LIMIT, WEAPON_SLOT_SECONDARY};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::house_diplomacy_state::HouseAlliances;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::MissionType;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object_state::TerrainObjectIds;

pub use vera20k_sim_world::sim::combat::{BUNKER_AIR_WEAPON, WeaponSlot};

/// The fire state of an occupied building attacker
/// ([`is_occupied`]), read in Phase 1. Its weapon is
/// GetWeapon's, read live ([`get_weapon`]).
#[derive(Debug, Clone, Copy)]
pub struct GarrisonSnapshot {
    /// `+0x69C`, the firing occupant's index: the shot's muzzle port.
    pub fire_index: i32,
    /// GetROF's divisor: all occupants (+0x694), or just the anti-air crew
    /// for a Battle Bunker's air shot.
    pub occupant_count: i32,
}

/// The modeled fields of a native WeaponStruct, borrowed at the query point.
/// An existing record may have no WeaponType and still retain its FLH.
#[derive(Debug, Clone, Copy)]
pub struct WeaponRecord<'a> {
    pub weapon_id: Option<&'a str>,
    pub flh: crate::rules::flh::Flh,
    /// `weapon_id` as the type's RuleSet resolved it.
    resolved: crate::rules::ruleset::ResolvedWeapon,
    /// Air-targeted Battle Bunker shots may use a different firing port.
    pub(super) air_garrison: Option<GarrisonSnapshot>,
}

impl WeaponRecord<'_> {
    /// The occupied building's fire state for an air-targeted Battle Bunker
    /// shot, `None` for every other record.
    pub fn air_garrison(&self) -> Option<GarrisonSnapshot> {
        self.air_garrison
    }

    /// The record's WeaponType pointer: `rules.weapon(self.weapon_id?)`,
    /// read through the handle the type resolved when `rules` built it.
    #[inline]
    pub fn weapon<'r>(&self, rules: &'r RuleSet) -> Option<&'r WeaponType> {
        rules.resolved_weapon(self.weapon_id?, self.resolved)
    }
}

/// Result of weapon selection: the chosen weapon and its warhead.
pub struct SelectedWeapon<'a> {
    /// Section id of the selected weapon.
    pub weapon_id: &'a str,
    pub weapon: &'a WeaponType,
    pub warhead: &'a WarheadType,
    /// FLH slot: index 1 is `Secondary`, every other index is `Primary`.
    pub slot: WeaponSlot,
    /// Native weapon-array index returned by the selection ladder.
    pub index: i32,
    pub(super) air_garrison: Option<GarrisonSnapshot>,
}

impl<'a> SelectedWeapon<'a> {
    /// A selection with no occupied-building fire state, as tests of the
    /// runtime's fire phases build one.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        weapon_id: &'a str,
        weapon: &'a WeaponType,
        warhead: &'a WarheadType,
        slot: WeaponSlot,
        index: i32,
    ) -> Self {
        Self {
            weapon_id,
            weapon,
            warhead,
            slot,
            index,
            air_garrison: None,
        }
    }
}

impl SelectedWeapon<'_> {
    /// The occupied building's fire state for an air-targeted Battle Bunker
    /// shot, `None` for every other record.
    pub fn air_garrison(&self) -> Option<GarrisonSnapshot> {
        self.air_garrison
    }

    /// Keep the occupied building's fire state on a replacement selection.
    pub fn with_air_garrison(mut self, air_garrison: Option<GarrisonSnapshot>) -> Self {
        self.air_garrison = air_garrison;
        self
    }

    /// Modules receive a regular secondary-fire slot for an occupant's AA shot.
    pub fn module_slot(&self) -> i64 {
        if self.slot == WeaponSlot::BunkerAir {
            1
        } else {
            i64::from(self.index)
        }
    }
}

/// Native `AbstractClass::WhatAmI` families the ladder distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TechnoKind {
    Infantry,
    Unit,
    Aircraft,
    Building,
}

impl TechnoKind {
    pub(crate) fn from_category(category: EntityCategory) -> Self {
        match category {
            EntityCategory::Infantry => Self::Infantry,
            EntityCategory::Unit => Self::Unit,
            EntityCategory::Aircraft => Self::Aircraft,
            EntityCategory::Structure => Self::Building,
        }
    }
}

/// Attacker-side instance state read by the selection ladder. Type data is
/// read from the attacker's `ObjectType` separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttackerFacts {
    pub kind: TechnoKind,
    pub veterancy: u16,
    /// `TechnoClass+0x138 CurrentWeaponNumber` — the gunner slot. Constructor
    /// state 0; `SetGunnerWeapon` writes the passenger's `IFVMode`.
    pub current_weapon_number: i32,
    /// `Some(slot)` iff `InOpenToppedTransport (+0x82)` and the passenger
    /// type's `OpenTransportWeapon != -1` — the exact pair arm G tests.
    pub open_transport_weapon: Option<i32>,
    /// `TechnoClass+0x140 CurrentGattlingStage`.
    pub gattling_stage: i32,
    /// Infantry: `SequenceAnim (+0x6C4)` in {Deploy, Deployed, DeployedFire,
    /// DeployedIdle} (`0x005218E0`; `Undeploy` excluded). Unit: `+0x6E0`
    /// deployed flag, set only when the deploy animation finishes
    /// (`0x00746CD0`). False for every other class.
    pub deploy_fire_active: bool,
    /// `BuildingClass::IsOccupied @ 0x00458DD0` (vtable `+0x400`; the base
    /// `0x0041BFB0` returns 0 for every non-building class).
    pub is_occupied_building: bool,
    /// `TechnoClass+0x1CC DrainTarget != NULL`.
    pub drain_target_active: bool,
    /// `MissionClass::GetCurrentMission (vt+0x184, 0x005B3040) == 0x10
    /// (Unload)` — current mission, or the queued one when none is current.
    pub mission_is_unload: bool,
    /// `BuildingClass+0x661 IsOverpowered`.
    pub is_overpowered_building: bool,
    /// `AircraftClass+0x6CA` spawn retreat/collision flag
    /// (`SpawnRetreat__Push 0x0054E47D`).
    pub aircraft_spawn_collision: bool,
    /// `TechnoClass+0x2FC` Ammo, which Ares' NoAmmoWeapon arm reads.
    pub ammo: i32,
    /// `ObjectClass+0x84 Owner`, for Phobos `CanTargetHouses` and own-house
    /// mind-control checks. `None` in fixtures without a house.
    pub owner: Option<crate::sim::intern::InternedId>,
    /// `TechnoClass+0x82 InOpenToppedTransport`, independent of whether an
    /// `OpenTransportWeapon` slot is configured.
    pub in_open_topped_transport: bool,
    /// `BuildingClass+0x702 UpgradeLevel > 0` (the installed upgrade count).
    pub building_upgraded: bool,
}

/// Runtime-supplied half of Phobos weapon selection: the checks that need the
/// live world. The lower combat-rules crate cannot name those owners, so the
/// runtime selection entry points build this context and the pure selection
/// ladder asks its callbacks when a rule reaches them.
pub struct MultiWeaponExtraCheck<'a> {
    /// `MultiWeaponCanFire`: targeting eligibility, houses, AttachEffects,
    /// bombs and live target state.
    pub can_fire: &'a dyn Fn(&AttackerFacts, &TargetFacts<'_>, &WeaponType) -> bool,
    /// Live `CellClass::GetContent` answer for `MultiWeaponCanFire` and
    /// `PickWeaponIndex`; `None` keeps the facts' own answer.
    pub cell_techno_content: Option<&'a dyn Fn(&TargetFacts<'_>) -> Option<bool>>,
    /// `EnumFunctions::CanTargetHouse` for the live alliance graph.
    pub can_target_house: Option<&'a dyn Fn(&AttackerFacts, &TargetFacts<'_>, &WeaponType) -> bool>,
    /// `WeaponTypeExt::HasRequiredAttachedEffects(target, firer)`.
    pub attached_effects_allowed: Option<&'a dyn Fn(&TargetFacts<'_>, &WeaponType) -> bool>,
    /// `pThis->DistanceFrom(pTarget)` in leptons.
    pub target_distance: Option<&'a dyn Fn(&TargetFacts<'_>) -> Option<i32>>,
    /// `WeaponTypeExt::GetRangeWithModifiers(weapon, pThis, range)`.
    pub range_with_modifiers: Option<&'a dyn Fn(&WeaponType, i32) -> i32>,
}

/// Flight virtuals are queried only where the selection ladder asks them.
/// Gathering target facts must not eagerly move the canonical fallback cell.
#[derive(Debug, Clone, Copy)]
pub enum TargetFlight<'a> {
    Live {
        entity: &'a GameEntity,
        status: crate::sim::entity_store::HotStatus,
        terrain: Option<&'a ResolvedTerrainGrid>,
        rules: &'a RuleSet,
        interner: &'a StringInterner,
    },
    InQuery {
        entity: &'a GameEntity,
        status: crate::sim::entity_store::HotStatus,
        cells: &'a NativeCellQuery<'a>,
        rules: &'a RuleSet,
        interner: &'a StringInterner,
    },
    #[cfg(any(test, feature = "test-support"))]
    Supplied { high: bool },
}

impl<'a> TargetFlight<'a> {
    fn admits_house(
        self,
        flags: crate::rules::phobos_shields::AffectedHouse,
        owner: Option<crate::sim::intern::InternedId>,
        allied: bool,
    ) -> bool {
        use crate::rules::phobos_shields::AffectedHouse;
        if flags == AffectedHouse::ALL {
            return true;
        }
        let Some(owner) = owner else {
            return true;
        };
        match self {
            Self::Live {
                entity, interner, ..
            }
            | Self::InQuery {
                entity, interner, ..
            } => {
                if entity.owner() == owner {
                    return flags.contains(AffectedHouse::OWNER);
                }
                if flags.contains(AffectedHouse::NEUTRAL)
                    && interner.house_is_passive(entity.owner())
                {
                    return true;
                }
            }
            #[cfg(any(test, feature = "test-support"))]
            Self::Supplied { .. } => {}
        }
        flags.contains(if allied {
            AffectedHouse::ALLIES
        } else {
            AffectedHouse::ENEMIES
        })
    }

    pub fn entity(self) -> Option<&'a GameEntity> {
        match self {
            Self::Live { entity, .. } | Self::InQuery { entity, .. } => Some(entity),
            #[cfg(any(test, feature = "test-support"))]
            Self::Supplied { .. } => None,
        }
    }

    pub fn status(self) -> Option<crate::sim::entity_store::HotStatus> {
        match self {
            Self::Live { status, .. } | Self::InQuery { status, .. } => Some(status),
            #[cfg(any(test, feature = "test-support"))]
            Self::Supplied { .. } => None,
        }
    }

    fn high(self) -> bool {
        match self {
            Self::Live {
                entity,
                status,
                terrain,
                rules,
                interner,
            } => crate::sim::movement::air_movement_state::is_high_flying(
                entity,
                status,
                terrain,
                Some((rules, interner)),
            ),
            Self::InQuery {
                entity,
                status,
                cells,
                rules,
                interner,
            } => crate::sim::movement::air_movement_state::is_high_flying_in_query(
                entity,
                status,
                cells,
                Some((rules, interner)),
            ),
            #[cfg(any(test, feature = "test-support"))]
            Self::Supplied { high, .. } => high,
        }
    }
}

/// Cell-side facts Phobos `IsCellEligible` needs for a non-Techno target.
/// `techno_content` is filled by `WorldCheck` from the live occupancy when it
/// has a world; fixture callers may leave it `None`.
#[derive(Debug, Clone, Copy)]
pub struct CellEligibilityFacts {
    pub cell: (u16, u16),
    pub land_type: u8,
    pub bridge_flag: bool,
    pub techno_content: Option<bool>,
    /// World coordinates of the TerrainClass object (`TerrainClass::GetCoords`)
    /// for Phobos `ForceWeapon.InRange` distance checks.
    pub world_coord: Option<(i32, i32, i32)>,
}

/// Target-side facts read by the ladder.
#[derive(Debug, Clone, Copy)]
pub enum TargetFacts<'a> {
    /// Real TerrainClass Object target: neither CellClass nor TechnoClass.
    /// Used by Unit73FBAC ->746CD0/6F3330 for repair's Wood-warhead query.
    /// `cell` carries the Terrain object's cell facts for Phobos
    /// `MultiWeaponCanFire`; `None` skips its cell eligibility check.
    Terrain { cell: Option<CellEligibilityFacts> },
    /// `CellClass` target (force-fire on terrain).
    Cell {
        /// Query cell, for the live occupancy content lookup.
        cell: (u16, u16),
        /// `CellClass+0xEC LandType`.
        land_type: u8,
        /// The cell's tile is in the theater's WaterSet: the negation of
        /// CellClass vt+0x50 (`0x004867E0`, see
        /// [`ResolvedTerrainGrid::native_cell_is_water_set_tile`]).
        tile_in_water_set: bool,
        /// `CellClass+0x140 Flags & 0x100` (structural bridge cell).
        bridge_flag: bool,
        /// Firestorm 2.0's web test of a cell (`What_Weapon_Should_I_Use`
        /// `0x0062A089..0x0062A0D2`): not one of the bridge set's first two
        /// tiles, not a bridge cell and no standing low bridge overlay
        /// (74..=99).
        webbable: bool,
        /// Target cell overlay is a wall (`OverlayType->Wall`).
        overlay_wall: bool,
        /// The wall overlay's `Armor=wood`, used by Phobos' wood warhead
        /// wall exception.
        overlay_wall_wood: bool,
        /// `OverlayType->Wall` and `OverlayData >> 4 != OverlayType->DamageLevels`:
        /// Phobos `0x6F33CD` calls `GetWeaponIndexAgainstWall` only while the
        /// wall is not at its destroyed damage stage (`Hooks.Firing.cpp:74..86`).
        overlay_wall_intact: bool,
        /// Whether the cell holds a Techno when the caller knows it
        /// (`None` leaves Phobos' `explicitEmptyCells` check to the live
        /// context). A `Some(false)` with `NO_CONTENT` disallowed rejects.
        techno_content: Option<bool>,
    },
    /// Any `TechnoClass` target.
    Techno {
        obj: &'a ObjectType,
        kind: TechnoKind,
        /// `ObjectClass::IsHighFlying @ 0x005F6B90` (vtable `+0x54`):
        /// marked on the map and `GetHeight() >= 2 * LeptonsPerLevel`.
        flight: TargetFlight<'a>,
        /// `FootClass+0x8C OnBridge`.
        on_bridge: bool,
        /// Whether the target's occupied cell has a structural bridge
        /// (`CellClass::ContainsBridge` used by Phobos `MultiWeaponCanFire`).
        cell_bridge: bool,
        /// `LandType` of the target's occupied cell (`vt+0x1BC` → `+0xEC`).
        cell_land_type: u8,
        /// `TechnoClass+0x220 CloakState != 0` — a submerged/cloaking sub.
        submerged: bool,
        /// `TechnoClass+0x220 CloakState`: 0 uncloaked, 1 cloaking, 2
        /// cloaked, 3 uncloaking (YRpp `CloakState`).
        cloak_state: i32,
        /// `TechnoClass::IsDisguised` (`TechnoClass+0x219`).
        disguised: bool,
        /// `TechnoClass::IsUnderEMP`.
        under_emp: bool,
        /// `HouseClass::Is_Ally_ByObject @ 0x004F9A90` of the attacker's
        /// owner against this target.
        is_ally: bool,
        /// Firestorm 2.0's web test of an object (`What_Weapon_Should_I_Use`
        /// `0x0062A0D6..0x0062A137`): an infantryman whose type is not
        /// `IsWebImmune=` and who is not Is_Immobilized (EMP or a web).
        webbable: bool,
        /// `ObjectClass+0x84 Owner`.
        owner: Option<InternedId>,
        /// Current `Health` for Phobos `IsHealthInThreshold`; `None` leaves
        /// the threshold check to the live context (or passes when unknown).
        health: Option<i32>,
        /// `TechnoClass::GetVeterancy` rank: 0 rookie, 1 veteran, 2+ elite.
        veterancy: u8,
        /// `TechnoClass::DriverKilled`.
        driver_killed: bool,
        /// `TechnoClass BunkerLinkedItem`: a vehicle installed in a tank
        /// bunker (`unit.bunker.link().installed_in().is_some()`, the link
        /// Phobos hook `0x6F3528` reads).
        bunker_linked: bool,
    },
}

impl TargetFacts<'_> {
    /// Return a copy of these facts with `is_ally` replaced (used when reusing
    /// precomputed scanner target facts across candidates in a threat scan).
    #[inline]
    pub fn with_ally(mut self, ally: bool) -> Self {
        if let Self::Techno { is_ally, .. } = &mut self {
            *is_ally = ally;
        }
        self
    }

    #[inline]
    pub fn with_health(mut self, health: i32) -> Self {
        if let Self::Techno { health: slot, .. } = &mut self {
            *slot = Some(health);
        }
        self
    }
}

/// ParasiteClass CanInfect `0x0062A8E0`, the one implementation both callers
/// use (AttachTo and GetFireError): a live, unlimboed, uninfected,
/// Parasiteable Foot outside a tank bunker, plus the water-set cell a Naval
/// owner requires. GetFireError returns ILLEGAL (5) otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParasiteVictimFacts {
    pub(crate) infectable: bool,
    pub(crate) on_water_set: bool,
}

impl ParasiteVictimFacts {
    /// The water gate (`0x0062A950..0x0062A96D`) tests the victim's GetCell
    /// (vt+0x1BC, `0x005F6960` for every Foot): the cell at its Location, or
    /// off the map the shared dummy, whose tile 0xFFFF is never WaterSet. A
    /// fixture without a map passes. Native comparison:
    /// `tools/spatial_oracle/parasite_water_gate.json`.
    pub fn of(
        target: &GameEntity,
        status: crate::sim::entity_store::HotStatus,
        health: super::Health,
        target_obj: &ObjectType,
        terrain: Option<&ResolvedTerrainGrid>,
        eater: Option<u64>,
    ) -> Self {
        let on_water_set =
            terrain.is_none_or(|grid| {
                grid.native_cell_is_water_set_tile(grid.native_cell_identity((
                    target.position.rx() as i16,
                    target.position.ry() as i16,
                )))
            });
        Self {
            infectable: matches!(
                target.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            ) && !status.in_limbo()
                && status.is_object_alive()
                && health.current() != 0
                && eater.is_none()
                && target_obj.parasiteable
                && target.bunker.link().installed_in().is_none(),
            on_water_set,
        }
    }

    /// The owner half: a Naval owner also needs the water-set victim cell.
    pub fn admits(self, naval_owner: bool) -> bool {
        self.infectable && (!naval_owner || self.on_water_set)
    }
}

impl TargetFacts<'_> {
    fn techno(&self) -> Option<&Self> {
        match self {
            TargetFacts::Techno { .. } => Some(self),
            TargetFacts::Cell { .. } | TargetFacts::Terrain { .. } => None,
        }
    }

    pub fn is_high_flying(&self) -> bool {
        match self {
            TargetFacts::Techno { flight, .. } => flight.high(),
            // `CellClass` vtable `+0x54` @ `0x00410530` returns 0.
            TargetFacts::Cell { .. } | TargetFacts::Terrain { .. } => false,
        }
    }

    /// Multi-weapon selection uses the same marked and two-level threshold
    /// as [`Self::is_high_flying`].
    pub fn is_in_air(&self) -> bool {
        self.is_high_flying()
    }

    fn armor(&self) -> Option<ArmorId> {
        match self {
            Self::Techno { obj, .. } => Some(obj.armor_id()),
            _ => None,
        }
    }

    /// `TechnoClass_ReplaceArmorWithShields @ 0x6FCB64` (CanFire): the live
    /// target's active shield supplies its own armour when the candidate
    /// warhead does not penetrate it.
    fn armor_for(&self, warhead: Option<&crate::rules::warhead_type::WarheadType>) -> ArmorId {
        match self {
            Self::Techno { obj, flight, .. } => {
                let Some(warhead) = warhead else {
                    return obj.armor_id();
                };
                match flight {
                    TargetFlight::Live {
                        entity,
                        rules,
                        interner,
                        ..
                    }
                    | TargetFlight::InQuery {
                        entity,
                        rules,
                        interner,
                        ..
                    } => crate::sim::shield_state::warhead_armor_for_target(
                        interner, rules, entity, warhead,
                    ),
                    #[cfg(any(test, feature = "test-support"))]
                    TargetFlight::Supplied { .. } => obj.armor_id(),
                }
            }
            _ => ArmorId::NONE,
        }
    }

    fn kind(&self) -> Option<TechnoKind> {
        match self {
            TargetFacts::Techno { kind, .. } => Some(*kind),
            TargetFacts::Cell { .. } | TargetFacts::Terrain { .. } => None,
        }
    }

    /// Firestorm 2.0's webbable target (`0x0062A083..0x0062A137`); a Terrain
    /// object is not one.
    fn webbable(&self) -> bool {
        match self {
            TargetFacts::Techno { webbable, .. } | TargetFacts::Cell { webbable, .. } => *webbable,
            TargetFacts::Terrain { .. } => false,
        }
    }
}

/// [`fire_error::weapon_damage_value`](super::fire_error::weapon_damage_value)
/// (`0x006F3970(-1)`) of a live object, through GetWeapon ([`get_weapon`],
/// vt+0x3F8) as native reads it, so an occupied building answers with its
/// occupant's weapon. GetFireError asks it through
/// `FireSubject::weapon_damage_value_with`.
pub fn weapon_damage_value(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> i32 {
    super::fire_error::weapon_damage_value(
        rules.phobos(),
        entity.category() == EntityCategory::Unit,
        entity.building_upgrades().count() > 0,
        entity.category() == EntityCategory::Structure && obj.occupants_fire(),
        obj.turret_count,
        obj.is_gattling,
        obj.multi_weapon,
        obj.gunner,
        obj.weapon_count,
        entity.current_weapon_number(),
        |slot| {
            get_weapon(entity, obj, slot, entities, rules, interner)
                .map(|weapon| weapon.damage.wrapping_add(weapon.ambient_damage))
        },
    )
}

/// The house (`+0x21C`) of whoever mind-controls (`+0x2C0`) the
/// `OpenTopped=` transport (`+0x11C`, TechnoType `+0x5E4`) `rider` rides:
/// the threat scan's (`0x006F7EA2..0x006F7ED8`, `0x006F89D1..0x006F8A0A`),
/// `Greatest_Threat`'s global walk (`0x006F8FA8..0x006F8FD7`) and the
/// allied-target drop's (`0x006FA30C..0x006FA342`).
///
/// These reads use `TechnoClass+0x11C` Transporter, not VERA's wider carrier
/// relation: a garrison occupant or a `CargoClass::AddPassenger` cargo rider
/// stores a carrier without setting Transporter (vera20k#3838), so it has no
/// controlled-transport house.
pub fn controlled_transport_house(
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
    rider: &GameEntity,
) -> Option<InternedId> {
    let transport = entities.get(rider.passenger_role().transporter()?)?;
    let object = interner.object_type(transport.type_ref(), rules)?;
    // Phobos ThreatEvals OpenToppedOwner hooks (`0x6FA33C`, `0x6F89F4`,
    // `0x6F7EC2`, `0x6F8FD7`; Hooks.Transport.cpp:6-42): a passenger whose
    // transport resolves `Passengers.SyncOwner` skips the controlled-
    // transport owner override.
    if rules.phobos()
        && object
            .passengers_sync_owner()
            .unwrap_or(rules.phobos_globals.passengers_sync_owner)
    {
        return None;
    }
    object
        .open_topped
        .then(|| transport.seldom.mind_control.controller())
        .flatten()
        .and_then(|controller| entities.get(controller))
        .map(|controller| controller.owner())
}

/// VERA uses the mounted gun or the commando's normal weapons. A
/// sabotage charge does not make the accompanying rifle anti-armor.
pub fn personnel_fire_only(obj: &ObjectType, rank: u16, slot: i32, rules: &RuleSet) -> bool {
    if !(obj.gunner && slot > 0
        || obj.category == crate::rules::object_type::ObjectCategory::Infantry)
    {
        return false;
    }
    let mut rifle = false;
    for index in if obj.gunner { slot..=slot } else { 0..=1 } {
        // Garrison profiles substitute a weapon name on a copy of the type.
        let Some(gun) = weapon_for_index(obj, rank, index).and_then(|w| rules.weapon(w.weapon_id?))
        else {
            continue;
        };
        if gun.never_use || gun.sabotage_cursor {
            continue;
        }
        let Some(wh) = rules.weapon_warhead(gun) else { return false };
        let best = |skip, count| {
            wh.verses_f64.iter().skip(skip).take(count).copied().fold(0.0_f64, f64::max)
        };
        let long = gun.range_leptons >= 8 * 256 || gun.range_leptons < 0;
        if (!long && !obj.c4 && !obj.gunner)
            || gun.damage <= 0
            || projectile_aa(rules, gun)
            || best(0, 3) <= (if long { 2.0 } else { 10.0 }) * best(3, 6)
        {
            return false;
        }
        rifle = true;
    }
    rifle
}

/// `TechnoClass::GetWeapon @ 0x0070E140`: `-1` → no weapon; elite objects use
/// `EliteWeapon[idx]` when that slot names a weapon, else `Weapon[idx]`.
/// Veteran tier does not swap. Indices outside the 18-slot array are treated
/// as no weapon (native would read past the array — UNCHECKED, unreachable
/// with stock data).
#[inline]
pub fn weapon_for_index(obj: &ObjectType, veterancy: u16, index: i32) -> Option<WeaponRecord<'_>> {
    if index < 0 {
        return None;
    }
    let slot_index = usize::try_from(index).ok()?;
    // Ares7177C0/7177E0 ->1003DBC0 exposes the extension WeaponStruct
    // vectors beyond the original eighteen (TechnoTypeClass_GetWeapon
    // 10042510, TechnoTypeClass_GetEliteWeapon 100424E0). The type owns
    // their lifetime.
    let slot_count = obj.weapon_record_count();
    if slot_index >= slot_count {
        return None;
    }
    let elite = uses_elite_weapon(obj, veterancy, slot_index);
    let weapon_id = if elite {
        obj.elite_weapon_at(slot_index)
    } else {
        obj.weapon_at(slot_index)
    };
    Some(WeaponRecord {
        weapon_id,
        flh: obj.weapon_flh(index, elite),
        resolved: obj.resolved_weapons().slot(slot_index, elite),
        air_garrison: None,
    })
}

/// [`weapon_for_index`] of `entity`, whose type is `obj`, at its live rank:
/// `TechnoClass::GetWeapon @ 0x0070E140` before the building override. A Wasm
/// module's `PrimaryWeapon` or `SecondaryWeapon` modifier
/// (`ext_state::modifiers`) takes the weapon's place at every rank and keeps
/// the slot's FLH.
#[inline]
pub fn own_weapon<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    rules: &'r RuleSet,
) -> Option<WeaponRecord<'r>> {
    let record = weapon_for_index(obj, entity.veterancy.rank(), index);
    let Some(weapon) = module_weapon(entity, index, rules) else {
        return record;
    };
    Some(WeaponRecord {
        weapon_id: Some(&weapon.id),
        flh: record.map_or_else(Default::default, |record| record.flh),
        resolved: rules.resolve_weapon(&weapon.id),
        air_garrison: None,
    })
}

/// [`own_weapon`]'s WeaponType in slot 0.
#[inline]
pub fn own_primary<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    rules: &'r RuleSet,
) -> Option<&'r WeaponType> {
    foot_weapon_type_for_index(entity, obj, 0, rules)
}

/// Whether [`own_weapon`]'s slot 0 names a weapon.
pub fn own_primary_named(entity: &GameEntity, obj: &ObjectType, rules: &RuleSet) -> bool {
    own_weapon(entity, obj, 0, rules).is_some_and(|record| record.weapon_id.is_some())
}

/// The weapon a module modifier puts in `entity`'s own slot `index`.
#[inline]
fn module_weapon<'r>(
    entity: &GameEntity,
    index: i32,
    rules: &'r RuleSet,
) -> Option<&'r WeaponType> {
    entity
        .module_weapon(index)
        .and_then(|weapon| rules.weapon_at(weapon))
}

/// `TechnoClass::IsNotSprayAttack @ 0x0070DD70`: the type's `SprayAttack`
/// byte at `+0x691`, negated. `GetDeployWeapon @ 0x0070E120` consumes this
/// full 0/1 result as its `GetWeapon @ 0x0070E140` index.
pub fn is_not_spray_attack(obj: &ObjectType) -> bool {
    !obj.spray_attack
}

/// `TechnoClass::GetDeployWeapon @ 0x0070E120`: choose slot 1 unless the type
/// is `SprayAttack`, then forward that index through the sole `GetWeapon`
/// owner above. The index remains available when the selected WeaponStruct's
/// WeaponType pointer is null, as it is in native's fixed slot array.
pub fn deploy_weapon<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    rules: &'r RuleSet,
) -> (i32, Option<(&'r str, WeaponSlot)>) {
    let index = if is_not_spray_attack(obj) { 1 } else { 0 };
    let weapon = own_weapon(entity, obj, index, rules)
        .and_then(|record| record.weapon_id)
        .map(|id| {
            (
                id,
                if index == 1 {
                    WeaponSlot::Secondary
                } else {
                    WeaponSlot::Primary
                },
            )
        });
    (index, weapon)
}

/// Whether `TechnoClass::GetWeapon @ 0x0070E140` answers slot `index` with the
/// elite record: an elite object (`VeterancyClass::IsElite`) whose
/// `EliteWeapon[index]` names a weapon. Callers that read the record's other
/// fields (the elite FLH) ask this too.
#[inline]
pub(crate) fn uses_elite_weapon(obj: &ObjectType, veterancy: u16, index: usize) -> bool {
    veterancy >= RANK_ELITE_U16 && obj.elite_weapon_at(index).is_some()
}

/// `GetWeapon(0)` weapon id at the given veterancy.
pub fn primary_for_tier(obj: &ObjectType, veterancy: u16) -> Option<&str> {
    weapon_for_index(obj, veterancy, 0).and_then(|record| record.weapon_id)
}

/// TechnoType query `0x00712130`: normal primary is required; either the
/// two records share a WeaponType or one has signed `Burst > 1`.
/// Building Mission_Attack44B2D0 asks the first installed upgrade's type,
/// independently of the host's rank, selected index and actual GetWeapon.
pub fn has_shared_or_bursting_weapons(obj: &ObjectType, rules: &RuleSet) -> bool {
    let Some(primary) = obj.primary() else {
        return false;
    };
    let secondary = obj.weapon_at(WEAPON_SLOT_SECONDARY);
    secondary == Some(primary)
        || rules.weapon(primary).is_some_and(|weapon| weapon.burst > 1)
        || secondary
            .and_then(|id| rules.weapon(id))
            .is_some_and(|weapon| weapon.burst > 1)
}

/// `GetWeapon(1)` weapon id at the given veterancy.
#[cfg(any(test, feature = "test-support"))]
pub fn secondary_for_tier(obj: &ObjectType, veterancy: u16) -> Option<&str> {
    weapon_for_index(obj, veterancy, 1).and_then(|record| record.weapon_id)
}

/// The native "does this object have a weapon" predicate. **Exactly one weapon
/// slot decides.**
///
/// gamemd-derived: `TechnoClass::Is_Armed @ 0x00701120` (vtable `+0x2AC`;
/// `read_memory 0x007F4C0C`, and the Aircraft/Foot/Infantry/Unit tables at
/// `0x007E2550`/`0x007E8F40`/`0x007EB304`/`0x007F5F1C` hold the same body) is
/// `w = GetCurrentWeapon(); w != NULL && w->WeaponType != NULL`.
/// `TechnoClass::GetCurrentWeapon @ 0x0070E1A0` (vtable `+0x3F4`) asks
/// `GetWeapon(CurrentWeaponNumber (+0x138))` when
/// `TechnoTypeClass::HasTurrets @ 0x00717880` (`TurretCount (+0x808) > 0`) and
/// `GetWeapon(0)` otherwise. `BuildingClass::Is_Armed @ 0x00458DB0`
/// (`read_memory 0x007E4168`) overrides the slot: an occupied building
/// (`vt+0x400`, `BuildingClass::IsOccupied 0x00458DD0`) is armed
/// unconditionally, otherwise it falls through to the Techno test.
///
/// A non-turret type is armed only through slot 0; a `TurretCount>0`
/// type is armed only through its current gunner slot — which is why this is
/// still a distinct predicate from reading `obj.primary()`, even now that
/// `obj.primary()` is the native `Primary` field for every type (see
/// `native_processing::WeaponSlots`). The elite tier is applied by `GetWeapon`,
/// so the read goes through the live [`current_weapon`] query.
///
/// Verified call sites of this predicate, all reached in ordinary play:
/// - `TechnoClass::CanAcquireTarget @ 0x007091D0` ends with
///   `vt+0x2AC` — the gate behind every passive target scan
///   (`TechnoClass::PassiveAcquireGate 0x00709290` consumes it).
/// - `TechnoClass::What_Action_OnCell @ 0x00700600` inlines the whole body at
///   `0x007008BD..0x007008CE` (`CALL [EDX+0x3F4]` / `TEST EAX,EAX` /
///   `CMP dword [EAX],0x0`, both misses jumping past the ATTACK arms to
///   `0x00700AB7`) — the force-fire cursor and order gate.
/// - `TechnoClass::RespondToBaseAttack @ 0x00708080` victim/candidate gates and
///   `FootClass::Evaluate_Target_Threat @ 0x004D97A0`.
/// - `UnitClass::Can_Enter_Cell @ 0x0073F0A0` wall-overlay and enemy-gate arms.
///
#[inline]
pub fn is_armed(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> bool {
    // Building458DB0 returns true before GetCurrentWeapon for an occupied
    // host, even when the current firing occupant has no weapon.
    is_occupied(entity, obj) || current_weapon(entity, obj, entities, rules, interner).is_some()
}

/// Aircraft auxiliary+18/41B7F0: the primary projectile selects the attack
/// approach and release branches. All callers use the live weapon tier.
pub fn aircraft_strafes(rules: &RuleSet, obj: &ObjectType, entity: &GameEntity) -> bool {
    own_primary(entity, obj, rules)
        .and_then(|weapon| rules.weapon_projectile(weapon))
        .is_some_and(|projectile| projectile.rot <= 1 && !projectile.inviso)
}

/// `TechnoClass::GetWeaponRange @ 0x007012C0` (vt+0x168, no class
/// override): the raw signed range of `GetWeapon(index)`, 0 without one,
/// capped by [`open_topped_cargo_range`]. With Phobos on, the
/// `TechnoClass_WeaponRange` hook (`0x7012C2`) replaces the open-topped
/// walk with [`open_topped_phobos_cargo_range`] (cargo `OpenTransportWeapon`
/// / `SelectWeapon` + `FireInTransport`); the stock walk stays for retail
/// rules. It deliberately excludes InRange's bonuses and range overrides.
/// Read by the flak scatter, the aircraft fire location, the scan radius
/// (`Threat_Range`, `Greatest_Threat`), the base-defence threat score and an
/// open-topped mover's per-cell stop.
pub fn weapon_range(
    entity: &GameEntity,
    obj: &ObjectType,
    index: i32,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> i32 {
    let Some(weapon) = get_weapon(entity, obj, index, entities, rules, interner) else {
        return 0;
    };
    let range = crate::sim::attach_effect_state::range_with_modifiers(
        entity,
        &weapon.id,
        weapon.range_leptons,
        rules,
        Some(entities),
        interner,
    );
    let ignore_rangefinding = rules.phobos()
        && obj.open_topped
        && obj
            .open_topped_ignore_rangefinding()
            .unwrap_or(rules.phobos_globals.open_topped_ignore_rangefinding);
    if ignore_rangefinding {
        return range;
    }
    let cargo = if rules.phobos() {
        open_topped_phobos_cargo_range(entity, obj, entities, rules, interner)
    } else {
        open_topped_cargo_range(entity, obj, entities, rules, interner)
    };
    cargo.map_or(range, |cargo| range.min(cargo))
}

/// [`TerrainObjectIds`] for the world-less `weapon_range` query: target
/// facts only need terrain-object ids when the caller has a world store, and
/// the Phobos `GetWeaponRange` hook only consults `SelectWeapon` for the
/// transport's held target.
struct NoTerrainObjects;

impl TerrainObjectIds for NoTerrainObjects {
    fn contains_terrain_object(&self, _stable_id: u64) -> bool {
        false
    }
}

/// Phobos `TechnoClass_WeaponRange` (`Hooks.WeaponRange.cpp:5-49`, hook
/// `0x7012C2`): with `!IgnoreRangefinding && OpenTopped`, each passenger's
/// `OpenTransportWeapon` (when set) or `SelectWeapon(transport.Target)` is
/// resolved through `GetWeapon`, and only weapons with `FireInTransport=yes`
/// contribute to the minimum range passed to `GetRangeWithModifiers`.
fn open_topped_phobos_cargo_range(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> Option<i32> {
    if !obj.open_topped {
        return None;
    }
    let mut shortest = None;
    for &id in entity.passenger_role().cargo()?.passengers() {
        let Some(passenger) = entities.get(id) else {
            continue;
        };
        let Some(kind) = interner.object_type(passenger.type_ref(), rules) else {
            continue;
        };
        let index = if kind.open_transport_weapon != -1 {
            kind.open_transport_weapon
        } else {
            let target = entities.attack_target_of(entity.stable_id());
            let mission = entities.mission(passenger.stable_id()).unwrap_or_default();
            let attacker = attacker_facts(passenger, mission, kind);
            select_weapon_against(
                rules,
                passenger,
                kind,
                &attacker,
                target.as_ref(),
                entities,
                &NoTerrainObjects,
                None,
                0,
                interner,
                None,
                None,
            )
            .map_or(0, |(index, _)| index)
        };
        let Some(weapon) = get_weapon(passenger, kind, index, entities, rules, interner) else {
            continue;
        };
        if !weapon.fire_in_transport {
            continue;
        }
        let source = crate::sim::attach_effect_state::range_modifier_source(
            passenger,
            Some(entities),
            rules,
            interner,
        );
        let range = crate::sim::attach_effect_state::range_with_attach_effects(
            source,
            &weapon.id,
            weapon.range_leptons,
            rules,
        );
        shortest = Some(shortest.map_or(range, |shortest: i32| shortest.min(range)));
    }
    shortest
}

/// GetWeaponRange's `OpenTopped=` arm (`0x007012ED..`, the same walk as
/// `0x00710590`): the shortest range among the passengers' current weapons
/// (`GetCurrentWeapon`, vt+0x3F4), walked from the cargo head. `None` when
/// `obj` is not open-topped or no passenger is armed: native starts from
/// `INT_MAX`, which caps nothing.
pub(crate) fn open_topped_cargo_range(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> Option<i32> {
    if !obj.open_topped {
        return None;
    }
    let mut shortest = None;
    // Cargo owns the native head/+30 sequence. Neither limbo nor death
    // filters belong to this reader; boarded passengers are in limbo.
    for &id in entity.passenger_role().cargo()?.passengers() {
        let Some(passenger) = entities.get(id) else {
            continue;
        };
        let Some(kind) = interner.object_type(passenger.type_ref(), rules) else {
            continue;
        };
        if let Some(weapon) = current_weapon(passenger, kind, entities, rules, interner) {
            let range = crate::sim::attach_effect_state::range_with_modifiers(
                passenger,
                &weapon.id,
                weapon.range_leptons,
                rules,
                Some(entities),
                interner,
            );
            shortest = Some(shortest.map_or(range, |shortest: i32| shortest.min(range)));
        }
    }
    shortest
}

/// `TechnoClass::GetCurrentWeapon @ 0x0070E1A0` (vt+0x3F4): GetWeapon
/// (vt+0x3F8, [`get_weapon`]) of the gunner slot of a `TurretCount>0` type,
/// slot 0 otherwise, so an occupied building answers its firing occupant's
/// weapon.
#[inline]
pub fn current_weapon<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
) -> Option<&'r WeaponType> {
    let index = if obj.turret_count > 0 {
        entity.current_weapon_number()
    } else {
        0
    };
    get_weapon(entity, obj, index, entities, rules, interner)
}

/// Phobos `TechnoExt::GetCurrentWeapon(pThis, pType, index, secondary)`
/// (`Ext/Techno/WeaponHelpers.cpp:161..189`): the weapon-slot index and weapon
/// a wall picking attempt starts from. A non-Gattling turret uses its current
/// weapon number (`-1` -> slot 0), a Gattling type uses
/// `CurrentGattlingStage * 2` plus the secondary bit, and every other type
/// uses slot 0 or 1.
fn wall_current_weapon<'r>(
    obj: &ObjectType,
    attacker: &AttackerFacts,
    secondary: bool,
    get_weapon: &mut dyn FnMut(i32) -> Option<&'r WeaponType>,
) -> (i32, Option<&'r WeaponType>) {
    let is_turret = obj.turret_count > 0 && !obj.is_gattling;
    let index = if is_turret {
        if secondary {
            -1
        } else if attacker.current_weapon_number != -1 {
            attacker.current_weapon_number
        } else {
            0
        }
    } else if obj.is_gattling {
        attacker
            .gattling_stage
            .wrapping_mul(2)
            .wrapping_add(i32::from(secondary))
    } else {
        i32::from(secondary)
    };
    let weapon = (index >= 0).then(|| get_weapon(index)).flatten();
    (index, weapon)
}

/// Phobos `TechnoExt::GetWeaponIndexAgainstWall` (`Ext/Techno/WeaponHelpers.cpp:169..230`,
/// hooks `0x6F33CD`, `0x70095A`, `0x51C1F1`, `0x73F495`, `0x6F8C9D`): the
/// weapon index used against an `OverlayType` whose `Wall=yes`. A
/// non-Gattling turret, `AllowWeaponSelectAgainstWalls=no`, a missing
/// primary wall warhead, an Ares/Phobos no-ammo primary, or a primary blocked
/// by `AttachEffect.CheckOnFirer` falls through to the secondary slot when the
/// secondary warhead can hit the wall and `NoSecondaryWeaponFallback` (or the
/// primary's AttachEffect refusal) permits it.
///
/// `ae_allows` reports whether `AttachEffect.CheckOnFirer` gates on `weapon`
/// admit the firing object; callers without a live world pass `|_| true`.
pub fn weapon_index_against_wall<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    wall_armor_is_wood: bool,
    mut ae_allows: impl FnMut(&WeaponType) -> bool,
    mut get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    let allow_selection = rules.phobos()
        && obj
            .phobos_weapon_selection
            .allow_weapon_select_against_walls
            .unwrap_or(rules.phobos_globals.allow_weapon_select_against_walls);
    let is_turret = obj.turret_count > 0 && !obj.is_gattling;
    if is_turret || !allow_selection {
        return if is_turret {
            if attacker.current_weapon_number != -1 {
                attacker.current_weapon_number
            } else {
                0
            }
        } else if obj.is_gattling {
            attacker.gattling_stage.wrapping_mul(2)
        } else {
            0
        };
    }
    let (weapon_index, primary) = wall_current_weapon(obj, attacker, false, &mut get_weapon);
    if weapon_index == -1 {
        return 0;
    }
    let primary_ae_forbids = primary.is_some_and(|weapon| {
        !weapon.skip_weapon_picking() && weapon.attach_effect_check_on_firer && !ae_allows(weapon)
    });
    let primary_hits_wall = primary
        .and_then(|weapon| rules.weapon_warhead(weapon))
        .is_some_and(|warhead| warhead.wall || (warhead.wood && wall_armor_is_wood));
    if primary_hits_wall && !can_fire_no_ammo_weapon(obj, attacker, 1) && !primary_ae_forbids {
        return weapon_index;
    }
    let (secondary_index, secondary) = wall_current_weapon(obj, attacker, true, &mut get_weapon);
    let secondary_ae_forbids = secondary.is_some_and(|weapon| {
        !weapon.skip_weapon_picking() && weapon.attach_effect_check_on_firer && !ae_allows(weapon)
    });
    let secondary_hits_wall = secondary
        .and_then(|weapon| rules.weapon_warhead(weapon))
        .is_some_and(|warhead| warhead.wall || (warhead.wood && wall_armor_is_wood));
    if secondary_hits_wall
        && (!obj.phobos_weapon_selection.no_secondary_weapon_fallback || primary_ae_forbids)
        && !secondary_ae_forbids
    {
        return secondary_index;
    }
    weapon_index
}

/// [`current_weapon`] of a freshly constructed object that is not on the map,
/// such as the building being placed (`Display+0x11A4`). It has no upgrades,
/// occupants or elite rank, and every retail building has `TurretCount=0`, so
/// `GetCurrentWeapon @ 0x0070E1A0` reads weapon slot 0.
pub fn fresh_object_current_weapon<'r>(
    obj: &'r ObjectType,
    rules: &'r RuleSet,
) -> Option<&'r WeaponType> {
    weapon_for_index(obj, 0, 0)?.weapon(rules)
}

/// `TechnoClass::SelectNavalTargetingWeapon @ 0x006F3820` (vtable `+0x2E8`,
/// no class overrides). Returns `-1` (cannot engage on water), `0` or `1`.
///
/// Switches on the ATTACKER type's `NavalTargeting=`; reads the target
/// type's `Underwater`, `Organic`, `SpeedType`, `Unnatural` and the target's
/// `CloakState`. A non-Techno target (cell, null) returns `-1`.
pub fn select_naval_targeting_weapon(obj: &ObjectType, target: Option<&TargetFacts>) -> i32 {
    let Some(TargetFacts::Techno {
        obj: target_obj,
        submerged,
        ..
    }) = target
    else {
        return -1;
    };
    match obj.naval_targeting {
        // Default: anything surfaced is fair game; a submerged sub is not.
        0 => {
            if !target_obj.underwater {
                0
            } else if *submerged {
                -1
            } else {
                0
            }
        }
        // Destroyer: depth charge against subs, deck gun otherwise.
        1 => i32::from(target_obj.underwater),
        // ASW: subs only.
        2 => {
            if target_obj.underwater {
                0
            } else {
                -1
            }
        }
        // Squid: punch organics and unnaturals, grab the rest.
        3 => i32::from(target_obj.organic || target_obj.unnatural),
        // Tanya/Boris/Ghost: C4 unless hover-naval or organic. SpeedType 3 is
        // `Hover` per VERA's binary-ordered enum table (`0x0081DA58`).
        4 => i32::from(target_obj.speed_type != SpeedType::Hover && !target_obj.organic),
        // Dogs / AEGIS / flak / SAM / Chaos drone / Terror drone: never.
        6 => -1,
        // 5 (`break`) and every unlisted value fall out to slot 0.
        _ => 0,
    }
}

fn projectile_aa(rules: &RuleSet, weapon: &WeaponType) -> bool {
    rules
        .weapon_projectile(weapon)
        .is_some_and(|projectile| projectile.aa)
}

/// `0x00772A90`: a weapon's class bits in a threat mask, from its
/// projectile (`Weapon+0xA0`): `AA=` (`+0x2A4`) gives `4`, `AG=` (`+0x2A5`)
/// ORs `0xB8`. A weapon naming no projectile section reads the reader's
/// defaults (AA=no, AG=yes), as weapon selection does; retail weapons always
/// name one.
///
/// Tiberian Sun's `AV=` (docs/en/ts-limpets.md) comes first: Firestorm 2.0
/// `WeaponTypeClass::Allowable_Threat @ 0x00681150` answers only `0x10`
/// (vehicles, the same bit in gamemd's mask) for an AV projectile
/// (`0x00681153..0x00681162`), whatever its AA and AG say.
fn weapon_class_bits(rules: &RuleSet, weapon: &WeaponType) -> u32 {
    let (aa, ag, av) = rules
        .weapon_projectile(weapon)
        .map_or((false, true, false), |projectile| {
            (projectile.aa, projectile.ag, projectile.av)
        });
    if av {
        return 0x10;
    }
    let mut bits = 0;
    if aa {
        bits = 4;
    }
    if ag {
        bits |= 0xB8;
    }
    bits
}

/// The weapon class bits a scanner's `Greatest_Threat` override ORs into its
/// mask ([`super::threat_mask`]). `UnitClass @ 0x007431C9..0x0074324D` takes
/// only the CurrentWeaponNumber weapon when `TurretCount>0` and not
/// `IsGattling`, otherwise slots 0 and 1; `InfantryClass @
/// 0x0051E2C7..0x0051E319` and `BuildingClass @ 0x00445F00` take slots 0
/// and 1. Each slot is the scanner's GetWeapon ([`get_weapon`]), including
/// the Battle Bunker's air weapon when one of its occupants can fire at air.
pub fn passive_scan_class_bits<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: AttackerFacts,
    get_weapon: impl Fn(i32) -> Option<&'r WeaponType>,
) -> u32 {
    let slot_bits = |index| get_weapon(index).map_or(0, |weapon| weapon_class_bits(rules, weapon));
    // Phobos `0x445F04`: an upgraded or `CanOccupyFire` building resumes the
    // native SelectAutoTarget path without OR-ing every MultiWeapon slot's
    // ThreatTypes.
    let building_native = attacker.kind == TechnoKind::Building
        && (attacker.building_upgraded || obj.occupants_fire());
    let phobos_multi = rules.phobos()
        && !building_native
        && obj.multi_weapon
        && !obj.is_gattling
        && (obj.turret_count <= 0 || !obj.gunner);
    if attacker.kind == TechnoKind::Unit
        && obj.turret_count > 0
        && !obj.is_gattling
        && !phobos_multi
    {
        slot_bits(attacker.current_weapon_number)
    } else if phobos_multi {
        // Phobos `UpdateAdditionalAttributes` ThreatTypes: OR AllowedThreats
        // over every slot in `0..WeaponCount`.
        let mut bits = 0;
        for index in 0..obj.weapon_count.max(0) {
            bits |= slot_bits(index);
        }
        if attacker.is_occupied_building
            && obj.is_battle_bunker()
            && get_weapon(BUNKER_AIR_WEAPON).is_some()
        {
            bits |= 4;
        }
        bits
    } else {
        let crew_air = attacker.is_occupied_building
            && obj.is_battle_bunker()
            && get_weapon(BUNKER_AIR_WEAPON).is_some();
        slot_bits(0) | slot_bits(1) | if crew_air { 4 } else { 0 }
    }
}

/// Warhead `+0x149`, which the Verses parse sets (`0x0075DE5A..0x0075DE9A`)
/// when the exact doubles `Verses[4]` and `Verses[6]` are both `0.0`, read
/// through slot 0's weapon at the live tier (`0x0051E329..0x0051E343`).
/// Ares3.0 reader hook75DDCC ->10054410 skips that derivation and clears
/// the flag at75DE98. The rule owner retains this distinction from its table.
pub fn primary_warhead_spares_medium_and_wood(
    rules: &RuleSet,
    obj: &ObjectType,
    entity: &GameEntity,
) -> bool {
    let warhead = own_primary(entity, obj, rules).and_then(|weapon| rules.weapon_warhead(weapon));
    warhead.is_some_and(WarheadType::uses_medium_wood_target_mask)
}

/// Native `FCOMP Verses[armor], 0.0` (`0x006F3705` / `0x006F3738`): the
/// double is compared for exact equality with zero.
pub fn verses_is_zero(warhead: Option<&WarheadType>, armor: ArmorId) -> bool {
    warhead.is_some_and(|warhead| {
        // Ares 3.0 hook10054360 retains numeric zero and secondary-first
        // ordering. Its independent fire/acquisition flags do not select slots.
        f64::from_bits(warhead.interaction(armor).multiplier().bits()) == 0.0
    })
}

/// Class overrides and base-ladder arms whose answer never reads the target.
fn target_independent_weapon_index(
    rules: &RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
) -> Option<i32> {
    match attacker.kind {
        TechnoKind::Infantry if obj.deploy_fire => {
            return Some(if attacker.deploy_fire_active {
                obj.deploy_fire_weapon
            } else {
                attacker.open_transport_weapon.unwrap_or(0)
            });
        }
        TechnoKind::Unit if attacker.deploy_fire_active && obj.deploy_fire => {
            return Some(obj.deploy_fire_weapon);
        }
        _ => {}
    }
    // A @ 0x006F333B: turreted non-gattling types fire the gunner slot,
    // unconditionally (`-1` collapses to 0). Phobos hook 0x6F3360 skips this
    // arm for a MultiWeapon type that is not a gunner Unit so its own
    // `SelectMultiWeapon` can choose later. A gunner Unit keeps the slot.
    let phobos_multi_weapon = rules.phobos() && obj.multi_weapon;
    if obj.turret_count > 0
        && !obj.is_gattling
        && !(phobos_multi_weapon && (attacker.kind != TechnoKind::Unit || !obj.gunner))
    {
        return Some(if attacker.current_weapon_number == -1 {
            0
        } else {
            attacker.current_weapon_number
        });
    }
    // B @ 0x006F337D: retail garrisons use the occupant's gun in slot 0.
    // VERA's Battle Bunker checks the target before choosing its slot.
    if attacker.is_occupied_building {
        return Some(0);
    }
    None
}

/// When the attacker's weapon selection is guaranteed to return the same slot
/// for every live target without consulting `TargetFacts`, return that slot.
/// Covers `target_independent_weapon_index`, arms C/D/E (missing primary or
/// secondary weapon, or `NeverUse` secondary), arm F (`!has_target`), arm G
/// (`OpenTransportWeapon`), and Ares `NoAmmoWeapon`.
/// Same as [`fixed_weapon_index_for_target`], reusing pre-resolved slots 0 and
/// 1 when the caller has already fetched them for the scanner.
#[inline]
pub fn fixed_weapon_index_with_slots(
    rules: &RuleSet,
    attacker_obj: &ObjectType,
    attacker: &AttackerFacts,
    has_target: bool,
    primary: Option<&WeaponType>,
    secondary: Option<&WeaponType>,
) -> Option<i32> {
    if attacker.is_occupied_building && attacker_obj.is_battle_bunker() {
        return None;
    }
    if let Some(index) = target_independent_weapon_index(rules, attacker_obj, attacker) {
        return Some(index);
    }
    if attacker_obj.uses_multi_weapon(rules.phobos()) {
        return None;
    }
    // Arms C/D/E: without both weapons or with a NeverUse secondary,
    // `techno_what_weapon_should_i_use` always returns 0.
    let Some(secondary) = secondary else {
        return Some(0);
    };
    if primary.is_none() || secondary.never_use {
        return Some(0);
    }
    if !has_target {
        return Some(0);
    }
    // On a Phobos game the target-sensitive hooks at `0x6F33CD` (before
    // OpenTransportWeapon) and `0x6F3415` (NoAmmoWeapons) can choose a
    // different slot, so leave those cases to the full ladder.
    let selection = &attacker_obj.phobos_weapon_selection;
    let low_ammo = attacker_obj.ammo >= 0 && attacker.ammo <= selection.no_ammo_amount;
    if rules.phobos()
        && (attacker.open_transport_weapon.is_some()
            || (low_ammo
                && (!selection.no_ammo_weapons.is_empty() || selection.no_ammo_weapon >= 0)))
    {
        return None;
    }
    // Arm G: open-topped passenger with explicit OpenTransportWeapon.
    if let Some(slot) = attacker.open_transport_weapon {
        return Some(slot);
    }
    // Ares NoAmmoWeapon arm (before H).
    if rules.ares()
        && attacker_obj.ammo >= 0
        && let Some(slot) = attacker_obj
            .techno_combat()
            .ammo()
            .no_ammo_weapon(attacker.ammo)
    {
        return Some(slot);
    }
    None
}

#[inline]
pub(super) fn fixed_weapon_index_for_target(
    rules: &RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &ObjectType,
    attacker: &AttackerFacts,
    has_target: bool,
    entities: &EntityStore,
    interner: &StringInterner,
) -> Option<i32> {
    if attacker.is_occupied_building && attacker_obj.is_battle_bunker() {
        return None;
    }
    if let Some(index) = target_independent_weapon_index(rules, attacker_obj, attacker) {
        return Some(index);
    }
    if attacker_obj.uses_multi_weapon(rules.phobos()) {
        return None;
    }
    let secondary = get_weapon(attacker_entity, attacker_obj, 1, entities, rules, interner);
    let primary = secondary
        .and_then(|_| get_weapon(attacker_entity, attacker_obj, 0, entities, rules, interner));
    fixed_weapon_index_with_slots(
        rules,
        attacker_obj,
        attacker,
        has_target,
        primary,
        secondary,
    )
}

/// Weapon-slot selection with the class overrides that run BEFORE the base
/// ladder. Returns the weapon-array index native returns; it never returns
/// "no weapon" — legality is `GetFireError`'s job ([`super::fire_error`]).
///
/// - `InfantryClass @ 0x005218E0`: a `DeployFire=yes` infantry never enters
///   the ladder — deployed sequences fire `DeployFireWeapon`, otherwise
///   `OpenTransportWeapon` inside an open-topped transport, otherwise slot 0.
/// - `UnitClass @ 0x00746CD0`: a deployed (`+0x6E0`) `DeployFire=yes` vehicle
///   fires `DeployFireWeapon`; everything else runs the ladder.
pub fn what_weapon_should_i_use<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    what_weapon_should_i_use_with_extra_check(rules, obj, attacker, target, None, get_weapon)
}

/// [`what_weapon_should_i_use`] with the runtime half of Phobos
/// `MultiWeaponCanFire`. Pure fixture queries pass `None` and evaluate the
/// type-level filters only.
pub fn what_weapon_should_i_use_with_extra_check<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    mut get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    what_weapon_should_i_use_impl(
        rules,
        obj,
        attacker,
        target,
        extra_check,
        true,
        &mut get_weapon,
    )
}

/// Selection entry with Phobos' `SelectWeaponMutex`: force-weapon's
/// `ApplyForceWeaponInRange` calls the ordinary selector for the default
/// weapon, which skips `ForceWeapon` but still runs `MultiWeapon`.
fn what_weapon_should_i_use_impl<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    allow_force_weapon: bool,
    get_weapon: &mut dyn FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    if attacker.is_occupied_building
        && obj.is_battle_bunker()
        && target.is_some_and(TargetFacts::is_high_flying)
        && get_weapon(BUNKER_AIR_WEAPON).is_some()
    {
        return BUNKER_AIR_WEAPON;
    }
    if let Some(index) = target_independent_weapon_index(rules, obj, attacker) {
        return index;
    }
    techno_what_weapon_should_i_use(
        rules,
        obj,
        attacker,
        target,
        extra_check,
        allow_force_weapon,
        get_weapon,
    )
}

/// Whether the airstrike secondary is selected for a techno target.
///
/// Phobos gates it twice (`TechnoClass_WhatWeaponShouldIUse_Airstrike`,
/// `0x6F348F`): the warhead's `AirstrikeTargets` must admit the kind, and the
/// target type's `AllowAirstrike` must permit the type, defaulting to `CanC4`
/// for a building and to targetable for every other kind. With Phobos off this
/// is the vanilla arm: a C4-able building that is not both a resource
/// destination and a resource gatherer.
fn airstrike_secondary_selected(
    phobos: bool,
    warhead: &WarheadType,
    target_obj: &ObjectType,
    kind: TechnoKind,
) -> bool {
    if phobos {
        use crate::rules::airstrike_targets::AirstrikeKind;
        let target_kind = match kind {
            TechnoKind::Infantry => AirstrikeKind::Infantry,
            TechnoKind::Unit => AirstrikeKind::Unit,
            TechnoKind::Aircraft => AirstrikeKind::Aircraft,
            TechnoKind::Building => AirstrikeKind::for_building(target_obj.is_1x1_with_undeploy()),
        };
        warhead.airstrike_targets.allows(target_kind)
            && target_obj.allows_airstrike_weapon(kind == TechnoKind::Building)
    } else {
        kind == TechnoKind::Building
            && target_obj.can_c4
            && (!target_obj.resource_destination || !target_obj.resource_gatherer)
    }
}

const SECONDARY_CAN_TARGET_WORDS: usize = (WEAPON_COUNT_LIMIT as usize + 63) / 64;

fn mark_secondary_candidate(bits: &mut [u64; SECONDARY_CAN_TARGET_WORDS], index: i32) {
    let index = index as usize;
    bits[index / 64] |= 1u64 << (index % 64);
}

fn is_secondary_candidate(bits: &[u64; SECONDARY_CAN_TARGET_WORDS], index: i32) -> bool {
    let index = index as usize;
    bits[index / 64] & (1u64 << (index % 64)) != 0
}

/// Phobos `TechnoTypeExt::SelectMultiWeapon` hook at `0x6F3428`:
/// returns `Some(index)` when its own selection handled the target, `None`
/// (`-1` in native) to continue the stock ladder. The ForceWeapon hook runs
/// before this one (`SelectForceWeapon`).
fn select_multi_weapon<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: &TargetFacts<'_>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    get_weapon: &mut dyn FnMut(i32) -> Option<&'r WeaponType>,
) -> Option<i32> {
    if obj.is_gattling || (obj.turret_count > 0 && obj.gunner) {
        return None;
    }
    let no_secondary = obj.phobos_weapon_selection.no_secondary_weapon_fallback;
    let allow_aa = obj
        .phobos_weapon_selection
        .no_secondary_weapon_fallback_allow_aa;
    let weapon_count = obj
        .weapon_count
        .min(obj.multi_weapon_select_count)
        .min(WEAPON_COUNT_LIMIT);
    if weapon_count < 2 {
        return Some(0);
    }
    if weapon_count == 2 && !no_secondary {
        return None;
    }
    let secondary_only = match *target {
        TargetFacts::Cell {
            land_type,
            tile_in_water_set,
            bridge_flag,
            ..
        } => {
            let on_land = land_type != LandType::Water.as_index() && !tile_in_water_set;
            (on_land || (bridge_flag && obj.naval)) && obj.land_targeting == 2
        }
        TargetFacts::Techno {
            flight,
            on_bridge,
            cell_land_type,
            ..
        } => {
            let on_water = !flight.high()
                && !on_bridge
                && (cell_land_type == LandType::Water.as_index()
                    || cell_land_type == LandType::Beach.as_index());
            let naval_secondary = on_water && select_naval_targeting_weapon(obj, Some(target)) == 1;
            (attacker.kind == TechnoKind::Building && attacker.is_overpowered_building)
                || (attacker.kind == TechnoKind::Aircraft && attacker.aircraft_spawn_collision)
                || naval_secondary
                || (!flight.high() && !on_water && obj.land_targeting == 2)
        }
        TargetFacts::Terrain { .. } => false,
    };
    let has_list = !obj.multi_weapon_secondary_flags().is_empty();
    let mut secondary_can_targets = [0u64; SECONDARY_CAN_TARGET_WORDS];
    if let TargetFacts::Techno {
        obj: target_obj,
        kind,
        flight,
        on_bridge,
        cell_land_type,
        is_ally,
        ..
    } = *target
    {
        let is_in_air = flight.high();
        let mut naval_secondary = false;
        if !on_bridge
            && (cell_land_type == LandType::Water.as_index()
                || cell_land_type == LandType::Beach.as_index())
            && !is_in_air
        {
            let result = select_naval_targeting_weapon(obj, Some(target));
            if result != -1 {
                naval_secondary = result == 1;
            }
        }
        let start = if has_list { 0 } else { 1 };
        for index in start..weapon_count {
            if has_list && !obj.multi_weapon_is_secondary(index) {
                continue;
            }
            let Some(weapon) = get_weapon(index) else {
                mark_secondary_candidate(&mut secondary_can_targets, index);
                continue;
            };
            if weapon.never_use {
                mark_secondary_candidate(&mut secondary_can_targets, index);
                continue;
            }
            let warhead = rules.weapon_warhead(weapon);
            let mut secondary_priority = naval_secondary || secondary_only;
            if !secondary_priority {
                if warhead.is_some_and(|w| w.airstrike) {
                    // `SelectMultiWeapon`: airborne airstrike targets turn
                    // secondary priority off with `.AllowAA`; grounded ones
                    // turn it off with `NoSecondaryWeaponFallback`.
                    secondary_priority = if is_in_air { !allow_aa } else { !no_secondary };
                } else if is_in_air {
                    secondary_priority = !allow_aa;
                } else if weapon.drain_weapon
                    && target_obj.drainable
                    && !attacker.drain_target_active
                    && !is_ally
                {
                    secondary_priority = !no_secondary;
                } else if warhead.is_some_and(|w| w.electric_assault)
                    && is_ally
                    && kind == TechnoKind::Building
                    && target_obj.overpowerable
                {
                    secondary_priority = !no_secondary;
                }
            }
            if secondary_priority {
                if multi_weapon_can_fire(rules, attacker, target, extra_check, weapon, false) {
                    return Some(index);
                }
                mark_secondary_candidate(&mut secondary_can_targets, index);
            }
        }
    } else if secondary_only {
        for index in 0..weapon_count {
            if !obj.is_secondary_weapon(rules, index) {
                continue;
            }
            let Some(weapon) = get_weapon(index) else {
                continue;
            };
            if multi_weapon_can_fire(rules, attacker, target, extra_check, weapon, false) {
                return Some(index);
            }
        }
        return Some(0);
    } else if no_secondary {
        return Some(0);
    }
    for index in 0..weapon_count {
        if is_secondary_candidate(&secondary_can_targets, index) {
            continue;
        }
        let Some(weapon) = get_weapon(index) else {
            continue;
        };
        if multi_weapon_can_fire(rules, attacker, target, extra_check, weapon, false) {
            return Some(index);
        }
    }
    Some(0)
}

/// Phobos `TechnoTypeExt::SelectForceWeapon` (`Ext/TechnoType/Body.cpp:66`):
/// returns `Some(index)` when a force-weapon key chooses the slot, `None`
/// (`-1` in native) otherwise.
#[allow(clippy::too_many_arguments)]
fn select_force_weapon<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: &TargetFacts<'_>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    allow_force_weapon: bool,
    get_weapon: &mut dyn FnMut(i32) -> Option<&'r WeaponType>,
) -> Option<i32> {
    if !allow_force_weapon || !obj.phobos_weapon_selection.has_force_weapon() {
        return None;
    }
    let selection = &obj.phobos_weapon_selection;
    let mut selected = -1;
    let target_techno = matches!(target, TargetFacts::Techno { .. });
    if let TargetFacts::Techno {
        obj: target_obj,
        cloak_state,
        disguised,
        under_emp,
        ..
    } = target
    {
        if selection.force_weapon_naval_decloaked >= 0
            && target_obj.cloakable
            && target_obj.naval
            && *cloak_state == 0
        {
            selected = selection.force_weapon_naval_decloaked;
        } else if selection.force_weapon_cloaked >= 0 && *cloak_state == 2 {
            selected = selection.force_weapon_cloaked;
        } else if selection.force_weapon_disguised >= 0 && *disguised {
            selected = selection.force_weapon_disguised;
        } else if selection.force_weapon_under_emp >= 0 && *under_emp {
            selected = selection.force_weapon_under_emp;
        }
    }
    let techno_only = selection
        .force_weapon_in_range_techno_only
        .unwrap_or(rules.phobos_globals.force_weapon_in_range_techno_only);
    if selected < 0
        && (target_techno || !techno_only)
        && (!selection.force_weapon_in_range.is_empty()
            || !selection.force_aa_weapon_in_range.is_empty())
    {
        selected = apply_force_weapon_in_range(
            rules,
            obj,
            attacker,
            target,
            selection,
            extra_check,
            get_weapon,
        );
    }
    if selected < 0
        && let TargetFacts::Techno {
            obj: target_obj,
            kind,
            ..
        } = target
    {
        let is_in_air = target.is_in_air();
        selected = match kind {
            TechnoKind::Building => {
                if selection.force_weapon_defenses >= 0
                    && target_obj.build_cat
                        == Some(crate::rules::object_type::BuildCategory::Combat)
                {
                    selection.force_weapon_defenses
                } else {
                    selection.force_weapon_buildings
                }
            }
            TechnoKind::Infantry => {
                if selection.force_aa_weapon_infantry >= 0 && is_in_air {
                    selection.force_aa_weapon_infantry
                } else {
                    selection.force_weapon_infantry
                }
            }
            TechnoKind::Unit => {
                if selection.force_aa_weapon_units >= 0 && is_in_air {
                    selection.force_aa_weapon_units
                } else if selection.force_weapon_naval_units >= 0 && target_obj.naval {
                    selection.force_weapon_naval_units
                } else {
                    selection.force_weapon_units
                }
            }
            TechnoKind::Aircraft => {
                if selection.force_aa_weapon_aircraft >= 0 && is_in_air {
                    selection.force_aa_weapon_aircraft
                } else {
                    selection.force_weapon_aircraft
                }
            }
        };
    }
    (selected >= 0).then_some(selected)
}

/// Phobos `ApplyForceWeaponInRange` (`Ext/Techno/WeaponHelpers.cpp:302..360`).
#[allow(clippy::too_many_arguments)]
fn apply_force_weapon_in_range<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: &TargetFacts<'_>,
    selection: &crate::rules::object_type::PhobosWeaponSelection,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    get_weapon: &mut dyn FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    let use_aa = !selection.force_aa_weapon_in_range.is_empty() && target.is_in_air();
    let (indices, overrides, per_type_apply) = if use_aa {
        (
            &selection.force_aa_weapon_in_range,
            &selection.force_aa_weapon_in_range_overrides,
            selection.force_aa_weapon_in_range_apply_range_modifiers,
        )
    } else {
        (
            &selection.force_weapon_in_range,
            &selection.force_weapon_in_range_overrides,
            selection.force_weapon_in_range_apply_range_modifiers,
        )
    };
    let apply_range_modifiers = per_type_apply.unwrap_or(if use_aa {
        rules
            .phobos_globals
            .force_aa_weapon_in_range_apply_range_modifiers
    } else {
        rules
            .phobos_globals
            .force_weapon_in_range_apply_range_modifiers
    });
    let Some(distance) = extra_check
        .and_then(|check| check.target_distance)
        .and_then(|distance| distance(target))
    else {
        return -1;
    };
    let default_index = what_weapon_should_i_use_impl(
        rules,
        obj,
        attacker,
        Some(target),
        extra_check,
        false,
        &mut *get_weapon,
    );
    let default_weapon = get_weapon(default_index);
    let range_with_modifiers = extra_check.and_then(|check| check.range_with_modifiers);
    for (position, &weapon_index) in indices.iter().enumerate() {
        let mut range = 0i32;
        if let Some(&override_range) = overrides.get(position)
            && override_range > 0.0
        {
            range = (override_range * 256.0) as i32;
        }
        if weapon_index >= 0 {
            let weapon = if weapon_index == default_index {
                default_weapon
            } else {
                get_weapon(weapon_index)
            };
            if range > 0 || apply_range_modifiers {
                let Some(weapon) = weapon else {
                    continue;
                };
                if range <= 0 {
                    range = weapon.range_leptons;
                }
                if apply_range_modifiers {
                    range = range_with_modifiers.map_or(range, |range_with_modifiers| {
                        range_with_modifiers(weapon, range)
                    });
                }
            }
            if distance <= range {
                return weapon_index;
            }
        } else {
            if range > 0 || apply_range_modifiers {
                if let Some(weapon) = default_weapon {
                    if range <= 0 {
                        range = weapon.range_leptons;
                    }
                    if apply_range_modifiers {
                        range = range_with_modifiers.map_or(range, |range_with_modifiers| {
                            range_with_modifiers(weapon, range)
                        });
                    }
                }
            }
            // Don't force weapon if range satisfied.
            if distance <= range {
                break;
            }
        }
    }
    -1
}

/// `EnumFunctions::IsCellEligible` (`Utilities/EnumFunctions.cpp`), shared by
/// the pure selector and the runtime `crit` owner.
pub fn cell_eligible(
    land: Option<LandType>,
    allowed: crate::rules::phobos_crit::AffectedTarget,
    techno_content: Option<bool>,
    bridge_land: bool,
) -> bool {
    use crate::rules::phobos_crit::AffectedTarget;
    if allowed == AffectedTarget::ALL {
        return true;
    }
    if techno_content == Some(false) && !allowed.contains(AffectedTarget::NO_CONTENT) {
        return false;
    }
    if allowed.contains(AffectedTarget::ALL_CELLS) {
        if land == Some(LandType::Water) && !bridge_land {
            allowed.contains(AffectedTarget::WATER)
        } else {
            allowed.contains(AffectedTarget::LAND)
        }
    } else {
        allowed != AffectedTarget::NONE
    }
}

/// `EnumFunctions::IsTechnoEligible` with `considerAircraftSeparately = false`,
/// shared by the pure selector and the runtime `crit` owner.
pub fn techno_eligible(
    category: EntityCategory,
    is_strange_building: bool,
    allowed: crate::rules::phobos_crit::AffectedTarget,
) -> bool {
    use crate::rules::phobos_crit::AffectedTarget;
    if allowed == AffectedTarget::ALL {
        return true;
    }
    if allowed.contains(AffectedTarget::ALL_CONTENTS) {
        return match category {
            EntityCategory::Infantry => allowed.contains(AffectedTarget::INFANTRY),
            EntityCategory::Unit | EntityCategory::Aircraft => {
                allowed.contains(AffectedTarget::UNIT)
            }
            EntityCategory::Structure => allowed.contains(if is_strange_building {
                AffectedTarget::UNIT
            } else {
                AffectedTarget::BUILDING
            }),
        };
    }
    allowed != AffectedTarget::NONE
}

/// Whether Phobos weapon selection against a Terrain object can depend on
/// live world state (cell contents, AttachEffect range modifiers, attached
/// bombs) that the batched path-search key does not capture. Such movers
/// bypass the batch cache so a route is never served from a stale selection.
pub fn phobos_world_sensitive_weapon_selection<'r>(
    rules: &RuleSet,
    obj: &ObjectType,
    mut get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> bool {
    use crate::rules::phobos_crit::AffectedTarget;
    if !rules.phobos() {
        return false;
    }
    if obj.multi_weapon
        || obj.phobos_weapon_selection.is_non_default()
        || obj.phobos_weapon_selection.has_wall_or_no_ammo_selection()
    {
        return true;
    }
    for index in 0..2 {
        if let Some(weapon) = get_weapon(index)
            && !weapon.skip_weapon_picking()
            && weapon.weapon_targeting().can_target != AffectedTarget::ALL
        {
            return true;
        }
    }
    false
}

/// Phobos `PickWeaponIndex` (`Ext/Techno/WeaponHelpers.cpp:7..102`) as the
/// `0x6F36DB` hook: `Some(0|1)` replaces the stock Q..V arms; `None` (`-1`)
/// leaves them to run.
fn pick_weapon_index(
    rules: &RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: &TargetFacts<'_>,
    primary: &WeaponType,
    secondary: &WeaponType,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
) -> Option<i32> {
    let second_allowed = secondary.skip_weapon_picking()
        || weapon_pick_eligible(rules, attacker, target, secondary, extra_check, None);
    if !second_allowed {
        return Some(0);
    }
    let second_is_aa = matches!(target, TargetFacts::Techno { .. })
        && target.is_in_air()
        && projectile_aa(rules, secondary);
    let first_skip = primary.skip_weapon_picking();
    let first_ae = first_skip
        || extra_check
            .and_then(|check| check.attached_effects_allowed)
            .is_none_or(|allowed| allowed(target, primary));
    let allow_fallback = !obj.phobos_weapon_selection.no_secondary_weapon_fallback;
    let allow_aa_fallback = allow_fallback
        || obj
            .phobos_weapon_selection
            .no_secondary_weapon_fallback_allow_aa;
    if !allow_fallback
        && (!allow_aa_fallback || !second_is_aa)
        && first_ae
        && !can_fire_no_ammo_weapon(obj, attacker, 1)
    {
        return Some(0);
    }
    if !first_skip
        && (!first_ae
            || !weapon_pick_eligible(
                rules,
                attacker,
                target,
                primary,
                extra_check,
                Some(first_ae),
            ))
    {
        return Some(1);
    }
    if !matches!(target, TargetFacts::Techno { .. })
        && (obj.naval_targeting == 1 || obj.land_targeting == 2)
        && let Some(land_type) = target_cell_land_type(target)
        && land_type != LandType::Water.as_index()
        && land_type != LandType::Beach.as_index()
    {
        return Some(1);
    }
    None
}

/// `TechnoExt::CanFireNoAmmoWeapon` (`WeaponHelpers.cpp:109..125`).
fn can_fire_no_ammo_weapon(obj: &ObjectType, attacker: &AttackerFacts, weapon_index: i32) -> bool {
    let selection = &obj.phobos_weapon_selection;
    obj.ammo > 0
        && attacker.ammo <= selection.no_ammo_amount
        && (selection.no_ammo_weapon == weapon_index || selection.no_ammo_weapon == -1)
}

fn target_cell_land_type(target: &TargetFacts<'_>) -> Option<u8> {
    match target {
        TargetFacts::Cell { land_type, .. } => Some(*land_type),
        TargetFacts::Terrain { cell: Some(cell) } => Some(cell.land_type),
        _ => None,
    }
}

/// The `!SkipWeaponPicking` block of `PickWeaponIndex` and
/// `MultiWeaponCanFire`: cell eligibility, techno eligibility, houses, health,
/// veterancy, AttachEffects and DriverKilled.
fn weapon_pick_eligible(
    _rules: &RuleSet,
    attacker: &AttackerFacts,
    target: &TargetFacts<'_>,
    weapon: &WeaponType,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    ae_allowed: Option<bool>,
) -> bool {
    let targeting = weapon.weapon_targeting();
    let cell_facts = match target {
        TargetFacts::Techno {
            flight,
            cell_land_type,
            cell_bridge,
            ..
        } => {
            if flight.high() {
                None
            } else {
                Some((
                    LandType::from_index(*cell_land_type),
                    *cell_bridge,
                    Some(true),
                ))
            }
        }
        TargetFacts::Cell {
            land_type,
            bridge_flag,
            techno_content,
            ..
        } => {
            let content = extra_check
                .and_then(|check| check.cell_techno_content)
                .and_then(|content| content(target))
                .or(*techno_content);
            Some((LandType::from_index(*land_type), *bridge_flag, content))
        }
        TargetFacts::Terrain { cell } => cell.map(|cell| {
            let content = extra_check
                .and_then(|check| check.cell_techno_content)
                .and_then(|content| content(target))
                .or(cell.techno_content);
            (
                LandType::from_index(cell.land_type),
                cell.bridge_flag,
                content,
            )
        }),
    };
    if let Some((land_type, bridge, content)) = cell_facts
        && !cell_eligible(land_type, targeting.can_target, content, bridge)
    {
        return false;
    }
    let TargetFacts::Techno {
        obj,
        kind,
        flight,
        health,
        veterancy,
        driver_killed,
        is_ally,
        ..
    } = *target
    else {
        return true;
    };
    let category = match kind {
        TechnoKind::Infantry => EntityCategory::Infantry,
        TechnoKind::Unit => EntityCategory::Unit,
        TechnoKind::Aircraft => EntityCategory::Aircraft,
        TechnoKind::Building => EntityCategory::Structure,
    };
    let is_strange_building = kind == TechnoKind::Building && obj.is_1x1_with_undeploy();
    if !techno_eligible(category, is_strange_building, targeting.can_target) {
        return false;
    }
    let house_allowed = match extra_check.and_then(|check| check.can_target_house) {
        Some(can_target_house) => can_target_house(attacker, target, weapon),
        None => flight.admits_house(weapon.can_target_houses(), attacker.owner, is_ally),
    };
    if !house_allowed {
        return false;
    }
    if let Some(health) = health
        && !super::combat_state::health_in_threshold(
            health,
            obj.strength,
            targeting.min_health,
            targeting.max_health,
        )
    {
        return false;
    }
    let rank = match veterancy {
        0 => crate::rules::phobos_airburst::AffectedVeterancy::ROOKIE,
        1 => crate::rules::phobos_airburst::AffectedVeterancy::VETERAN,
        _ => crate::rules::phobos_airburst::AffectedVeterancy::ELITE,
    };
    if !targeting.veterancy.contains(rank) {
        return false;
    }
    let attached_effects_allowed = ae_allowed.unwrap_or_else(|| {
        extra_check
            .and_then(|check| check.attached_effects_allowed)
            .is_none_or(|allowed| allowed(target, weapon))
    });
    if !attached_effects_allowed {
        return false;
    }
    if !weapon.can_target_driver_killed() && driver_killed {
        return false;
    }
    true
}

/// Phobos `TechnoExt::MultiWeaponCanFire` (`WeaponHelpers.cpp:362..506`).
///
/// The pure type-level filters run here. The runtime passes `extra_check` for
/// the checks that need the live world: `SkipWeaponPicking` eligibility
/// (`CanTarget`, `CanTargetHouses`, health threshold, AttachEffects), the
/// `AttachedBomb` check and live target state (`IsBeingWarpedOut`,
/// `IsMindControlled`, `DrainingMe`, `ParasiteEatingMe`). Fixture queries pass
/// `None` and evaluate the type-level filters only.
fn multi_weapon_can_fire(
    rules: &RuleSet,
    attacker: &AttackerFacts,
    target: &TargetFacts<'_>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    weapon: &crate::rules::weapon_type::WeaponType,
    ignore_never_use: bool,
) -> bool {
    if weapon.never_use && !ignore_never_use {
        return false;
    }
    // `WeaponHelpers.cpp:366`: a passenger inside an open-topped transport
    // cannot fire a weapon without `FireInTransport`.
    if attacker.in_open_topped_transport && !weapon.fire_in_transport {
        return false;
    }
    let warhead = rules.weapon_warhead(weapon);
    let projectile = rules.weapon_projectile(weapon);
    let is_in_air = target.is_in_air();
    if is_in_air {
        if !projectile.is_some_and(|projectile| projectile.aa) {
            return false;
        }
    } else {
        if projectile.is_some_and(|projectile| projectile.aa_only) {
            return false;
        }
        if warhead.is_some_and(|w| w.electric_assault) {
            let overpowered_ally = match target {
                TargetFacts::Techno {
                    obj,
                    kind: TechnoKind::Building,
                    is_ally: true,
                    ..
                } => obj.overpowerable,
                _ => false,
            };
            if !overpowered_ally {
                return false;
            }
        } else if warhead.is_some_and(|w| w.is_locomotor)
            && target.kind() == Some(TechnoKind::Building)
        {
            return false;
        }
    }
    let allowed = match *target {
        TargetFacts::Techno {
            obj, kind, is_ally, ..
        } => {
            if warhead.is_some_and(|w| w.mind_control) && obj.immune_to_psionics {
                false
            } else if weapon.drain_weapon && (!obj.drainable || is_ally) {
                false
            } else if warhead.is_some_and(|w| w.parasite) && kind == TechnoKind::Building {
                false
            } else if let Some(warhead) = warhead
                && warhead.airstrike
                && !multi_weapon_airstrike_allows(warhead, obj, kind)
            {
                false
            } else {
                !verses_is_zero(warhead, target.armor_for(warhead))
            }
        }
        TargetFacts::Cell {
            overlay_wall,
            overlay_wall_wood,
            ..
        } => !overlay_wall || warhead.is_some_and(|w| w.wall || (w.wood && overlay_wall_wood)),
        TargetFacts::Terrain { .. } => warhead.is_some_and(|w| w.wood),
    };
    if !allowed {
        return false;
    }
    extra_check.is_none_or(|check| (check.can_fire)(attacker, target, weapon))
}

/// Phobos `WeaponHelpers.cpp:467..484` airstrike eligibility inside
/// `MultiWeaponCanFire`: the warhead's `AirstrikeTargets` bit, then
/// `AllowAirstrike`. Foot types default to `true`; buildings default to
/// `CanC4` and are rejected when that permission holds unless the building is
/// both a resource destination and a resource gatherer.
fn multi_weapon_airstrike_allows(
    warhead: &crate::rules::warhead_type::WarheadType,
    target_obj: &ObjectType,
    kind: TechnoKind,
) -> bool {
    use crate::rules::airstrike_targets::AirstrikeKind;
    let target_kind = match kind {
        TechnoKind::Infantry => AirstrikeKind::Infantry,
        TechnoKind::Unit => AirstrikeKind::Unit,
        TechnoKind::Aircraft => AirstrikeKind::Aircraft,
        TechnoKind::Building => AirstrikeKind::for_building(target_obj.is_1x1_with_undeploy()),
    };
    if !warhead.airstrike_targets.allows(target_kind) {
        return false;
    }
    if kind == TechnoKind::Building {
        let allowed = target_obj.allow_airstrike.unwrap_or(target_obj.can_c4);
        !(allowed && (!target_obj.resource_destination || !target_obj.resource_gatherer))
    } else {
        target_obj.allow_airstrike.unwrap_or(true)
    }
}

/// `TechnoClass::What_Weapon_Should_I_Use @ 0x006F3330`, arm by arm in native
/// order. Addresses name the first instruction of each arm.
fn techno_what_weapon_should_i_use<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    allow_force_weapon: bool,
    get_weapon: &mut dyn FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    // C @ 0x006F3391 / D @ 0x006F33AB: both slots must resolve to a weapon.
    let Some(secondary) = get_weapon(1) else {
        return 0;
    };
    let Some(primary) = get_weapon(0) else {
        return 0;
    };
    // E @ 0x006F33BF.
    if secondary.never_use {
        return 0;
    }
    // F @ 0x006F33CD.
    let Some(target) = target else {
        return 0;
    };
    // Phobos hook 0x6F33CD (`TechnoClass_WhatWeaponShouldIUse_AfterTarget`):
    // cell targets can pick the secondary when the primary's cell eligibility
    // or self AttachEffect gate fails, and intact walls use
    // `GetWeaponIndexAgainstWall` (`Ext/Techno/Hooks.Firing.cpp:54..89`).
    if rules.phobos()
        && let TargetFacts::Cell {
            land_type,
            bridge_flag,
            techno_content,
            overlay_wall,
            overlay_wall_wood,
            overlay_wall_intact,
            ..
        } = *target
    {
        let content = extra_check
            .and_then(|check| check.cell_techno_content)
            .and_then(|content| content(target))
            .or(techno_content);
        let primary_cell_eligible = cell_eligible(
            LandType::from_index(land_type),
            primary.weapon_targeting().can_target,
            content,
            bridge_flag,
        );
        let ae_forbids_primary = primary.attach_effect_check_on_firer
            && extra_check
                .and_then(|check| check.attached_effects_allowed)
                .is_some_and(|allowed| !allowed(target, primary));
        if !primary.skip_weapon_picking()
            && (!primary_cell_eligible || ae_forbids_primary)
            && (!obj.phobos_weapon_selection.no_secondary_weapon_fallback
                || can_fire_no_ammo_weapon(obj, attacker, 1))
        {
            return 1;
        }
        if overlay_wall && overlay_wall_intact {
            return weapon_index_against_wall(
                rules,
                obj,
                attacker,
                overlay_wall_wood,
                |weapon| {
                    extra_check
                        .and_then(|check| check.attached_effects_allowed)
                        .is_none_or(|allowed| allowed(target, weapon))
                },
                |index| get_weapon(index),
            );
        }
    }
    // G @ 0x006F33D9: open-topped passengers fire their OpenTransportWeapon.
    if let Some(slot) = attacker.open_transport_weapon {
        return slot;
    }
    // Phobos hook 0x6F3415 replaces the Ares no-ammo hook for Phobos games
    // (`Ext/Techno/Hooks.Firing.cpp:91..126`): try `NoAmmoWeapons` through
    // `MultiWeaponCanFire`, then fall back to `NoAmmoWeapon`.
    if rules.phobos() {
        if let Some(slot) =
            select_phobos_no_ammo_weapon(rules, obj, attacker, target, extra_check, get_weapon)
        {
            return slot;
        }
    }
    // Ares TechnoClass_SelectWeapon_NoAmmoWeapon (Ares.dll 10047AE0, hook
    // 0x6F3410, before H): a type with `Ammo= >= 0` fires `NoAmmoWeapon`
    // once its count is at or below `NoAmmoAmount`. Phobos replaces it.
    else if rules.ares()
        && obj.ammo >= 0
        && let Some(slot) = obj.techno_combat().ammo().no_ammo_weapon(attacker.ammo)
    {
        return slot;
    }
    let techno = target.techno();
    let secondary_aa = projectile_aa(rules, secondary);
    let secondary_warhead = rules.weapon_warhead(secondary);
    let primary_warhead = rules.weapon_warhead(primary);
    // H @ 0x006F3422: gattling stage pair. Note the AA test reads
    // `GetWeapon(1)`'s projectile regardless of the current stage.
    if obj.is_gattling {
        // `LEA` at `0x006F345C`/`0x006F346A`: no clamp, and `2s` wraps.
        let stage = attacker.gattling_stage;
        if secondary_aa && techno.is_some_and(TargetFacts::is_high_flying) {
            return stage.wrapping_mul(2).wrapping_add(1);
        }
        return stage.wrapping_mul(2);
    }
    // Phobos hook 0x6F3428 (`TechnoClass_WhatWeaponShouldIUse_ForceWeapon`):
    // `SelectForceWeapon` then `SelectMultiWeapon` replace arms I..V when
    // either chooses an index. It is after arms C..H and before airstrike arm
    // I. `ApplyForceWeaponInRange` re-enters the selector under the
    // `SelectWeaponMutex`, which skips ForceWeapon but keeps MultiWeapon.
    if rules.phobos() {
        if let Some(index) = select_force_weapon(
            rules,
            obj,
            attacker,
            target,
            extra_check,
            allow_force_weapon,
            get_weapon,
        ) {
            return index;
        }
        if obj.multi_weapon
            && let Some(index) =
                select_multi_weapon(rules, obj, attacker, target, extra_check, get_weapon)
        {
            return index;
        }
    }
    // I @ 0x006F3477: Airstrike secondary. Phobos adds two gates here
    // (`TechnoClass_WhatWeaponShouldIUse_Airstrike`, `0x6F348F`).
    if let Some(warhead) = secondary_warhead.filter(|warhead| warhead.airstrike) {
        let TargetFacts::Techno {
            obj: target_obj,
            kind,
            ..
        } = target
        else {
            return 0;
        };
        return i32::from(airstrike_secondary_selected(
            rules.phobos(),
            warhead,
            target_obj,
            *kind,
        ));
    }
    // J @ 0x006F3528: IsLocomotor primary (Magnetron) vs a building. Phobos
    // (hook `0x6F3528`, "weapon selection don't check if secondary's warhead
    // has IsLocomotor=yes"): a vehicle installed in a tank bunker counts as a
    // building target, and a secondary IsLocomotor warhead chooses primary.
    let locomotor_pair = rules.selects_locomotor_weapon_pair();
    let locomotor_target = matches!(
        target,
        TargetFacts::Techno {
            kind: TechnoKind::Building,
            ..
        }
    ) || (locomotor_pair
        && matches!(
            target,
            TargetFacts::Techno {
                bunker_linked: true,
                ..
            }
        ));
    if primary_warhead.is_some_and(|warhead| warhead.is_locomotor) && locomotor_target {
        return 1;
    }
    if locomotor_pair
        && secondary_warhead.is_some_and(|warhead| warhead.is_locomotor)
        && locomotor_target
    {
        return 0;
    }
    // K @ 0x006F3558: DrainWeapon secondary vs a Drainable non-ally while not
    // already draining.
    if secondary.drain_weapon
        && let Some(TargetFacts::Techno {
            obj: target_obj,
            is_ally,
            ..
        }) = techno
        && target_obj.drainable
        && !attacker.drain_target_active
        && !is_ally
    {
        return 1;
    }
    // L @ 0x006F35A8: AreaFire secondary while unloading.
    if secondary.area_fire && attacker.mission_is_unload {
        return 1;
    }
    // M @ 0x006F35D4: an overpowered building fires its secondary.
    if attacker.kind == TechnoKind::Building && attacker.is_overpowered_building {
        return 1;
    }
    // N @ 0x006F35F9: ElectricAssault secondary charges an allied
    // Overpowerable building.
    if let TargetFacts::Techno {
        obj: target_obj,
        kind: TechnoKind::Building,
        is_ally: true,
        ..
    } = target
        && secondary_warhead.is_some_and(|warhead| warhead.electric_assault)
        && target_obj.overpowerable
    {
        return 1;
    }
    // O @ 0x006F3648: an aircraft pushed to spawn-retreat/collision.
    if attacker.kind == TechnoKind::Aircraft && attacker.aircraft_spawn_collision {
        return 1;
    }
    // P @ 0x006F3671: cell target on land (or a bridge cell for a Naval
    // type) with LandTargeting=2. The cell IsHighFlying test is always false.
    if let TargetFacts::Cell {
        land_type,
        tile_in_water_set,
        bridge_flag,
        ..
    } = *target
    {
        let on_land = land_type != LandType::Water.as_index() && !tile_in_water_set;
        if (on_land || (bridge_flag && obj.naval)) && obj.land_targeting == 2 {
            return 1;
        }
    }
    // Firestorm 2.0 `TechnoClass::What_Weapon_Should_I_Use` 0x00629F20: when
    // either slot's warhead is `Webby=` (`0x00629FB5`, `0x0062A028`), it
    // picks the secondary exactly when the target's webbability equals the
    // secondary's (`0x0062A13A..0x0062A145`): a web gun webs what it can,
    // the other gun takes the rest. gamemd's ladder has no such arm; it sits
    // here, after the arms gamemd adds. Residuals: Firestorm first drops a
    // slot whose Can_Fire answers CANT, ILLEGAL or REARM, which this ladder
    // does not ask. It has no arms C/D either: an empty slot's Can_Fire
    // answers CANT (`0x0062F8D6`), so a unit whose only weapon webs picks
    // the empty slot for what it cannot web and holds its fire
    // (`UnitClass::Firing_AI` `0x0064E7CD`), where C/D here answer slot 0
    // and it fires the web gun at everything.
    let webs = |warhead: Option<&WarheadType>| warhead.is_some_and(|w| w.webby().is_some());
    let secondary_webs = webs(secondary_warhead);
    if secondary_webs || webs(primary_warhead) {
        return i32::from(target.webbable() == secondary_webs);
    }
    // Phobos hook 0x6F36DB (`TechnoClass_WhatWeaponShouldIUse_NoSecondary`):
    // `PickWeaponIndex` can choose slot 0 or 1 before the stock Q..V arms, or
    // return -1 to leave them alone. A non-Techno target is Primary when the
    // hook does not decide.
    if rules.phobos()
        && let Some(index) = pick_weapon_index(
            rules,
            obj,
            attacker,
            target,
            primary,
            secondary,
            extra_check,
        )
    {
        return index;
    }
    // Q @ 0x006F36DB.
    let Some(TargetFacts::Techno {
        flight,
        on_bridge,
        cell_land_type,
        ..
    }) = techno
    else {
        return 0;
    };
    let armor = |warhead| target.armor_for(warhead);
    // R @ 0x006F36E3 / S @ 0x006F3716: the only Verses reads, both `== 0.0`.
    if verses_is_zero(secondary_warhead, armor(secondary_warhead)) {
        return 0;
    }
    if verses_is_zero(primary_warhead, armor(primary_warhead)) {
        return 1;
    }
    // T @ 0x006F3754: a target on water (and not high-flying, not on a
    // bridge deck) goes through the naval selector; `-1` collapses to 0 here
    // and only GetFireError turns it into ILLEGAL.
    let mut on_water = *cell_land_type == LandType::Water.as_index()
        || *cell_land_type == LandType::Beach.as_index();
    if flight.high() {
        on_water = false;
    }
    if !*on_bridge && on_water {
        let naval = select_naval_targeting_weapon(obj, Some(target));
        if naval != -1 {
            return naval;
        }
        return 0;
    }
    // U @ 0x006F37B9.
    if !flight.high() && obj.land_targeting == 2 {
        return 1;
    }
    // V @ 0x006F37E7: unconditional AA-secondary against a high-flying target.
    if secondary_aa && flight.high() {
        return 1;
    }
    0
}

/// Phobos `TechnoExt::SelectNoAmmoWeapon` hook `0x6F3415`
/// (`Ext/Techno/Hooks.Firing.cpp:91..126`): when `Ammo >= 0` and the count is
/// at or below `NoAmmoAmount`, try each `NoAmmoWeapons` index in order with
/// `MultiWeaponCanFire`, then `NoAmmoWeapon`. The upstream line 112 passes
/// `ignoreNeverUse` as a discarded comma operand; this reader follows the
/// declared fourth parameter and the documented `IgnoreNeverUse` meaning.
fn select_phobos_no_ammo_weapon<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: &TargetFacts<'_>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
    get_weapon: &mut dyn FnMut(i32) -> Option<&'r WeaponType>,
) -> Option<i32> {
    let selection = &obj.phobos_weapon_selection;
    if obj.ammo < 0 || attacker.ammo > selection.no_ammo_amount {
        return None;
    }
    for &index in &selection.no_ammo_weapons {
        let Some(weapon) = get_weapon(index) else {
            continue;
        };
        if multi_weapon_can_fire(
            rules,
            attacker,
            target,
            extra_check,
            weapon,
            selection.no_ammo_weapons_ignore_never_use,
        ) {
            return Some(index);
        }
    }
    let fallback = selection.no_ammo_weapon;
    (fallback >= 0).then_some(fallback)
}

/// Native SelectWeapon (vt+0x2E4) and GetWeapon (vt+0x3F8, [`get_weapon`])
/// of a live object: an occupied building's index resolves to its firing
/// occupant's weapon. It asks no legality: Evaluate owns the subsequent full
/// fire-error query; Mission_Attack 418432..418476 selects on each burst
/// iteration after one admission only.
#[inline]
pub fn resolve_selected_weapon<'a>(
    rules: &'a RuleSet,
    entity: &GameEntity,
    obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    entities: &EntityStore,
    interner: &StringInterner,
) -> Option<SelectedWeapon<'a>> {
    resolve_selected_weapon_with_extra_check(
        rules, entity, obj, attacker, target, entities, interner, None,
    )
}

/// [`resolve_selected_weapon`] with Phobos `MultiWeaponCanFire`'s live-world
/// check, used where the caller already has the selection world.
#[inline]
pub fn resolve_selected_weapon_with_extra_check<'a>(
    rules: &'a RuleSet,
    entity: &GameEntity,
    obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    entities: &EntityStore,
    interner: &StringInterner,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
) -> Option<SelectedWeapon<'a>> {
    if !entity.category().is_structure() && !attacker.is_occupied_building {
        let index = what_weapon_should_i_use_with_extra_check(
            rules,
            obj,
            attacker,
            target,
            extra_check,
            |index| foot_weapon_type_for_index(entity, obj, index, rules),
        );
        let weapon = foot_weapon_type_for_index(entity, obj, index, rules)?;
        return selected_weapon_from_type(rules, index, weapon);
    }
    let record = |index| {
        weapon_record_for_armor(entity, obj, index, entities, rules, interner, || {
            target.and_then(TargetFacts::armor)
        })
    };
    let index = what_weapon_should_i_use_with_extra_check(
        rules,
        obj,
        attacker,
        target,
        extra_check,
        |index| record(index)?.weapon(rules),
    );
    selected_weapon(rules, index, record(index)?)
}

/// GetWeapon (vt+0x3F8, [`get_weapon`]) of an index SelectWeapon answered,
/// with its warhead: an occupied building's firing occupant's weapon,
/// otherwise the object's own slot at its live rank. A delayed building
/// shot resolves its saved index here without re-running the ladder.
pub fn resolve_weapon_index<'a>(
    rules: &'a RuleSet,
    entity: &GameEntity,
    obj: &'a ObjectType,
    index: i32,
    entities: &EntityStore,
    interner: &StringInterner,
) -> Option<SelectedWeapon<'a>> {
    resolve_weapon_index_against(
        rules,
        entity,
        obj,
        index,
        entities,
        interner,
        entities.attack_target_of(entity.stable_id()),
    )
}

#[inline]
pub fn resolve_weapon_index_against<'a>(
    rules: &'a RuleSet,
    entity: &GameEntity,
    obj: &'a ObjectType,
    index: i32,
    entities: &EntityStore,
    interner: &StringInterner,
    target: Option<TargetKind>,
) -> Option<SelectedWeapon<'a>> {
    if !entity.category().is_structure() && index != BUNKER_AIR_WEAPON {
        let weapon = foot_weapon_type_for_index(entity, obj, index, rules)?;
        return selected_weapon_from_type(rules, index, weapon);
    }
    let record = weapon_record_against(entity, obj, index, entities, rules, interner, target)?;
    selected_weapon(rules, index, record)
}

#[inline]
pub fn selected_weapon_from_type<'a>(
    rules: &'a RuleSet,
    index: i32,
    weapon: &'a WeaponType,
) -> Option<SelectedWeapon<'a>> {
    Some(SelectedWeapon {
        weapon_id: &weapon.id,
        weapon,
        warhead: rules.weapon_warhead(weapon)?,
        slot: WeaponSlot::from_index(index),
        index,
        air_garrison: None,
    })
}

#[inline]
pub fn selected_weapon<'a>(
    rules: &'a RuleSet,
    index: i32,
    record: WeaponRecord<'a>,
) -> Option<SelectedWeapon<'a>> {
    let weapon = record.weapon(rules)?;
    Some(SelectedWeapon {
        weapon_id: &weapon.id,
        weapon,
        warhead: rules.weapon_warhead(weapon)?,
        slot: WeaponSlot::from_index(index),
        index,
        air_garrison: record.air_garrison,
    })
}

/// `HouseClass::Is_Ally_ByObject @ 0x004F9A90` reduced to house identity:
/// same house, or the asker's alliance bit for the other house. Without an
/// alliance map only the same-house case is knowable.
pub fn is_ally_by_object(
    alliances: Option<&HouseAlliances>,
    interner: &StringInterner,
    asker: InternedId,
    other: InternedId,
) -> bool {
    asker == other || alliances.is_some_and(|alliances| alliances.is_allied(interner, asker, other))
}

/// Read the attacker facts from live entity state.
///
/// `drain_target_active` reads the live drain link (`TechnoClass+0x1CC`,
/// [`Drain`](crate::sim::credit_income_state::Drain)).
///
/// RESIDUAL (GSI-08.02, row 122) — inputs whose native state VERA does not
/// yet represent are pinned at their constructor value:
/// - `aircraft_spawn_collision` = false (`AircraftClass+0x6CA`): the kamikaze
///   tracker's membership (`sim::kamikaze`), which Push sets only on a
///   `MissileSpawn=` child (`0x0054E47D`; any other child crashes). Dormant:
///   arms C/D return 0 first for a type without both weapons, as every retail
///   `MissileSpawn=` type is.
#[inline]
pub fn attacker_facts(
    entity: &GameEntity,
    mission: crate::sim::mission::MissionCom,
    obj: &ObjectType,
) -> AttackerFacts {
    attacker_facts_with_gattling_stage(entity, mission, obj, 0)
}

/// Build [`AttackerFacts`] with the attacker's gattling stage, read by the
/// caller from the entity-store gattling column (`EntityStore::gattling`)
/// before the call: `attacker_facts` takes only a `&GameEntity`, which no
/// longer owns the column. Callers without a store keep the stage-0
/// [`attacker_facts`] form.
#[inline]
pub fn attacker_facts_with_gattling_stage(
    entity: &GameEntity,
    mission: crate::sim::mission::MissionCom,
    obj: &ObjectType,
    gattling_stage: i32,
) -> AttackerFacts {
    attacker_facts_with_effective_mission_and_gattling_stage(
        entity,
        mission.effective(),
        obj,
        gattling_stage,
    )
}

/// Build [`AttackerFacts`] when the caller already carries the attacker's
/// effective mission selector without a full [`MissionCom`] copy.
#[inline]
pub fn attacker_facts_with_effective_mission(
    entity: &GameEntity,
    effective_mission: crate::sim::mission::MissionId,
    obj: &ObjectType,
) -> AttackerFacts {
    attacker_facts_with_effective_mission_and_gattling_stage(entity, effective_mission, obj, 0)
}

/// [`attacker_facts_with_gattling_stage`] for a caller that already carries
/// the effective mission selector.
#[inline]
pub fn attacker_facts_with_effective_mission_and_gattling_stage(
    entity: &GameEntity,
    effective_mission: crate::sim::mission::MissionId,
    obj: &ObjectType,
    gattling_stage: i32,
) -> AttackerFacts {
    let kind = TechnoKind::from_category(entity.category());
    let deploy_fire_active = match kind {
        // Deployed infantry sequences 27..=30; deployed vehicles use the Unit
        // deployment leaf byte.
        TechnoKind::Infantry => entity
            .mission_leaf
            .as_infantry()
            .is_some_and(|leaf| (27..=30).contains(&leaf.doing())),
        TechnoKind::Unit => entity
            .mission_leaf
            .as_unit()
            .is_some_and(|leaf| leaf.deployed() != 0),
        TechnoKind::Aircraft | TechnoKind::Building => false,
    };
    let has_attachments = entity.has_attachments();
    AttackerFacts {
        kind,
        veterancy: entity.veterancy.rank(),
        current_weapon_number: entity.current_weapon_number(),
        open_transport_weapon: if obj.open_transport_weapon != -1
            && has_attachments
            && entity.passenger_role().in_open_transport()
        {
            Some(obj.open_transport_weapon)
        } else {
            None
        },
        gattling_stage,
        deploy_fire_active,
        is_occupied_building: if kind == TechnoKind::Building {
            is_occupied(entity, obj)
        } else {
            false
        },
        drain_target_active: entity.drain.is_stored() && entity.drain.target().is_some(),
        mission_is_unload: effective_mission.known() == Some(MissionType::Unload),
        is_overpowered_building: entity.building.is_stored()
            && entity.building.tesla_charge.is_overpowered(),
        aircraft_spawn_collision: false,
        ammo: entity.ammo_current(),
        owner: Some(entity.owner()),
        in_open_topped_transport: has_attachments && entity.passenger_role().in_open_transport(),
        building_upgraded: kind == TechnoKind::Building && entity.building_upgrades().count() > 0,
    }
}

/// Target facts for a Techno target at game frame `frame`. `terrain == None`
/// (headless fixtures) reads the occupied cell as clear land.
#[inline]
pub fn techno_target_facts<'a>(
    target: &'a GameEntity,
    target_cloak: Option<&'a crate::sim::cloak_disguise_state::CloakRuntime>,
    target_status: crate::sim::entity_store::HotStatus,
    target_obj: &'a ObjectType,
    terrain: Option<&'a ResolvedTerrainGrid>,
    is_ally: bool,
    frame: i32,
    rules: &'a RuleSet,
    interner: &'a StringInterner,
) -> TargetFacts<'a> {
    let cell_land_type = terrain
        .and_then(|grid| grid.hot_cell_at(target.position.rx(), target.position.ry()))
        .map(|cell| cell.land_type)
        .unwrap_or(LandType::Clear.as_index());
    let cell_bridge = terrain
        .and_then(|grid| {
            grid.cell(target.position.rx(), target.position.ry())
                .map(|cell| cell.bridge_facts.has_structural_bridge())
        })
        .unwrap_or_else(|| target_status.on_bridge());
    TargetFacts::Techno {
        obj: target_obj,
        kind: TechnoKind::from_category(target.category()),
        flight: TargetFlight::Live {
            entity: target,
            status: target_status,
            terrain,
            rules,
            interner,
        },
        on_bridge: target_status.on_bridge(),
        cell_bridge,
        cell_land_type,
        submerged: target_cloak.is_some_and(|cloak| cloak.state() != 0),
        cloak_state: target_cloak.map_or(0, |cloak| cloak.state()),
        disguised: target
            .disguise_state()
            .is_some_and(|disguise| disguise.is_disguised()),
        under_emp: target.is_under_emp(crate::sim::animation_state::UnitDeathCounter::default()),
        is_ally,
        webbable: target.category().is_infantry()
            && !target_obj.is_web_immune
            && !target.is_immobilized(
                frame,
                crate::sim::animation_state::UnitDeathCounter::default(),
            ),
        owner: Some(target.owner()),
        health: None,
        veterancy: target.veterancy.rank().min(2) as u8,
        driver_killed: target.driver_killed(),
        bunker_linked: target.bunker.link().installed_in().is_some(),
    }
}

/// Target facts for a force-fire cell holding overlay `overlay` (Cell
/// `+0x44`).
pub fn cell_target_facts(
    rx: u16,
    ry: u16,
    terrain: Option<&ResolvedTerrainGrid>,
    overlay: Option<crate::rules::overlay_types::OverlayId>,
    overlay_data: Option<u8>,
    rules: Option<&RuleSet>,
) -> TargetFacts<'static> {
    // `0x0062A0C5..0x0062A0D0`: a standing low bridge (overlay 74..=99).
    let low_bridge = overlay.is_some_and(|overlay| {
        crate::sim::bridge_state::ordinary::standing(
            i32::from(overlay),
            crate::sim::bridge_state::ramp_repair::Family::Low,
        )
    });
    let overlay_flags =
        overlay.and_then(|overlay| rules.and_then(|rules| rules.overlay_registry().flags(overlay)));
    let overlay_wall = overlay_flags.is_some_and(|flags| flags.wall);
    let overlay_wall_wood = overlay_flags.is_some_and(|flags| flags.wall && flags.armor_is_wood);
    let overlay_wall_intact = overlay_flags
        .zip(overlay_data)
        .is_some_and(|(flags, data)| flags.wall && i32::from(data >> 4) != flags.damage_levels);
    match terrain.and_then(|grid| grid.cell(rx, ry).map(|cell| (grid, cell))) {
        Some((grid, cell)) => {
            let bridge_flag = cell.bridge_facts.has_structural_bridge();
            // `0x0062A0A6..0x0062A0B8`: ITType against the bridge set's
            // first tile and the one after it.
            let base = grid.concrete_bridge_set_base();
            let tile = cell.final_tile_index;
            let bridge_tile = base != -1 && (tile == base || tile == base.wrapping_add(1));
            TargetFacts::Cell {
                cell: (rx, ry),
                land_type: cell.land_type,
                tile_in_water_set: grid.tile_is_water_set(cell.final_tile_index),
                bridge_flag,
                webbable: !bridge_tile && !bridge_flag && !low_bridge,
                overlay_wall,
                overlay_wall_wood,
                overlay_wall_intact,
                techno_content: None,
            }
        }
        None => TargetFacts::Cell {
            cell: (rx, ry),
            land_type: LandType::Clear.as_index(),
            tile_in_water_set: false,
            bridge_flag: false,
            webbable: !low_bridge,
            overlay_wall,
            overlay_wall_wood,
            overlay_wall_intact,
            techno_content: None,
        },
    }
}

/// The cell facts of one Terrain object for Phobos `MultiWeaponCanFire`.
pub fn cell_eligibility_facts(
    rx: u16,
    ry: u16,
    terrain: Option<&ResolvedTerrainGrid>,
    overlay: Option<crate::rules::overlay_types::OverlayId>,
    rules: Option<&RuleSet>,
) -> CellEligibilityFacts {
    match cell_target_facts(rx, ry, terrain, overlay, None, rules) {
        TargetFacts::Cell {
            cell,
            land_type,
            bridge_flag,
            techno_content,
            ..
        } => CellEligibilityFacts {
            cell,
            land_type,
            bridge_flag,
            techno_content,
            world_coord: None,
        },
        _ => unreachable!("cell_target_facts always builds TargetFacts::Cell"),
    }
}

/// SelectWeapon (vt+0x2E4) against a `TargetKind`, then GetWeapon of its
/// index ([`resolve_weapon_index`]): resolve the target, build both fact sets
/// and run the ladder. No legality is asked. The index is retained even when
/// GetWeapon has no weapon, so the caller can still ask GetFireError. `None`
/// means a supplied target is gone. A null target still enters the native
/// selection ladder.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
) -> Option<(i32, Option<SelectedWeapon<'a>>)> {
    select_weapon_against_with_extra_check(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        terrain,
        alliances,
        None,
    )
}

/// [`select_weapon_against`] with the runtime half of Phobos
/// `MultiWeaponCanFire`.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against_with_extra_check<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
) -> Option<(i32, Option<SelectedWeapon<'a>>)> {
    let cells = terrain.map(NativeCellQuery::canonical);
    select_weapon_against_in_query_with_extra_check(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells.as_ref(),
        alliances,
        extra_check,
    )
}

/// [`select_weapon_against`] when the caller already resolved an entity
/// target reference and its type, avoiding repeat id/type lookups.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against_resolved<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    resolved_target: Option<(&GameEntity, Option<&ObjectType>)>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
) -> Option<(i32, Option<SelectedWeapon<'a>>)> {
    select_weapon_against_resolved_with_extra_check(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        resolved_target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        terrain,
        alliances,
        None,
    )
}

/// [`select_weapon_against_resolved`] with the runtime half of Phobos
/// `MultiWeaponCanFire`.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against_resolved_with_extra_check<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    resolved_target: Option<(&GameEntity, Option<&ObjectType>)>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
) -> Option<(i32, Option<SelectedWeapon<'a>>)> {
    let cells = terrain.map(NativeCellQuery::canonical);
    let index = select_weapon_index_against_in_query_resolved(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        resolved_target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells.as_ref(),
        alliances,
        extra_check,
    )?;
    Some((
        index,
        resolve_weapon_index_against(
            rules,
            attacker_entity,
            attacker_obj,
            index,
            entities,
            interner,
            target.copied(),
        ),
    ))
}

/// The SelectWeapon owner with a caller-owned native query identity. Input
/// probes pass an isolated identity; simulation retains the canonical Dummy.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against_in_query<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
) -> Option<(i32, Option<SelectedWeapon<'a>>)> {
    select_weapon_against_in_query_with_extra_check(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells,
        alliances,
        None,
    )
}

/// [`select_weapon_against_in_query`] with the runtime half of Phobos
/// `MultiWeaponCanFire`.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_against_in_query_with_extra_check<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
) -> Option<(i32, Option<SelectedWeapon<'a>>)> {
    let index = select_weapon_index_against_in_query_with_extra_check(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells,
        alliances,
        extra_check,
    )?;
    Some((
        index,
        resolve_weapon_index_against(
            rules,
            attacker_entity,
            attacker_obj,
            index,
            entities,
            interner,
            target.copied(),
        ),
    ))
}

/// The same SelectWeapon target adapter, before GetWeapon/warhead resolution.
/// VoiceAttack7090AD..7090C6 consumes the index and raw WeaponType damage;
/// unlike firing consumers it must not require a resolved Warhead. Both
/// consumers enter the single class/Techno selection ladder below.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_index_against_in_query(
    rules: &RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
) -> Option<i32> {
    select_weapon_index_against_in_query_with_extra_check(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells,
        alliances,
        None,
    )
}

/// [`select_weapon_index_against_in_query`] with the runtime half of Phobos
/// `MultiWeaponCanFire`.
#[allow(clippy::too_many_arguments)]
pub fn select_weapon_index_against_in_query_with_extra_check(
    rules: &RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
) -> Option<i32> {
    select_weapon_index_against_in_query_resolved(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        None,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells,
        alliances,
        extra_check,
    )
}

#[allow(clippy::too_many_arguments)]
fn select_weapon_index_against_in_query_resolved(
    rules: &RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    resolved_target: Option<(&GameEntity, Option<&ObjectType>)>,
    entities: &EntityStore,
    terrain_objects: &impl TerrainObjectIds,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
    extra_check: Option<&MultiWeaponExtraCheck<'_>>,
) -> Option<i32> {
    if !(attacker.is_occupied_building && attacker_obj.is_battle_bunker())
        && let Some(index) = target_independent_weapon_index(rules, attacker_obj, attacker)
    {
        return Some(index);
    }
    let terrain = cells.map(NativeCellQuery::terrain);
    let target_facts = match target.copied() {
        Some(TargetKind::Entity(target_id)) => {
            // SelectWeapon6F3330 distinguishes Techno bit0 from Terrain
            // WhatAmI24 before its shared ladder. The Object-ID arm retains
            // the actual Terrain identity rather than treating it as NULL.
            let target_entity = match resolved_target {
                Some((entity, _)) => {
                    debug_assert_eq!(entity.stable_id(), target_id);
                    Some(entity)
                }
                None => entities.get(target_id),
            };
            if let Some(target_entity) = target_entity {
                let target_obj = match resolved_target {
                    Some((_, obj)) => obj?,
                    None => interner.object_type(target_entity.type_ref(), rules)?,
                };
                if let Some(index) = fixed_weapon_index_for_target(
                    rules,
                    attacker_entity,
                    attacker_obj,
                    attacker,
                    true,
                    entities,
                    interner,
                ) {
                    return Some(index);
                }
                let is_ally = is_ally_by_object(
                    alliances,
                    interner,
                    attacker_entity.owner(),
                    target_entity.owner(),
                );
                let target_status = entities.status(target_id).unwrap_or_default();
                let mut facts = techno_target_facts(
                    target_entity,
                    entities.cloak(target_id),
                    target_status,
                    target_obj,
                    terrain,
                    is_ally,
                    binary_frame as i32,
                    rules,
                    interner,
                );
                if let Some((_, core)) = entities.get_with_core(target_id)
                    && let TargetFacts::Techno { health, .. } = &mut facts
                {
                    *health = Some(core.health().current());
                }
                if let Some(cells) = cells
                    && let TargetFacts::Techno { flight, .. } = &mut facts
                {
                    *flight = TargetFlight::InQuery {
                        entity: target_entity,
                        status: target_status,
                        cells,
                        rules,
                        interner,
                    };
                }
                Some(facts)
            } else if terrain_objects.contains_terrain_object(target_id) {
                let world_coord = terrain_objects.terrain_object_world_coord(target_id);
                let cell = terrain_objects
                    .terrain_object_cell(target_id)
                    .map(|(rx, ry)| {
                        let mut facts = cell_eligibility_facts(
                            rx,
                            ry,
                            terrain,
                            overlays.and_then(|grid| grid.cell(rx, ry).overlay_id),
                            Some(rules),
                        );
                        facts.world_coord = world_coord;
                        facts
                    });
                Some(TargetFacts::Terrain { cell })
            } else {
                return None;
            }
        }
        Some(TargetKind::Cell(rx, ry)) => Some(cell_target_facts(
            rx,
            ry,
            terrain,
            overlays.and_then(|grid| grid.cell(rx, ry).overlay_id),
            overlays.map(|grid| grid.cell(rx, ry).overlay_data),
            Some(rules),
        )),
        None => None,
    };
    Some(what_weapon_should_i_use_with_extra_check(
        rules,
        attacker_obj,
        attacker,
        target_facts.as_ref(),
        extra_check,
        |index| {
            get_weapon_against(
                attacker_entity,
                attacker_obj,
                index,
                entities,
                rules,
                interner,
                target.copied(),
            )
        },
    ))
}

/// The occupied arm of `BuildingClass::GetWeapon @ 0x004526F0`, which answers
/// every index: the firing occupant's `EliteOccupyWeapon` (`+0xE20`) when it
/// is elite, else its `OccupyWeapon` (`+0xE04`); when that names no weapon,
/// the occupant's own GetWeapon(0) (vt+0x3F8, `0x0070E140`) at its rank. An
/// elite occupant without `EliteOccupyWeapon=` therefore fires its elite
/// primary, never the normal `OccupyWeapon`. No target is read; whether the
/// weapon may fire is GetFireError's.
fn occupant_weapon_record<'r>(
    entity: &GameEntity,
    occupant: &'r ObjectType,
    rules: &'r RuleSet,
) -> Option<WeaponRecord<'r>> {
    let elite = entity.veterancy.rank() >= RANK_ELITE_U16;
    let occupy = if elite {
        occupant.elite_occupy_weapon.as_deref()
    } else {
        occupant.occupy_weapon.as_deref()
    };
    if let Some(weapon_id) = occupy {
        // InfantryType5236A0 clears E08/E0C/E10 and E24/E28/E2C;
        // ReadINI5240A0 writes only the E04/E20 WeaponType pointers.
        Some(WeaponRecord {
            weapon_id: Some(weapon_id),
            flh: crate::rules::flh::Flh::default(),
            resolved: occupant.resolved_weapons().occupy(elite),
            air_garrison: None,
        })
    } else {
        own_weapon(entity, occupant, 0, rules)
    }
}

fn air_gun_admits(
    record: &WeaponRecord<'_>,
    rules: &RuleSet,
    armor: Option<ArmorId>,
    passive_only: bool,
) -> bool {
    let Some(weapon) = record.weapon(rules) else {
        return false;
    };
    if weapon.never_use || !projectile_aa(rules, weapon) {
        return false;
    }
    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return false;
    };
    armor.is_none_or(|armor| {
        let interaction = warhead.interaction(armor);
        interaction.can_fire() && (!passive_only || interaction.can_passively_acquire())
    })
}

/// The first anti-air gun in firing order and the number of infantry who can
/// take that shot. Each soldier prefers their garrison gun, then their own
/// primary and secondary at their current rank. Probing never moves the port.
fn bunker_air_weapon<'r>(
    building: &GameEntity,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
    armor: Option<ArmorId>,
) -> Option<WeaponRecord<'r>> {
    let occupants = building.passenger_role().occupants();
    let ids = occupants.ids();
    // Removing an occupant can leave the saved port past the new end.
    let start = usize::try_from(occupants.fire_index())
        .ok()
        .filter(|&i| i < ids.len())
        .unwrap_or(0);
    let (before, after) = ids.split_at(start);
    let choose = |passive_only: bool| {
        let mut shooters = after
            .iter()
            .enumerate()
            .map(|(i, id)| (start + i, id))
            .chain(before.iter().enumerate())
            .filter_map(|(index, id)| {
                let occupant = entities.get(*id)?;
                let kind = interner.object_type_in_category(
                    occupant.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )?;
                let gun = [
                    occupant_weapon_record(occupant, kind, rules),
                    own_weapon(occupant, kind, 0, rules),
                    own_weapon(occupant, kind, 1, rules),
                ]
                .into_iter()
                .flatten()
                .find(|record| air_gun_admits(record, rules, armor, passive_only))?;
                Some((index as i32, gun))
            });
        let (fire_index, gun) = shooters.next()?;
        Some(WeaponRecord {
            air_garrison: Some(GarrisonSnapshot {
                fire_index,
                occupant_count: 1 + shooters.count() as i32,
            }),
            ..gun
        })
    };
    // Prefer a gun that can acquire this armor. A manually ordered shot
    // can still use a weapon whose warhead allows firing but forbids acquisition.
    choose(true).or_else(|| armor.and_then(|_| choose(false)))
}

/// `BuildingClass::IsOccupied @ 0x00458DD0` (vt+0x400; every other class
/// answers false through `0x0041BFB0`): a building whose type is
/// `CanBeOccupied=` (`+0x157B`) and `CanOccupyFire=` (`+0x157C`), holding an
/// occupant (vt+0x408, `+0x694`). Original RA2 has no `CanOccupyFire=`:
/// in RA2 Mode `CanBeOccupied=` alone arms the garrison, with the gun on the
/// building's own Primary/Secondary ([`ObjectType::occupants_fire`]).
#[inline]
pub fn is_occupied(entity: &GameEntity, obj: &ObjectType) -> bool {
    entity.category().is_structure()
        && obj.can_be_occupied
        && obj.occupants_fire()
        && entity.has_attachments()
        && entity.passenger_role().occupants().count() > 0
}

/// `BuildingClass @ 0x00458E00` (vt+0x404): half the shorter side of the
/// type's foundation (width `0x0045EC90`, height `0x0045ECA0(0)`), truncated.
pub fn half_foundation(obj: &ObjectType) -> i32 {
    let (width, height) = obj.foundation.dimensions();
    i32::from(width.min(height)) / 2
}

/// An occupied building's reach in cells: [`half_foundation`] plus
/// `[CombatDamage] OccupyWeaponRange=` (`Rules+0xF48`). InRange replaces the
/// range with it shifted to leptons (`0x006F7288..0x006F729F`), and
/// Greatest_Threat walks one ring beyond it (`0x006F9189..0x006F91A3`).
pub fn occupied_reach_cells(obj: &ObjectType, rules: &RuleSet) -> i32 {
    occupied_reach_cells_with(None, obj, rules)
}

/// [`occupied_reach_cells`] with the weapon a module modifier puts in the
/// building's slot 0, when `building` holds one.
fn occupied_reach_cells_with(
    building: Option<&GameEntity>,
    obj: &ObjectType,
    rules: &RuleSet,
) -> i32 {
    if rules.ra2() {
        // Original RA2 has no [CombatDamage] OccupyWeaponRange override: the
        // garrison gun keeps its own WeaponType Range (AlliedOccupyW /
        // SovietOccupyW are Range=7). Use the building's Primary slot range in
        // cells, matching the gun `get_weapon_record` resolves for index 0.
        if let Some(weapon) = building
            .and_then(|building| module_weapon(building, 0, rules))
            .or_else(|| rules.weapon(obj.weapon_at(0)?))
        {
            return weapon.range_leptons.wrapping_shr(8);
        }
    }
    half_foundation(obj).wrapping_add(rules.garrison_rules.occupy_weapon_range)
}

/// Best Range crate factor among `building`'s occupants (1.0 without one).
fn occupied_range_crate_factor(building: &GameEntity, entities: Option<&EntityStore>) -> f64 {
    let Some(entities) = entities else {
        return 1.0;
    };
    building
        .passenger_role()
        .occupants()
        .ids()
        .iter()
        .filter_map(|id| entities.get(*id))
        .filter(|occupant| occupant.seldom.crate_multipliers.has_range())
        .map(|occupant| occupant.seldom.crate_multipliers.range_factor())
        .fold(1.0_f64, f64::max)
}

/// [`occupied_reach_cells`] shifted to leptons (`SHL EDI,0x8`) times the
/// occupants' best Range crate factor (VERA's Extra Upgrade Crates): a
/// garrison of upgraded infantry reaches farther without losing fractional
/// cells. Unchanged without one.
pub fn occupied_reach_leptons_upgraded(
    building: &GameEntity,
    obj: &ObjectType,
    rules: &RuleSet,
    entities: Option<&EntityStore>,
) -> i32 {
    let leptons = occupied_reach_cells_with(Some(building), obj, rules).wrapping_shl(8);
    let factor = occupied_range_crate_factor(building, entities);
    if leptons > 0 && factor > 1.0 {
        (f64::from(leptons) * factor).min(f64::from(i32::MAX / 2)) as i32
    } else {
        leptons
    }
}

/// [`occupied_reach_cells`] times the occupants' best Range crate factor
/// (VERA's Extra Upgrade Crates), truncated from [`occupied_reach_leptons_upgraded`]
/// for scan ring bounding. Unchanged without one.
pub fn occupied_reach_cells_upgraded(
    building: &GameEntity,
    obj: &ObjectType,
    rules: &RuleSet,
    entities: Option<&EntityStore>,
) -> i32 {
    let reach = occupied_reach_cells_with(Some(building), obj, rules);
    if occupied_range_crate_factor(building, entities) > 1.0 {
        crate::util::lepton::lepton_to_cell(occupied_reach_leptons_upgraded(
            building, obj, rules, entities,
        ))
    } else {
        reach
    }
}

/// The occupant an occupied building ([`is_occupied`]) fires through at
/// `fire_index` (or its current `Occupants[+0x69C]` when `None`), while that
/// index is below the occupant count (`+0x694`).
#[inline]
pub fn occupant_id_at(
    entity: &GameEntity,
    obj: &ObjectType,
    fire_index: Option<i32>,
) -> Option<u64> {
    if !is_occupied(entity, obj) {
        return None;
    }
    let occupants = entity.passenger_role().occupants();
    let index = fire_index.unwrap_or_else(|| occupants.fire_index());
    // Native452742 uses signed DWORD. Unsafe negative/stale slots are not
    // representable object references; do not narrow a valid index to u8.
    occupants.ids().get(usize::try_from(index).ok()?).copied()
}

/// The occupant an occupied building ([`is_occupied`]) fires through,
/// `Occupants[+0x69C]`, while that fire index is below the occupant count
/// (`+0x694`). Past it, none: `BuildingClass::GetWeapon @ 0x004526F0` then
/// answers the building's own slots, with no wrap.
#[inline]
pub fn firing_occupant_id(entity: &GameEntity, obj: &ObjectType) -> Option<u64> {
    occupant_id_at(entity, obj, None)
}

/// NPATCH (#2982, NPExt changelog item 66): the occupant a garrison kill
/// credits — the rotation slot one step back from the post-advance fire index,
/// i.e. the shooter. FireAt advanced the index before its bullet killed.
pub fn garrison_shooter_id(entity: &GameEntity, obj: &ObjectType) -> Option<u64> {
    if !is_occupied(entity, obj) {
        return None;
    }
    let occupants = entity.passenger_role().occupants();
    let count = occupants.ids().len();
    if count == 0 {
        return None;
    }
    let advanced = usize::try_from(occupants.fire_index()).ok()?;
    occupants.ids().get((advanced + count - 1) % count).copied()
}

/// Resolve a non-structure, non-bunker weapon directly without computing FLH or
/// Kratos crawling offsets (which `get_weapon` / `get_weapon_against` discard).
#[inline]
fn foot_weapon_type_for_index<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    rules: &'r RuleSet,
) -> Option<&'r WeaponType> {
    if let Some(weapon) = module_weapon(entity, index, rules) {
        return Some(weapon);
    }
    if index < 0 {
        return None;
    }
    let slot_index = index as usize;
    if slot_index >= obj.weapon_record_count() {
        return None;
    }
    let elite = uses_elite_weapon(obj, entity.veterancy.rank(), slot_index);
    let weapon_id = if elite {
        obj.elite_weapon_at(slot_index)
    } else {
        obj.weapon_at(slot_index)
    }?;
    rules.resolved_weapon(weapon_id, obj.resolved_weapons().slot(slot_index, elite))
}

/// GetWeapon's WeaponType projection. Record metadata is resolved by the
/// same owner that GetFLH consumes, [`get_weapon_record`].
#[inline]
pub fn get_weapon<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
) -> Option<&'r WeaponType> {
    if !entity.category().is_structure() && index != BUNKER_AIR_WEAPON {
        return foot_weapon_type_for_index(entity, obj, index, rules);
    }
    get_weapon_record(entity, obj, index, entities, rules, interner)?.weapon(rules)
}

/// Get the gun for a particular target, including an object being probed
/// before a bunker has accepted it as its attack target.
#[inline]
pub fn get_weapon_against<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
    target: Option<TargetKind>,
) -> Option<&'r WeaponType> {
    if !entity.category().is_structure() && index != BUNKER_AIR_WEAPON {
        return foot_weapon_type_for_index(entity, obj, index, rules);
    }
    weapon_record_against(entity, obj, index, entities, rules, interner, target)?.weapon(rules)
}

/// `BuildingClass::GetWeapon4526F0`: first armed normal upgrade record in
/// the installed prefix, then the firing occupant's record, then the host's
/// own base/elite record (`Techno70E140`). GetFLH6F3B28 reads this same
/// record's FLH. The host still owns its pose, pixel offsets and garrison gates.
#[inline]
pub fn get_weapon_record<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
) -> Option<WeaponRecord<'r>> {
    weapon_record_against(
        entity,
        obj,
        index,
        entities,
        rules,
        interner,
        entities.attack_target_of(entity.stable_id()),
    )
}

#[inline]
pub fn weapon_record_against<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
    target: Option<TargetKind>,
) -> Option<WeaponRecord<'r>> {
    weapon_record_for_armor(entity, obj, index, entities, rules, interner, || {
        let target = entities.get(target?.object_id()?)?;
        Some(interner.object_type(target.type_ref(), rules)?.armor_id())
    })
}

#[inline]
fn weapon_record_for_armor<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
    armor: impl FnOnce() -> Option<ArmorId>,
) -> Option<WeaponRecord<'r>> {
    if index == BUNKER_AIR_WEAPON {
        return (obj.is_battle_bunker() && is_occupied(entity, obj))
            .then(|| bunker_air_weapon(entity, entities, rules, interner, armor()))
            .flatten();
    }
    if entity.category().is_structure() {
        let upgrades = entity.building_upgrades();
        for &kind in upgrades
            .types()
            .iter()
            .take(upgrades.count().max(0) as usize)
            .flatten()
        {
            let Some(upgrade) = interner.object_type_in_category(
                kind,
                crate::rules::object_type::ObjectCategory::Building,
                rules,
            ) else {
                continue;
            };
            // TypeGetWeapon7177C0 always selects the NORMAL upgrade record,
            // with the original caller index; host veterancy is irrelevant.
            if let Some(record) = weapon_for_index(upgrade, 0, index)
                && record.weapon_id.is_some()
            {
                return Some(record);
            }
        }
        if let Some(id) = firing_occupant_id(entity, obj) {
            if rules.ra2() {
                // Original RA2 keeps the garrison gun on the building itself
                // (e.g. [CARUS03] Primary=AlliedOccupyW, Secondary=SovietOccupyW).
                // The occupant only supplies the trigger; its own weapon dict is
                // not consulted. Resolve through the building's slot so the
                // native Per Index selection and FLH stay intact.
                return own_weapon(entity, obj, index, rules)
                    .or_else(|| own_weapon(entity, obj, 0, rules));
            }
            let occupant = entities.get(id)?;
            let kind = interner.object_type_in_category(
                occupant.type_ref(),
                crate::rules::object_type::ObjectCategory::Infantry,
                rules,
            )?;
            return occupant_weapon_record(occupant, kind, rules);
        }
    }
    let mut record = own_weapon(entity, obj, index, rules)?;
    // Kratos PP v0.2.4 CrawlingFLH::OnUpdate, dispatched at the entry to
    // TechnoClass::AI 0x006F9E50 (stock prologue resumes at 0x006F9E55),
    // selects by the man's rank even when GetWeapon 0x0070E140 falls back to
    // his normal gun. Resolve per shooter at the GetFLH 0x006F3B28 read so
    // infantry sharing a type cannot overwrite each other's muzzle position.
    if rules.kratos()
        && entity.category().is_infantry()
        && !obj.fearless
        && let Some(infantry) = entity.infantry
        && (0..=1).contains(&index)
    {
        let elite = entity.veterancy.rank() >= RANK_ELITE_U16;
        record.flh = obj
            .kratos_crawling()
            .flh(index as usize, elite, infantry.is_prone());
    }
    Some(record)
}

#[cfg(all(test, tests_sim_combat_core))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn multi_weapon_house_masks_distinguish_owner_ally_enemy_and_neutral() {
        use crate::rules::phobos_shields::AffectedHouse as H;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n1=Neutral\n[Neutral]\nMultiplayPassive=yes\n",
        ))
        .unwrap();
        let mut interner = StringInterner::default();
        let owner = interner.intern("Americans");
        let passive = interner.intern("Civilians");
        interner.bind_house_passivity(passive, rules.country_multiplay_passive("Neutral"));
        let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 5, 5);
        let flight = |entity| TargetFlight::Live {
            entity,
            status: Default::default(),
            terrain: None,
            rules: &rules,
            interner: &interner,
        };
        unit.set_owner_for_test(owner);
        let target = flight(&unit);
        assert!(target.admits_house(H::OWNER, Some(owner), true));
        assert!(!target.admits_house(H::ALLIES, Some(owner), true));
        assert!(target.admits_house(H::ALLIES, Some(passive), true));
        assert!(!target.admits_house(H::OWNER, Some(passive), true));
        assert!(target.admits_house(H::ENEMIES, Some(passive), false));
        assert!(!target.admits_house(H::NEUTRAL, Some(passive), false));
        let mut neutral = GameEntity::test_default(2, "MTNK", "Neutral", 6, 5);
        neutral.set_owner_for_test(passive);
        assert!(flight(&neutral).admits_house(H::NEUTRAL, Some(owner), false));
    }

    fn facts(kind: TechnoKind) -> AttackerFacts {
        AttackerFacts {
            kind,
            veterancy: 0,
            current_weapon_number: 0,
            open_transport_weapon: None,
            gattling_stage: 0,
            deploy_fire_active: false,
            is_occupied_building: false,
            drain_target_active: false,
            mission_is_unload: false,
            is_overpowered_building: false,
            aircraft_spawn_collision: false,
            ammo: -1,
            owner: None,
            in_open_topped_transport: false,
            building_upgraded: false,
        }
    }

    fn techno<'a>(obj: &'a ObjectType, kind: TechnoKind) -> TargetFacts<'a> {
        techno_bunker(obj, kind, false)
    }

    fn techno_bunker<'a>(
        obj: &'a ObjectType,
        kind: TechnoKind,
        bunker_linked: bool,
    ) -> TargetFacts<'a> {
        TargetFacts::Techno {
            obj,
            kind,
            flight: TargetFlight::Supplied { high: false },
            on_bridge: false,
            cell_bridge: false,
            cell_land_type: LandType::Clear.as_index(),
            submerged: false,
            cloak_state: 0,
            disguised: false,
            under_emp: false,
            is_ally: false,
            webbable: false,
            owner: None,
            health: None,
            veterancy: 0,
            driver_killed: false,
            bunker_linked,
        }
    }

    fn flying<'a>(target: TargetFacts<'a>, high: bool) -> TargetFacts<'a> {
        match target {
            TargetFacts::Techno {
                obj,
                kind,
                on_bridge,
                cell_bridge,
                cell_land_type,
                submerged,
                cloak_state,
                disguised,
                under_emp,
                is_ally,
                webbable,
                owner,
                health,
                veterancy,
                driver_killed,
                bunker_linked,
                ..
            } => TargetFacts::Techno {
                obj,
                kind,
                flight: TargetFlight::Supplied { high },
                on_bridge,
                cell_bridge,
                cell_land_type,
                submerged,
                cloak_state,
                disguised,
                under_emp,
                is_ally,
                webbable,
                owner,
                health,
                veterancy,
                driver_killed,
                bunker_linked,
            },
            cell => cell,
        }
    }

    fn high_flying<'a>(target: TargetFacts<'a>) -> TargetFacts<'a> {
        flying(target, true)
    }

    // ---- Ladder arms -------------------------------------------------------

    /// Every row of the original `What_Weapon_Should_I_Use`
    /// (`tools/spatial_oracle/gattling_select.py`: `0x006F3330` through the
    /// Unit `0x00746CD0` and Building vtables), through
    /// `what_weapon_should_i_use`: the gattling stage pair over stage x slot-1
    /// AA x high flier x elite x NeverUse, the arms ahead of it, the target
    /// kinds and the unclamped stages (`2s` wraps).
    #[test]
    fn original_weapon_selection_rows() {
        let payload: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/gattling_select.json",
        ))
        .unwrap();
        let defaults = &payload["defaults"];
        let rows = payload["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 134);
        for row in rows {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let group = |key: &str, field: &str| -> serde_json::Value {
                input
                    .get(key)
                    .and_then(|group| group.get(field))
                    .unwrap_or(&defaults[key][field])
                    .clone()
            };
            let scalar = |key: &str| input.get(key).unwrap_or(&defaults[key]).clone();
            let flag = |value: serde_json::Value| {
                value
                    .as_bool()
                    .unwrap_or_else(|| value.as_i64().unwrap() != 0)
            };
            let int = |value: serde_json::Value| value.as_i64().unwrap();
            let building = scalar("class").as_str().unwrap() == "building";
            let turret_count = int(group("type", "turret_count"));
            // Slot 1's AA sits on its projectile, NeverUse on the weapon;
            // `present: false` leaves the slot empty.
            let weapon = |name: &str, key: &str| -> Option<String> {
                flag(group(key, "present")).then(|| {
                    format!(
                        "[{name}]\nDamage=10\nWarhead=WH\nProjectile={}\nNeverUse={}\n",
                        if key.ends_with('1') && flag(group(key, "aa")) {
                            "AAP"
                        } else {
                            "AGP"
                        },
                        if key.ends_with('1') && flag(group(key, "never_use")) {
                            "yes"
                        } else {
                            "no"
                        },
                    )
                })
            };
            let slots = [
                ("W0", "slot0"),
                ("W1", "slot1"),
                ("E0", "elite_slot0"),
                ("E1", "elite_slot1"),
            ]
            .map(|(name, key)| weapon(name, key));
            let mut section = format!(
                "[GAT]\nStrength=100\nArmor=none\nIsGattling={}\nTurretCount={turret_count}\n\
                 WeaponCount=2\nDeployFire={}\nDeployFireWeapon={}\nOpenTransportWeapon={}\n\
                 CanBeOccupied={}\nCanOccupyFire={}\n",
                if flag(group("type", "is_gattling")) {
                    "yes"
                } else {
                    "no"
                },
                if flag(group("type", "deploy_fire")) {
                    "yes"
                } else {
                    "no"
                },
                int(group("type", "deploy_fire_weapon")),
                int(group("type", "open_transport_weapon")),
                if flag(group("type", "can_be_occupied")) {
                    "yes"
                } else {
                    "no"
                },
                if flag(group("type", "can_occupy_fire")) {
                    "yes"
                } else {
                    "no"
                },
            );
            let keys = if turret_count > 0 {
                ["Weapon1", "Weapon2", "EliteWeapon1", "EliteWeapon2"]
            } else {
                ["Primary", "Secondary", "ElitePrimary", "EliteSecondary"]
            };
            for (key, (weapon, slot)) in keys
                .iter()
                .zip(["W0", "W1", "E0", "E1"].iter().zip(slots.iter()))
            {
                if slot.is_some() {
                    section.push_str(&format!("{key}={weapon}\n"));
                }
            }
            let text = format!(
                "[{}]\n0=GAT\n1=TGT\n[AircraftTypes]\n0=AIR\n\
                 [InfantryTypes]\n[{}]\n0=TBLD\n{section}\
                 [TGT]\nStrength=100\nArmor=none\n[AIR]\nStrength=100\nArmor=none\n\
                 [TBLD]\nStrength=100\nArmor=none\n\
                 [AAP]\nAA=yes\nAG=yes\n[AGP]\nAA=no\nAG=yes\n\
                 [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{}",
                if building {
                    "BuildingTypes"
                } else {
                    "VehicleTypes"
                },
                if building {
                    "VehicleTypes"
                } else {
                    "BuildingTypes"
                },
                slots.iter().flatten().cloned().collect::<String>(),
            );
            let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
            let gat = rules.object("GAT").unwrap();
            let mut attacker = facts(if building {
                TechnoKind::Building
            } else {
                TechnoKind::Unit
            });
            let veterancy = scalar("veterancy").as_f64().unwrap();
            attacker.veterancy = if veterancy >= 2.0 {
                200
            } else if veterancy >= 1.0 {
                100
            } else {
                0
            };
            attacker.current_weapon_number = int(scalar("current_weapon")) as i32;
            attacker.gattling_stage = int(scalar("stage")) as i32;
            attacker.deploy_fire_active = !building && flag(scalar("deployed"));
            attacker.is_occupied_building = building
                && int(scalar("occupants")) > 0
                && gat.can_be_occupied
                && gat.can_occupy_fire;
            let open_transport_weapon = int(group("type", "open_transport_weapon"));
            attacker.open_transport_weapon = (flag(scalar("open_topped"))
                && open_transport_weapon != -1)
                .then_some(open_transport_weapon as i32);
            let high_flying = group("target", "high_flying").as_bool().unwrap_or(false);
            let (tgt, air, tbld) = (
                rules.object("TGT").unwrap(),
                rules.object("AIR").unwrap(),
                rules.object("TBLD").unwrap(),
            );
            let target = match group("target", "kind").as_str().unwrap() {
                "none" => None,
                "cell" => Some(TargetFacts::Cell {
                    cell: (0, 0),
                    land_type: 0,
                    tile_in_water_set: false,
                    bridge_flag: false,
                    webbable: true,
                    overlay_wall: false,
                    overlay_wall_wood: false,
                    overlay_wall_intact: false,
                    techno_content: None,
                }),
                "terrain" => Some(TargetFacts::Terrain { cell: None }),
                kind => {
                    let (obj, kind) = match kind {
                        "aircraft" => (air, TechnoKind::Aircraft),
                        "unit" => (tgt, TechnoKind::Unit),
                        "building" => (tbld, TechnoKind::Building),
                        other => panic!("{name}: target kind {other}"),
                    };
                    let target = techno(obj, kind);
                    Some(if high_flying {
                        self::high_flying(target)
                    } else {
                        target
                    })
                }
            };
            assert_eq!(
                i64::from(what_weapon_should_i_use(
                    &rules,
                    gat,
                    &attacker,
                    target.as_ref(),
                    |index| rules
                        .weapon(weapon_for_index(gat, attacker.veterancy, index)?.weapon_id?),
                )),
                row["index"].as_i64().unwrap(),
                "{name}"
            );
        }
    }

    /// Ares NoAmmoWeapon (Ares.dll 10047AE0, hook 0x6F3410): once Ammo is
    /// at or below `NoAmmoAmount` the ladder answers `NoAmmoWeapon` right
    /// after the open-topped arm; above it the ladder runs on to slot 0.
    #[test]
    fn ares_no_ammo_weapon_answers_at_low_ammo() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=LAUNCH\n1=TGT\n[LAUNCH]\nStrength=100\nAmmo=4\n\
             NoAmmoAmount=1\nNoAmmoWeapon=1\nPrimary=W0\nSecondary=W1\n\
             [TGT]\nStrength=100\n[W0]\nDamage=10\nWarhead=WH\nProjectile=P\n\
             [W1]\nDamage=10\nWarhead=WH\nProjectile=P\n[P]\nAG=yes\n[WH]\nVerses=100%\n",
        ))
        .unwrap();
        let launcher = rules.object("LAUNCH").unwrap();
        let target = techno(rules.object("TGT").unwrap(), TechnoKind::Unit);
        let select = |ammo| {
            let mut attacker = facts(TechnoKind::Unit);
            attacker.ammo = ammo;
            what_weapon_should_i_use(&rules, launcher, &attacker, Some(&target), |index| {
                rules.weapon(weapon_for_index(launcher, 0, index)?.weapon_id?)
            })
        };
        assert_eq!((select(2), select(1), select(0)), (0, 1, 1));
    }

    /// Phobos `GetWeaponIndexAgainstWall` (`WeaponHelpers.cpp:169..230`,
    /// `Hooks.Firing.cpp:54..89`): an intact wall cell picks the secondary
    /// when the primary cannot damage it; a primary that fails cell
    /// eligibility also picks the secondary before the wall branch.
    #[test]
    fn phobos_wall_and_cell_hooks_pick_secondary() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n[CombatDamage]\nAllowWeaponSelectAgainstWalls=yes\n\
             [VehicleTypes]\n0=TNK\n1=TNKNO\n2=CELL\n3=TGT\n\
             [TNK]\nStrength=100\nPrimary=W0\nSecondary=W1\n\
             [TNKNO]\nStrength=100\nAllowWeaponSelectAgainstWalls=no\nPrimary=W0\nSecondary=W1\n\
             [CELL]\nStrength=100\nPrimary=C0\nSecondary=C1\n\
             [TGT]\nStrength=100\nArmor=none\n\
             [WeaponTypes]\n0=W0\n1=W1\n2=C0\n3=C1\n\
             [W0]\nDamage=10\nCanTarget=all\nWarhead=WH0\nProjectile=P\n\
             [W1]\nDamage=10\nCanTarget=all\nWarhead=WH1\nProjectile=P\n\
             [C0]\nDamage=10\nCanTarget=land\nWarhead=WH0\nProjectile=P\n\
             [C1]\nDamage=10\nCanTarget=all\nWarhead=WH1\nProjectile=P\n\
             [Warheads]\n0=WH0\n1=WH1\n\
             [WH0]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nWall=no\nWood=no\n\
             [WH1]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nWall=yes\nWood=yes\n\
             [Projectiles]\n0=P\n[P]\nAG=yes\nAA=no\n",
        ))
        .unwrap();
        let cell = |wall: bool, intact: bool, content: Option<bool>| TargetFacts::Cell {
            cell: (5, 5),
            land_type: LandType::Clear.as_index(),
            tile_in_water_set: false,
            bridge_flag: false,
            webbable: false,
            overlay_wall: wall,
            overlay_wall_wood: false,
            overlay_wall_intact: intact,
            techno_content: content,
        };
        let select = |name: &str, target: &TargetFacts<'_>| {
            let obj = rules.object(name).unwrap();
            let attacker = facts(TechnoKind::Unit);
            what_weapon_should_i_use(&rules, obj, &attacker, Some(target), |index| {
                rules.weapon(weapon_for_index(obj, 0, index)?.weapon_id?)
            })
        };
        assert_eq!(select("TNK", &cell(true, true, None)), 1);
        assert_eq!(select("TNK", &cell(true, false, None)), 0);
        assert_eq!(select("TNKNO", &cell(true, true, None)), 0);
        assert_eq!(select("CELL", &cell(false, false, Some(false))), 1);
        assert_eq!(select("CELL", &cell(false, false, Some(true))), 0);
    }

    /// Phobos `NoAmmoWeapons` hook `0x6F3415`
    /// (`Ext/Techno/Hooks.Firing.cpp:95..126`): at or below `NoAmmoAmount`
    /// the first fireable `NoAmmoWeapons` index wins, then the
    /// `NoAmmoWeapon` fallback; above it the stock ladder still decides.
    #[test]
    fn phobos_no_ammo_weapons_selects_and_falls_back() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [VehicleTypes]\n0=NA\n1=NB\n2=NC\n3=NC2\n4=TGT\n\
             [NA]\nStrength=100\nAmmo=4\nNoAmmoAmount=1\nNoAmmoWeapons=1\nPrimary=W0\nSecondary=W1\n\
             [NB]\nStrength=100\nAmmo=4\nNoAmmoAmount=1\nNoAmmoWeapons=1\nNoAmmoWeapon=1\nPrimary=W0\nSecondary=WZ\n\
             [NC]\nStrength=100\nAmmo=4\nMultiWeapon=yes\nWeaponCount=3\nMultiWeapon.SelectCount=1\n\
             NoAmmoAmount=1\nNoAmmoWeapons=2\nNoAmmoWeapons.IgnoreNeverUse=yes\n\
             Weapon1=W0\nWeapon2=W1\nWeapon3=WN\n\
             [NC2]\nStrength=100\nAmmo=4\nMultiWeapon=yes\nWeaponCount=3\nMultiWeapon.SelectCount=1\n\
             NoAmmoAmount=1\nNoAmmoWeapons=2\nNoAmmoWeapons.IgnoreNeverUse=no\n\
             Weapon1=W0\nWeapon2=W1\nWeapon3=WN\n\
             [TGT]\nStrength=100\nArmor=none\n\
             [WeaponTypes]\n0=W0\n1=W1\n2=WZ\n3=WN\n\
             [W0]\nDamage=10\nWarhead=WH0\nProjectile=P\n\
             [W1]\nDamage=10\nWarhead=WH1\nProjectile=P\n\
             [WZ]\nDamage=10\nWarhead=WHZ\nProjectile=P\n\
             [WN]\nDamage=10\nNeverUse=yes\nWarhead=WH1\nProjectile=P\n\
             [Warheads]\n0=WH0\n1=WH1\n2=WHZ\n\
             [WH0]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [WH1]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [WHZ]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
             [Projectiles]\n0=P\n[P]\nAG=yes\nAA=no\n",
        ))
        .unwrap();
        let target_obj = rules.object("TGT").unwrap();
        let select = |name: &str, ammo: i32| {
            let obj = rules.object(name).unwrap();
            let target = techno(target_obj, TechnoKind::Unit);
            let mut attacker = facts(TechnoKind::Unit);
            attacker.ammo = ammo;
            what_weapon_should_i_use(&rules, obj, &attacker, Some(&target), |index| {
                rules.weapon(weapon_for_index(obj, 0, index)?.weapon_id?)
            })
        };
        assert_eq!((select("NA", 2), select("NA", 1)), (0, 1));
        assert_eq!((select("NB", 2), select("NB", 1)), (0, 1));
        assert_eq!((select("NC", 2), select("NC", 1)), (0, 2));
        assert_eq!((select("NC2", 2), select("NC2", 1)), (0, 0));
    }

    /// Phobos `MultiWeapon=yes` with `WeaponCount=3` reads `Weapon3` and its
    /// `SelectMultiWeapon` hook (`0x6F3428`) picks the first index from
    /// `MultiWeapon.SelectCount` whose weapon can fire at the target. A
    /// `MultiWeapon.IsSecondary` list changes the order and `SelectCount=2`
    /// falls back to the stock ladder.
    #[test]
    fn phobos_multi_weapon_selects_across_three_slots() {
        let base = "[VehicleTypes]\n0=MW\n1=TGT\n[MW]\nStrength=100\nMultiWeapon=yes\n\
             WeaponCount=3\nMultiWeapon.SelectCount=3\nWeapon1=W0\nWeapon2=W1\nWeapon3=W2\n\
             [TGT]\nStrength=100\nArmor=none\n\
             [WeaponTypes]\n0=W0\n1=W1\n2=W2\n\
             [Warheads]\n0=WH0\n1=WH1\n\
             [Projectiles]\n0=P\n\
             [W0]\nDamage=10\nWarhead=WH0\nProjectile=P\n\
             [W1]\nDamage=10\nWarhead=WH0\nProjectile=P\n\
             [W2]\nDamage=10\nWarhead=WH1\nProjectile=P\n\
             [WH0]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
             [WH1]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [P]\nAG=yes\nAA=no\n";
        let rules = RuleSet::from_ini(&IniFile::from_str(base)).unwrap();
        assert!(rules.phobos());
        assert!(
            rules.object("MW").unwrap().weapon_at(2).is_some(),
            "Weapon3 is read under MultiWeapon"
        );
        let select = |rules: &RuleSet, high: bool| {
            let mw = rules.object("MW").unwrap();
            let target_obj = rules.object("TGT").unwrap();
            let target = techno(target_obj, TechnoKind::Unit);
            let target = if high { high_flying(target) } else { target };
            what_weapon_should_i_use(
                rules,
                mw,
                &facts(TechnoKind::Unit),
                Some(&target),
                |index| rules.weapon(weapon_for_index(mw, 0, index)?.weapon_id?),
            )
        };
        assert_eq!(
            select(&rules, false),
            2,
            "slots 0 and 1 have zero Verses; slot 2 wins"
        );

        let stock = RuleSet::from_ini(&IniFile::from_str(
            &base.replace("MultiWeapon.SelectCount=3", "MultiWeapon.SelectCount=2"),
        ))
        .unwrap();
        assert_eq!(
            select(&stock, false),
            0,
            "SelectCount=2 leaves the stock ladder"
        );

        let priority_base = "[VehicleTypes]\n0=MW\n1=TGT\n[MW]\nStrength=100\nMultiWeapon=yes\n\
             WeaponCount=3\nMultiWeapon.SelectCount=3\n{secondary}\
             Weapon1=W0\nWeapon2=W1\nWeapon3=W2\n\
             [TGT]\nStrength=100\nArmor=none\n\
             [WeaponTypes]\n0=W0\n1=W1\n2=W2\n\
             [Warheads]\n0=WH1\n\
             [Projectiles]\n0=PAA\n\
             [W0]\nDamage=10\nWarhead=WH1\nProjectile=PAA\n\
             [W1]\nDamage=10\nWarhead=WH1\nProjectile=PAA\n\
             [W2]\nDamage=10\nWarhead=WH1\nProjectile=PAA\n\
             [WH1]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [PAA]\nAG=yes\nAA=yes\n";
        let listed = RuleSet::from_ini(&IniFile::from_str(
            &priority_base.replace("{secondary}", "MultiWeapon.IsSecondary=0\n"),
        ))
        .unwrap();
        assert_eq!(
            select(&listed, true),
            0,
            "IsSecondary=0 makes slot 0 the secondary"
        );
        let default_order = RuleSet::from_ini(&IniFile::from_str(
            &priority_base.replace("{secondary}", ""),
        ))
        .unwrap();
        assert_eq!(
            select(&default_order, true),
            1,
            "default secondary scanning starts at slot 1 and prefers it vs an air target"
        );
    }

    /// A marked target below two levels still uses a ground weapon.
    #[test]
    fn phobos_multi_weapon_in_air_uses_high_flight_threshold() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [VehicleTypes]\n0=MW\n1=TGT\n[MW]\nStrength=100\nMultiWeapon=yes\n\
             WeaponCount=3\nMultiWeapon.SelectCount=3\nWeapon1=W0\nWeapon2=W1\nWeapon3=W2\n\
             [TGT]\nStrength=100\nArmor=none\n\
             [WeaponTypes]\n0=W0\n1=W1\n2=W2\n\
             [Warheads]\n0=WH\n\
             [Projectiles]\n0=PAG\n1=PAA\n\
             [W0]\nDamage=10\nWarhead=WH\nProjectile=PAG\n\
             [W1]\nDamage=10\nWarhead=WH\nProjectile=PAG\n\
             [W2]\nDamage=10\nWarhead=WH\nProjectile=PAA\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [PAG]\nAG=yes\nAA=no\n\
             [PAA]\nAG=yes\nAA=yes\n",
        ))
        .unwrap();
        let mw = rules.object("MW").unwrap();
        let target_obj = rules.object("TGT").unwrap();
        let select = |target: TargetFacts<'_>| {
            what_weapon_should_i_use(
                &rules,
                mw,
                &facts(TechnoKind::Unit),
                Some(&target),
                |index| rules.weapon(weapon_for_index(mw, 0, index)?.weapon_id?),
            )
        };
        assert_eq!(select(techno(target_obj, TechnoKind::Unit)), 0);
        assert_eq!(select(high_flying(techno(target_obj, TechnoKind::Unit))), 2);
    }

    /// A missing target stops weapon selection. A live terrain object
    /// still goes through the selection rules.
    #[test]
    fn a_gone_target_ends_selection_and_a_terrain_object_enters_the_ladder() {
        struct Terrain(Option<u64>);
        impl TerrainObjectIds for Terrain {
            fn contains_terrain_object(&self, stable_id: u64) -> bool {
                self.0 == Some(stable_id)
            }
        }
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nPrimary=MAIN\nSecondary=AUX\n\
             [WeaponTypes]\n0=MAIN\n1=AUX\n[MAIN]\nDamage=20\nWarhead=AP\n\
             [AUX]\nDamage=5\nWarhead=AP\n[Warheads]\n0=AP\n[AP]\nVerses=100%\n",
        ))
        .unwrap();
        let obj = rules.object("TANK").unwrap();
        let mut entity = GameEntity::test_default(1, "TANK", "Americans", 0, 0);
        entity.set_category_for_test(EntityCategory::Unit);
        let mut attacker = attacker_facts(&entity, crate::sim::mission::MissionCom::default(), obj);
        // A passenger uses its transport weapon only for a present target.
        attacker.open_transport_weapon = Some(1);
        let entities = EntityStore::default();
        let interner = crate::sim::intern::test_interner();
        let select = |terrain: &Terrain, target: Option<&TargetKind>| {
            select_weapon_index_against_in_query(
                &rules, &entity, obj, &attacker, target, &entities, terrain, None, 0, &interner,
                None, None,
            )
        };

        let tree = TargetKind::Entity(99);
        assert_eq!(select(&Terrain(None), Some(&tree)), None);
        assert_eq!(select(&Terrain(Some(99)), None), Some(0));
        assert_eq!(select(&Terrain(Some(99)), Some(&tree)), Some(1));
    }

    #[test]
    fn phobos_building_threat_mask_skips_upgraded_and_occupant_fire_buildings() {
        let base = "[General]\nPhobos=yes\n[BuildingTypes]\n0=TOWER\n\
             [TOWER]\nStrength=100\nMultiWeapon=yes\nWeaponCount=3\n\
             Weapon1=G\nWeapon2=G\nWeapon3=A\n\
             [WeaponTypes]\n0=G\n1=A\n\
             [G]\nProjectile=AG\n[A]\nProjectile=AA\n\
             [AG]\nAG=yes\n[AA]\nAG=yes\nAA=yes\n";
        let rules = RuleSet::from_ini(&IniFile::from_str(base)).unwrap();
        let obj = rules.object("TOWER").unwrap();
        let entities = EntityStore::default();
        let interner = crate::sim::intern::test_interner();
        let entity = GameEntity::test_default_of_category(
            1,
            "TOWER",
            "Owner",
            0,
            0,
            EntityCategory::Structure,
        );
        let weapon_at = |index| get_weapon(&entity, obj, index, &entities, &rules, &interner);
        let mut attacker = facts(TechnoKind::Building);
        assert_ne!(
            passive_scan_class_bits(&rules, obj, attacker, weapon_at) & 4,
            0,
            "MultiWeapon ORs all three slots, including slot 2's air threat"
        );
        attacker.building_upgraded = true;
        assert_eq!(
            passive_scan_class_bits(&rules, obj, attacker, weapon_at) & 4,
            0,
            "upgraded buildings resume native slot 0/1 scanning"
        );
        attacker.building_upgraded = false;
        let occupant_rules = RuleSet::from_ini(&IniFile::from_str(
            &base.replace("MultiWeapon=yes", "MultiWeapon=yes\nCanOccupyFire=yes"),
        ))
        .unwrap();
        let occupant_obj = occupant_rules.object("TOWER").unwrap();
        let get_occupant_weapon = |index| {
            get_weapon(
                &entity,
                occupant_obj,
                index,
                &entities,
                &occupant_rules,
                &interner,
            )
        };
        assert_eq!(
            passive_scan_class_bits(&occupant_rules, occupant_obj, attacker, get_occupant_weapon)
                & 4,
            0,
            "occupied-fire buildings stay on the native path"
        );
    }

    fn with_target_state<'a>(
        mut target: TargetFacts<'a>,
        cloak_state: i32,
        disguised: bool,
        under_emp: bool,
    ) -> TargetFacts<'a> {
        if let TargetFacts::Techno {
            cloak_state: state,
            disguised: disguised_slot,
            under_emp: emp_slot,
            ..
        } = &mut target
        {
            *state = cloak_state;
            *disguised_slot = disguised;
            *emp_slot = under_emp;
        }
        target
    }

    /// Phobos `SelectForceWeapon` (`Ext/TechnoType/Body.cpp:66`): state keys
    /// precede `ForceWeapon.InRange`, which precedes the target-kind keys and
    /// `ForceAAWeapon` air overrides.
    #[test]
    fn phobos_force_weapon_keys_override_selection_by_target_state() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [VehicleTypes]\n0=ATT\n1=TGT\n2=NAV\n[InfantryTypes]\n0=INF\n\
             [AircraftTypes]\n0=AIR\n[BuildingTypes]\n0=BLD\n1=DEF\n\
             [ATT]\nStrength=100\nMultiWeapon=yes\nWeaponCount=3\nMultiWeapon.SelectCount=3\n\
             Weapon1=W0\nWeapon2=W1\nWeapon3=W2\n\
             ForceWeapon.Buildings=1\nForceWeapon.Defenses=2\nForceWeapon.Infantry=2\n\
             ForceWeapon.Units=1\nForceWeapon.Aircraft=1\nForceAAWeapon.Aircraft=2\n\
             ForceWeapon.Cloaked=2\nForceWeapon.Disguised=2\nForceWeapon.UnderEMP=0\n\
             ForceWeapon.Naval.Decloaked=2\n\
             [TGT]\nStrength=100\nArmor=none\n\
             [NAV]\nStrength=100\nArmor=none\nNaval=yes\nCloakable=yes\n\
             [INF]\nStrength=100\nArmor=none\n[AIR]\nStrength=100\nArmor=none\n\
             [BLD]\nStrength=100\nArmor=none\n[DEF]\nStrength=100\nArmor=none\nBuildCat=Combat\n\
             [WeaponTypes]\n0=W0\n1=W1\n2=W2\n[Warheads]\n0=WH\n[Projectiles]\n0=P\n\
             [W0]\nDamage=10\nWarhead=WH\nProjectile=P\n\
             [W1]\nDamage=10\nWarhead=WH\nProjectile=P\n\
             [W2]\nDamage=10\nWarhead=WH\nProjectile=P\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [P]\nAG=yes\nAA=yes\n",
        ))
        .unwrap();
        let attacker = rules.object("ATT").unwrap();
        let select = |target: TargetFacts<'_>| {
            what_weapon_should_i_use(
                &rules,
                attacker,
                &facts(TechnoKind::Unit),
                Some(&target),
                |index| rules.weapon(weapon_for_index(attacker, 0, index)?.weapon_id?),
            )
        };
        let unit = rules.object("TGT").unwrap();
        assert_eq!(
            select(techno(unit, TechnoKind::Unit)),
            1,
            "ForceWeapon.Units overrides the default slot"
        );
        assert_eq!(
            select(with_target_state(
                techno(unit, TechnoKind::Unit),
                2,
                false,
                false
            )),
            2,
            "ForceWeapon.Cloaked precedes target-kind keys"
        );
        assert_eq!(
            select(with_target_state(
                techno(unit, TechnoKind::Unit),
                0,
                true,
                false
            )),
            2,
            "ForceWeapon.Disguised"
        );
        assert_eq!(
            select(with_target_state(
                techno(unit, TechnoKind::Unit),
                0,
                false,
                true
            )),
            0,
            "ForceWeapon.UnderEMP returns an explicit slot 0"
        );
        assert_eq!(
            select(techno(rules.object("BLD").unwrap(), TechnoKind::Building)),
            1
        );
        assert_eq!(
            select(techno(rules.object("DEF").unwrap(), TechnoKind::Building)),
            2,
            "Combat BuildCat selects ForceWeapon.Defenses"
        );
        assert_eq!(
            select(techno(rules.object("INF").unwrap(), TechnoKind::Infantry)),
            2
        );
        let air = techno(rules.object("AIR").unwrap(), TechnoKind::Aircraft);
        assert_eq!(select(air), 1);
        assert_eq!(
            select(high_flying(air)),
            2,
            "ForceAAWeapon.Aircraft wins in air"
        );
        assert_eq!(
            select(techno(rules.object("NAV").unwrap(), TechnoKind::Unit)),
            2,
            "decloaked cloaking naval unit selects ForceWeapon.Naval.Decloaked"
        );
        let cell = TargetFacts::Cell {
            cell: (0, 0),
            land_type: LandType::Clear.as_index(),
            tile_in_water_set: false,
            bridge_flag: false,
            webbable: true,
            overlay_wall: false,
            overlay_wall_wood: false,
            overlay_wall_intact: false,
            techno_content: None,
        };
        assert_eq!(select(cell), 0, "target-kind keys skip non-Techno targets");
    }

    /// Phobos `ApplyForceWeaponInRange` (`WeaponHelpers.cpp:302`): overrides
    /// and weapon ranges, negative entries as stop markers, `TechnoOnly`,
    /// `ApplyRangeModifiers`, and the `ForceAAWeapon.InRange` air switch.
    #[test]
    fn phobos_force_weapon_in_range_checks_distance_and_scope() {
        #[derive(Clone, Copy)]
        enum Kind {
            Unit,
            Aircraft,
            Cell,
        }
        let base = "[General]\nPhobos=yes\n[VehicleTypes]\n0=ATT\n1=TGT\n\
             [AircraftTypes]\n0=TGT\n\
             [ATT]\nStrength=100\nMultiWeapon=yes\nWeaponCount=3\nMultiWeapon.SelectCount=3\n\
             Weapon1=W0\nWeapon2=W1\nWeapon3=W2\n{force}\
             [TGT]\nStrength=100\nArmor=none\n\
             [WeaponTypes]\n0=W0\n1=W1\n2=W2\n[Warheads]\n0=WH\n[Projectiles]\n0=P\n\
             [W0]\nDamage=10\nWarhead=WH\nProjectile=P\nRange=5\n\
             [W1]\nDamage=10\nWarhead=WH\nProjectile=P\nRange=4\n\
             [W2]\nDamage=10\nWarhead=WH\nProjectile=P\nRange=3\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [P]\nAG=yes\nAA=yes\n";
        let run = |force: &str, distance: i32, kind: Kind, range_extra: i32| -> i32 {
            let text = base.replace("{force}", force);
            let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
            let attacker = rules.object("ATT").unwrap();
            let target_obj = rules.object("TGT").unwrap();
            let target = match kind {
                Kind::Unit => techno(target_obj, TechnoKind::Unit),
                Kind::Aircraft => high_flying(techno(target_obj, TechnoKind::Aircraft)),
                Kind::Cell => TargetFacts::Cell {
                    cell: (0, 0),
                    land_type: LandType::Clear.as_index(),
                    tile_in_water_set: false,
                    bridge_flag: false,
                    webbable: true,
                    overlay_wall: false,
                    overlay_wall_wood: false,
                    overlay_wall_intact: false,
                    techno_content: None,
                },
            };
            let can_fire = |_: &AttackerFacts, _: &TargetFacts<'_>, _: &WeaponType| true;
            let target_distance = move |_: &TargetFacts<'_>| Some(distance);
            let range_with_modifiers = move |_: &WeaponType, range: i32| range + range_extra;
            let extra = MultiWeaponExtraCheck {
                can_fire: &can_fire,
                cell_techno_content: None,
                can_target_house: None,
                attached_effects_allowed: None,
                target_distance: Some(&target_distance),
                range_with_modifiers: Some(&range_with_modifiers),
            };
            what_weapon_should_i_use_with_extra_check(
                &rules,
                attacker,
                &facts(TechnoKind::Unit),
                Some(&target),
                Some(&extra),
                |index| rules.weapon(weapon_for_index(attacker, 0, index)?.weapon_id?),
            )
        };
        let list = "ForceWeapon.InRange=2,1,-1,2\nForceWeapon.InRange.Overrides=10,0,12,50\n";
        assert_eq!(
            run(list, 2000, Kind::Unit, 0),
            2,
            "slot 2 override 10 cells"
        );
        assert_eq!(
            run(list, 2800, Kind::Unit, 0),
            0,
            "negative entry stops at 12 cells without forcing"
        );
        assert_eq!(
            run(list, 3500, Kind::Unit, 0),
            2,
            "past the stop marker slot 2 override 50 cells wins"
        );

        let in_range = "ForceWeapon.InRange=2\n";
        assert_eq!(
            run(in_range, 100, Kind::Cell, 0),
            0,
            "TechnoOnly defaults to yes"
        );
        let in_range_cells = "ForceWeapon.InRange=2\nForceWeapon.InRange.TechnoOnly=no\nForceWeapon.InRange.Overrides=1\n";
        assert_eq!(run(in_range_cells, 100, Kind::Cell, 0), 2);

        assert_eq!(
            run(in_range, 1000, Kind::Unit, 0),
            0,
            "3-cell weapon misses 1000 leptons without modifiers"
        );
        let apply_modifiers =
            "ForceWeapon.InRange=2\nForceWeapon.InRange.ApplyRangeModifiers=yes\n";
        assert_eq!(
            run(apply_modifiers, 1000, Kind::Unit, 1024),
            2,
            "ApplyRangeModifiers adds 4 cells"
        );

        let aa = "ForceWeapon.InRange=1\nForceWeapon.InRange.Overrides=1\nForceAAWeapon.InRange=2\nForceAAWeapon.InRange.Overrides=1\n";
        assert_eq!(run(aa, 100, Kind::Unit, 0), 1);
        assert_eq!(
            run(aa, 100, Kind::Aircraft, 0),
            2,
            "ForceAAWeapon.InRange replaces the list for airborne targets"
        );
    }

    /// `NoSecondaryWeaponFallback` / `.AllowAA` in both `SelectMultiWeapon`
    /// and the stock `PickWeaponIndex` hook at `0x6F36DB`.
    #[test]
    fn phobos_no_secondary_weapon_fallback_and_allow_aa() {
        let multi_base = "[General]\nPhobos=yes\n[VehicleTypes]\n0=MW\n1=TGT\n\
             [MW]\nStrength=100\nMultiWeapon=yes\nWeaponCount=3\n\
             MultiWeapon.SelectCount=3\nWeapon1=WG\nWeapon2=WA\nWeapon3=WA\n{flags}\
             [TGT]\nStrength=100\nArmor=none\n[WeaponTypes]\n0=WG\n1=WA\n\
             [Warheads]\n0=WH\n[Projectiles]\n0=PAGAA\n1=PAA\n\
             [WG]\nDamage=10\nWarhead=WH\nProjectile=PAGAA\n\
             [WA]\nDamage=10\nWarhead=WH\nProjectile=PAA\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [PAGAA]\nAG=yes\nAA=yes\n[PAA]\nAG=no\nAA=yes\n";
        let select_multi = |flags: &str, high: bool| -> i32 {
            let text = multi_base.replace("{flags}", flags);
            let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
            let attacker = rules.object("MW").unwrap();
            let target = techno(rules.object("TGT").unwrap(), TechnoKind::Unit);
            let target = if high { high_flying(target) } else { target };
            what_weapon_should_i_use(
                &rules,
                attacker,
                &facts(TechnoKind::Unit),
                Some(&target),
                |index| rules.weapon(weapon_for_index(attacker, 0, index)?.weapon_id?),
            )
        };
        assert_eq!(
            select_multi("", true),
            1,
            "secondary AA is checked first against an airborne target"
        );
        assert_eq!(
            select_multi(
                "NoSecondaryWeaponFallback=yes\nNoSecondaryWeaponFallback.AllowAA=yes\n",
                true
            ),
            0,
            "AllowAA stops the airborne secondary priority so slot 0 is scanned first"
        );
        assert_eq!(
            select_multi("NoSecondaryWeaponFallback=yes\n", true),
            1,
            "without AllowAA the airborne secondary priority stays"
        );

        let stock_base = "[General]\nPhobos=yes\n[VehicleTypes]\n0=T\n1=TGT\n\
             [T]\nStrength=100\nPrimary=W0\nSecondary=W1\n{flags}\
             [TGT]\nStrength=100\nArmor=none\n[WeaponTypes]\n0=W0\n1=W1\n\
             [Warheads]\n0=WH\n[Projectiles]\n0=PAG\n1=PAA\n\
             [W0]\nDamage=10\nWarhead=WH\nProjectile=PAG\n{w0}\
             [W1]\nDamage=10\nWarhead=WH\nProjectile=PAA\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [PAG]\nAG=yes\nAA=no\n[PAA]\nAG=no\nAA=yes\n";
        let select_stock = |flags: &str, w0: &str, high: bool| -> i32 {
            let text = stock_base.replace("{flags}", flags).replace("{w0}", w0);
            let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
            let attacker = rules.object("T").unwrap();
            let target = techno(rules.object("TGT").unwrap(), TechnoKind::Unit);
            let target = if high { high_flying(target) } else { target };
            what_weapon_should_i_use(
                &rules,
                attacker,
                &facts(TechnoKind::Unit),
                Some(&target),
                |index| rules.weapon(weapon_for_index(attacker, 0, index)?.weapon_id?),
            )
        };
        assert_eq!(
            select_stock("", "", true),
            1,
            "stock AA arm picks secondary"
        );
        assert_eq!(
            select_stock("NoSecondaryWeaponFallback=yes\n", "", true),
            0,
            "primary stays selected when AA fallback is disabled"
        );
        assert_eq!(
            select_stock(
                "NoSecondaryWeaponFallback=yes\nNoSecondaryWeaponFallback.AllowAA=yes\n",
                "",
                true
            ),
            1,
            "AllowAA keeps the airborne secondary fallback"
        );
        assert_eq!(select_stock("", "", false), 0);
        assert_eq!(
            select_stock("", "CanTarget=buildings\n", false),
            1,
            "PickWeaponIndex returns secondary when primary eligibility fails"
        );
    }

    /// `phobos_world_sensitive_weapon_selection` guards the batched path cache
    /// only when Phobos selection rules can read live world state.
    #[test]
    fn phobos_world_sensitive_selection_flags_multi_force_and_can_target() {
        let base = "[General]\nPhobos=yes\n[VehicleTypes]\n0=T\n\
             [T]\nStrength=100\n{keys}Primary=W0\nSecondary=W1\n\
             [WeaponTypes]\n0=W0\n1=W1\n[Projectiles]\n0=P\n[P]\nAG=yes\n\
             [W0]\n{w0}Damage=1\nWarhead=WH\nProjectile=P\n\
             [W1]\nDamage=1\nWarhead=WH\nProjectile=P\n[WH]\nVerses=100%\n";
        let probe = |keys: &str, w0: &str, phobos: bool| -> bool {
            let mut text = base.replace("{keys}", keys).replace("{w0}", w0);
            if !phobos {
                text = text.replace("Phobos=yes", "Phobos=no");
            }
            let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
            assert_eq!(rules.phobos(), phobos);
            let obj = rules.object("T").unwrap();
            phobos_world_sensitive_weapon_selection(&rules, obj, |index| {
                rules.weapon(weapon_for_index(obj, 0, index)?.weapon_id?)
            })
        };
        assert!(!probe("", "", false));
        assert!(!probe("", "", true));
        assert!(probe("MultiWeapon=yes\n", "", true));
        assert!(probe("NoSecondaryWeaponFallback=yes\n", "", true));
        assert!(probe("ForceWeapon.Units=0\n", "", true));
        assert!(probe("", "CanTarget=units\n", true));
        assert!(!probe("", "CanTarget=units\n", false));
    }

    /// Phobos hook `0x6F3528` ("weapon selection don't check if secondary's
    /// warhead has IsLocomotor=yes"): under Phobos or Fix Original Gameplay
    /// Bugs a secondary IsLocomotor weapon yields to primary against a
    /// building, and a vehicle installed in a tank bunker is a building target.
    #[test]
    fn phobos_weapon_selection_checks_secondary_locomotor_and_bunker_targets() {
        let text = "\
[VehicleTypes]
0=GUNNER
1=LIFTER
2=BUNKERED
[BuildingTypes]
0=HALL
[GUNNER]
Strength=100
Primary=GUN
Secondary=BEAM
[LIFTER]
Strength=100
Primary=BEAM
Secondary=GUN
[BUNKERED]
Strength=100
Armor=none
[HALL]
Strength=100
Armor=none
[GUN]
Damage=10
Projectile=P
Warhead=ZERO
[BEAM]
Damage=10
Projectile=P
Warhead=LIFT
[ZERO]
Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%
[LIFT]
IsLocomotor=yes
Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[P]
Inviso=yes
Image=none
";
        for (phobos, fixed) in [(false, false), (false, true), (true, false)] {
            let mut rules = RuleSet::from_ini(&IniFile::from_str(text)).unwrap();
            rules.general.fix_original_bugs = fixed;
            rules.set_phobos_for_test(phobos);
            let paired = phobos || fixed;
            let attacker = facts(TechnoKind::Unit);
            let gunner = rules.object("GUNNER").unwrap();
            let lifter = rules.object("LIFTER").unwrap();
            let hall = rules.object("HALL").unwrap();
            let bunkered = rules.object("BUNKERED").unwrap();
            let select = |obj: &ObjectType, target: TargetFacts<'_>| {
                what_weapon_should_i_use(&rules, obj, &attacker, Some(&target), |index| {
                    rules.weapon(weapon_for_index(obj, 0, index)?.weapon_id?)
                })
            };
            assert_eq!(
                select(gunner, techno(&hall, TechnoKind::Building)),
                i32::from(!paired),
                "secondary IsLocomotor vs building, phobos {phobos} fixed {fixed}"
            );
            assert_eq!(
                select(lifter, techno_bunker(&bunkered, TechnoKind::Unit, false)),
                0,
                "primary IsLocomotor vs a free vehicle, phobos {phobos} fixed {fixed}"
            );
            assert_eq!(
                select(lifter, techno_bunker(&bunkered, TechnoKind::Unit, true)),
                i32::from(paired),
                "primary IsLocomotor vs a bunker-installed vehicle, phobos {phobos} fixed {fixed}"
            );
        }
    }
}
