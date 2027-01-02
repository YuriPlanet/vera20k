//! Lookups on a loaded `RuleSet`: object types, weapons, warheads and
//! projectiles by name or handle, costs, superweapons, particles, voxel
//! anims, prerequisites, the extension switches and the type counts.

use std::collections::HashMap;

use crate::rules::ares_prerequisites::GenericPrerequisite;
use crate::rules::object_type::{AircraftEdgeMode, ObjectCategory, ObjectType};
use crate::rules::particle_system_type::{ParticleSystemType, ParticleSystemTypeId};
use crate::rules::particle_type::{ParticleType, ParticleTypeId};
use crate::rules::prerequisite::{Prerequisite, PrerequisiteGroup};
use crate::rules::projectile_type::ProjectileType;
use crate::rules::ruleset::HouseCostFactorSource;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::voxel_anim_type::{VoxelAnimType, VoxelAnimTypeId};
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;

#[cfg(any(test, feature = "test-support"))]
use super::next_rule_set_serial;
use super::{
    HouseCostFactors, ProjectileHandle, ResolvedDebris, ResolvedWeapon, RuleSet, TypeHandle,
    TypeWeapons, WarheadHandle, WeaponHandle, WeaponParts, native_minutes_to_frames,
    upper_name_key,
};
#[cfg(any(test, feature = "test-support"))]
use super::{NAME_KEY_COPIES, TYPE_NAME_LOOKUPS};

