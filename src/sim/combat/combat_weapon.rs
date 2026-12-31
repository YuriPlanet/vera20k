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
use crate::rules::object_type::{ObjectType, WEAPON_SLOT_SECONDARY};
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
    pub owner: InternedId,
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

impl TargetFlight<'_> {
    fn admits_house(
        self,
        flags: crate::rules::phobos_shields::AffectedHouse,
        owner: InternedId,
        allied: bool,
    ) -> bool {
        use crate::rules::phobos_shields::AffectedHouse;
        if flags == AffectedHouse::ALL {
            return true;
        }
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
            Self::Supplied { high } => high,
        }
    }
}

/// Target-side facts read by the ladder.
#[derive(Debug, Clone, Copy)]
pub enum TargetFacts<'a> {
    /// Real TerrainClass Object target: neither CellClass nor TechnoClass.
    /// Used by Unit73FBAC ->746CD0/6F3330 for repair's Wood-warhead query.
    Terrain,
    /// `CellClass` target (force-fire on terrain).
    Cell {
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
        /// `LandType` of the target's occupied cell (`vt+0x1BC` → `+0xEC`).
        cell_land_type: u8,
        /// `TechnoClass+0x220 CloakState != 0` — a submerged/cloaking sub.
        submerged: bool,
        /// `HouseClass::Is_Ally_ByObject @ 0x004F9A90` of the attacker's
        /// owner against this target.
        is_ally: bool,
        /// Firestorm 2.0's web test of an object (`What_Weapon_Should_I_Use`
        /// `0x0062A0D6..0x0062A137`): an infantryman whose type is not
        /// `IsWebImmune=` and who is not Is_Immobilized (EMP or a web).
        webbable: bool,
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
                && target.parasite().eater().is_none()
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
            TargetFacts::Cell { .. } | TargetFacts::Terrain => None,
        }
    }

    fn is_high_flying(&self) -> bool {
        match self {
            TargetFacts::Techno { flight, .. } => flight.high(),
            // `CellClass` vtable `+0x54` @ `0x00410530` returns 0.
            TargetFacts::Cell { .. } | TargetFacts::Terrain => false,
        }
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
            TargetFacts::Cell { .. } | TargetFacts::Terrain => None,
        }
    }

    /// Firestorm 2.0's webbable target (`0x0062A083..0x0062A137`); a Terrain
    /// object is not one.
    fn webbable(&self) -> bool {
        match self {
            TargetFacts::Techno { webbable, .. } | TargetFacts::Cell { webbable, .. } => *webbable,
            TargetFacts::Terrain => false,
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
        obj.turret_count,
        obj.is_gattling,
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
    let source = crate::sim::attach_effect_state::range_modifier_source(
        entity,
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
    if obj.uses_multi_weapon(rules.phobos()) {
        (0..obj.multi_weapon_select_count() as i32).fold(0, |bits, i| bits | slot_bits(i))
    } else if attacker.kind == TechnoKind::Unit && obj.turret_count > 0 && !obj.is_gattling {
        slot_bits(attacker.current_weapon_number)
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
    phobos: bool,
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
    // unconditionally (`-1` collapses to 0), unless Phobos `MultiWeapon=yes`
    // owns weapon selection.
    if obj.turret_count > 0 && !obj.is_gattling && !obj.uses_multi_weapon(phobos) {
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
    if let Some(index) = target_independent_weapon_index(rules.phobos(), attacker_obj, attacker) {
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
    if let Some(index) = target_independent_weapon_index(rules.phobos(), attacker_obj, attacker) {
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
    mut get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    if attacker.is_occupied_building
        && obj.is_battle_bunker()
        && target.is_some_and(TargetFacts::is_high_flying)
        && get_weapon(BUNKER_AIR_WEAPON).is_some()
    {
        return BUNKER_AIR_WEAPON;
    }
    if let Some(index) = target_independent_weapon_index(rules.phobos(), obj, attacker) {
        return index;
    }
    if obj.uses_multi_weapon(rules.phobos()) {
        return select_multi_weapon(rules, obj, attacker, target, get_weapon);
    }
    techno_what_weapon_should_i_use(rules, obj, attacker, target, get_weapon)
}

/// Phobos `TechnoExt::PickWeaponIndex` for `MultiWeapon=yes` types: evaluates
/// slots `0..MultiWeapon.SelectCount`, honoring `MultiWeapon.IsSecondary`,
/// projectile AA/AG admission, warhead verses, and target-filter gates.
fn select_multi_weapon<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    mut get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
) -> i32 {
    let select_count = obj.multi_weapon_select_count();
    if select_count == 0 {
        return 0;
    }
    let Some(target) = target else {
        return 0;
    };
    if let Some(slot) = attacker.open_transport_weapon {
        return slot;
    }
    if rules.ares()
        && obj.ammo >= 0
        && let Some(slot) = obj.techno_combat().ammo().no_ammo_weapon(attacker.ammo)
    {
        return slot;
    }

    let target_high_flying = target.techno().is_some_and(TargetFacts::is_high_flying);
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
        TargetFacts::Terrain => false,
    };

    let mut first_primary: Option<i32> = None;
    let mut first_secondary: Option<i32> = None;

    for idx in 0..select_count as i32 {
        let Some(weapon) = get_weapon(idx) else {
            continue;
        };
        if weapon.never_use {
            continue;
        }
        let is_secondary = obj.multi_weapon_is_secondary(idx);
        if secondary_only && !is_secondary {
            continue;
        }
        let proj_ok = if target_high_flying {
            projectile_aa(rules, weapon)
        } else {
            rules.weapon_projectile(weapon).map_or(true, |proj| proj.ag)
        };
        if !proj_ok {
            continue;
        }
        if let TargetFacts::Techno {
            obj: target_obj,
            kind,
            flight,
            is_ally,
            ..
        } = target
        {
            if let Some(warhead) = rules.weapon_warhead(weapon) {
                if warhead.airstrike {
                    if !airstrike_secondary_selected(true, warhead, target_obj, *kind) {
                        continue;
                    }
                } else if warhead.electric_assault {
                    if !(*kind == TechnoKind::Building && *is_ally && target_obj.overpowerable) {
                        continue;
                    }
                } else if !warhead.mind_control
                    && !warhead.temporal
                    && !warhead.ivan_bomb
                    && verses_is_zero(Some(warhead), target.armor_for(Some(warhead)))
                {
                    continue;
                }
            }
            if !weapon.skip_weapon_picking() {
                let target_kind = match kind {
                    TechnoKind::Building => crate::rules::phobos_crit::AffectedTarget::BUILDING,
                    TechnoKind::Infantry => crate::rules::phobos_crit::AffectedTarget::INFANTRY,
                    TechnoKind::Unit => crate::rules::phobos_crit::AffectedTarget::UNIT,
                    TechnoKind::Aircraft => crate::rules::phobos_crit::AffectedTarget::AIRCRAFT,
                };
                if weapon.weapon_targeting().can_target.bits() & target_kind.bits() == 0 {
                    continue;
                }
                if !flight.admits_house(weapon.can_target_houses(), attacker.owner, *is_ally) {
                    continue;
                }
            }
        } else if let TargetFacts::Cell {
            land_type,
            tile_in_water_set,
            ..
        } = *target
            && !weapon.skip_weapon_picking()
        {
            let on_water = land_type == LandType::Water.as_index() || tile_in_water_set;
            let cell_kind = if on_water {
                crate::rules::phobos_crit::AffectedTarget::WATER
            } else {
                crate::rules::phobos_crit::AffectedTarget::LAND
            };
            if weapon.weapon_targeting().can_target.bits() & cell_kind.bits() == 0 {
                continue;
            }
        }
        if is_secondary {
            if first_secondary.is_none() {
                first_secondary = Some(idx);
            }
        } else if first_primary.is_none() {
            first_primary = Some(idx);
        }
    }

    if secondary_only {
        first_secondary.unwrap_or(0)
    } else {
        first_primary.or(first_secondary).unwrap_or(0)
    }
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

/// `TechnoClass::What_Weapon_Should_I_Use @ 0x006F3330`, arm by arm in native
/// order. Addresses name the first instruction of each arm.
fn techno_what_weapon_should_i_use<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    mut get_weapon: impl FnMut(i32) -> Option<&'r WeaponType>,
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
    // G @ 0x006F33D9: open-topped passengers fire their OpenTransportWeapon.
    if let Some(slot) = attacker.open_transport_weapon {
        return slot;
    }
    // Ares TechnoClass_SelectWeapon_NoAmmoWeapon (Ares.dll 10047AE0, hook
    // 0x6F3410, before H): a type with `Ammo= >= 0` fires `NoAmmoWeapon`
    // once its count is at or below `NoAmmoAmount`.
    if rules.ares()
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
    // J @ 0x006F3528: IsLocomotor primary (Magnetron) vs a building.
    if primary_warhead.is_some_and(|warhead| warhead.is_locomotor)
        && target.kind() == Some(TechnoKind::Building)
    {
        return 1;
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
    if !entity.category().is_structure() && !attacker.is_occupied_building {
        let index = what_weapon_should_i_use(rules, obj, attacker, target, |index| {
            foot_weapon_type_for_index(entity, obj, index, rules)
        });
        let weapon = foot_weapon_type_for_index(entity, obj, index, rules)?;
        return selected_weapon_from_type(rules, index, weapon);
    }
    let record = |index| {
        weapon_record_for_armor(entity, obj, index, entities, rules, interner, || {
            target.and_then(TargetFacts::armor)
        })
    };
    let index = what_weapon_should_i_use(rules, obj, attacker, target, |index| {
        record(index)?.weapon(rules)
    });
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
        owner: entity.owner(),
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
    }
}

/// Target facts for a Techno target at game frame `frame`. `terrain == None`
/// (headless fixtures) reads the occupied cell as clear land.
#[inline]
pub fn techno_target_facts<'a>(
    target: &'a GameEntity,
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
        cell_land_type,
        submerged: target.has_attachments()
            && target.cloak().is_some_and(|cloak| cloak.state() != 0),
        is_ally,
        webbable: target.category().is_infantry()
            && !target_obj.is_web_immune
            && !target.is_immobilized(
                frame,
                crate::sim::animation_state::UnitDeathCounter::default(),
            ),
    }
}

/// Target facts for a force-fire cell holding overlay `overlay` (Cell
/// `+0x44`).
pub fn cell_target_facts(
    rx: u16,
    ry: u16,
    terrain: Option<&ResolvedTerrainGrid>,
    overlay: Option<crate::rules::overlay_types::OverlayId>,
) -> TargetFacts<'static> {
    // `0x0062A0C5..0x0062A0D0`: a standing low bridge (overlay 74..=99).
    let low_bridge = overlay.is_some_and(|overlay| {
        crate::sim::bridge_state::ordinary::standing(
            i32::from(overlay),
            crate::sim::bridge_state::ramp_repair::Family::Low,
        )
    });
    match terrain.and_then(|grid| grid.cell(rx, ry).map(|cell| (grid, cell))) {
        Some((grid, cell)) => {
            let bridge_flag = cell.bridge_facts.has_structural_bridge();
            // `0x0062A0A6..0x0062A0B8`: ITType against the bridge set's
            // first tile and the one after it.
            let base = grid.concrete_bridge_set_base();
            let tile = cell.final_tile_index;
            let bridge_tile = base != -1 && (tile == base || tile == base.wrapping_add(1));
            TargetFacts::Cell {
                land_type: cell.land_type,
                tile_in_water_set: grid.tile_is_water_set(cell.final_tile_index),
                bridge_flag,
                webbable: !bridge_tile && !bridge_flag && !low_bridge,
            }
        }
        None => TargetFacts::Cell {
            land_type: LandType::Clear.as_index(),
            tile_in_water_set: false,
            bridge_flag: false,
            webbable: !low_bridge,
        },
    }
}

/// SelectWeapon (vt+0x2E4) against a `TargetKind`, then GetWeapon of its
/// index ([`resolve_weapon_index`]): resolve the target, build both fact sets
/// and run the ladder. No legality is asked. The index is retained even when
/// GetWeapon has no weapon, so the caller can still ask GetFireError. `None`
/// means a supplied target is gone. A null target still enters the native
/// selection ladder.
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
    let cells = terrain.map(NativeCellQuery::canonical);
    select_weapon_against_in_query(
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
    let index = select_weapon_index_against_in_query(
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
) -> Option<i32> {
    if !(attacker.is_occupied_building && attacker_obj.is_battle_bunker())
        && let Some(index) = target_independent_weapon_index(rules.phobos(), attacker_obj, attacker)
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
                    target_status,
                    target_obj,
                    terrain,
                    is_ally,
                    binary_frame as i32,
                    rules,
                    interner,
                );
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
                Some(TargetFacts::Terrain)
            } else {
                return None;
            }
        }
        Some(TargetKind::Cell(rx, ry)) => Some(cell_target_facts(
            rx,
            ry,
            terrain,
            overlays.and_then(|grid| grid.cell(rx, ry).overlay_id),
        )),
        None => None,
    };
    Some(what_weapon_should_i_use(
        rules,
        attacker_obj,
        attacker,
        target_facts.as_ref(),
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
        assert!(target.admits_house(H::OWNER, owner, true));
        assert!(!target.admits_house(H::ALLIES, owner, true));
        assert!(target.admits_house(H::ALLIES, passive, true));
        assert!(!target.admits_house(H::OWNER, passive, true));
        assert!(target.admits_house(H::ENEMIES, passive, false));
        assert!(!target.admits_house(H::NEUTRAL, passive, false));
        let mut neutral = GameEntity::test_default(2, "MTNK", "Neutral", 6, 5);
        neutral.set_owner_for_test(passive);
        assert!(flight(&neutral).admits_house(H::NEUTRAL, owner, false));
    }

    fn facts(kind: TechnoKind) -> AttackerFacts {
        AttackerFacts {
            owner: InternedId::from_index(0),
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
        }
    }

    fn techno<'a>(obj: &'a ObjectType, kind: TechnoKind) -> TargetFacts<'a> {
        TargetFacts::Techno {
            obj,
            kind,
            flight: TargetFlight::Supplied { high: false },
            on_bridge: false,
            cell_land_type: LandType::Clear.as_index(),
            submerged: false,
            is_ally: false,
            webbable: false,
        }
    }

    fn high_flying<'a>(target: TargetFacts<'a>) -> TargetFacts<'a> {
        match target {
            TargetFacts::Techno {
                obj,
                kind,
                on_bridge,
                cell_land_type,
                submerged,
                is_ally,
                webbable,
                ..
            } => TargetFacts::Techno {
                obj,
                kind,
                flight: TargetFlight::Supplied { high: true },
                on_bridge,
                cell_land_type,
                submerged,
                is_ally,
                webbable,
            },
            cell => cell,
        }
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
                    land_type: 0,
                    tile_in_water_set: false,
                    bridge_flag: false,
                    webbable: true,
                }),
                "terrain" => Some(TargetFacts::Terrain),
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
}
