//! Building storage-derived animation callers; original6C9650/445FE4/450CCB.
use super::{RuleSet, Simulation, requested_damage_state};
use crate::sim::ares_tiberium_storage::TiberiumStore;
use crate::sim::ares_tiberium_storage::ares_ledger_store;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits, NativeF64Bits};

/// Four retained Techno StorageClass float slots and Building's last refinery
/// tier+6F0. Building load reads the raw body; placement construction preserves
/// this owner. Ordinary construction6C95E0/43B9AF starts with all zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct BuildingStorage {
    amounts: [NativeF32Bits; 4],
    refinery_tier: i32,
}

impl BuildingStorage {
    /// A fixture's value.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_amounts_for_test(&mut self, amounts: [NativeF32Bits; 4]) {
        self.amounts = amounts;
    }

    /// A fixture's value.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_refinery_tier_for_test(&mut self, refinery_tier: i32) {
        self.refinery_tier = refinery_tier;
    }
}
impl Default for BuildingStorage {
    fn default() -> Self {
        Self {
            amounts: [NativeF32Bits::POSITIVE_ZERO; 4],
            refinery_tier: 0,
        }
    }
}
impl super::BuildingArt {
    /// The store leaves the building for its House at Added_To_Game
    /// (`sim::ares_tiberium_storage`, while the money takes its Ares form).
    pub(crate) fn take_storage_amounts(&mut self) -> [NativeF32Bits; 4] {
        std::mem::replace(&mut self.storage.amounts, [NativeF32Bits::POSITIVE_ZERO; 4])
    }

    /// The store comes back from its House at Removed_From_Game.
    pub(crate) fn restore_storage_amounts(&mut self, amounts: [NativeF32Bits; 4]) {
        self.storage.amounts = amounts;
    }
}
impl BuildingStorage {
    /// `StorageClass::GetTotalAmount @ 0x006C9650` of these four slots, through
    /// its one port ([`TiberiumStore::total_amount`]).
    fn total(self) -> i32 {
        TiberiumStore::from_amounts(self.amounts).total_amount()
    }
    /// gamemd's IDIV (445FE4, 450DAA, 450E12) traps on `Storage=0` under a
    /// stored total (and on MIN/-1); VERA carries on with the empty tier.
    fn tier(self, capacity: i32) -> i32 {
        let total = self.total();
        if total == 0 {
            return 0;
        }
        total.wrapping_shl(2).checked_div(capacity).unwrap_or(0)
    }
    fn silo_frame(self, capacity: i32) -> i32 {
        if capacity <= 0 {
            return 0;
        }
        let numerator = self.total().wrapping_shl(2);
        X87::ftol_i32_low_masked(X87::add(
            X87::div(X87::load_i32(numerator), X87::load_i32(capacity)),
            X87::load_f64(NativeF64Bits::HALF),
        ))
        .clamp(0, 3)
    }
}
fn active_slot(tier: i32) -> Option<u8> {
    match tier {
        i32::MIN..=-1 => None,
        0 => Some(3),
        1 => Some(4),
        2 => Some(5),
        _ => Some(6),
    }
}
/// The building's storage as the art reads it: a store its House holds
/// in game (only while the money takes its Ares form) comes from that
/// House ([`Simulation::ares_ledger_store`]).
fn storage_view(entities: &EntityStore, houses: &Houses, id: u64) -> Option<BuildingStorage> {
    let storage = entities.get(id)?.building_art.storage;
    if let Some(store) = ares_ledger_store(entities, houses, id) {
        return Some(BuildingStorage {
            amounts: store.amounts(),
            ..storage
        });
    }
    Some(storage)
}