impl RuleSet {
    /// Look up a game object by ID.
    /// Case-insensitive type-name lookup matching the original engine's
    /// find-or-allocate (stricmp-style) name resolution.
    ///
    /// Exact match first — O(1) and the normal path, since RA2 type IDs are
    /// consistently cased. Only on a case-mismatch miss does it scan for the
    /// unique case-insensitive match. Valid RA2 data never holds two names
    /// equal-ignoring-case (the original engine's case-insensitive find merges
    /// them), so the scan yields at most one hit and the result stays
    /// deterministic for lockstep.
    pub(super) fn lookup_ci<'a, T, S: std::hash::BuildHasher>(
        map: &'a HashMap<String, T, S>,
        id: &str,
    ) -> Option<&'a T> {
        map.get(id).or_else(|| {
            map.iter()
                .find_map(|(key, value)| key.eq_ignore_ascii_case(id).then_some(value))
        })
    }

    /// The C4 charge's fuse, `ftol(C4Delay * 900.0)`, which the plant starts
    /// the building's C4Timer with (`InfantryClass::Per_Cell_Process
    /// 0x0051A5E2..0x0051A608`). Under the process's chop control word retail
    /// `.03`, scanned through `float`, gives 26.
    pub fn c4_delay_frames(&self) -> i32 {
        native_minutes_to_frames(self.c4_delay)
    }

    /// The building's flash at a C4 plant, `ftol(C4Delay * 900.0 * 0.5)`
    /// (`0x0051A5B6..0x0051A5D0`): the 900.0 product stays on the x87 stack
    /// for the halving. Retail gives 13.
    pub fn c4_flash_frames(&self) -> i32 {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
        X87::ftol_i32_low_masked(X87::mul(
            X87::mul(
                X87::load_f64(NativeF64Bits::from_bits(self.c4_delay.to_bits())),
                X87::load_i32(900),
            ),
            X87::load_f64(NativeF64Bits::HALF),
        ))
    }

    /// Test builds only: how many times this thread has looked a type's
    /// record up by name ([`Self::object`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn type_name_lookups() -> u64 {
        TYPE_NAME_LOOKUPS.with(std::cell::Cell::get)
    }

    /// Test builds only: how many uppercase copies of a type name this
    /// thread has made to look one up ([`upper_name_key`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn name_key_copies() -> u64 {
        NAME_KEY_COPIES.with(std::cell::Cell::get)
    }

    /// Resolve a type name to its handle, case-insensitively (engine parity).
    pub fn type_handle(&self, id: &str) -> Option<TypeHandle> {
        self.object_index.get(&*upper_name_key(id)).copied()
    }

    /// TAction106's active6DF5D1 and FlashCameo115's6E4150 compare IDs with exact case,
    /// scanning TechnoType::Array A8EB04/countA8EB10 backwards. This has
    /// different semantics from broad `object()` and subtype lookup.
    ///
    /// The old ObjectType projection merges repeated IDs in one category.
    /// Native can construct those from >24-byte factory inputs. If the last
    /// native match is one of these unrepresentable identities, return None;
    /// never redirect the mutation to an earlier/global broad-lookup winner.
    pub fn native_techno_type_exact(&self, id: &str) -> Option<&ObjectType> {
        self.native_techno_type_order
            .iter()
            .rev()
            .find(|(_, stored_id, _)| stored_id == id)
            .and_then(|(_, _, handle)| *handle)
            .map(|handle| self.object_by_handle(handle))
    }

    /// Ares 3.0 TechnoTypeClass::Find (Ares.dll 10007EA0): unless the name is
    /// `none` or `<none>` (CCINIClass::IsBlank 10003950), the first type of
    /// the same TechnoType array whose ID matches ignoring ASCII case
    /// (`strcmpi`). An unrepresentable first match answers None, as above.
    pub fn ares_find_techno_type(&self, id: &str) -> Option<&ObjectType> {
        if crate::rules::ini_parser::is_native_none_type_name(id) {
            return None;
        }
        // The first slot of the ID, indexed once: trigger events ask this
        // every frame (VERA-only; the same answer as the scan).
        self.ares_techno_type_first
            .get(&*upper_name_key(id))
            .and_then(|&slot| self.native_techno_type_order[slot].2)
            .map(|handle| self.object_by_handle(handle))
    }

    /// This set's identity: nonzero and distinct from every other `RuleSet`
    /// built in the process. It reaches no result; caches of handles compare
    /// it to know whose handles they hold.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// This set as a distinct set: a test's copy of a shared retail load.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_fresh_serial(mut self) -> Self {
        self.serial = next_rule_set_serial();
        self.resolve_handles();
        self.rebuild_sound_names();
        self
    }

    /// Dereference a handle to its object. Handles only originate from this
    /// `RuleSet`, so the index is always in bounds.
    #[inline]
    pub fn object_by_handle(&self, handle: TypeHandle) -> &ObjectType {
        &self.object_list[handle.0 as usize]
    }

    /// Look up a game object by ID (case-insensitive, engine parity).
    pub fn object(&self, id: &str) -> Option<&ObjectType> {
        #[cfg(any(test, feature = "test-support"))]
        TYPE_NAME_LOOKUPS.with(|count| count.set(count.get() + 1));
        self.type_handle(id).map(|h| self.object_by_handle(h))
    }

    /// Test-only mutable view of one type, for fixtures that start from retail
    /// rules and enable a Phobos key without rewriting a whole INI layer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn object_mut_for_test(&mut self, id: &str) -> Option<&mut ObjectType> {
        let handle = self.type_handle(id)?;
        self.object_list.get_mut(handle.0 as usize)
    }

    /// Cameo10034E75/10034F3F and SPECIAL_PLACE10038EB9 use the same
    /// retained flag. Expose the fact without exporting mutable SWExt state.
    pub fn super_weapon_uses_ai_targeting(&self, id: &str) -> bool {
        if self.ares {
            self.super_weapon_target_policy(id)
                .is_some_and(|policy| policy.use_ai_targeting())
        } else if self.phobos {
            self.super_weapon(id)
                .is_some_and(|sw| sw.phobos_use_ai_targeting())
        } else {
            false
        }
    }

    /// The ordered SWTypeExt targeting fields of an Ares GenericWarhead or
    /// UnitDelivery type. Stock types keep their retail dispatch owners.
    pub fn super_weapon_target_policy(
        &self,
        id: &str,
    ) -> Option<crate::rules::superweapon_targeting::AresSuperWeaponTargetingState> {
        if !self.super_weapon(id)?.kind.has_ares_handler() {
            return None;
        }
        self.super_weapon_metadata(id)
            .map(|metadata| metadata.targeting())
    }

    /// `Type == Rules+0x498` (`[General] PrismType=`, `0x0044B2F8`). Ares
    /// asks the type's `PrismForwarding=` instead (`rules::ares_prism_forwarding`).
    pub fn is_prism_type(&self, object: &ObjectType) -> bool {
        self.general
            .prism_type
            .as_deref()
            .is_some_and(|prism_type| object.id.eq_ignore_ascii_case(prism_type))
    }

    /// The RocketStruct a Rocket owner of this type flies by and whether its
    /// Type is the CMisl type ([`MissileSpawnRules::rocket_block`]). A game
    /// Ares plays in takes a `Missile.Custom` AircraftType's own block first:
    /// hooks 0x6622E0 (Ares.dll 100610F0), 0x66305A (10060FA0), 0x6632F2
    /// (100610C0) and 0x6634F6 (10061090). That block's Type is the type
    /// itself, which Process's Boomer arms compare with CMislType.
    ///
    /// [`MissileSpawnRules::rocket_block`]: crate::rules::missile_spawn::MissileSpawnRules::rocket_block
    pub fn rocket_block(
        &self,
        type_name: &str,
    ) -> (&crate::rules::missile_spawn::MissileSpawnParams, bool) {
        if self.ares
            && let Some(block) = self
                .ares_missile(type_name)
                .and_then(|missile| missile.custom_block())
        {
            let cmisl = block
                .type_name
                .eq_ignore_ascii_case(&self.missile_spawn.cmisl.type_name);
            return (block, cmisl);
        }
        self.missile_spawn.rocket_block(type_name)
    }

    /// The puffs and impact weapon of a Rocket owner of this type. Ares
    /// reads them for every AircraftType (`Missile.TakeOffAnim`,
    /// `Missile.TrailerAnim`, `Missile.TrailerSeparation`, hooks 0x66238A,
    /// 0x662512, 0x6627E5 and 0x662D85; the weapons only for
    /// `Missile.Custom`, 0x663218).
    pub fn rocket_type_ext(
        &self,
        type_name: &str,
    ) -> crate::rules::missile_spawn::RocketTypeExt<'_> {
        if self.ares
            && let Some(missile) = self.ares_missile(type_name)
        {
            return crate::rules::missile_spawn::RocketTypeExt {
                takeoff_anim: missile.takeoff_anim(),
                trailer_anim: missile.trailer_anim(),
                trailer_separation: missile.trailer_separation(),
                weapons: [missile.weapon(false), missile.weapon(true)],
            };
        }
        crate::rules::missile_spawn::RocketTypeExt::STOCK
    }

    /// Frames a launched missile node of a `Spawns=` pool of this type waits
    /// before it expires its child, or `None` when the pool's nodes are not
    /// missiles. The node flag is set for the three Rules families
    /// (`0x006B6D60`, `0x006B78F8`) and the wait reads their frames
    /// (`0x006B7A72`); Ares adds a `Missile.Custom` type with its own
    /// PauseFrames + TiltFrames (SpawnManagerClass_CTOR_CustomMissile
    /// 10061320, Update_CustomMissile 100613A0, Update_CustomMissile2
    /// 100613C0).
    pub fn spawn_missile_wait_frames(&self, type_name: &str) -> Option<u32> {
        if self.ares
            && let Some(block) = self
                .ares_missile(type_name)
                .and_then(|missile| missile.custom_block())
        {
            return Some(block.tilt_frames.wrapping_add(block.pause_frames).max(0) as u32);
        }
        self.missile_spawn
            .family_of(type_name)
            .map(|family| self.missile_spawn.kamikaze_wait_frames(family))
    }

    fn ares_missile(
        &self,
        type_name: &str,
    ) -> Option<&crate::rules::ares_techno_type::CustomMissileRules> {
        self.object_in_category(ObjectCategory::Aircraft, type_name)?
            .techno_combat()
            .missile()
    }

    /// The effective Phobos edge mode for aircraft `id`: its own
    /// `SpawnFromEdge` / `RetreatToEdge`, else the matching `[General]` key.
    /// With Phobos off this is always `Owner`, the stock choice.
    pub fn aircraft_edge_mode(&self, id: &str, retreat: bool) -> AircraftEdgeMode {
        if !self.phobos() {
            return AircraftEdgeMode::Owner;
        }
        let global = if retreat {
            self.general.aircraft_retreat_to_edge
        } else {
            self.general.aircraft_spawn_from_edge
        };
        let per_type = self
            .object_in_category(ObjectCategory::Aircraft, id)
            .and_then(|object| {
                if retreat {
                    object.retreat_to_edge
                } else {
                    object.spawn_from_edge
                }
            });
        per_type.unwrap_or(global)
    }

    /// Resolve one name within a specific native TechnoType registry.
    /// Category plus case-insensitive ID is the stable analogue of the
    /// category-distinct pointer retained by native TaskForce entries.
    pub fn object_in_category(&self, category: ObjectCategory, id: &str) -> Option<&ObjectType> {
        self.type_handle_in_category(category, id)
            .map(|handle| self.object_by_handle(handle))
    }

    /// The handle of the object [`Self::object_in_category`] answers.
    pub fn type_handle_in_category(
        &self,
        category: ObjectCategory,
        id: &str,
    ) -> Option<TypeHandle> {
        self.object_category_index.get(category, id)
    }

    /// The computer's base defense candidates of a House's side
    /// (`HouseTypeClass+0xBC`): Allied for side 0, Soviet for 1, Third for any
    /// other (`0x00507BCA..0x00507BFA`).
    pub fn base_defense_types(&self, side_index: i32) -> &[String] {
        if (self.ares || side_index >= 3)
            && let Some(types) = self.side_base_defenses(side_index)
        {
            return types;
        }
        match side_index {
            0 => &self.allied_base_defense_types,
            1 => &self.soviet_base_defense_types,
            _ => &self.third_base_defense_types,
        }
    }

    /// The BuildingType at native array index `index` (`BuildingTypes[index]`,
    /// the index `ObjectType::base_plan_type_index` and BasePlan nodes hold).
    /// `None` for a negative index, one past the array, or a registered name
    /// without a section.
    pub fn building_type_at(&self, index: i32) -> Option<&ObjectType> {
        self.type_array_at(ObjectCategory::Building, index)
    }

    /// Resolve one scenario BasePlan token through the native BuildingType
    /// registry only, matching
    /// `BuildingTypeClass__FindIndexByName @ 0x0045E7B0` used by
    /// `FUN_0042EBE0`, and return its ordered index.
    pub fn building_type_index(&self, id: &str) -> Option<i32> {
        self.type_array_index(ObjectCategory::Building, id)
    }

    /// The ids of one native TechnoType array (`InfantryTypeClass::Array`
    /// `0xA8E34C`, `UnitTypeClass::Array` `0xA83CE4`, `AircraftTypeClass::
    /// Array` `0xA8B21C`, `BuildingTypeClass::Array` `0xA83C6C`), in index
    /// order: the registry's first spelling of each identity.
    pub fn type_array_ids(&self, category: ObjectCategory) -> &[String] {
        match category {
            ObjectCategory::Infantry => &self.infantry_ids,
            ObjectCategory::Vehicle => &self.vehicle_ids,
            ObjectCategory::Aircraft => &self.aircraft_ids,
            ObjectCategory::Building => &self.building_ids,
        }
    }

    /// The type at native array index `index` of `category`'s array; `None`
    /// for a negative index, one past the array, or a registered name
    /// without a section.
    pub fn type_array_at(&self, category: ObjectCategory, index: i32) -> Option<&ObjectType> {
        let id = self
            .type_array_ids(category)
            .get(usize::try_from(index).ok()?)?;
        self.object_in_category(category, id)
    }

    /// The native array index (`+0xDF8`) of `id` in `category`'s array.
    pub fn type_array_index(&self, category: ObjectCategory, id: &str) -> Option<i32> {
        self.type_array_indices.get(category, id)
    }

    /// Installed Ares Building Find10007E50, shared with BuiltAt's current-pass
    /// vector reader. Runtime upgrade queries use the current registered IDs,
    /// rejecting none/<none> before the first case-insensitive stored-ID hit.
    pub fn ares_find_building(&self, token: &str) -> Option<i32> {
        crate::rules::native_processing::ares_type_index_of_name(
            token,
            self.type_array_ids(ObjectCategory::Building)
                .iter()
                .map(String::as_str),
        )
        .map(|index| i32::try_from(index).expect("BuildingTypes exceeds native i32 index space"))
    }

    /// Resolve a TaskForce member through the exact native family order used
    /// by `gamemd.exe 0x004C4EF0`: Infantry, Unit, then Aircraft. BuildingType
    /// is never searched.
    pub fn task_force_member_object(&self, id: &str) -> Option<&ObjectType> {
        let key = upper_name_key(id);
        [
            ObjectCategory::Infantry,
            ObjectCategory::Vehicle,
            ObjectCategory::Aircraft,
        ]
        .into_iter()
        .find_map(|category| self.object_in_category(category, &key))
    }

    /// Resolve AITrigger token 6 through the exact native family order used
    /// by `gamemd.exe 0x0041F77D..0x0041F7E4`: Infantry, Unit, Aircraft,
    /// then Building.
    pub fn ai_trigger_object(&self, id: &str) -> Option<&ObjectType> {
        let key = upper_name_key(id);
        [
            ObjectCategory::Infantry,
            ObjectCategory::Vehicle,
            ObjectCategory::Aircraft,
            ObjectCategory::Building,
        ]
        .into_iter()
        .find_map(|category| self.object_in_category(category, &key))
    }

    /// First registered BuildingType whose merged ART `ToOverlay=` resolves to
    /// the requested overlay. Native stops on this first match even when that
    /// type is later rejected as `Unsellable=`.
    pub fn first_building_type_for_overlay(
        &self,
        overlay_id: crate::rules::overlay_types::OverlayId,
        overlays: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) -> Option<&ObjectType> {
        self.object_list.iter().find(|object| {
            object.category == crate::rules::object_type::ObjectCategory::Building
                && object
                    .to_overlay
                    .as_deref()
                    .and_then(|name| overlays.id_for_name(name))
                    == Some(overlay_id)
        })
    }

    /// TechnoType virtual `+0x84`, the cost a House pays for `object`.
    ///
    /// `TechnoTypeClass::Cost_Of @ 0x00711F00` (Infantry, Unit and Aircraft
    /// types) returns the type's virtual `+0xAC` cost ([`Self::type_cost`])
    /// for a null House; otherwise it stores the country factor
    /// (`0x0050BDF0`) and the FactoryPlant factor (`0x0050BEB0`) as floats
    /// and returns `ftol(cost * plant * country)` (`0x00711F35..0x00711F41`).
    /// The BuildingType override `0x0045EDD0` adjusts its actual cost
    /// (virtual `+0xAC` = `0x0045ED50`) the same way, adds the halved sum of
    /// both PadAircraft costs when it bundles them, and adds its FreeUnit's
    /// cost, clamping only that arm at zero (`0x0045EE47..0x0045EE50`).
    /// Native comparison: `tools/spatial_oracle/cost_of`.
    pub fn cost_of(&self, object: &ObjectType, house: Option<&HouseCostFactors>) -> i32 {
        self.cost_of_with(
            object,
            house.map(|factors| factors as &dyn HouseCostFactorSource),
        )
    }

    /// [`Self::cost_of`] with an object-aware factor source: a BuildingType
    /// override prices its bundled PadAircraft and FreeUnit through the
    /// source again, so each nested type gets its own restricted-plant
    /// factor (`0x0045EDD0` calls the nested type's `Cost_Of`).
    pub fn cost_of_with(
        &self,
        object: &ObjectType,
        house: Option<&dyn HouseCostFactorSource>,
    ) -> i32 {
        let cost = self.adjusted_cost(object, house);
        if object.category != ObjectCategory::Building {
            return cost;
        }
        let mut cost = cost;
        if let Some((first, second)) = self.bundled_pad_aircraft(object) {
            let pads = self
                .adjusted_cost(second, house)
                .wrapping_add(self.adjusted_cost(first, house));
            cost = cost.wrapping_add(pads / 2);
        }
        match object
            .free_unit
            .as_deref()
            .and_then(|name| self.object(name))
        {
            Some(free) => cost.wrapping_add(self.adjusted_cost(free, house)).max(0),
            None => cost,
        }
    }

    /// `0x00711F00` over the type's virtual `+0xAC` cost ([`Self::type_cost`]).
    fn adjusted_cost(&self, object: &ObjectType, house: Option<&dyn HouseCostFactorSource>) -> i32 {
        let cost = self.type_cost(object);
        let Some(factors) = house.map(|house| house.factors_for(object)) else {
            return cost;
        };
        // NPATCH (#2960): dolphins and squids are Organic VehicleTypes, and
        // an industrial plant no longer discounts them. Keep the country's
        // own Cost*Mult.
        let organic_vehicle =
            self.npatch_fixes() && object.category == ObjectCategory::Vehicle && object.organic;
        if organic_vehicle {
            factors.country_adjust(cost, object.factor_slot())
        } else if self.ares {
            factors.ares_adjust(
                cost,
                object.factor_slot(),
                object.ares_production().factory_plant_multiplier(),
            )
        } else {
            factors.adjust(cost, object.factor_slot())
        }
    }

    /// The two PadAircraft a BuildingType bundles into its price: with
    /// `SeparateAircraft=no`, when it is the first `Dock=` of the first
    /// PadAircraft (`0x0045ED63..0x0045ED7D`).
    fn bundled_pad_aircraft(&self, object: &ObjectType) -> Option<(&ObjectType, &ObjectType)> {
        if self.general.separate_aircraft {
            return None;
        }
        let [first_id, second_id, ..] = self.general.pad_aircraft_types.as_slice() else {
            return None;
        };
        let (first, second) = (self.object(first_id)?, self.object(second_id)?);
        first
            .dock
            .first()
            .is_some_and(|dock| dock.eq_ignore_ascii_case(&object.id))
            .then_some((first, second))
    }

    /// TechnoType virtual `+0xAC` (GetCost): `Cost=` (`0x00711EB0`), or a
    /// BuildingType's [`Self::building_actual_cost`] (`0x0045ED50`).
    pub fn type_cost(&self, object: &ObjectType) -> i32 {
        if object.category == ObjectCategory::Building {
            self.building_actual_cost(object)
        } else {
            object.cost
        }
    }

    /// BuildingType virtual `+0xAC` value. Wall sale invokes and discards it;
    /// receiver anger uses the same authority.
    pub fn building_actual_cost(&self, object: &ObjectType) -> i32 {
        let mut value = object.cost;
        if let Some((first, second)) = self.bundled_pad_aircraft(object) {
            value = value.wrapping_sub(first.cost.wrapping_add(second.cost) / 2);
        }
        if let Some(free_unit) = object.free_unit.as_deref() {
            value = value
                .wrapping_sub(self.object(free_unit).map_or(0, |free| free.cost))
                .max(0);
        }
        value
    }

    /// Look up a TerrainObjectType by section name, case-insensitive.
    /// Short names use a stack key instead of allocating a temporary string.
    pub fn terrain_object_type_case_insensitive(&self, name: &str) -> Option<&TerrainObjectType> {
        crate::util::native_string::with_ascii_uppercase(name, |key| {
            self.terrain_object_types.get(key)
        })
    }

    /// Incremental projection of the retained FindOrAllocate71E2A0 result.
    /// Existing types keep their bound assets; no global Rules/ART rebuild.
    pub(crate) fn install_map_terrain_type(&mut self, terrain: TerrainObjectType) {
        // This name-keyed projection covers distinct short stored IDs.
        // Repeated >24-byte inputs can allocate equal-ID native slots; their
        // separate per-slot identity remains outside this projection's scope.
        self.terrain_object_types
            .insert(terrain.name.to_ascii_uppercase(), terrain);
    }

    /// Look up a weapon by ID (case-insensitive, gamemd parity).
    pub fn weapon(&self, id: &str) -> Option<&WeaponType> {
        self.weapon_handle(id)
            .map(|handle| self.weapon_by_handle(handle))
    }

    /// The handle of the weapon [`Self::weapon`] answers for `id`.
    pub fn weapon_handle(&self, id: &str) -> Option<WeaponHandle> {
        Self::lookup_ci(&self.weapons, id).copied()
    }

    /// Weapon `id`'s position in this set's weapons, in the order the native
    /// Weapon family allocated them: the Weapon ID Wasm extension modules
    /// see (RFC 0001 appendix 8.1; provisional numbering).
    pub fn weapon_index(&self, id: &str) -> Option<u32> {
        self.weapon_handle(id).map(|handle| handle.0)
    }

    /// Weapon `id` as this set resolves it, for [`Self::resolved_weapon`].
    pub fn resolve_weapon(&self, id: &str) -> ResolvedWeapon {
        ResolvedWeapon {
            rules_serial: self.serial,
            handle: self.weapon_handle(id),
        }
    }

    /// The weapon at [`Self::weapon_index`] `index`.
    #[inline]
    pub fn weapon_at(&self, index: u32) -> Option<&WeaponType> {
        self.weapon_types.get(index as usize)
    }

    /// Warhead `id`'s position in this set's warheads, as
    /// [`Self::weapon_index`] numbers weapons.
    pub fn warhead_index(&self, id: &str) -> Option<u32> {
        self.warhead_handle(id).map(|handle| handle.0)
    }

    /// The warhead at [`Self::warhead_index`] `index`.
    #[inline]
    pub fn warhead_at(&self, index: u32) -> Option<&WarheadType> {
        self.warhead_types.get(index as usize)
    }

    /// Projectile `id`'s position in this set's projectiles (their handle
    /// order, which follows the weapons that name them): the Projectile ID
    /// Wasm extension modules see (RFC 0001 appendix 8.1; provisional).
    pub fn projectile_index(&self, id: &str) -> Option<u32> {
        self.projectile_handle(id).map(|handle| handle.0)
    }

    /// The projectile at [`Self::projectile_index`] `index`.
    #[inline]
    pub fn projectile_at(&self, index: u32) -> Option<&ProjectileType> {
        self.projectile_types.get(index as usize)
    }

    /// The weapon `handle` names in this set, which made it.
    #[inline]
    pub fn weapon_by_handle(&self, handle: WeaponHandle) -> &WeaponType {
        &self.weapon_types[handle.0 as usize]
    }

    /// [`Self::weapon`] of `id`, through `resolved` when this set resolved
    /// it from `id`; debug builds compare the handle with the name's.
    #[inline]
    pub fn resolved_weapon(&self, id: &str, resolved: ResolvedWeapon) -> Option<&WeaponType> {
        if resolved.rules_serial != self.serial {
            return self.weapon(id);
        }
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || resolved.handle == self.weapon_handle(id),
            "weapon {id:?} resolved to {:?}, unlike its name",
            resolved.handle
        );
        resolved.handle.map(|handle| self.weapon_by_handle(handle))
    }

    /// Resolve every type's weapon records against this set's weapons
    /// ([`TypeWeapons`]), every weapon's warhead and projectile
    /// ([`WeaponParts`]), and every type's and warhead's `DebrisTypes=`
    /// against its `[VoxelAnims]` ([`ResolvedDebris`]). Runs when the set
    /// is built, after the records' last writer
    /// (`RulesTypeReferences::apply_to` sets the occupy weapons, and the
    /// ordered Rules pass the warheads' debris), and when a copy takes its
    /// own serial.
    pub(super) fn resolve_handles(&mut self) {
        let resolve = |id: Option<&str>| id.and_then(|id| self.weapon_handle(id));
        let resolved: Vec<TypeWeapons> = self
            .object_list
            .iter()
            .map(|object| TypeWeapons {
                rules_serial: self.serial,
                base: object
                    .weapon_list
                    .iter()
                    .map(|slot| resolve(slot.as_deref()))
                    .collect(),
                elite: object
                    .elite_weapon_list
                    .iter()
                    .map(|slot| resolve(slot.as_deref()))
                    .collect(),
                occupy: [
                    resolve(object.occupy_weapon.as_deref()),
                    resolve(object.elite_occupy_weapon.as_deref()),
                ],
            })
            .collect();
        for (object, weapons) in self.object_list.iter_mut().zip(resolved) {
            object.project_resolved_weapons(weapons);
        }
        let parts: Vec<WeaponParts> = self
            .weapon_types
            .iter()
            .map(|weapon| WeaponParts {
                rules_serial: self.serial,
                warhead: weapon
                    .warhead
                    .as_deref()
                    .and_then(|id| self.warhead_handle(id)),
                projectile: weapon
                    .projectile
                    .as_deref()
                    .and_then(|id| self.projectile_handle(id)),
            })
            .collect();
        for (weapon, parts) in self.weapon_types.iter_mut().zip(parts) {
            weapon.project_parts(parts);
        }
        let object_debris: Vec<ResolvedDebris> = self
            .object_list
            .iter()
            .map(|object| self.resolve_debris(&object.debris_types))
            .collect();
        for (object, debris) in self.object_list.iter_mut().zip(object_debris) {
            object.project_resolved_debris(debris);
        }
        let warhead_debris: Vec<ResolvedDebris> = self
            .warhead_types
            .iter()
            .map(|warhead| self.resolve_debris(&warhead.debris_types))
            .collect();
        for (warhead, debris) in self.warhead_types.iter_mut().zip(warhead_debris) {
            warhead.project_resolved_debris(debris);
        }
        self.radiation_site_warhead = self.warhead_handle(&self.radiation.site_warhead);
        // Phobos `ValueableVector<AnimTypeClass*>` / `NullableVector` drop
        // every name `AnimTypeClass::Find` cannot resolve before the runtime
        // random pick. Resolve the five warp animation lists once against the
        // final `[Animations]` registry.
        let anim_type_names = self.anim_type_names.clone();
        let resolve_anim = |name: &String| {
            let upper = name.to_ascii_uppercase();
            anim_type_names.contains(&upper).then_some(upper)
        };
        for object in &mut self.object_list {
            for list in [
                &mut object.phobos_warp_out,
                &mut object.phobos_warp_in,
                &mut object.phobos_chronoshift_warp_out,
                &mut object.phobos_chronoshift_warp_in,
                &mut object.phobos_warp_away,
            ] {
                *list = list.iter().filter_map(resolve_anim).collect();
            }
        }
    }

    /// The warhead `[Radiation] RadSiteWarhead=` names, as
    /// [`Self::warhead`] answers for it, through the handle this set
    /// resolved; debug builds compare it with the name's.
    #[inline]
    pub fn radiation_site_warhead(&self) -> Option<&WarheadType> {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.radiation_site_warhead == self.warhead_handle(&self.radiation.site_warhead),
            "RadSiteWarhead resolved to {:?}, unlike its name {:?}",
            self.radiation_site_warhead,
            self.radiation.site_warhead
        );
        self.radiation_site_warhead
            .map(|handle| self.warhead_by_handle(handle))
    }

    /// `names`, a `DebrisTypes=` list, as this set resolves it.
    fn resolve_debris(&self, names: &[String]) -> ResolvedDebris {
        ResolvedDebris {
            rules_serial: self.serial,
            types: names
                .iter()
                .map(|name| self.voxel_anim_type_id_by_name(name))
                .collect(),
        }
    }

    /// `object`'s `DebrisTypes=` as `[VoxelAnims]` types, in list order,
    /// `None` for a name none has: the ids this set resolved when it holds
    /// `object`, else each name looked up.
    pub fn object_debris_types<'a>(
        &self,
        object: &'a ObjectType,
    ) -> std::borrow::Cow<'a, [Option<VoxelAnimTypeId>]> {
        self.debris_types(&object.debris_types, object.resolved_debris())
    }

    /// `warhead`'s `DebrisTypes=`, as [`Self::object_debris_types`] reads a
    /// type's.
    pub fn warhead_debris_types<'a>(
        &self,
        warhead: &'a WarheadType,
    ) -> std::borrow::Cow<'a, [Option<VoxelAnimTypeId>]> {
        self.debris_types(&warhead.debris_types, warhead.resolved_debris())
    }

    /// `names` through `resolved` when this set resolved it; debug builds
    /// compare the ids with the names'.
    fn debris_types<'a>(
        &self,
        names: &[String],
        resolved: &'a ResolvedDebris,
    ) -> std::borrow::Cow<'a, [Option<VoxelAnimTypeId>]> {
        if resolved.rules_serial != self.serial {
            return std::borrow::Cow::Owned(self.resolve_debris(names).types.into_vec());
        }
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || resolved.types == self.resolve_debris(names).types,
            "debris {names:?} resolved to {:?}, unlike their names",
            resolved.types
        );
        std::borrow::Cow::Borrowed(&resolved.types)
    }

    /// Number of WeaponType global88756C allocation slots, including refused
    /// ambiguous slots. Consumers must preserve these positions for Action42.
    pub fn weapon_array_len(&self) -> usize {
        self.weapon_array.len()
    }

    /// WeaponType global88756C's allocation index, used by Action42 at
    /// 6E2390. Negative/out-of-range indices and ambiguous truncated
    /// Weapon/Warhead names refuse admission rather than selecting an alias.
    pub fn weapon_by_array_index(&self, index: i32) -> Option<&WeaponType> {
        let (name, unambiguous) = self.weapon_array.get(usize::try_from(index).ok()?)?;
        unambiguous.then(|| self.weapon(name)).flatten()
    }

    /// Look up a warhead by ID (case-insensitive, gamemd parity).
    pub fn warhead(&self, id: &str) -> Option<&WarheadType> {
        self.warhead_handle(id)
            .map(|handle| self.warhead_by_handle(handle))
    }

    /// The handle of the warhead [`Self::warhead`] answers for `id`.
    pub fn warhead_handle(&self, id: &str) -> Option<WarheadHandle> {
        Self::lookup_ci(&self.warheads, id).copied()
    }

    /// The warhead `handle` names in this set, which made it.
    #[inline]
    pub fn warhead_by_handle(&self, handle: WarheadHandle) -> &WarheadType {
        &self.warhead_types[handle.0 as usize]
    }

    /// The warhead [`Self::warhead`] answers for `id`, to rewrite. Its
    /// handle stays the same, so the weapons' resolved parts stay current.
    pub fn warhead_mut(&mut self, id: &str) -> Option<&mut WarheadType> {
        let handle = self.warhead_handle(id)?;
        Some(&mut self.warhead_types[handle.0 as usize])
    }

    /// Handle of `weapon`'s `Warhead=`, using the pre-resolved handle when
    /// `weapon` belongs to this `RuleSet`.
    #[inline]
    pub fn weapon_warhead_handle(&self, weapon: &WeaponType) -> Option<WarheadHandle> {
        let parts = weapon.parts();
        if parts.rules_serial == self.serial {
            parts.warhead
        } else {
            weapon
                .warhead
                .as_deref()
                .and_then(|id| self.warhead_handle(id))
        }
    }

    /// [`Self::warhead`] of `weapon`'s `Warhead=`, through the handle this
    /// set resolved when it holds `weapon`; debug builds compare the handle
    /// with the name's.
    #[inline]
    pub fn weapon_warhead(&self, weapon: &WeaponType) -> Option<&WarheadType> {
        let parts = weapon.parts();
        if parts.rules_serial != self.serial {
            return weapon.warhead.as_deref().and_then(|id| self.warhead(id));
        }
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || parts.warhead
                    == weapon
                        .warhead
                        .as_deref()
                        .and_then(|id| self.warhead_handle(id)),
            "weapon {:?} resolved its warhead to {:?}, unlike its name",
            weapon.id,
            parts.warhead
        );
        parts.warhead.map(|handle| self.warhead_by_handle(handle))
    }
}

