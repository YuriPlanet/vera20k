//! Phobos DigitalDisplay value projection.
//!
//! `TechnoExt::GetValuesForDisplay` (`src/Ext/Techno/Body.Visuals.cpp`)
//! resolves each `DisplayInfoType` from live Techno state. This module is the
//! single Rust owner of that mapping: presentation asks for `(value, maximum)`
//! and never reaches into another module's private fields. It only reads;
//! it never advances timers, draws RNG or writes state.
//!
//! `Shield` reads the runtime-switched Phobos shield state. `PassengerKill`
//! reads the PassengerDeletion clock; a display whose value is absent draws
//! nothing, matching Phobos's `value <= -1 || maxValue <= 0` skip.

use crate::rules::digital_display::DigitalInfoType;
use crate::rules::ruleset::RuleSet;
use crate::sim::capture_manager::capture_effective_count;
use crate::sim::combat::veterancy::VeterancyRank;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

/// Phobos `GetValuesForDisplay` for one display entry. `value < 0` or
/// `maximum <= 0` means "do not draw".
pub fn values_for_display(
    sim: &Simulation,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    info_type: DigitalInfoType,
    info_index: i32,
    viewer: Option<InternedId>,
) -> Option<(i32, i32)> {
    let frame = sim.session().binary_frame() as i32;
    let value = match info_type {
        DigitalInfoType::Health => {
            let mut value = sim
                .entities()
                .health(entity.stable_id())
                .map_or(0, |h| h.current());
            let mut maximum = object.strength;
            if !sim.session().is_observer_view()
                && entity.active_disguise().is_some()
                && !viewer.is_some_and(|viewer| {
                    sim.house_alliances()
                        .is_allied(sim.interner(), entity.owner(), viewer)
                })
                && object
                    .digital_display_health_fake_at_disguise()
                    .unwrap_or(rules.digital_display_globals().health_fake_at_disguise)
                && let Some(disguise_type) = entity
                    .disguise_state()
                    .and_then(|d| d.type_id())
                    .and_then(|type_id| sim.object_type(type_id, rules))
            {
                let new_max = disguise_type.strength;
                let ratio = f64::from(value) / f64::from(maximum);
                value = (ratio * f64::from(new_max)) as i32;
                maximum = new_max;
            }
            (value, maximum)
        }
        DigitalInfoType::Shield => {
            let shield = entity.shield()?;
            let ty = rules.shield_type(shield.type_name())?;
            if shield.broken_non_respawning(ty, sim.session().binary_frame() as i32) {
                return None;
            }
            (shield.hp(), ty.strength())
        }
        DigitalInfoType::Ammo => (entity.ammo()?.current(), object.ammo),
        DigitalInfoType::MindControl => {
            let manager = sim.substrate.entities.capture_manager(entity.stable_id())?;
            let count = capture_effective_count(
                &sim.substrate.entities,
                &sim.interner,
                entity.stable_id(),
                rules,
            )
            .unwrap_or_else(|| manager.count());
            (count, manager.max_control())
        }
        DigitalInfoType::Spawns => {
            let manager = sim.spawn_manager(entity.stable_id())?;
            if object.spawns.is_none() || object.spawns_number <= 0 {
                return None;
            }
            let value = match info_index {
                1 => manager.count_docked_spawns(),
                2 => manager.count_launching_spawns(),
                _ => manager.count_alive_spawns(),
            };
            (value as i32, object.spawns_number)
        }
        DigitalInfoType::Passengers => (
            entity
                .passenger_role()
                .cargo()
                .map_or(0, |cargo| cargo.count()) as i32,
            object.passengers,
        ),
        DigitalInfoType::Tiberium => {
            let slot = (info_index > 0 && info_index as usize <= rules.tiberium_types.len())
                .then(|| (info_index - 1) as usize);
            let amount = if entity.category() == crate::map::entities::EntityCategory::Structure {
                // Native `TechnoClass::GetStorage` for a structure is its
                // `StorageClass` (`+0x33C`), whose four float slots include
                // Ares ledger transfers and fractional holds. Phobos casts
                // `GetAmount(index)` / `GetTotalAmount()` to `int`
                // (`Ext/Techno/Body.Visuals.cpp:580-588`); VERA's building
                // storage view is the same owner that feeds refinery/silo art.
                if let Some(storage) = crate::sim::building_art::storage_view(
                    sim.entities(),
                    &sim.houses,
                    entity.stable_id(),
                ) {
                    storage.display_amount(slot)
                } else {
                    0
                }
            } else {
                // A harvester stores discrete bales; `StorageClass`'s amounts
                // are level counts, not credits (`Value=` is applied only when
                // unloading into the owner). Fractional slots only arise in
                // building/house stores, read above.
                let bales = entity.storage_bales(sim.miner(entity.stable_id()));
                match slot {
                    Some(slot) => bales
                        .iter()
                        .filter(|bale| usize::from(bale.tiberium_type.0) == slot)
                        .count() as i32,
                    None => bales.len() as i32,
                }
            };
            (amount, object.storage)
        }
        DigitalInfoType::Experience => {
            let raw = f32::from_bits(entity.veterancy.raw().bits());
            let per_point = rules.general.veteran_ratio * f64::from(object.cost);
            (
                (f64::from(raw) * per_point) as i32,
                (2.0 * per_point) as i32,
            )
        }
        DigitalInfoType::Occupants => {
            if !entity.category().is_structure()
                || !object.can_be_occupied
            {
                return None;
            }
            (
                entity.passenger_role().occupants().count(),
                i32::try_from(object.max_number_occupants).unwrap_or(i32::MAX),
            )
        }
        DigitalInfoType::GattlingStage => {
            if !object.is_gattling {
                return None;
            }
            (
                if sim.entities().gattling(entity.stable_id()).value() != 0 {
                    sim.entities().gattling(entity.stable_id()).stage() + 1
                } else {
                    0
                },
                object.gattling_stages.weapon_stages(),
            )
        }
        DigitalInfoType::Rof => {
            if !crate::sim::combat::combat_weapon::is_armed(
                entity,
                object,
                sim.entities(),
                rules,
                sim.interner(),
            ) {
                return None;
            }
            let rearm = sim.entities().rearm_timer(entity.stable_id())?;
            (rearm.remaining(frame), rearm.duration())
        }
        DigitalInfoType::Reload => {
            if object.ammo <= 0 {
                return None;
            }
            let ammo = entity.ammo().map_or(0, |ammo| ammo.current());
            let timer = entity.ammo_reload_timer();
            let maximum = if timer.duration() != 0 {
                timer.duration()
            } else if ammo != 0 || object.empty_reload <= 0 {
                object.reload
            } else {
                object.empty_reload
            };
            let value = if ammo >= object.ammo {
                0
            } else {
                timer.remaining(frame)
            };
            (value, maximum)
        }
        DigitalInfoType::SpawnTimer => {
            let manager = sim.spawn_manager(entity.stable_id())?;
            if object.spawns.is_none() || object.spawns_number <= 0 {
                return None;
            }
            let slots = manager.slots();
            let value = if info_index > 0 && info_index as usize <= slots.len() {
                slots[info_index as usize - 1].timer().remaining(frame)
            } else {
                // Phobos scans `SpawnNodeStatus::Dead` nodes and keeps the
                // smallest nonzero remaining; 0 means "no dead node".
                slots
                    .iter()
                    .filter(|slot| {
                        slot.state() == crate::sim::spawn_manager::SpawnSlotState::Regenerating
                    })
                    .map(|slot| slot.timer().remaining(frame))
                    .fold(
                        0,
                        |best, time| {
                            if best == 0 || time < best { time } else { best }
                        },
                    )
            };
            (value, manager.regen_rate() as i32)
        }
        DigitalInfoType::GattlingTimer => {
            if !object.is_gattling {
                return None;
            }
            let stage = sim.entities().gattling(entity.stable_id()).stage();
            let elite = entity.veterancy.rank_kind() == VeterancyRank::Elite;
            let mut value = sim.entities().gattling(entity.stable_id()).value();
            let mut maximum = object.gattling_stages.threshold(stage, elite);
            if stage > 0 {
                let previous = object.gattling_stages.threshold(stage - 1, elite);
                value -= previous;
                maximum -= previous;
            }
            (value, maximum)
        }
        DigitalInfoType::ProduceCash => {
            if !entity.category().is_structure()
                || object.produce_cash_amount <= 0
            {
                return None;
            }
            let timer = sim
                .entities()
                .produce_cash(entity.stable_id())
                .unwrap_or_default()
                .timer();
            (timer.remaining(frame), timer.duration())
        }
        // Phobos `Body.Visuals.cpp:687-698`: a type without a
        // PassengerDeletion config draws nothing; otherwise the deletion
        // clock's remaining and full duration.
        DigitalInfoType::PassengerKill => {
            if object.phobos_passenger_deletion().is_none() {
                return None;
            }
            let timer = entity.passenger_deletion_timer();
            (timer.remaining(frame), timer.duration())
        }
        // Phobos `Body.Visuals.cpp:696-717`: `Behavior=` off draws nothing;
        // the timed arm reads `AutoDeathTimer`, the ammo arm reads the current
        // and type `Ammo=`.
        DigitalInfoType::AutoDeath => {
            let settings = object.phobos_auto_death();
            if settings.behavior.is_none() {
                return None;
            }
            if settings.after_delay > 0 {
                let timer = entity.auto_death_timer();
                (timer.remaining(frame), timer.duration())
            } else if settings.on_ammo_depletion {
                let current = entity.ammo().map_or(0, |ammo| ammo.current());
                (current, object.ammo)
            } else {
                return None;
            }
        }
        DigitalInfoType::SuperWeapon => {
            if !entity.category().is_structure() {
                return None;
            }
            // Phobos `GetSuperWeaponCount` always includes Ares'
            // `SuperWeapons=` list; Phobos reads it itself when Ares is absent.
            let additional: &[String] = object.additional_super_weapons();
            // `getSuperTimer`: an index within `GetSuperWeaponCount()` (the two
            // stock slots plus the list) selects that slot, even an empty one;
            // zero or an index past the end falls back to the first set slot.
            let count = 2 + additional.len();
            let selected = if info_index > 0 && info_index as usize <= count {
                match info_index {
                    1 => object.super_weapon.as_deref(),
                    2 => object.super_weapon2.as_deref(),
                    _ => additional.get(info_index as usize - 3).map(String::as_str),
                }
            } else {
                object
                    .super_weapon
                    .as_deref()
                    .or(object.super_weapon2.as_deref())
                    .or_else(|| additional.first().map(String::as_str))
            };
            let name = selected?;
            let type_id = sim.interner().get(name)?;
            let instance = sim.super_weapons().get(&entity.owner())?.get(&type_id)?;
            (instance.charge_remaining(frame), instance.charge_duration())
        }
        DigitalInfoType::IronCurtain => {
            // `IsIronCurtained` (`0x0041BF40`) only tests the timer, so a Force
            // Shield counts too.
            let state = sim.entities().invulnerability(entity.stable_id())?;
            if !crate::sim::superweapon::invulnerability::is_invulnerable(Some(&state), frame as u32)
            {
                return None;
            }
            (state.timer().remaining(frame), state.timer().duration())
        }
        DigitalInfoType::TemporalLife => {
            // `TemporalTargetingMe` names the chain head; `WarpRemaining`
            // lives on that attacker's own TemporalClass link.
            let head = entity.temporal().chain_head()?;
            let attacker = sim.entities().get(head)?;
            let remaining = attacker.temporal().warp_remaining()?;
            (remaining, object.strength.wrapping_mul(10))
        }
        DigitalInfoType::FactoryProcess => {
            if !entity.category().is_structure() {
                return None;
            }
            let owner = entity.owner();
            let human = sim
                .houses()
                .get(&owner)
                .is_some_and(|house| house.is_human());
            let primary = sim.production().is_primary_factory(entity.stable_id());
            let own = || {
                sim.production()
                    .factories()
                    .building_factory(entity.stable_id())
                    .filter(|factory| factory.object().is_some())
                    .map(|factory| factory.progress())
            };
            let house = |category| {
                sim.production()
                    .factories()
                    .view(owner, category)
                    .filter(|factory| factory.object.is_some())
                    .map(|factory| factory.progress)
            };
            let factory_ty = object.factory_type();
            let category = crate::sim::production::factory_category_for_building(object);
            let selected = if !human {
                own()
            } else if !primary {
                None
            } else if info_index == 2 {
                // `Primary_ForDefenses`, only for `Factory=BuildingType`.
                (factory_ty == Some(crate::rules::object_type::FactoryType::BuildingType))
                    .then(|| house(crate::sim::production::ProductionCategory::Defense))
                    .flatten()
            } else if info_index == 1 {
                category.and_then(house)
            } else {
                category.and_then(house).or_else(|| {
                    (factory_ty == Some(crate::rules::object_type::FactoryType::BuildingType))
                        .then(|| house(crate::sim::production::ProductionCategory::Defense))
                        .flatten()
                })
            };
            let progress = selected?;
            (i32::from(progress), 54)
        }
    };
    Some(value)
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::world::Simulation;

    fn fixture(ini: &str) -> (Simulation, RuleSet) {
        let rules = RuleSet::from_ini(&IniFile::from_str(ini)).expect("fixture rules");
        let mut sim = Simulation::with_seed(1);
        let owner = sim.interner.intern("Neutral");
        let type_ref = sim.interner.intern("TEST");
        let mut entity = GameEntity::test_default(1, "TEST", "Neutral", 10, 10);
        entity.set_owner_for_test(owner);
        entity.set_type_ref_for_test(type_ref);
        sim.substrate.entities.insert(entity);
        sim.substrate
            .entities
            .health_mut_for_test(1)
            .unwrap()
            .set_for_test(100);
        (sim, rules)
    }

    const VEHICLE: &str = "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=200\nAmmo=10\nReload=100\n";

    #[test]
    fn health_and_ammo_project_the_entity_and_type_values() {
        let (mut sim, rules) = fixture(VEHICLE);
        let type_ref = sim.entities().get(1).unwrap().type_ref();
        let object = sim
            .interner()
            .object_type(type_ref, &rules)
            .unwrap()
            .clone();
        let entity = sim.entities().get(1).unwrap();
        assert_eq!(
            values_for_display(
                &sim,
                entity,
                &object,
                &rules,
                DigitalInfoType::Health,
                0,
                None
            ),
            Some((100, 200))
        );
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(10)));
        entity.ammo_mut().unwrap().add(-6);
        let entity = sim.entities().get(1).unwrap();
        assert_eq!(
            values_for_display(
                &sim,
                entity,
                &object,
                &rules,
                DigitalInfoType::Ammo,
                0,
                None
            ),
            Some((4, 10))
        );
    }

    #[test]
    fn absent_owners_produce_no_display() {
        let (sim, rules) = fixture(VEHICLE);
        let type_ref = sim.entities().get(1).unwrap().type_ref();
        let object = sim
            .interner()
            .object_type(type_ref, &rules)
            .unwrap()
            .clone();
        let entity = sim.entities().get(1).unwrap();
        for info_type in [
            DigitalInfoType::Shield,
            DigitalInfoType::MindControl,
            DigitalInfoType::Spawns,
            DigitalInfoType::Occupants,
            DigitalInfoType::ProduceCash,
            DigitalInfoType::PassengerKill,
            DigitalInfoType::AutoDeath,
            DigitalInfoType::SuperWeapon,
            DigitalInfoType::IronCurtain,
            DigitalInfoType::TemporalLife,
            DigitalInfoType::FactoryProcess,
        ] {
            assert_eq!(
                values_for_display(&sim, entity, &object, &rules, info_type, 0, None),
                None,
                "{info_type:?}"
            );
        }
    }

    #[test]
    fn zero_maximum_is_kept_for_the_renderer_to_skip() {
        let (sim, rules) = fixture("[VehicleTypes]\n0=TEST\n[TEST]\nStrength=0\nAmmo=0\n");
        let type_ref = sim.entities().get(1).unwrap().type_ref();
        let object = sim
            .interner()
            .object_type(type_ref, &rules)
            .unwrap()
            .clone();
        let entity = sim.entities().get(1).unwrap();
        assert_eq!(
            values_for_display(
                &sim,
                entity,
                &object,
                &rules,
                DigitalInfoType::Health,
                0,
                None
            ),
            Some((100, 0))
        );
    }

    #[test]
    fn tiberium_counts_whole_bales_by_type() {
        use crate::rules::tiberium_type::TiberiumTypeId;
        use crate::sim::miner::{CargoBale, ResourceType};

        let (mut sim, rules) = fixture(
            "[Tiberiums]\n0=ORE\n1=GEM\n[ORE]\nValue=25\n[GEM]\nValue=50\n\
             [VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\nStorage=100\n",
        );
        let ore = CargoBale {
            tiberium_type: TiberiumTypeId(0),
            resource_type: ResourceType::Ore,
            value: 25,
        };
        let gem = CargoBale {
            tiberium_type: TiberiumTypeId(1),
            resource_type: ResourceType::Gem,
            value: 50,
        };
        sim.substrate.add_storage_bales(1, ore, 2);
        sim.substrate.add_storage_bales(1, gem, 1);
        let type_ref = sim.entities().get(1).unwrap().type_ref();
        let object = sim
            .interner()
            .object_type(type_ref, &rules)
            .unwrap()
            .clone();
        let entity = sim.entities().get(1).unwrap();
        assert_eq!(
            values_for_display(
                &sim,
                entity,
                &object,
                &rules,
                DigitalInfoType::Tiberium,
                0,
                None
            ),
            Some((3, 100)),
            "two ore bales plus one gem bale are three Storage units"
        );
        assert_eq!(
            values_for_display(
                &sim,
                entity,
                &object,
                &rules,
                DigitalInfoType::Tiberium,
                1,
                None
            ),
            Some((2, 100)),
            "the first Tiberium slot counts only its own bales"
        );
        assert_eq!(
            values_for_display(
                &sim,
                entity,
                &object,
                &rules,
                DigitalInfoType::Tiberium,
                2,
                None
            ),
            Some((1, 100)),
            "the second Tiberium slot counts only its own bale"
        );
    }

    #[test]
    fn building_tiberium_reads_storage_float_slots_and_truncates_totals() {
        use crate::map::entities::EntityCategory;
        use crate::util::native_x87::NativeF32Bits;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Tiberiums]\n0=ORE\n1=GEM\n\
             [BuildingTypes]\n0=TEST\n[TEST]\nStrength=1000\nStorage=100\n",
        ))
        .expect("fixture rules");
        let mut sim = Simulation::with_seed(1);
        let owner = sim.interner.intern("Neutral");
        let type_ref = sim.interner.intern("TEST");
        let mut entity = GameEntity::test_default_of_category(
            1,
            "TEST",
            "Neutral",
            10,
            10,
            EntityCategory::Structure,
        );
        entity.set_owner_for_test(owner);
        entity.set_type_ref_for_test(type_ref);
        sim.substrate.entities.insert(entity);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .building_art
            .storage_mut_for_test()
            .set_amounts_for_test([
                NativeF32Bits::from_bits(1.9f32.to_bits()),
                NativeF32Bits::from_bits(2.5f32.to_bits()),
                NativeF32Bits::POSITIVE_ZERO,
                NativeF32Bits::POSITIVE_ZERO,
            ]);
        let type_ref = sim.entities().get(1).unwrap().type_ref();
        let object = sim
            .interner()
            .object_type(type_ref, &rules)
            .unwrap()
            .clone();
        let entity = sim.entities().get(1).unwrap();
        for (index, expected) in [(0, Some((3, 100))), (1, Some((1, 100))), (2, Some((2, 100)))] {
            assert_eq!(
                values_for_display(
                    &sim,
                    entity,
                    &object,
                    &rules,
                    DigitalInfoType::Tiberium,
                    index,
                    None
                ),
                expected,
                "Tiberium index {index}"
            );
        }
    }
}