impl Simulation {
    /// `GetHealthRatio <= ConditionYellow` picks the slot's name and flag for `0x00451890`:
    /// OnConstructionComplete `0x00446021..0x0044605A`, UpdateAnimation `0x00450D2B..0x00450D5E`.
    fn allocate_storage_slot(&mut self, id: u64, slot: u8, rules: &RuleSet) {
        let Some(entity) = self.entities().get(id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let damaged = requested_damage_state(
            entity.health,
            object.strength,
            rules.general.condition_yellow,
        );
        self.set_building_anim_slot(id, slot, damaged, false, 0, rules);
    }
    /// `BuildingClass::OnConstructionComplete @ 0x00445F80`, `0x00445FE4..0x00446019`: the
    /// refinery tier, the `+0x33C` storage total times 4 over `Storage=`, into `+0x6F0`.
    pub(super) fn initialize_refinery_storage_anim(&mut self, id: u64, rules: &RuleSet) {
        let Some(entity) = self.entities().get(id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let capacity = object.storage;
        let Some(storage) = storage_view(&self.substrate.entities, &self.houses, id) else {
            return;
        };
        let tier = storage.tier(capacity);
        self.substrate
            .entities
            .get_mut(id)
            .expect("storage_view found the building just above")
            .building_art
            .storage
            .refinery_tier = tier;
        if let Some(slot) = active_slot(tier) {
            self.allocate_storage_slot(id, slot, rules);
        }
    }
    ///UpdateAnimation450CCB then450DAA, before the shared Techno update. This
    /// owns no inferred harvest fill; the raw saved storage is authoritative.
    pub(crate) fn update_building_storage_anims(&mut self, id: u64, rules: &RuleSet) {
        let Some(entity) = self.entities().get(id) else {
            return;
        };
        if entity.category() != crate::map::entities::EntityCategory::Structure {
            return;
        }
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let (capacity, refinery) = (object.storage, object.refinery);
        // The type's ART resolved from its own ID, which names it as the
        // entity's type reference does.
        if object.silo_damage(rules) {
            let frame = storage_view(&self.substrate.entities, &self.houses, id)
                .map_or(0, |storage| storage.silo_frame(capacity));
            if frame == 0 {
                clear_building_anim_slot(
                    &mut self.substrate,
                    &mut self.terrain_objects,
                    &mut self.fog,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.expiry_listeners,
                    self.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    id,
                    10,
                );
            } else {
                let slot_anim = |sim: &Self| {
                    sim.entities()
                        .get(id)
                        .expect("building checked live at the top of this update")
                        .building_art
                        .anim_slots[10]
                };
                if slot_anim(self).is_none() {
                    self.allocate_storage_slot(id, 10, rules);
                }
                // 450D7B..450D81 stores the frame through Anims[10] without a
                // null test, so an ART with no slot-10 anim (or no damaged
                // variant once damaged) faults gamemd. VERA writes no frame
                // instead, as the slot-9 store 45127B..451286 in this same
                // function does for its null Anim; the silo shows no fill
                // anim and the next update retries the allocation, as native
                // re-enters 451890 while the slot stays null.
                if let Some(anim) = slot_anim(self) {
                    self.substrate
                        .anims
                        .get_mut(anim)
                        .expect("retained SiloDamage Anim exists")
                        .jump_to_frame(frame);
                }
            }
        }
        if !refinery {
            return;
        }
        let storage = storage_view(&self.substrate.entities, &self.houses, id)
            .expect("building checked live at the top of this update");
        let tier = storage.tier(capacity);
        if tier == storage.refinery_tier {
            return;
        }
        if let Some(slot) = active_slot(storage.refinery_tier) {
            clear_building_anim_slot(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.fog,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                self.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                id,
                slot,
            );
        }
        //450E12 re-reads storage after the synchronous old Anim destructor.
        let tier = storage_view(&self.substrate.entities, &self.houses, id)
            .expect("building checked live at the top of this update")
            .tier(capacity);
        self.substrate
            .entities
            .get_mut(id)
            .expect("building checked live at the top of this update")
            .building_art
            .storage
            .refinery_tier = tier;
        if let Some(slot) = active_slot(tier) {
            self.allocate_storage_slot(id, slot, rules);
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile};
    use crate::sim::game_entity::GameEntity;
    fn rules(capacity: i32, silo: bool) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[BuildingTypes]\n0=B\n[B]\nStrength=100\nStorage={capacity}\nRefinery={}\n[Animations]\n0=N\n1=D\n",
            !silo
        ));
        let art = IniFile::from_str(&format!(
            "[B]\nSiloDamage={silo}\nActiveAnim=N\nActiveAnimDamaged=D\nActiveAnimTwo=N\nActiveAnimTwoDamaged=D\nActiveAnimThree=N\nActiveAnimThreeDamaged=D\nActiveAnimFour=N\nActiveAnimFourDamaged=D\nSpecialAnim=N\nSpecialAnimDamaged=D\n[N]\nRate=300\nLoopCount=-1\n[D]\nRate=300\nLoopCount=-1\n"
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        for name in ["N", "D"] {
            registry.bind_anim_frame_count_for_test(name, 100);
        }
        rules.install_art_data(registry);
        rules
    }
    #[test]
    fn silo_without_slot_10_anim_skips_the_frame_write() {
        let ini = IniFile::from_str(
            "[BuildingTypes]\n0=B\n[B]\nStrength=100\nStorage=100\n[Animations]\n0=N\n",
        );
        let art = IniFile::from_str("[B]\nSiloDamage=yes\nActiveAnim=N\n[N]\nRate=300\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("N", 100);
        rules.install_art_data(registry);
        let mut sim = Simulation::new();
        let id = sim.substrate.allocate_stable_id();
        let mut entity = GameEntity::test_default_of_category(
            id,
            "B",
            "A",
            2,
            2,
            crate::map::entities::EntityCategory::Structure,
        );
        entity.set_type_ref_for_test(sim.interner.intern("B"));
        entity.set_owner_for_test(sim.interner.intern("A"));
        entity.health.set_for_test(100);
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.building_art.storage = BuildingStorage {
            amounts: [NativeF32Bits::from_bits(50.0f32.to_bits()); 4],
            refinery_tier: 0,
        };
        sim.substrate.entities.insert(entity);
        for _ in 0..2 {
            sim.update_building_storage_anims(id, &rules);
        }
        assert_eq!(
            sim.entities().get(id).unwrap().building_art.anim_slots[10],
            None
        );
        assert_eq!(sim.substrate.anims.iter().count(), 0);
    }

    #[test]
    fn original_1176_storage_rows_drive_real_initial_and_update_slots() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/building_storage_animation.json",
        ))
        .unwrap();
        let mut configs = std::collections::BTreeMap::new();
        for capacity in [i32::MIN, -100, -1, 0, 1, 100, i32::MAX] {
            for silo in [false, true] {
                configs.insert((capacity, silo), rules(capacity, silo));
            }
        }
        let rows = corpus["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1176);
        let mut faults = 0;
        for (index, row) in rows.iter().enumerate() {
            let input = &row["input"];
            let output = &row["output"];
            let capacity = input["capacity"].as_i64().unwrap() as i32;
            let source = input["source"].as_str().unwrap();
            let current = input["current"].as_i64().unwrap() as i32;
            let tier = input["old_tier"].as_i64().unwrap() as i32;
            let rules = &configs[&(capacity, source == "silo")];
            let mut sim = Simulation::new();
            let id = sim.substrate.allocate_stable_id();
            let mut entity = GameEntity::test_default_of_category(
                id,
                "B",
                "A",
                2,
                2,
                crate::map::entities::EntityCategory::Structure,
            );
            entity.set_type_ref_for_test(sim.interner.intern("B"));
            entity.set_owner_for_test(sim.interner.intern("A"));
            entity.health.set_for_test(current);
            entity.lifecycle.set_in_limbo_for_test(false);
            entity.building_art.damage_state_active = current <= 50;
            entity.building_art.storage = BuildingStorage {
                amounts: std::array::from_fn(|i| {
                    NativeF32Bits::from_bits(
                        u32::from_str_radix(input["amount_bits"][i].as_str().unwrap(), 16).unwrap(),
                    )
                }),
                refinery_tier: tier,
            };
            sim.substrate.entities.insert(entity);
            let old = if source == "update" {
                active_slot(tier).map(|slot| {
                    (
                        slot,
                        sim.set_building_anim_slot(id, slot, current <= 50, false, 0, rules)
                            .unwrap(),
                    )
                })
            } else {
                None
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if source == "initial" {
                    sim.grand_opening(
                        id,
                        false,
                        true,
                        rules,
                        None,
                        &mut crate::sim::world::FrameEffects::default(),
                    );
                } else {
                    sim.update_building_storage_anims(id, rules);
                }
            }));
            // gamemd's IDIV traps on these rows; VERA carries on with the
            // empty tier.
            if output["fault"].is_string() {
                assert!(result.is_ok(), "native IDIV row{index}: {row}");
                faults += 1;
                continue;
            }
            result.unwrap();
            assert_eq!(
                sim.entities()
                    .get(id)
                    .unwrap()
                    .building_art
                    .storage
                    .refinery_tier,
                output["tier"].as_i64().unwrap() as i32,
                "tier row{index}"
            );
            if let Some((slot, old)) = old {
                assert_eq!(
                    sim.anim(old).is_none(),
                    output["deletions"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|s| s.as_u64() == Some(u64::from(slot))),
                    "old lifetime row{index}"
                );
            }
            let actual: Vec<_> = sim
                .substrate
                .anims
                .iter()
                .filter(|(a, _)| old.is_none_or(|(_, old)| **a != old))
                .map(|(_, a)| {
                    (
                        a.building_slot().unwrap().1,
                        sim.interner.resolve(a.type_id()).to_owned(),
                    )
                })
                .collect();
            let expected: Vec<_> = output["replacements"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    (
                        r["slot"].as_u64().unwrap() as u8,
                        r["name"].as_str().unwrap()[..1].to_owned(),
                    )
                })
                .collect();
            assert_eq!(actual, expected, "allocation row{index}");
            let silo_frame = sim.entities().get(id).unwrap().building_art.anim_slots[10]
                .map(|a| sim.anim(a).unwrap().runtime().current_frame);
            assert_eq!(
                silo_frame,
                output["silo_frame"].as_i64().map(|f| f as i32),
                "Silo frame row{index}"
            );
        }
        assert_eq!(faults, 120);
    }
}