impl RuleSet {
    /// Look up a projectile by ID (case-insensitive, gamemd parity).
    pub fn projectile(&self, id: &str) -> Option<&ProjectileType> {
        self.projectile_handle(id)
            .map(|handle| self.projectile_by_handle(handle))
    }

    /// The handle of the projectile [`Self::projectile`] answers for `id`.
    pub fn projectile_handle(&self, id: &str) -> Option<ProjectileHandle> {
        Self::lookup_ci(&self.projectiles, id).copied()
    }

    /// The projectile `handle` names in this set, which made it.
    #[inline]
    pub fn projectile_by_handle(&self, handle: ProjectileHandle) -> &ProjectileType {
        &self.projectile_types[handle.0 as usize]
    }

    /// Phobos `BulletTypeExt::GetDefaultBulletType`: the rules' registered
    /// `<none>` projectile or the constructor-default projectile.
    pub fn default_projectile_type(&self) -> &ProjectileType {
        self.default_projectile
            .map(|handle| self.projectile_by_handle(handle))
            .unwrap_or(&self.default_projectile_fallback)
    }

    /// The projectile [`Self::projectile`] answers for `id`, to rewrite. Its
    /// handle stays the same, so the weapons' resolved parts stay current.
    pub fn projectile_mut(&mut self, id: &str) -> Option<&mut ProjectileType> {
        let handle = self.projectile_handle(id)?;
        Some(&mut self.projectile_types[handle.0 as usize])
    }

