//! A super weapon building's charge animations: the SuperAnim slots 14..17
//! (`SuperAnim=`, `SuperAnimTwo=`, `SuperAnimThree=`, `SuperAnimFour=`).
//!
//! Slot 14 plays while the weapon charges, 15 opens, 16 holds open and 17
//! closes. The building's first opening picks 14 or 16
//! ([`Simulation::open_super_weapon_anims`]); each UpdateAnimation then swaps
//! 14 for 15 once little charge remains and 16 for 17 once the weapon has
//! recharged from a launch ([`Simulation::update_super_weapon_anims`]). The
//! completion transitions 15 -> 16 and 17 -> 14 belong to the slot owner
//! (`building_anim_slot_expired`).
//!
//! Evidence: `tools/superweapon_oracle.py` runs both blocks on the original
//! code (`super_anim` and `opening_super_anim` rows), replayed in the tests
//! below.

use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::anim_class::AnimStore;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::native_x87::{NativeF32Bits, X87Chop53, X87Ordering};

const SUPER_ANIM: u8 = 14;
const SUPER_ANIM_OPENING: u8 = 15;
const SUPER_ANIM_OPEN: u8 = 16;
const SUPER_ANIM_CLOSING: u8 = 17;

/// `[0x007E44C0]`, `(float)(1 / 900)`: frames to minutes.
const FRAMES_TO_MINUTES: NativeF32Bits = NativeF32Bits::from_bits(0x3A91_A2B4);
/// `[0x007E44C4]` = 990.0: a `ChargedAnimTime=` above it turns the swaps off.
const CHARGED_ANIM_TIME_LIMIT: f32 = 990.0;

/// `fild remaining; fmul [0x7E44C0]; fcomp ChargedAnimTime` with the swap
/// taken unless the product is greater (`TEST AH,0x41; JE`, `0x0045105E`).
fn near_charged(remaining: i32, charged_anim_time: f32) -> bool {
    let minutes = X87Chop53::mul(
        X87Chop53::load_i32(remaining),
        X87Chop53::load_f32(FRAMES_TO_MINUTES).expect("finite native constant"),
    );
    if charged_anim_time.is_nan() {
        // An unordered compare sets C0 and C3: the swap is taken.
        return true;
    }
    let Ok(limit) = X87Chop53::load_f32(NativeF32Bits::from_bits(charged_anim_time.to_bits()))
    else {
        // -inf: every charge compares greater (+inf never passes the 990
        // gate).
        return false;
    };
    X87Chop53::compare(minutes, limit) != X87Ordering::Greater
}

/// `(remaining / 15) * 60 <= 4` (`0x0044645A..0x0044647B`, a signed
/// truncating division): the first opening shows the open slot only when
/// the weapon is a whole second from ready or less.
fn opens_charged(remaining: i32) -> bool {
    (remaining / 15).wrapping_mul(60) <= 4
}

/// The type's `SuperWeapon=` array index (`+0x16F0`, -1 for none).
fn super_weapon_index(object: &ObjectType, rules: &RuleSet) -> Option<i32> {
    object
        .super_weapon
        .as_deref()
        .and_then(|name| rules.super_weapon_index(name))
        .map(|index| index as i32)
}

/// VERA's Superweapon Limit: the frames left on `building`'s own shot of the
/// Super its `SuperWeapon=` names. `None` when the type keeps gamemd's one
/// charge per house, so the stock pass below answers (a Battle Lab shares the
/// house's charge). Each such building opens and closes its own anims on its
/// own timer instead of all of them on the first building's.
fn own_charge_remaining(
    interner: &StringInterner,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    entity: &crate::sim::game_entity::GameEntity,
    object: &ObjectType,
) -> Option<i32> {
    if !object.super_weapon_per_building {
        return None;
    }
    let id = interner.get(object.super_weapon.as_deref()?)?;
    let instance = super_weapons.get(&entity.owner())?.get(&id)?;
    instance.building_charge_remaining(entity.stable_id(), binary_frame as i32)
}