    /// [`Self::projectile`] of `weapon`'s `Projectile=`, through the handle
    /// this set resolved when it holds `weapon`; debug builds compare the
    /// handle with the name's.
    #[inline]
    pub fn weapon_projectile(&self, weapon: &WeaponType) -> Option<&ProjectileType> {
        let parts = weapon.parts();
        if parts.rules_serial != self.serial {
            return weapon
                .projectile
                .as_deref()
                .and_then(|id| self.projectile(id));
        }
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || parts.projectile
                    == weapon
                        .projectile
                        .as_deref()
                        .and_then(|id| self.projectile_handle(id)),
            "weapon {:?} resolved its projectile to {:?}, unlike its name",
            weapon.id,
            parts.projectile
        );
        parts
            .projectile
            .map(|handle| &self.projectile_types[handle.0 as usize])
    }

    /// Registered projectile types, including their retained animation references.
    pub fn projectiles_iter(&self) -> impl Iterator<Item = &ProjectileType> {
        self.projectiles
            .values()
            .map(|handle| &self.projectile_types[handle.0 as usize])
    }

    /// Every projectile with its ID, in the ID map's order.
    pub(super) fn projectile_entries(&self) -> impl Iterator<Item = (&String, &ProjectileType)> {
        self.projectiles
            .iter()
            .map(|(id, handle)| (id, &self.projectile_types[handle.0 as usize]))
    }

    /// Deterministic hash of the processed source INI this RuleSet was built from
    /// (RULESMD, optional LANGRULE, selected mode, then the map's rules-shaped
    /// pass). Stamped into
    /// diagnostic-log/snapshot headers so playback can detect a mismatched rules set —
    /// sensitive to scalar value overrides, not just the type-registry lists.
    pub fn source_ini_hash(&self) -> u64 {
        self.source_ini_hash
    }

    /// Whether Ares plays in this game: its Rules layers or map hold an Ares
    /// key, or the game ships `ares.mix` (`rules::ares_switch`). Sim and
    /// presentation read this one answer, in every build.
    #[inline]
    pub fn ares(&self) -> bool {
        self.ares
    }

    /// VERA: whether the player's Ares setting Off is what keeps Ares from
    /// playing in this game: its Rules layers or map hold a key that turns
    /// Ares on for a player set to Auto (`ares_switch::AresInputs::kept_off`).
    /// Their games are not the same game, which a refused network start says.
    pub fn ares_kept_off(&self) -> bool {
        self.ares_kept_off
    }

    /// Whether Phobos plays in this game: its Rules layers or map hold a key
    /// of a Phobos piece that runs in every build, or `[General] Phobos=yes`
    /// (`rules::phobos_switch`). Sim and presentation read this one answer.
    #[inline]
    pub fn phobos(&self) -> bool {
        self.phobos
    }

    /// Phobos `TurretShadow=`: this type's turret and barrel also draw a
    /// stencil shadow. The art key overrides `[AudioVisual] DrawTurretShadow=`,
    /// and neither applies without the Phobos switch. The atlas layer list and
    /// both draw paths read this one answer.
    pub fn phobos_turret_shadow(&self, type_id: &str) -> bool {
        if !self.phobos() {
            return false;
        }
        let art_id = self
            .object(type_id)
            .map(|object| object.image.as_str())
            .filter(|image| !image.is_empty())
            .unwrap_or(type_id);
        self.art()
            .get(art_id)
            .and_then(|entry| entry.phobos_turret_shadow)
            .unwrap_or(self.phobos_visuals.draw_turret_shadow)
    }

    /// Phobos' `[AITargetTypes]` lists, in key order. Empty unless the rules
    /// carry the section; the Phobos attack actions are their only readers.
    pub fn ai_target_types(&self) -> &[Vec<String>] {
        &self.ai_target_types
    }

    /// Test-only override for a fixture built from retail rules, where adding a
    /// Phobos key would mean rebuilding every layer. Production reads the
    /// switch from the rules instead.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_phobos_for_test(&mut self, on: bool) {
        self.phobos = on;
    }

    /// Whether Kratos plays in this game: its Rules, art, mode or map hold a
    /// key of a Kratos piece that runs in every build
    /// (`rules::kratos_switch`). Sim and presentation read this one answer.
    #[inline]
    pub fn kratos(&self) -> bool {
        self.kratos
    }

    /// Kratos DamageText `Awake`: `[AudioVisual] DamageText.Hidden=yes`
    /// (or its `DamageText.0.` layer) disables the whole display component.
    #[inline]
    pub fn kratos_damage_text_disabled(&self) -> bool {
        self.kratos_damage_text_disabled
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn kratos_damage_text_default(&self) -> &crate::rules::kratos_damage_text::DamageTextData {
        &self.kratos_damage_text_default
    }

    /// Kratos `[CombatDamage] AllowAIAttackFriendlies=`: whether a computer
    /// house's `TechnoClass::AI_Update` allied-target drop is skipped. False
    /// without the per-game Kratos switch, including under the Off setting.
    #[inline]
    pub fn allows_ai_attack_friendlies(&self) -> bool {
        self.kratos_ai_attack_friendlies
            .allows_ai_attack_friendlies(self.kratos())
    }

    /// Kratos `[CombatDamage] AllowUnitAsBaseNormal=`: whether ordinary
    /// non-building units may lend base space. False without Kratos.
    #[inline]
    pub fn allows_unit_as_base_normal(&self) -> bool {
        self.kratos_base_normal.allows_unit(self.kratos())
    }

    /// Kratos `[CombatDamage] AllowJumpjetAsBaseNormal=`: whether jumpjet
    /// units may lend base space even while moving. False without Kratos.
    #[inline]
    pub fn allows_jumpjet_as_base_normal(&self) -> bool {
        self.kratos_base_normal.allows_jumpjet(self.kratos())
    }

    /// Kratos `[CombatDamage] AllowStandAsBaseNormal=`: whether Kratos Stand
    /// objects may lend base space. False without Kratos; VERA has no Stand
    /// owner yet, so this key is parsed/hashed but admits no providers.
    #[inline]
    pub fn allows_stand_as_base_normal(&self) -> bool {
        self.kratos_base_normal.allows_stand(self.kratos())
    }

    /// Whether the Kratos mobile-base scans can produce providers at all:
    /// a global unit/jumpjet switch is on and some non-building type actually
    /// enables `BaseNormal`.
    #[inline]
    pub fn has_mobile_base_normal(&self) -> bool {
        self.kratos_base_normal
            .allows_mobile_build_area(self.kratos())
            && self
                .object_list
                .iter()
                .any(|object| object.category != ObjectCategory::Building && object.base_normal)
    }

    /// Whether NPatch plays in this game: its Rules layers or map hold a key
    /// of an NPatch piece that runs in every build
    /// (`rules::npatch_switch`). Sim and presentation read this one answer.
    #[inline]
    pub fn npatch(&self) -> bool {
        self.npatch
    }

    /// Whether NPatch's bug-fix chains apply. Separate from [`Self::npatch`]
    /// so an individual NPatch feature key enables only its own feature; the
    /// fixes need the explicit `[General] NPatch=yes` master switch.
    #[inline]
    pub fn npatch_fixes(&self) -> bool {
        self.npatch_fixes
    }

    /// VERA: whether this game fixes the original engine's gameplay bugs
    /// (`[General] FixOriginalBugs=yes`, which the Fix Original Gameplay Bugs
    /// option composes into the scenario root with its rules data fixes;
    /// docs/en/original-bug-fixes.md). Each fixed chain asks its own
    /// predicate below, which also says how Ares and NPatch's fixes of the
    /// same bug take part, so no fix applies twice.
    #[inline]
    pub fn fixes_original_bugs(&self) -> bool {
        self.general.fix_original_bugs
    }

    /// Whether `ObjectClass::DistanceSquaredXY_To_Object @ 0x005F6500` and
    /// its coordinate twin square in 64 bits and clamp, as Ares hooks them
    /// (`util::native_coord::squared_xy_distance`): when Ares plays, or under
    /// [`Self::fixes_original_bugs`]. Natively the 32-bit sum wraps past
    /// about 128 cells on a diagonal, so a harvester takes a far refinery
    /// for the nearest and a team recruits a far member.
    #[inline]
    pub fn squares_distance_wide(&self) -> bool {
        self.ares || self.fixes_original_bugs()
    }

    /// Whether a NULL `Assign_Target` (`0x006FCF5B`) keeps a mid-burst
    /// index, as NPATCH (issue #2945) does, so cancelling a burst cannot
    /// skip the weapon's reload: under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. A game whose Rules were read the Ares
    /// way keeps every index anyway (`Ares 0x6FCF53`), which wins
    /// (`concrete_effects::represented_assign_target_admitted`).
    #[inline]
    pub fn keeps_interrupted_burst(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether ARCHIVE (`EventClass::Execute @ 0x004C6DAA`, event 0x1E)
    /// leaves a building being sold without an archive, as Ares's
    /// `Networking_RespondToEvent_Selling` (hook `0x4C6DDB`) does: when Ares
    /// plays, or under [`Self::fixes_original_bugs`]. Natively a Construction
    /// Yard sold and then undeployed is both sold and turned back into an
    /// MCV.
    #[inline]
    pub fn refuses_selling_archive(&self) -> bool {
        self.ares || self.fixes_original_bugs()
    }

    /// Whether an aircraft's follow-up shot (`AircraftClass::Mission_Attack`
    /// state 5, `0x004186B6`) charges its round as state 4's release does
    /// (`0x0041840E`), so state 1's entry spends it: under
    /// [`Self::fixes_original_bugs`] alone, as neither Ares nor NPatch fixes
    /// it. Natively the shot is free (aircraft `DecreaseAmmo @ 0x0041B900`
    /// is a bare RET), so an aircraft that does not strafe, whose state-4
    /// check sees its target out of range and whose state-5 check one frame
    /// later sees it in range, fires twice on `Ammo=1`, the "double shot".
    #[inline]
    pub fn charges_follow_up_aircraft_shot(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether a Hover Foot's XY step (`HoverLocomotionClass::Process`,
    /// `0x00514746..0x00514973`) first asks Unit `Can_Enter_Cell`
    /// (`0x0073F0A0`) of a cell other than its own and its path head's, and
    /// stays out of one that a wall, the terrain, a building or the map
    /// refuses with no Unit or Infantry in it: under
    /// [`Self::fixes_original_bugs`] alone, as neither Ares nor NPatch fixes
    /// it. Natively the step moves along the steering facing and only
    /// Marks the new cell, while only the path head was asked
    /// (`ProcessMovement @ 0x00514F70`), so a hovercraft coasting on a
    /// sharp turn (SpeedUpdate `0x00515ED0` asks for no speed past 45
    /// degrees and brakes by `1 / (HoverBrake * 900)` a frame) slides into a
    /// wall cell, and orders that keep reversing it carry it through.
    #[inline]
    pub fn blocks_hover_slide_into_impassable(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether a refinery rechecks a vehicle's eligibility on DOCKING
    /// (0x0043C7F6), including orders copied from a miner's planning path.
    #[inline]
    pub fn checks_refinery_docking(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// With [`Self::fixes_original_bugs`], an unsuccessful pass lets the
    /// plane look for open ground nearby. The original keeps trying the same
    /// target even when soldiers or vehicles fill every landing cell within
    /// `ParadropRadius=`.
    #[inline]
    pub fn paradrops_beside_crowd(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether a computer house on Original AI also takes VERA AI's two
    /// no-ore fixes (`sim::miner::no_ore_rescan::takes_no_ore_fixes`):
    /// under [`Self::fixes_original_bugs`] alone. Natively a new harvester's
    /// scan while its war factory still holds it (radio contact 0, whose
    /// `WeaponsFactory=` arm `0x00742D46` only queues the ore it found)
    /// latches the house's no-ore flag at `0x0073E911` (`House+0x242`; RA2
    /// `+0x189`), and nothing clears that flag, which `AI_Choose_Unit`'s
    /// harvester branch and `Mission_Guard`'s AI arm (`0x00740922`) read as
    /// "no ore in reach" for the rest of the match.
    #[inline]
    pub fn fixes_original_ai_no_ore_latch(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether gamemd's enemy search (`HouseClass::AI_Building_Strategy`,
    /// `0x004FD538..0x004FD71E`) reads each candidate's centre at
    /// `0x004FD63A`, `0x004FD649` and `0x004FD651`, as its distance compare
    /// (`0x004FD6A5..0x004FD6FC`) and game.exe's same search (`0x004E8990`)
    /// mean, and the search in both games passes the house's allies, for
    /// every computer house: under [`Self::fixes_original_bugs`] alone.
    /// Natively the three reads take the searching house's own centre (`EBX`
    /// for the candidate's `ESI`), so every distance is zero and the first
    /// house in HouseClass::Array that is not the house, not passive and not
    /// defeated takes the anger point. The search runs only while the house
    /// has no enemy (`+0x5600 == -1`), and UpdateAngerNodes (`0x00504790`,
    /// game.exe `0x004EEBA0`) never makes an ally the enemy, so an ally's
    /// point leaves the house without one.
    #[inline]
    pub fn fixes_original_ai_enemy_search(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether a building hit by its own house or by a house its owner counts
    /// an ally leaves out the base-attack record (`House+0x54D8` and
    /// `+0x54DC`) and RespondToBaseAttack, for every house: under
    /// [`Self::fixes_original_bugs`] alone. Natively
    /// `BuildingClass::ReceiveDamage @ 0x00442230` writes the record for any
    /// attacker (`0x0044229C`, `0x004422B4`) before RespondToBaseAttack
    /// (`0x00708080`) refuses an allied one at its first gate
    /// (`0x007080DF..0x007080ED`), so a house's own splash on its own base
    /// puts its AI in the base-attacked state, holds back rebuilds for
    /// `AIRestrictReplaceTime=` and meets an Ares AI superweapon's
    /// `attacked` constraint. Only the computer AI reads the record.
    #[inline]
    pub fn fixes_original_ai_friendly_base_attack(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether a computer house short of power asks the prerequisite helper
    /// about its advanced plant (`NodAdvancedPower=`) with the types of its
    /// buildings, for every computer house: under
    /// [`Self::fixes_original_bugs`] alone. Natively `AI_Choose_Building`
    /// hands `0x00505360` the house's BuildingClass objects
    /// (`0x004FE7A7..0x004FE83F`, `House+0x6C`; RA2 `0x004E99E4..0x004E9A79`
    /// into `0x004EF740`) where the helper compares BuildingTypes, so a
    /// prerequisite never matches and every house in a game whose Rules are
    /// not read the Ares way splices `NodRegularPower=` while the advanced
    /// plant has one: a Soviet computer never plans a Nuclear Reactor.
    #[inline]
    pub fn fixes_original_ai_advanced_power(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether a computer house's unit already attacking an object refuses
    /// to retaliate against an attacker whose threat score equals the
    /// target's: when Phobos plays, or under [`Self::fixes_original_bugs`].
    /// Natively retaliation refuses only a lower score, so a unit fired on by
    /// several equal attackers turns on each one that hits it, while the
    /// threat scan keeps its pick on a strictly greater score only.
    #[inline]
    pub fn retaliation_keeps_equal_threat_target(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether a Prism Tower under construction or being sold (body state 0,
    /// `Building+534`) supplies no support beam, as NPatch's fix (issue
    /// #2978): under NPatch's fixes or [`Self::fixes_original_bugs`].
    /// Natively the supporter walk (`0x0044B357..0x0044B4BD`) never asks the
    /// body state, though the firing path does.
    #[inline]
    pub fn prism_support_skips_unfinished_tower(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a magnetic wave (type 3) decays once its held target leaves
    /// its owner's weapon 0 `Range=`, as NPatch's fix (issue #2986): under
    /// NPatch's fixes, or under [`Self::fixes_original_bugs`] where Ares does
    /// not play. Natively `WaveClass::Update_Wave @ 0x00762AF0` skips type 3
    /// in the tracking decay, so a Magnetron's beam follows at any distance.
    /// Ares's `WaveClass_Update_Beam` (hook `0x762B62`) bounds it by
    /// IsCloseEnough instead, which an Ares game keeps.
    #[inline]
    pub fn bounds_magnetic_wave_tracking(&self) -> bool {
        self.npatch_fixes() || (self.fixes_original_bugs() && !self.ares)
    }

    /// Recheck a factory's production queue on temporal freeze and release.
    /// Ares already does this. The optional gameplay fixes reuse that same
    /// queue update without enabling any other Ares rules.
    #[inline]
    pub fn refreshes_temporal_factories(&self) -> bool {
        self.ares_form() || self.fixes_original_bugs()
    }

    /// Whether a temporal erase pays the attacker only Record_The_Kill's
    /// alliance-gated award, as NPatch's fix (issue #2942): under NPatch's
    /// fixes or [`Self::fixes_original_bugs`]. Natively the Update's
    /// `VeterancyStruct::Add` (`0x0071A917..0x0071A978`, no alliance test)
    /// pays as well, so an ally's victim pays and an enemy's pays twice.
    /// A game whose Rules are read the Ares way keeps Ares's replacement of
    /// the block (`TemporalClass_Update_Erase`, `1004BBC0`, hook `0x71A917`).
    #[inline]
    pub fn pays_temporal_erase_once(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a garrison kill pays the occupant who fired, as NPatch's fix
    /// (issue #2982): under NPatch's fixes or [`Self::fixes_original_bugs`].
    /// Natively FireAt advances the fire index (`0x006FF031`) before the
    /// bullet kills, and Record_The_Kill's branch 4 (`0x00702F98`) pays the
    /// next occupant in line.
    #[inline]
    pub fn credits_garrison_shooter(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a crash-latched Techno neither fires nor is fired at, as
    /// NPatch's fix (issue #2963): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively GetFireError's T19
    /// (`0x006FC2D2`) tests only the falling byte, so a Rocketeer going down
    /// still fires and is aimed at until impact.
    #[inline]
    pub fn refuses_crashing_techno(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a projectile whose low aircraft target dies or expires while
    /// it is not in the air loses the target, as NPatch's fix (issue #2951):
    /// under NPatch's fixes or [`Self::fixes_original_bugs`]. Natively
    /// PointerExpired (`0x00468517`) substitutes the cell under it, so
    /// anti-air fire that downs a landing aircraft flies into its airbase.
    #[inline]
    pub fn drops_expired_low_aircraft_target(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a host whose dead squid's link expires leaves its paralysis,
    /// as NPatch's fix (issue #2959): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively
    /// `FootClass::PointerExpired` (`0x004D998C..0x004D99A4`) clears only the
    /// link, so a ship held by a squid whose owner was defeated stays
    /// paralysed for good.
    #[inline]
    pub fn ends_paralysis_with_dead_squid(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a Magnetron lets go of what it holds on Stop and when its
    /// wave decays, as NPatch's fix (issue #2962): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively the IDLE event clears only
    /// radio, destination and target (`0x004C75F8`), and a decaying wave
    /// releases nothing, so the victim stays aloft with no beam.
    #[inline]
    pub fn releases_lift_without_beam(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a Magnetron's target alone keeps its victim aloft: any other
    /// target, or none, drops the victim at once (Phobos hook `0x6FCF3E`),
    /// and going idle no longer does (`0x007389B1`), as Phobos has it and as
    /// its vanilla fix "Locomotor warhead won't stop working when firer
    /// (except for vehicle) stop firing" repairs when Phobos plays or under
    /// [`Self::fixes_original_bugs`]. Natively only the idle entry, a
    /// destination or the next lifting shot lets go, so a non-vehicle firer
    /// that stops firing leaves its victim hanging.
    #[inline]
    pub fn releases_lift_with_target(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether a Magnetron's lift at `FootClass::ImbueLocomotor` clears the
    /// target's unload latch, drops its cell mark and clears `OnBridge`, as
    /// Phobos's hook `0x710352` fixes it: when Phobos plays, or under
    /// [`Self::fixes_original_bugs`]. Natively a harvester lifted while
    /// unloading never unloads again, and a hover unit lifted off a high
    /// bridge keeps `OnBridge` and its old cell mark, so it cannot be
    /// selected or targeted.
    #[inline]
    pub fn clears_lifted_target_state(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether a `Crashable=` unit killed while a Magnetron holds it leaves
    /// the lift (`+0x6AD`) so its Jumpjet brings it down to crash, as
    /// Phobos's hook `0x737D57` fixes it: when Phobos plays, or under
    /// [`Self::fixes_original_bugs`]. Natively it keeps the latch and lands
    /// with Health 0 without a crash.
    #[inline]
    pub fn releases_lift_on_crashable_death(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether a surface ship killed off the water surface explodes instead
    /// of sinking, as Phobos's hook `0x737E2A` fixes it: when Phobos plays,
    /// or under [`Self::fixes_original_bugs`]. Phobos tests `OnBridge`, then
    /// for a Hover locomotor whether a locomotor warhead holds it
    /// (`IsAttackedByLocomotor`, which VERA carries as `lift().swap_active()`)
    /// and otherwise `GetHeight() > 0`.
    #[inline]
    pub fn explodes_ship_above_surface(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether weapon selection checks the secondary slot's `IsLocomotor=`
    /// warhead against a building or a vehicle installed in a tank bunker, as
    /// Phobos's hook `0x6F3528` fixes it: when Phobos plays, or under
    /// [`Self::fixes_original_bugs`]. Natively only a primary `IsLocomotor=`
    /// warhead against a building switches to the secondary, a secondary
    /// `IsLocomotor=` weapon still fires at a building, and a bunker target
    /// is never swapped.
    #[inline]
    pub fn selects_locomotor_weapon_pair(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether a unit a Magnetron lifts flies as an unpowered object, as
    /// NPatch's fix (issue #2956): its own `Speed=` instead of
    /// `JumpjetSpeed=` (`0x0054AD5C`), no move sounds (`FootClass::AI @
    /// 0x004DA530`, which also skips that tail's Main random draw at
    /// `0x004DAACB`) and no crash voice or sound when dropped: under NPatch's
    /// fixes or [`Self::fixes_original_bugs`].
    #[inline]
    pub fn lifts_magnetron_victim_unpowered(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether radiation leaves an infantryman already at Health 0 alone, as
    /// NPatch's fix (issue #2950): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively Foot radiation
    /// (`0x004DA554..0x004DA635`) has no Health gate and ReceiveDamage
    /// reports Dead again (`0x0070202E`), so the corpse dies twice.
    #[inline]
    pub fn spares_dead_infantry_from_radiation(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a wave follows FireAt's weapon index rather than slot 0, as
    /// NPatch's fix (issue #2944): its geometry's `GetFLH`
    /// (`0x00762AF0`, `0x00762CA9`), the sonic cell damage's weapon
    /// (`WaveClass::DamageArea`, `0x0075F395`) and the radiation beam's
    /// anchor (`0x006FD620`): under NPatch's fixes, or under
    /// [`Self::fixes_original_bugs`] where Ares does not play. Natively a
    /// secondary wave weapon (`TELE`'s `MagneShake`, the IFV's
    /// `Weapon10/11`) draws and damages as the primary. Ares reads its own
    /// wave slot (hooks `0x762B62`, `0x75F38F`, `0x6FD64A`), which an Ares
    /// game keeps.
    #[inline]
    pub fn waves_follow_emitting_weapon(&self) -> bool {
        self.npatch_fixes() || (self.fixes_original_bugs() && !self.ares)
    }

    /// Whether a Chronosphere warp chosen before its Chronosphere was held
    /// (low power, no provider: `IsSuspended`) is refused at the click, as
    /// NPatch's fix (issue #2936): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively `Fire_SW @ 0x004FAE50`
    /// launches it through ClickFire's PostClick exemption
    /// (`0x006CB933..0x006CB95F`) and only then restarts the held
    /// Chronosphere's countdown (`0x004FAEA6..0x004FAEC1`).
    #[inline]
    pub fn refuses_warp_of_held_chronosphere(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether the MCV of a refused yard repack is deleted with the yard, as
    /// NPatch's fix (issue #2965): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively it stays in limbo,
    /// unreachable, and its tracking count (`Add_Tracking @ 0x004FF700`)
    /// feeds ShortGame's BaseUnit sum (`0x004F8E92..0x004F8F77`), so its
    /// house can never be defeated. The native refund of the sale stays: it
    /// is the original's own fallback for a refused Put. Ares's forced Put
    /// with no refund (`1005C5D0`, hook `0x449FF8`) is Ares's alone, since
    /// it puts the MCV on a cell the original refuses.
    #[inline]
    pub fn deletes_refused_repack_unit(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a unit that deploys into a building (`DeploysInto=`) or a
    /// building that undeploys into a unit (`UndeploysInto=`) keeps its
    /// share of Strength rounded to the nearest point
    /// ([`crate::sim::conversion_health::rounded_health`]): when Phobos plays,
    /// or under [`Self::fixes_original_bugs`]. Natively deploy and undeploy
    /// scale health by the ratio of Strengths and truncate, so a damaged MCV,
    /// Slave Miner or Construction Yard loses a point at nearly every
    /// conversion.
    #[inline]
    pub fn rounds_deploy_health(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether a shot-down Fly wreck whose cell lies outside the map's
    /// `Size=` diamond meets its impact at once: when Phobos plays, or under
    /// [`Self::fixes_original_bugs`]. Natively a crashing aircraft drops only
    /// over in-bounds cells, so a wreck past the map's edge never reaches the
    /// ground and stays counted toward its house's aircraft build limit. With
    /// this fix, a wreck outside the map meets its impact at once, also one
    /// that would have drifted back over the map or been quietly removed at
    /// the map edge. A map with no `Size=` (a headless fixture) is left alone.
    #[inline]
    pub fn lands_off_map_fly_wreck(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether a naval factory's rally point accepts only a water cell, as
    /// NPatch's fix (issue #2953): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively `SetRallyPoint @
    /// 0x00443860` resolves the click in the Amphibious zone, so a land cell
    /// is accepted and the ships beach on their way.
    #[inline]
    pub fn refuses_naval_rally_on_land(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a war factory still under construction (`Building+534` is 0)
    /// holds its finished vehicle, as NPatch's fix (issue #2954): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`].
    /// Natively `Exit_Object @ 0x00443C60` lets it out into the factory's own
    /// footprint, where it is stuck.
    #[inline]
    pub fn holds_unfinished_war_factory_exit(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a garrison ordered out with no free cell around its building
    /// stays inside, as NPatch's fix (issue #2967): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively
    /// the no-exit branch (`0x00458180`) calls `KillOccupants(NULL)`: the
    /// occupants vanish with no kill record.
    #[inline]
    pub fn keeps_garrison_without_exit(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether an `IsLocomotor=` detonation (the Magnetron's beam) refuses a
    /// unit installed in a Tank Bunker as it refuses one still in its war
    /// factory: when Phobos plays, or under [`Self::fixes_original_bugs`].
    /// Natively target assignment redirects to the bunker, but the beam's
    /// detonation refuses only a vehicle still in its war factory, so a
    /// Magnetron already aiming at a tank before it drove in lifts it out
    /// while keeping its bunker link. With this fix, a Magnetron still aiming
    /// at the bunkered tank keeps firing to no effect.
    #[inline]
    pub fn refuses_lift_from_bunker(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether the slaves of a destroyed Slave Miner pass to the house the game
    /// credits with the kill when no attacking object is left to name it:
    /// under [`Self::fixes_original_bugs`] alone, as neither Ares, NPatch nor
    /// Phobos fixes it. Natively FreeSlaves (`0x006B0AE0`) takes a killer and
    /// a house, but the death arm (`0x0070205C..0x00702065`) passes no house
    /// though the hit may name one (a Lightning Storm's its owner; a Psychic
    /// Dominator's its own only by [`Self::books_dominator_kills_to_owner`]),
    /// and neither removal of a dropped vehicle's landing calls it at all: the
    /// cell it crushes (`0x0054CD6E`) and the dropped vehicle itself
    /// (`0x00746381`) leave it to the Techno destructor, which knows no
    /// killer. The slaves then go to the Civilian house.
    #[inline]
    pub fn credits_freed_slaves(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether an ordinary capture of a mind-controlled building ends the
    /// controller's link, as NPatch's fix (issue #2969): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively
    /// `TechnoClass::ChangeOwner @ 0x007017A0` clears only `+0x2E0`, so the
    /// old controller keeps its ring and its control count.
    #[inline]
    pub fn capture_dissolves_mind_control(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a mind-controlled captive keeps the orders its change of owner
    /// leaves it, an attack-move included, as Phobos has it: its Capture
    /// (hook `0x471D40`) has no order reset (`0x00471EA5`).
    #[inline]
    pub fn captive_keeps_orders(&self) -> bool {
        self.phobos
    }

    /// Whether a captured building stops being others' attack target and
    /// refuses an ally's fresh C4, as NPatch's fix (issue #2973): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`].
    /// Natively ChangeOwner resets only the captured object's own orders
    /// (`0x00448CEF`), so a Tanya keeps attacking a building her house now
    /// owns or shares with an ally.
    #[inline]
    pub fn capture_clears_stale_targets(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether an attacker looking for a firing cell reads its own zone on the
    /// bridge deck when the cell it is entering is the first one of a bridge:
    /// under [`Self::fixes_original_bugs`] alone, as neither Ares, NPatch nor
    /// Phobos fixes it. Natively `Approach_Target @ 0x004D5690` passes its
    /// OnBridge byte to the zone lookup of its candidate cells
    /// (`0x004D63D0`, `0x004D669E`) but asks Is_Moving_Onto_Bridge
    /// (`0x004D6833`, `0x004D69A8`) for the rest of the search. While the
    /// body is still on the bank that byte is false, so the zone is the one
    /// of the river bed below the deck, every candidate fails and the unit
    /// drops its target.
    #[inline]
    pub fn approach_reads_bridge_ahead(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether every wall cell that a blast, a crusher or a sonic wave
    /// destroys runs the cell-target detach sweep
    /// (`Simulation::stop_all_targeting_target`): when Phobos plays, or under
    /// [`Self::fixes_original_bugs`]. Natively only area damage sweeps its own
    /// spread cells, so a wall cleared by a neighbour's collapse, a crusher or
    /// a sonic wave leaves units force-firing at the empty ground. Area
    /// damage's own sweep stays so vanishing non-wall overlays are covered too.
    #[inline]
    pub fn detaches_destroyed_wall_targets(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// `[CombatDamage] AdjacentWallDamage=` — the damage a destroyed wall
    /// passes to its four linked neighbours. Phobos hooks the native
    /// `push 200` at `0x00480EA8` (`CellClass::DestroyOverlay`), so a stock
    /// game keeps 200 whatever the key says.
    #[inline]
    pub fn adjacent_wall_damage(&self) -> i32 {
        if self.phobos() {
            self.combat_damage.adjacent_wall_damage
        } else {
            200
        }
    }

    /// Whether Stop leaves an aircraft its pad: an aircraft on Sleep, Guard
    /// or Enter whose dock is its first radio contact keeps that contact. One
    /// still coming down onto the pad on Enter loses it anyway, as the stop
    /// move sends the pad `OVER_OUT`, and asks again and lands as natively;
    /// under [`Self::phobos_stop`] a spent one keeps it.
    /// Active when Phobos plays, or under [`Self::fixes_original_bugs`].
    /// Natively Stop breaks every radio contact, so a landed aircraft loses
    /// its pad while staying on it and another aircraft can land on top of it.
    #[inline]
    pub fn stop_keeps_aircraft_pad(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether Stop ends an attack-move and a guarded post, sends an
    /// aircraft home at once and halts a Jumpjet ahead of itself, as Phobos
    /// has it (hook `0x4C75DA`). Its pad fix is
    /// [`Self::stop_keeps_aircraft_pad`].
    #[inline]
    pub fn phobos_stop(&self) -> bool {
        self.phobos
    }

    /// Whether a built Psychic Sensor stamps its detection circles and its
    /// removal takes back exactly those, as NPatch's fix (issue #2972):
    /// under NPatch's fixes, or under [`Self::fixes_original_bugs`] where
    /// the game does not take Ares's form ([`Self::ares_form`]). Natively
    /// `AddSensorArrayAt @ 0x00455820` refuses the Construction mission the
    /// build still holds, so nothing is stamped, while removal re-reads the
    /// owner and radius and takes away what was never added. Ares's form
    /// counts `SensorArray=` activations instead
    /// (`BuildingClass_SensorArrayActivate`, hook `0x455828`), which such a
    /// game keeps; there `DetectDisguise=` keeps the native path, so its
    /// half of the bug stays.
    #[inline]
    pub fn stamps_built_sensor_array(&self) -> bool {
        self.npatch_fixes() || (self.fixes_original_bugs() && !self.reads_ares_way)
    }

    /// Whether Secret Labs draw their technologies without repeats and keep
    /// granting when they outnumber them, as NPatch's fix (issue #2933): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`].
    /// Natively `0x0068C112..0x0068C1B5` indexes the original arrays by the
    /// drawn position, so labs repeat a technology, and more labs than
    /// technologies grant nothing.
    #[inline]
    pub fn draws_secret_lab_types_fairly(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether the Guard key's harvester arm asks that the issuing house
    /// controls the harvester, as NPatch's fix (issue #2955): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`].
    /// Natively `0x00730D60`'s harvester arm has no owner test, so a foreign
    /// harvester in the selection is put on Area Guard and stalls.
    #[inline]
    pub fn guard_key_asks_miner_owner(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a Psychic Dominator strike books its kills to the Dominator's
    /// owner, as NPatch's fix (issue #2938): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively it passes
    /// the Lightning Storm's house slot (`0x00A9FACC`), empty without a
    /// storm, so its kills reach no score.
    #[inline]
    pub fn books_dominator_kills_to_owner(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a `NavalTargeting=6` firer (a dog, a Terror or Chaos Drone)
    /// refuses a water or beach cell, as NPatch's fix (issue #2961): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`].
    /// Natively GetFireError's T41 (`0x006FC7EB..0x006FC868`) reads only
    /// `LandTargeting=`, so it force-fires at water.
    #[inline]
    pub fn refuses_naval_targeting_on_water(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a `LandTargeting=1` firer refuses a tree standing on land, as
    /// NPatch's fix (issue #2985): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively T41 reads the land
    /// type only for a cell target, so a submarine or dolphin force-fires
    /// at shore trees.
    #[inline]
    pub fn refuses_shore_trees_to_submerged(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a parasite whose aircraft host dies in the air is let go at
    /// the host's air coordinate and crashes, as NPatch's fix (issue #2957): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`].
    /// Natively `CanPlaceAtVictim` refuses an airborne victim (`0x0062AB52`)
    /// and `GetReleaseCoords` (`0x0062AC30`) drops the parasite onto the
    /// ground cell below.
    #[inline]
    pub fn keeps_air_parasite_eject_aloft(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether the Stop key passes over a berserk object, as Ares's
    /// `StopCommandClass_Execute_Berzerk` (`1005D110`, hook `0x730EE5`): when Ares plays, or under
    /// [`Self::fixes_original_bugs`].
    /// Natively every click-issued order refuses a berserk unit
    /// (`0x006FFEC9`, `0x004D74E0`) but the Stop walk (`0x00730ECD..`) does
    /// not, so Stop calms a unit the Chaos Drone turned.
    #[inline]
    pub fn stop_skips_berserk(&self) -> bool {
        self.ares || self.fixes_original_bugs()
    }

    /// Whether a building's sale marks its survivors out (NoSurvivor) once
    /// stage 1 has let them out, as Ares's `BuildingClass_Mi_Selling_Crew`
    /// (`1005C530`, hook `0x44A8A2`): where the game takes
    /// Ares's form ([`Self::ares_form`]), or under
    /// [`Self::fixes_original_bugs`]. Natively the stage-1 tail
    /// (`0x0044A8A2..0x0044A8B5`) leaves it clear, so a building destroyed
    /// during the pack-up lets its crew out a second time.
    #[inline]
    pub fn marks_sold_building_survivors_out(&self) -> bool {
        self.reads_ares_way || self.fixes_original_bugs()
    }

    /// Whether a Unit removed from the map (Limbo) lets go of its Tank
    /// Bunker, as Ares's `UnitClass_Remove` (`1005D610`, hook `0x7440BD`): when Ares plays, or under
    /// [`Self::fixes_original_bugs`].
    /// Natively `UnitClass::Remove` keeps the bunker link, so a bunker whose
    /// tank was chronoshifted or boarded stays occupied.
    #[inline]
    pub fn removed_unit_leaves_bunker(&self) -> bool {
        self.ares || self.fixes_original_bugs()
    }

    /// Whether a `Teleporter=` man's Limbo clears his Teleport locomotor's
    /// Marked coordinate, as Ares's `InfantryClass_Remove_Teleport`
    /// (`1005CD50`, hook `0x51DF27`): when Ares plays, or under
    /// [`Self::fixes_original_bugs`]. Natively
    /// `InfantryClass::Remove` leaves it, so a Chrono Legionnaire who boards
    /// mid-warp leaves the old Marked cell occupied.
    #[inline]
    pub fn limbo_forgets_teleport_mark(&self) -> bool {
        self.ares || self.fixes_original_bugs()
    }

    /// Whether a teleporting unit's position-update tail skips re-marking its
    /// departed cell when the owner is dead, in Limbo or sinking: when Phobos
    /// plays, or under [`Self::fixes_original_bugs`]. Natively the tail stamps
    /// the departed cell even after the warp killed the owner on an
    /// Iron-Curtained object, leaving an invisible blocked cell behind.
    #[inline]
    pub fn chrono_walk_skips_dead_owner_mark(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether an infantryman leaving a cell also resets that cell's infantry
    /// owner once the last infantryman has left (tracked via a per-cell
    /// count): when Phobos plays, or under [`Self::fixes_original_bugs`].
    /// Natively the owner resets only once sub-cells 2..4 are clear, which a
    /// tree's own occupation bits never are, so after one soldier crosses a
    /// tree's cell no other house's infantry can enter it.
    #[inline]
    pub fn counts_cell_infantry_for_owner_reset(&self) -> bool {
        self.phobos || self.fixes_original_bugs()
    }

    /// Whether an Amphibious, AmphibiousCrusher, AmphibiousDestroyer or
    /// WaterBeach MovementZone floats after a chrono warp onto water, as
    /// Ares's `TeleportLocomotionClass_UnfreezeObject_SinkOrSwim` (`1005D420`,
    /// hook `0x718871`): when Ares plays, or under
    /// [`Self::fixes_original_bugs`]. Natively the post-warp test asks only
    /// `Naval=` (and Hover), so an amphibious unit sinks.
    #[inline]
    pub fn chrono_floats_amphibious(&self) -> bool {
        self.ares || self.fixes_original_bugs()
    }

    /// Whether a Foot's parasite takes its new Location when the Foot is set
    /// elsewhere, as Ares's `FootClass_SetLocation_Parasite` (`1005CA50`,
    /// hook `0x4DB87E`): where the game takes
    /// Ares's form ([`Self::ares_form`]), or under
    /// [`Self::fixes_original_bugs`]. Natively `FootClass::SetLocation`
    /// leaves the parasite behind, so a Terror Drone stays at the old place
    /// of a chronoshifted host.
    #[inline]
    pub fn parasite_follows_set_location(&self) -> bool {
        self.reads_ares_way || self.fixes_original_bugs()
    }

    /// Whether an assaulter clearing a garrison is booked as the occupants'
    /// killer, as Ares's `1005C510` (hook `0x004586D6`): where the game takes
    /// Ares's form ([`Self::ares_form`]), or under
    /// [`Self::fixes_original_bugs`]. Natively
    /// `0x004586CA..0x004586D9` swaps the two: the assaulter is booked as
    /// lost to each occupant he kills, and the occupant's house scores. Ares's
    /// raid status (hook `0x4586CA`) is Ares's alone.
    #[inline]
    pub fn books_assault_kills_to_assaulter(&self) -> bool {
        self.reads_ares_way || self.fixes_original_bugs()
    }

    /// Whether a unit seeking repair takes only a station that answers its
    /// CAN_LOAD with ROGER, as Ares's `HouseClass_FindRepairBay` (`1005CB50`,
    /// hook `0x455E4C`): when Ares plays, or under
    /// [`Self::fixes_original_bugs`]. Natively `0x00455E4C` takes any nonzero
    /// answer, so a computer's damaged tank takes a Naval Yard that refused
    /// it (NEGATORY). Ares's type filter ahead of the query (BalloonHover,
    /// the other Naval kind, aircraft pads) is Ares's alone: it also stops a
    /// Kirov or Floating Disc from seeking the Service Depot.
    #[inline]
    pub fn repair_seek_takes_only_roger(&self) -> bool {
        self.ares || self.fixes_original_bugs()
    }

    /// Whether a falling or warping-in Unit refuses to deploy, as Ares's
    /// `TechnoClass_CanDeploySlashUnload_Immobile` (`1005D1C0`, hook
    /// `0x700E47`): where the game takes
    /// Ares's form ([`Self::ares_form`]), or under
    /// [`Self::fixes_original_bugs`]. Natively `CanDeploySlashUnload` asks
    /// neither, so an MCV can deploy in mid-air or mid-warp.
    #[inline]
    pub fn refuses_deploy_while_falling(&self) -> bool {
        self.reads_ares_way || self.fixes_original_bugs()
    }

    /// Whether a deployed man's Unload, after undeploying to Guard, returns 1
    /// as the function's other arms do, as Ares's
    /// `InfantryClass_Mi_Unload_Undeploy` (`1005CD20`, hook `0x51F716`): when Ares plays, or under
    /// [`Self::fixes_original_bugs`].
    /// Natively this arm falls through to FootUnload's 450, so the man
    /// stands idle for 450 frames.
    #[inline]
    pub fn undeploy_resumes_promptly(&self) -> bool {
        self.ares || self.fixes_original_bugs()
    }

    /// Whether a wave (sonic) damages a wall only with a `Wall=yes`
    /// warhead, as Ares's `WaveClass_DamageCell_Wall` (`1005D7A0`, hook
    /// `0x75F46E`): when Ares plays, not under [`Self::fixes_original_bugs`].
    /// Natively `WaveClass::DamageArea` (`0x0075F330`) damages the wall at
    /// `0x0075F46E` without asking `Wall=`, unlike every other damage path; retail's only sonic weapon is
    /// the Dolphin's, whose wave damages everything along its path, allies
    /// included, so breaking walls fits it and is left as players know it.
    #[inline]
    pub fn wave_wall_needs_wall_warhead(&self) -> bool {
        self.ares
    }

    /// Whether gas and fire particles name their system's Techno owner as
    /// the attacker and its house as the source, as Ares's
    /// `ParticleClass_Update_Gas` (`1005CFE0`, hook `0x62C2ED`) and
    /// `ParticleClass_Update_Fire` (`1005CFA0`, hook `0x62CDE8`): where the game takes
    /// Ares's form ([`Self::ares_form`]), or under
    /// [`Self::fixes_original_bugs`].
    /// Natively they pass no attacker, so their kills score no veterancy.
    /// Ares's gas `DamageRange=` is Ares's alone.
    #[inline]
    pub fn particles_name_techno_attacker(&self) -> bool {
        self.reads_ares_way || self.fixes_original_bugs()
    }

    /// Whether a War Factory captured while it lets a vehicle out keeps its
    /// Unload, so the vehicle drives out for the new owner (VERA issue
    /// #3593): under [`Self::fixes_original_bugs`] only; neither extension
    /// fixes it. Natively `TechnoClass::ChangeOwner` queues Guard on it too
    /// (`0x00701524..0x0070156E`); the factory is ready at once, so Guard
    /// replaces Unload and a vehicle captured before the door opens never
    /// leaves the bay.
    #[inline]
    pub fn lets_captured_factory_product_out(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether a Jumpjet in flight that moves into a playfield cell sets its
    /// `TechnoClass+0x3D5` playfield membership, as Fly's latch does for an
    /// aircraft (`0x004CD5F0`): under [`Self::fixes_original_bugs`] only;
    /// neither extension fixes it. Natively a Jumpjet that is not
    /// BalloonHover (FootAI admits those, `0x004DA670`) runs
    /// `TechnoClass::Per_Cell_Process` (`0x006F5139`) only at touchdown, so
    /// one that unlimboed outside the playfield (`0x006F6CFE`), such as a
    /// Night Hawk reinforcement at the map's edge, keeps 0 until it first
    /// lands, and Evaluate_Candidate refuses it (`0x006F7DF1`): no defense
    /// targets it.
    #[inline]
    pub fn jumpjet_flight_enters_playfield(&self) -> bool {
        self.fixes_original_bugs()
    }

    /// Whether a `Crashable=` transport destroyed on the ground lets its
    /// passengers out like any other transport, as NPatch's fix (NPExt
    /// changelog item 29, issue #2958): under NPatch's fixes or
    /// [`Self::fixes_original_bugs`]. Natively `UnitClass::ReceiveDamage`
    /// stops every `Crashable=` type's escape (`0x00737FB0`) for its Crash,
    /// which refuses a unit on the ground (`0x004DEBB6`), so UnInit kills the
    /// cargo uncredited (`KillPassengers(NULL)`, `0x005F660D`).
    #[inline]
    pub fn releases_grounded_crashable_passengers(&self) -> bool {
        self.npatch_fixes() || self.fixes_original_bugs()
    }

    /// Whether a Unit's `Burst=1` weapon with a non-zero lateral FLH
    /// alternates launch sides (VERA's form of NPatch's #2949): an explicit
    /// `[General] AlternateSingleBurstUnitSides=` decides, as any `[General]`
    /// key; without one, [`Self::fixes_original_bugs`]. Natively FireAt's
    /// remainder (`idiv` at `0x006FF2C5`, stored at `0x006FF2CB`) wraps a
    /// single-slot burst to 0, so every shot leaves the same side. NPatch's
    /// fixes alternate every Unit's `Burst=1` shot whatever this says
    /// (`burst::burst_slots_for_shot`).
    #[inline]
    pub fn alternates_single_burst_unit_sides(&self) -> bool {
        self.general
            .alternate_single_burst_unit_sides
            .unwrap_or(self.fixes_original_bugs())
    }

    /// Test hook for chains whose fixture INI is a captured corpus: turn the
    /// per-game switch on after loading. `npatch_switch_tests` covers the
    /// data reading itself.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_npatch_for_test(&mut self, npatch: bool) {
        self.npatch = npatch;
        self.npatch_fixes = npatch;
    }

    /// Test hook for whether Ares plays, so a fixture can check that a fix
    /// Ares makes its own way keeps the Ares form.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ares_for_test(&mut self, ares: bool) {
        self.ares = ares;
    }

    /// Test hook for whether the game takes Ares's form
    /// ([`Self::ares_form`]), so a fixture can check that a fix Ares makes in
    /// its form keeps it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ares_form_for_test(&mut self, form: bool) {
        self.reads_ares_way = form;
    }

    /// Test hook for the master switch alone, so a fixture can compare games
    /// that share every feature key and file but differ on the fixes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_npatch_fixes_for_test(&mut self, fixes: bool) {
        self.npatch_fixes = fixes;
    }

    /// VERA: whether this game plays RA2 Mode (docs/en/ra2-mode.md): original
    /// Red Alert 2's rules where they differ from Yuri's Revenge. Sim and
    /// rules read this one answer; app, asset and INI-root code read the
    /// launch's choice (`util::ra2_launch`) it comes from.
    #[inline]
    pub fn ra2(&self) -> bool {
        self.ra2
    }

    /// The harvester's short ore-scan ring in leptons: `[General]
    /// TiberiumShortScan=`, or in RA2 Mode `[AI] TiberiumNearScan=`, which
    /// game.exe's Mission_Harvest reads in its place (`0x00702988..`).
    pub fn tiberium_short_scan(&self) -> i32 {
        if self.ra2 {
            self.tiberium_near_scan
        } else {
            self.general.tiberium_short_scan
        }
    }

    /// The harvester's long ore-scan ring in leptons: `[General]
    /// TiberiumLongScan=`, or in RA2 Mode `[AI] TiberiumFarScan=`
    /// (`0x0070270C`, `0x007027E9`).
    pub fn tiberium_long_scan(&self) -> i32 {
        if self.ra2 {
            self.tiberium_far_scan
        } else {
            self.general.tiberium_long_scan
        }
    }

    /// Whether this game's Rules were read the Ares way
    /// (`ares_switch::ares_way`). The game's readers after the projection (its
    /// fixed ART, the asset closures) open the same mode with
    /// `ares_switch::read_ares_way`.
    pub fn reads_ares_way(&self) -> bool {
        self.reads_ares_way
    }

    /// Whether the code that needs Ares' own Rules takes its Ares form in this
    /// game: the superweapons, production, power and money. Their Ares arms
    /// read data only Rules read the Ares way hold (the SWTypeExt metadata
    /// and handler kinds, BuildingTypeExt, the factory owners, the generic
    /// prerequisites, a House type's power plants), and a stock arm can
    /// misread such data (a handler type's absent PreDependent). So they
    /// follow how the Rules were read, not [`Self::ares`] alone. A game Ares
    /// turned on in by its keys, read the stock way, keeps the stock form of
    /// these until loading reads its Rules the Ares way.
    pub fn ares_form(&self) -> bool {
        self.reads_ares_way
    }

    /// Resolve one retained palette request. Ares715857->715876 removes
    /// only the original successful-group limit: a supplied request resolves
    /// its own file; a failed file never inherits another type's group.
    /// Without Ares, retain the original one-successful-group compatibility
    /// policy and admit a supplied request only if it matches that group.
    /// None selects the singleton for the original effect/legacy consumers.
    /// This is the sole resource lookup/decoder used by core and client.
    pub fn load_extra_building_palette<'a>(
        &'a self,
        assets: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        requested_name: Option<&'a str>,
    ) -> Option<(&'a str, crate::assets::pal_file::Palette)> {
        let load = |name: &'a str| {
            let data = assets.get_ref(&format!("{name}{theater_ext}.pal"))?;
            crate::assets::pal_file::Palette::from_bytes(data)
                .ok()
                .map(|palette| (name, palette))
        };
        if self.ares
            && let Some(name) = requested_name
        {
            return load(name);
        }
        let selected = self
            .object_list
            .iter()
            .find_map(|object| load(object.custom_palette_name()?));
        if requested_name.is_some_and(|name| {
            selected
                .as_ref()
                .is_none_or(|(loaded, _)| !name.eq_ignore_ascii_case(loaded))
        }) {
            return None;
        }
        selected
    }

    /// Techno705D70 reads this type's actual DF0 group, not DD0 text or
    /// another type's success. The immutable asset owner qualifies and
    /// returns the retained name for a producer to freeze on its animation.
    pub fn loaded_custom_palette_name(&self, object: &ObjectType) -> Option<&str> {
        self.effect_assets
            .loaded_extra_building_palette_name(object.custom_palette_name()?)
    }

    /// Sorted (upper-case ID, value) pairs for the config hash. They hash as
    /// the `BTreeMap` these walks once collected, without letting a map's
    /// iteration order (per process for `HashMap`, per target for
    /// `LookupMap`) pick which case variant survives: IDs longer than the
    /// registry's 0x18 stored bytes can differ only by case, and all are kept.
    pub(super) fn by_upper_id<'a, T>(
        entries: impl Iterator<Item = (&'a String, T)>,
    ) -> Vec<(String, T)> {
        let mut entries: Vec<_> = entries
            .map(|(id, value)| (id.to_ascii_uppercase(), id, value))
            .collect();
        entries.sort_unstable_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        entries
            .into_iter()
            .map(|(upper, _, value)| (upper, value))
            .collect()
    }
}

impl RuleSet {
    /// FireAt's Building Height input: native BuildingRead4610D8..461101
    /// reads ART[effective Image].Height, retaining constructor default2 for
    /// fresh missing data. Explicit Image does not fall back to type ID.
    /// Stock reload equivalence is bounded by the retail Image census; arbitrary
    /// image-changing reload history remains an open producer contract.
    pub fn building_launch_height(&self, object: &ObjectType) -> i32 {
        self.art_registry
            .get(&object.image)
            .map_or(2, |art| art.height)
    }

    /// BuildingType Dimension2 @0x00464AF0, virtual+7C: the foundation's
    /// width/height in 256-lepton cells and fixed ART Height times 104. Shares
    /// the existing Height reader/default with FireAt's distinct Height * 200
    /// launch calculation. Original execution: building_brackets.json and
    /// spatial_oracle/height_factor.json; consumers do not copy this query.
    pub fn building_dimensions(&self, object: &ObjectType) -> [i32; 3] {
        let [width, height] = object.foundation.dimensions_leptons();
        [
            width,
            height,
            self.building_launch_height(object)
                .wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS),
        ]
    }
}

impl RuleSet {
    /// Whether `type_id` is in `[AI] BuildTech=` (`RulesClass+0x91C`, a
    /// vector of BuildingType pointers, so the match is by identity, here a
    /// case-insensitive name).
    pub fn is_build_tech(&self, type_id: &str) -> bool {
        self.build_tech_types
            .iter()
            .any(|tech| tech.eq_ignore_ascii_case(type_id))
    }

    /// Look up a superweapon type by ID (case-insensitive, gamemd parity).
    pub fn super_weapon(&self, id: &str) -> Option<&SuperWeaponType> {
        Self::lookup_ci(&self.super_weapons, id)
    }

    pub fn super_weapon_metadata(
        &self,
        id: &str,
    ) -> Option<&crate::rules::superweapon_type::AresSuperWeaponMetadata> {
        crate::util::native_string::with_ascii_uppercase(id, |key| {
            self.ares_super_weapon_metadata.get(key)
        })
    }

    /// The Phobos `SWTypeExt` metadata for a registered superweapon.
    pub fn phobos_super_weapon_metadata(
        &self,
        id: &str,
    ) -> Option<&crate::rules::phobos_superweapon::PhobosSuperWeaponMetadata> {
        crate::util::native_string::with_ascii_uppercase(id, |key| {
            self.phobos_super_weapon_metadata.get(key)
        })
    }

    /// The dropship loadout settings under VERA's and Phobos's names
    /// ([`crate::rules::phobos_dropship_loadout`]); the Phobos names count only
    /// while Phobos plays.
    pub fn dropship_loadout(&self) -> &crate::rules::phobos_dropship_loadout::DropshipLoadoutRules {
        &self.dropship_loadout
    }

    /// The `[GlobalControls]` parallel AI queue switches (Phobos extension).
    pub fn parallel_ai_queues(
        &self,
    ) -> &crate::rules::phobos_parallel_ai_queues::ParallelAiQueueRules {
        &self.parallel_ai_queues
    }

    /// Whether the Phobos parallel AI queue hooks act in this game: Phobos
    /// plays ([`Self::phobos`]) and Ares' `AllowParallelAIQueues=` gate is on.
    /// Each hook of that chain does nothing otherwise.
    pub fn parallel_ai_queues_act(&self) -> bool {
        self.phobos && self.parallel_ai_queues.allows_parallel()
    }

    /// Whether Ares' serial AI queues act in this game: Ares plays and
    /// `[GlobalControls] AllowParallelAIQueues=no`. Ares then lets one
    /// factory building per category start production at a time
    /// (`BuildingClass_Update_Factory`, hook `0x4502F4`, Ares.dll
    /// `10024E00`). The one key keeps it apart from the Phobos hooks
    /// ([`Self::parallel_ai_queues_act`]), so the two share the house's slots.
    pub fn serial_ai_queues_act(&self) -> bool {
        self.ares && !self.parallel_ai_queues.allows_parallel()
    }

    /// A superweapon type's `SuperWeaponTypeClass` array index (its
    /// `[SuperWeaponTypes]` position, case-insensitive), the value
    /// `SuperWeapon=` stores (BuildingType `+0x16F0`).
    pub fn super_weapon_index(&self, id: &str) -> Option<usize> {
        crate::rules::native_processing::super_weapon_index_of_name(
            id,
            self.super_weapon_order.iter().map(String::as_str),
        )
    }

    /// Look up a particle type by ID. Panics if `id` is out of range.
    pub fn particle_type(&self, id: ParticleTypeId) -> &ParticleType {
        &self.particle_types[id.0 as usize]
    }

    /// Iterate every parsed `[Particles]` definition.
    pub fn particle_types_iter(&self) -> impl Iterator<Item = &ParticleType> {
        self.particle_types.iter()
    }

    /// Look up a particle system type by ID. Panics if `id` is out of range.
    pub fn particle_system_type(&self, id: ParticleSystemTypeId) -> &ParticleSystemType {
        &self.particle_system_types[id.0 as usize]
    }

    /// Phobos `[ParticleSystemType] AdjustTargetCoordsOnRotation=` — whether
    /// `AI_Fire`'s rotating-owner block (`0x0062FA41..0x0062FBAF`) runs. The
    /// hook at `0x0062FA41` skips it only when the key says `no`; a stock game
    /// keeps the native block.
    #[inline]
    pub fn particle_system_adjust_target_coords_on_rotation(
        &self,
        id: ParticleSystemTypeId,
    ) -> bool {
        if self.phobos() {
            self.particle_system_type(id)
                .adjust_target_coords_on_rotation
        } else {
            true
        }
    }

    /// Phobos `[ParticleType] Gas.MaxDriftSpeed=` — the absolute limit the gas
    /// AI (`0x0062BE30`) clamps each horizontal drift word to. Stock gamemd
    /// clamps to `-2..=2`; the hook reads the particle type's value instead.
    #[inline]
    pub fn particle_gas_max_drift_speed(&self, id: ParticleTypeId) -> i32 {
        if self.phobos() {
            self.particle_type(id).gas_max_drift_speed
        } else {
            2
        }
    }

    /// Whether a particle system of type `id` changes nothing but its own
    /// picture, so a producer that keeps no hold on it may run it as a
    /// presentation object (`Simulation::spawn_effect_particle_system`).
    /// VERA-only.
    ///
    /// Such a type has `BehavesLike=Smoke` or `Spark`, whose system and
    /// particle AI read the world but write nothing in it beyond the system
    /// itself and a light the picture shows. `Gas`, `Fire` and the Firestorm
    /// `Web` damage or web what they reach, and `Railgun` and an unknown
    /// behaviour are refused. It has no `AlphaImage=`, whose glow the
    /// simulation keeps and saves. Every particle type its `HoldsWhat=`
    /// names, and each `NextParticle=` after that, has `BehavesLike=Smoke` or
    /// `Spark` too, `Damage=0`, no `Warhead=`, no `AlphaImage=`, and no Ares
    /// `DamageRange=`. A chain that comes back to a type it passed ends there.
    pub fn particle_system_presentation_only(&self, id: ParticleSystemTypeId) -> bool {
        use crate::rules::particle_system_type::ParticleSystemBehavesLike as System;
        use crate::rules::particle_type::ParticleBehavesLike as Particle;
        let Some(system) = self.particle_system_types.get(id.0 as usize) else {
            return false;
        };
        if !matches!(system.behaves_like, System::Smoke | System::Spark)
            || !system.alpha_image.is_empty()
        {
            return false;
        }
        let mut next = system.holds_what;
        // A chain that has not ended after visiting every type repeats one.
        for _ in 0..self.particle_types.len() {
            let Some(id) = next else {
                return true;
            };
            let Some(particle) = self.particle_types.get(id.0 as usize) else {
                return false;
            };
            if !matches!(particle.behaves_like, Particle::Smoke | Particle::Spark)
                || particle.damage != 0
                || particle.warhead.is_some()
                || !particle.alpha_image.is_empty()
                || particle.ares_damage_range.bits() & !(1 << 63) != 0
            {
                return false;
            }
            next = particle.next_particle;
        }
        true
    }

    /// Resolve an ordinal in the native ParticleSystemType registry A83D6C.
    pub fn particle_system_type_id_by_index(&self, index: i32) -> Option<ParticleSystemTypeId> {
        let index = usize::try_from(index).ok()?;
        self.particle_system_types
            .get(index)
            .map(|_| ParticleSystemTypeId(index as u32))
    }

    /// Resolve a particle type name to its ID (case-insensitive).
    pub fn p_type_id_by_name(&self, name: &str) -> Option<ParticleTypeId> {
        self.particle_types
            .iter()
            .position(|particle| particle.name.eq_ignore_ascii_case(name))
            .map(|index| ParticleTypeId(index as u32))
    }

    /// Resolve a particle system type name to its ID (case-insensitive).
    pub fn ps_type_id_by_name(&self, name: &str) -> Option<ParticleSystemTypeId> {
        crate::util::native_string::with_ascii_uppercase(name, |key| {
            self.particle_system_types_by_name.get(key).copied()
        })
    }

    /// Parsed VoxelAnim Types in their retained registry order.
    pub fn voxel_anim_types_iter(&self) -> impl Iterator<Item = &VoxelAnimType> {
        self.voxel_anim_types.iter()
    }

    /// Look up a `[VoxelAnims]` type by ID. Panics if `id` is out of range.
    pub fn voxel_anim_type(&self, id: VoxelAnimTypeId) -> &VoxelAnimType {
        &self.voxel_anim_types[id.0 as usize]
    }

    /// [`Self::voxel_anim_type`], or `None` for an id these rules do not hold.
    pub fn find_voxel_anim_type(&self, id: VoxelAnimTypeId) -> Option<&VoxelAnimType> {
        self.voxel_anim_types.get(id.0 as usize)
    }

    /// Resolve a `[VoxelAnims]` type name to its ID (case-insensitive).
    pub fn voxel_anim_type_id_by_name(&self, name: &str) -> Option<VoxelAnimTypeId> {
        crate::util::native_string::with_ascii_uppercase(name, |key| {
            self.voxel_anim_types_by_name.get(key).copied()
        })
    }

    /// Number of `[VoxelAnims]` types loaded, also used to validate saved IDs.
    pub fn voxel_anim_type_count(&self) -> usize {
        self.voxel_anim_types.len()
    }

    /// Number of particle types loaded from `[Particles]`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn particle_type_count(&self) -> usize {
        self.particle_types.len()
    }

    /// Number of particle system types loaded from `[ParticleSystems]`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn particle_system_type_count(&self) -> usize {
        self.particle_system_types.len()
    }

    /// `group`'s `[General] Prerequisite*` list.
    pub fn prerequisite_list(&self, group: PrerequisiteGroup) -> &[Prerequisite] {
        &self.prerequisite_lists[group.index()]
    }

    pub fn ares_prerequisite_group(&self, entry: Prerequisite) -> Option<&GenericPrerequisite> {
        self.ares_prerequisites
            .as_ref()?
            .group(entry.group_index()?)
    }

    /// Ares TechnoTypeExt::IsGenericPrerequisite1003DD00 and its six Foot
    /// lifecycle callers1004E750..1004E8B9. For a normal fresh match Types
    /// finish loading before these checks. Retain an immutable O(1) membership
    /// projection, rather than scanning every group for each live object.
    /// Original cache/live-reread limits: rules_oracle/ares_prerequisites.md.
    pub fn is_ares_prerequisite_alternate(&self, category: ObjectCategory, id: &str) -> bool {
        self.object_category_index
            .get(category, id)
            .is_some_and(|handle| self.ares_prerequisite_alternates.contains(&handle))
    }

    /// Resolve BuildingType FreeUnit, read by Grand_Opening446AA9. The native
    /// tail does not require Refinery; the type reader has already allocated
    /// a referenced UnitType, including names absent from VehicleTypes.
    pub fn building_free_unit(&self, structure_id: &str) -> Option<&str> {
        let obj = self.object(structure_id)?;
        let free_unit = obj.free_unit.as_deref()?;
        let resolved = self.object(free_unit)?;
        Some(resolved.id.as_str())
    }

    /// The 256ths-of-a-circle direction a produced aircraft takes. Phobos'
    /// `PoseDir.Production` overrides stock `PoseDir` while Phobos plays;
    /// `[General] Phobos=no` keeps the stock byte. Phobos' `GetLandingDir`
    /// truncates the value to a byte (`& 0xFF`), which the cast does.
    pub fn pose_dir_production(&self) -> u8 {
        if self.phobos() {
            self.general
                .pose_dir_production_override
                .unwrap_or(self.general.pose_dir) as u8
        } else {
            self.general.pose_dir as u8
        }
    }

    /// The 256ths-of-a-circle default direction of a field landing. Phobos'
    /// `PoseDir.Field` overrides `PoseDir * 32` while Phobos plays; a stock
    /// game keeps the eight-way `PoseDir` conversion, whose low byte and
    /// `<< 8` are the same 16-bit facing as stock's `Landing_Direction() << 13`.
    pub fn pose_dir_field(&self) -> u8 {
        let pose_dir = if self.phobos() {
            self.general
                .pose_dir_field_override
                .unwrap_or_else(|| self.general.pose_dir.wrapping_mul(32))
        } else {
            self.general.pose_dir.wrapping_mul(32)
        };
        pose_dir as u8
    }

    /// Whether a harvester type may dock at a specific structure according to Dock=.
    pub fn harvester_can_dock_at(&self, harvester_id: &str, structure_id: &str) -> bool {
        let Some(harvester) = self.object(harvester_id) else {
            return false;
        };
        let Some(_structure) = self.object(structure_id) else {
            return false;
        };
        harvester
            .dock
            .iter()
            .any(|dock| dock.eq_ignore_ascii_case(structure_id))
    }
}

impl RuleSet {
    /// Total number of game objects across all categories.
    #[cfg(test)]
    pub fn object_count(&self) -> usize {
        self.object_list.len()
    }

    /// Total number of weapons.
    #[cfg(any(test, feature = "test-support"))]
    pub fn weapon_count(&self) -> usize {
        self.weapons.len()
    }

    /// Total number of warheads.
    #[cfg(any(test, feature = "test-support"))]
    pub fn warhead_count(&self) -> usize {
        self.warheads.len()
    }

    /// Iterate all parsed warhead types.
    pub fn warheads_iter(&self) -> impl Iterator<Item = &WarheadType> {
        self.warheads
            .values()
            .map(|handle| &self.warhead_types[handle.0 as usize])
    }

    /// Every warhead with its ID, in the ID map's order.
    pub(super) fn warhead_entries(&self) -> impl Iterator<Item = (&String, &WarheadType)> {
        self.warheads
            .iter()
            .map(|(id, handle)| (id, &self.warhead_types[handle.0 as usize]))
    }

    /// Iterate all parsed weapon types.
    pub fn weapons_iter(&self) -> impl Iterator<Item = &WeaponType> {
        self.weapons
            .values()
            .map(|&handle| self.weapon_by_handle(handle))
    }

    /// Every weapon with its ID, in the ID map's order.
    pub(super) fn weapon_entries(&self) -> impl Iterator<Item = (&String, &WeaponType)> {
        self.weapons
            .iter()
            .map(|(id, &handle)| (id, self.weapon_by_handle(handle)))
    }

    /// Total number of projectiles.
    #[cfg(any(test, feature = "test-support"))]
    pub fn projectile_count(&self) -> usize {
        self.projectiles.len()
    }

    /// Iterate over all game objects in the registry.
    pub fn all_objects(&self) -> impl Iterator<Item = &ObjectType> {
        self.object_list.iter()
    }

    /// Visit AlphaImage names only for typed families whose native
    /// ObjectTypeClass reader has an allocated Rust owner. AnimType names are
    /// restricted to ART bodies admitted by the Rules processor.
    pub(crate) fn visit_alpha_image_names(&self, mut visit: impl FnMut(&str)) {
        for object in &self.object_list {
            visit(&object.alpha_image);
        }
        for projectile in self.projectiles_iter() {
            visit(&projectile.alpha_image);
        }
        for particle in &self.particle_types {
            visit(&particle.alpha_image);
        }
        for system in &self.particle_system_types {
            visit(&system.alpha_image);
        }
        for (_, smudge) in self.smudge_types.iter_with_id() {
            visit(&smudge.alpha_image);
        }
        for terrain in self.terrain_object_types.values() {
            visit(&terrain.alpha_image);
        }
        for voxel_anim in &self.voxel_anim_types {
            visit(&voxel_anim.alpha_image);
        }
        for image_name in self.overlay_registry().alpha_images() {
            visit(image_name);
        }
        for (name, admitted) in &self.anim_type_art_read_states {
            if *admitted
                && let Some(config) = self.art_registry.anim_runtime_config(name)
                && config.art_body_read
            {
                visit(&config.alpha_image);
            }
        }
    }
}