/// `BuildingClass::OnConstructionComplete @ 0x00445F80`'s first-opening
/// block `0x004463F0..0x00446580`: for each of the owner's Supers
/// matching the type's `SuperWeapon=`, construct slot 16 when its charge
/// is (all but) complete, else slot 14, in the damaged or garrisoned
/// variant the opening's other slots take. Ares 3.0
/// BuildingClass_Place_SuperWeaponAnimsB 10034AE0 (hook `0x0044656D`)
/// skips the stock second loop to `0x00446580`, the end of this block.
pub(crate) fn open_super_weapon_anims(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    damaged: bool,
    garrisoned: bool,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let remaining = if rules.ares_form() {
        // Installed Ares4463F0 ->10034A60 replaces the retail Type-vs-
        // definition-index scan. No eligible Super still creates14 when
        // the primary definition exists (10034A91..10034ACD).
        let selected = crate::sim::superweapon::first_available_building_super(
            &substrate.entities,
            &*interner,
            session,
            houses,
            super_weapons,
            rules,
            entity,
        )
        .map(|instance| {
            let frame = session.binary_frame() as i32;
            // The building's own shot under the Superweapon Limit, else
            // the House's one charge ([`own_charge_remaining`]).
            instance
                .building_charge_remaining(id, frame)
                .unwrap_or_else(|| instance.charge_remaining(frame))
        });
        if let Some(remaining) = selected {
            vec![remaining]
        } else {
            let primary = interner
                .object_type(entity.type_ref(), rules)
                .and_then(|object| super_weapon_index(object, rules))
                .is_some();
            if primary {
                set_building_anim_slot(
                    object_placement_scope_depth,
                    &mut *substrate,
                    &mut *interner,
                    building_upgrade_art_names,
                    &mut *terrain_objects,
                    ore_growth_config,
                    &mut *ore_growth_state,
                    session,
                    &mut *rng,
                    &mut *native_unique_ids_slot,
                    &mut *fog,
                    &mut *lifecycle_test_events,
                    &mut *sounds,
                    &mut *projectiles,
                    &mut *waves,
                    &mut *expiry_listeners,
                    &mut map.resolved_terrain,
                    &map.shared_cell_dummy,
                    &mut map.overlay_grid,
                    &mut map.smudge_grid,
                    &mut *dirty_cells,
                    power_states,
                    &mut *alpha_shapes,
                    id,
                    SUPER_ANIM,
                    damaged,
                    garrisoned,
                    0,
                    rules,
                );
            }
            return;
        }
    } else {
        let owner = entity.owner();
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            return;
        };
        let Some(index) = super_weapon_index(object, rules) else {
            return;
        };
        match own_charge_remaining(
            &*interner,
            super_weapons,
            session.binary_frame(),
            entity,
            object,
        ) {
            Some(remaining) => vec![remaining],
            None => crate::sim::superweapon::supers_of_kind_remaining(
                &*interner,
                super_weapons,
                session.binary_frame(),
                rules,
                owner,
                index,
            ),
        }
    };
    for remaining in remaining {
        let slot = if opens_charged(remaining) {
            SUPER_ANIM_OPEN
        } else {
            SUPER_ANIM
        };
        set_building_anim_slot(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            building_upgrade_art_names,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *fog,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            power_states,
            &mut *alpha_shapes,
            id,
            slot,
            damaged,
            garrisoned,
            0,
            rules,
        );
    }
}

/// `BuildingClass::UpdateAnimation @ 0x004509D0`'s SuperAnim block
/// `0x00450F9E..0x00451145`, reached on every visit (Ares 3.0
/// BuildingClass_ProcessAnims_SuperWeaponsB 10034B60, hook `0x00451132`,
/// skips the stock second pass to its end). Outside
/// Construction and Selling, for a type with `ChargedAnimTime=` at most
/// 990: for each of the owner's Supers matching the type's
/// `SuperWeapon=`, a charge within `ChargedAnimTime` minutes of ready
/// replaces an occupied slot 14 with 15 (`0x00451063..0x004510CC`);
/// otherwise an occupied slot 16 gives way to 17
/// (`0x004510CE..0x0045112D`). The new slot takes the damaged variant
/// when the building is at or below ConditionYellow, never the
/// garrisoned one.
pub(crate) fn update_super_weapon_anims(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    use crate::sim::mission::MissionType;
    let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
        return;
    };
    let ares = rules.ares_form();
    let owner = entity.owner();
    let health = hot.health();
    if matches!(
        hot.mission().current().known(),
        Some(MissionType::Construction | MissionType::Selling)
    ) {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    // The stock pass leaves here without a `SuperWeapon=` index; Ares
    // asks for the building's available Super below instead.
    let index = super_weapon_index(object, rules);
    if !ares && index.is_none() {
        return;
    }
    let charged_anim_time = object.charged_anim_time;
    if charged_anim_time > CHARGED_ANIM_TIME_LIMIT {
        return;
    }
    let strength = object.strength;
    let remaining = if ares {
        // Ares450F9E ->10034AF0: unavailable returns451145; only an
        // actual selected instance reaches the shared retail timer body.
        let Some(instance) = crate::sim::superweapon::first_available_building_super(
            &substrate.entities,
            &*interner,
            session,
            houses,
            super_weapons,
            rules,
            entity,
        ) else {
            return;
        };
        let frame = session.binary_frame() as i32;
        vec![
            object
                .super_weapon_per_building
                .then(|| instance.building_charge_remaining(id, frame))
                .flatten()
                .unwrap_or_else(|| instance.charge_remaining(frame)),
        ]
    } else {
        let Some(index) = index else {
            return;
        };
        match own_charge_remaining(
            &*interner,
            super_weapons,
            session.binary_frame(),
            entity,
            object,
        ) {
            Some(remaining) => vec![remaining],
            None => crate::sim::superweapon::supers_of_kind_remaining(
                &*interner,
                super_weapons,
                session.binary_frame(),
                rules,
                owner,
                index,
            ),
        }
    };
    for remaining in remaining {
        let (occupied, replacement) = if near_charged(remaining, charged_anim_time) {
            (SUPER_ANIM, SUPER_ANIM_OPENING)
        } else {
            (SUPER_ANIM_OPEN, SUPER_ANIM_CLOSING)
        };
        let present = substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.building_art.anim_slots[usize::from(occupied)].is_some());
        if !present {
            continue;
        }
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            map.smudge_grid.as_ref(),
            &mut *alpha_shapes,
            id,
            occupied,
        );
        let damaged =
            super::requested_damage_state(health, strength, rules.general.condition_yellow);
        set_building_anim_slot(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            building_upgrade_art_names,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *fog,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            power_states,
            &mut *alpha_shapes,
            id,
            replacement,
            damaged,
            false,
            0,
            rules,
        );
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    //! Native comparisons (`tools/superweapon_oracle.py` sections
    //! `super_anim` and `opening_super_anim`; `--check` regenerates them).

    use super::*;
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};
    use crate::sim::superweapon::SuperWeaponInstance;
    use serde_json::Value;
    use std::collections::BTreeMap;

    /// Each slot's art key; its variants add `Damaged`, `Garrisoned`.
    const SLOT_KEYS: [(u8, &str); 4] = [
        (SUPER_ANIM, "SuperAnim"),
        (SUPER_ANIM_OPENING, "SuperAnimTwo"),
        (SUPER_ANIM_OPEN, "SuperAnimThree"),
        (SUPER_ANIM_CLOSING, "SuperAnimFour"),
    ];
    const VARIANTS: [&str; 3] = ["", "Damaged", "Garrisoned"];

    fn oracle() -> &'static Value {
        crate::test_fixture::json("tools/superweapon_oracle.json")
    }

    fn int(value: &Value) -> i32 {
        i32::try_from(value.as_i64().unwrap()).unwrap()
    }

    /// The row's building (`SUPERB`, `SuperWeapon=` the type at the row's
    /// kind index), its Supers (one type per row Super, in array order) with
    /// their timers, and the slots it names.
    fn world(row: &Value, charged_anim_time: Option<f32>) -> (Simulation, RuleSet, u64) {
        let supers = row["supers"].as_array().unwrap();
        let names: BTreeMap<&str, &str> = row["names"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, name)| (key.as_str(), name.as_str().unwrap()))
            .collect();
        let mut text = String::from(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=SUPERB\n[SuperWeaponTypes]\n",
        );
        for index in 0..supers.len() {
            text += &format!("{index}=SW{index}\n");
        }
        for (index, row_super) in supers.iter().enumerate() {
            let kind = match int(&row_super[0]) {
                0 => "MultiMissile",
                2 => "LightningStorm",
                other => panic!("Type={other}"),
            };
            text += &format!("[SW{index}]\nType={kind}\n");
        }
        text += &format!("[SUPERB]\nStrength={}\n", int(&row["strength"]));
        if int(&row["kind"]) >= 0 {
            text += &format!("SuperWeapon=SW{}\n", int(&row["kind"]));
        }
        if let Some(minutes) = charged_anim_time {
            // The float's exact value: ReadDouble then a chopped FSTP dword
            // keeps it.
            text += &format!("ChargedAnimTime={}\n", f64::from(minutes));
        }
        text += "[Animations]\n";
        for (index, name) in names.values().enumerate() {
            text += &format!("{index}={name}\n");
        }
        let mut art = String::from("[SUPERB]\nFoundation=1x1\n");
        for (slot, key) in SLOT_KEYS {
            for (variant, suffix) in VARIANTS.iter().enumerate() {
                if let Some(name) = names.get(format!("{slot}/{variant}").as_str()) {
                    art += &format!("{key}{suffix}={name}\n");
                }
            }
        }
        for name in names.values() {
            art += &format!("[{name}]\n");
        }
        let art = IniFile::from_str(&art);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(&text),
            &art,
        )
        .unwrap();
        // The oracle writes the Type's name fields directly, leaving an
        // unnamed variant empty where ReadINI would copy the normal name into
        // it (`parse_building_anims`).
        let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
        for config in &mut registry.get_mut("SUPERB").unwrap().building_anims {
            let slot = config.native_slot;
            if !names.contains_key(format!("{slot}/1").as_str()) {
                config.damaged_variant = None;
            }
            if !names.contains_key(format!("{slot}/2").as_str()) {
                config.garrisoned_variant = None;
            }
        }
        rules.install_art_data(registry);
        if let Some(minutes) = charged_anim_time {
            assert_eq!(
                rules.object("SUPERB").unwrap().charged_anim_time.to_bits(),
                minutes.to_bits()
            );
        }
        let mut sim = Simulation::with_seed(9);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(owner, 1, None, true, 0, 10));
        sim.map.resolved_terrain = Some(test_grid(16, 16, test_flat_cell));
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let id = sim
            .spawn_object_at_height("SUPERB", "Russians", 5, 5, 0, 0, &rules)
            .unwrap();
        // The spawn's own opening is not the row's: start from empty slots.
        for slot in SUPER_ANIM..=SUPER_ANIM_CLOSING {
            crate::sim::building_art::clear_building_anim_slot(
                &mut sim.substrate,
                &mut sim.terrain_objects,
                &mut sim.fog,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                sim.map.smudge_grid.as_ref(),
                &mut sim.alpha_shapes,
                id,
                slot,
            );
        }
        let weapons = sim
            .super_weapons
            .map_mut_for_test()
            .entry(owner)
            .or_default();
        weapons.clear();
        for (index, row_super) in supers.iter().enumerate() {
            let type_id = sim.interner.intern(&format!("SW{index}"));
            let mut instance = SuperWeaponInstance::new(type_id, owner, 0);
            instance.set_is_active_for_test(true);
            instance.set_charge_start_tick_for_test(int(&row_super[1]));
            instance.set_charge_duration_for_test(int(&row_super[2]));
            sim.super_weapons
                .map_mut_for_test()
                .get_mut(&owner)
                .unwrap()
                .insert(type_id, instance);
        }
        sim.session
            .set_binary_frame_for_test(u32::try_from(int(&row["frame"])).unwrap());
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(int(&row["health"]));
        (sim, rules, id)
    }

    fn slot_names(
        entities: &EntityStore,
        anims: &AnimStore,
        interner: &StringInterner,
        id: u64,
    ) -> BTreeMap<u8, String> {
        let entity = entities.get(id).unwrap();
        (SUPER_ANIM..=SUPER_ANIM_CLOSING)
            .filter_map(|slot| {
                let anim = entity.building_art.anim_slots[usize::from(slot)]?;
                let anim = anims.get(anim)?;
                Some((slot, interner.resolve(anim.type_id()).to_string()))
            })
            .collect()
    }

    /// The slots after the native events, from `before`.
    fn native_slots(mut slots: BTreeMap<u8, String>, events: &Value) -> BTreeMap<u8, String> {
        for event in events.as_array().unwrap() {
            match event[0].as_str().unwrap() {
                "delete_slot" => {
                    slots.remove(&u8::try_from(int(&event[1])).unwrap());
                }
                "play" => {
                    let slot = u8::try_from(int(&event[2])).unwrap();
                    slots.insert(slot, event[1].as_str().unwrap().to_string());
                }
                other => panic!("event {other}"),
            }
        }
        slots
    }

    /// UpdateAnimation's SuperAnim block on every row with a ChargedAnimTime
    /// a rules file can hold; NaN and the infinities (no INI value reaches
    /// them: ReadDouble's FSTP dword chops an overflow to the largest float)
    /// replay the decision alone.
    #[test]
    fn update_super_weapon_anims_matches_native() {
        let oracle = oracle();
        let rows = oracle["super_anim"].as_array().unwrap();
        assert_eq!(rows.len(), 64);
        let mut replayed = 0;
        for row in rows {
            let minutes = f32::from_bits(u32::try_from(row["cat_bits"].as_u64().unwrap()).unwrap());
            if !minutes.is_finite() {
                let remaining = int(&row["supers"][0][2]);
                let swap = row["events"]
                    .as_array()
                    .unwrap()
                    .first()
                    .map(|event| int(&event[1]));
                let expected = if minutes > CHARGED_ANIM_TIME_LIMIT {
                    None
                } else if near_charged(remaining, minutes) {
                    Some(i32::from(SUPER_ANIM))
                } else {
                    Some(i32::from(SUPER_ANIM_OPEN))
                };
                assert_eq!(swap, expected, "{row}");
                continue;
            }
            let (mut sim, rules, id) = world(row, Some(minutes));
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .apply_test_fixture(MissionTestFixture {
                    current: MissionId::from_raw(int(&row["mission"])),
                    suspended: MissionId::NONE,
                    queued: MissionId::NONE,
                    movement_bypass_latch: 0,
                    handler_state: 0,
                    mission_start_frame: 0,
                    ai_counter: 0,
                    dispatch_timer: MissionDispatchTimer::at_frame(0),
                });
            // The slots stand in the building's damage state, as PlayAnim
            // keeps every slot (`0x00451890`).
            let damaged = super::super::requested_damage_state(
                sim.substrate.entities.health(id).unwrap(),
                int(&row["strength"]),
                rules.general.condition_yellow,
            );
            for slot in row["slots"].as_array().unwrap() {
                let slot = u8::try_from(int(slot)).unwrap();
                assert!(
                    crate::sim::building_art::set_building_anim_slot(
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &sim.building_upgrade_art_names,
                        &mut sim.terrain_objects,
                        &sim.ore_growth_config,
                        &mut sim.ore_growth_state,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        &mut sim.fog,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &mut sim.expiry_listeners,
                        &mut sim.map.resolved_terrain,
                        &sim.map.shared_cell_dummy,
                        &mut sim.map.overlay_grid,
                        &mut sim.map.smudge_grid,
                        &mut sim.dirty_cells,
                        &sim.power_states,
                        &mut sim.alpha_shapes,
                        id,
                        slot,
                        damaged,
                        false,
                        0,
                        &rules
                    )
                    .is_some(),
                    "{row}"
                );
            }
            let before = slot_names(
                &sim.substrate.entities,
                &sim.substrate.anims,
                &sim.interner,
                id,
            );
            update_super_weapon_anims(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.houses,
                &mut sim.expiry_listeners,
                &mut sim.map,
                &mut sim.dirty_cells,
                &sim.power_states,
                &sim.super_weapons,
                &mut sim.alpha_shapes,
                id,
                &rules,
            );
            assert_eq!(
                slot_names(
                    &sim.substrate.entities,
                    &sim.substrate.anims,
                    &sim.interner,
                    id
                ),
                native_slots(before, &row["events"]),
                "{row}"
            );
            replayed += 1;
        }
        assert_eq!(replayed, 58);
    }

    /// OnConstructionComplete's first-opening block, given the opening's
    /// damaged (`requested_damage_state`) and garrisoned (occupants above
    /// zero) flags.
    #[test]
    fn open_super_weapon_anims_matches_native() {
        let oracle = oracle();
        let rows = oracle["opening_super_anim"].as_array().unwrap();
        assert_eq!(rows.len(), 32);
        for row in rows {
            let (mut sim, rules, id) = world(row, None);
            let damaged = super::super::requested_damage_state(
                sim.substrate.entities.health(id).unwrap(),
                int(&row["strength"]),
                rules.general.condition_yellow,
            );
            let garrisoned = int(&row["occupants"]) > 0;
            open_super_weapon_anims(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.houses,
                &mut sim.expiry_listeners,
                &mut sim.map,
                &mut sim.dirty_cells,
                &sim.power_states,
                &sim.super_weapons,
                &mut sim.alpha_shapes,
                id,
                damaged,
                garrisoned,
                &rules,
            );
            assert_eq!(
                slot_names(
                    &sim.substrate.entities,
                    &sim.substrate.anims,
                    &sim.interner,
                    id
                ),
                native_slots(BTreeMap::new(), &row["events"]),
                "{row}"
            );
        }
    }

    #[test]
    fn frames_to_minutes_constant_is_the_retail_float() {
        assert_eq!(f32::from_bits(FRAMES_TO_MINUTES.bits()), 1.0f32 / 900.0);
    }
}
