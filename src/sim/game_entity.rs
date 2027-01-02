//! Identity, spatial state and sparse attachments of a live actor.
//!
//! The entity store pairs each actor with its per-frame component columns.
//! Construction produces both parts together. The wire view owns save order
//! independently of the in-memory layout.

#[cfg(test)]
use crate::sim::ammo::TechnoAmmo;
#[cfg(test)]
use crate::sim::cloak_disguise::CloakRuntime;
#[cfg(test)]
use crate::sim::combat::Health;
#[cfg(test)]
use crate::sim::entity_store::HotStatus;
use crate::sim::intern::InternedId;

#[cfg(any(test, feature = "test-support"))]
pub(crate) use vera20k_sim_world::sim::authority_tokens::NameNote;
pub(in crate::sim) use vera20k_sim_world::sim::game_entity_state::ActorInit;
pub(crate) use vera20k_sim_world::sim::game_entity_state::DistributedFireCandidate;
pub use vera20k_sim_world::sim::game_entity_state::SlaveSlot;
pub use vera20k_sim_world::sim::game_entity_state::TetherSlot;
pub use vera20k_sim_world::sim::game_entity_state::{
    BARREL_LEVEL, BuildingPart, GameEntity, GameEntityWire, GameEntityWireRef, GeneratedTechnoInit,
    Seldom, clear_legacy_bomb_decode, clear_legacy_miner_decode, clear_legacy_slave_manager_decode,
    clear_legacy_spawn_manager_decode, read_early_columns, unlimbo_barrel_target,
};
pub(crate) use vera20k_sim_world::sim::game_entity_state::{
    take_legacy_bombs, take_legacy_miners, take_legacy_slave_managers, take_legacy_spawn_managers,
};
// The recoil state type, owned by the `EntityStore` column in
// `sim-world`: re-exported so `world_spawn`'s construction staging and
// the store's closed API share one path in this crate too.
pub use vera20k_sim_world::sim::game_entity::voxel_recoil_state;

mod attach_effect;
mod emp;
mod foot_air;
mod pip_fill;
mod type_conversion;
#[cfg(all(test, tests_sim_c_g))]
mod wire_world_tests;

pub use pip_fill::rounded_pip_quantity;

pub(crate) use crate::sim::gate_runtime::BuildingGateRuntime;
pub(crate) use attach_effect::apply_ares_attach_effect_detonation;
pub(crate) use attach_effect::destroy_ares_attach_effects;
pub(crate) use attach_effect::limbo_ares_attach_effects;
pub(crate) use attach_effect::update_ares_attach_effects;
pub(crate) use attach_effect::validate_attached_stats_after_restore;
pub(crate) use emp::ares_cell_spread_items;
pub(crate) use emp::ares_cell_spread_technos;
pub(crate) use emp::copy_ares_emp_to_undeployed;
pub(crate) use emp::finish_ares_emp_recovery;
pub(crate) use emp::update_ares_emp_operability;
pub(crate) use type_conversion::ares_surface_conversion;
pub(crate) use type_conversion::store_techno_type;

/// Fixture writes that run a runtime owner's transition: the mission
/// authority's queue and commence, and the piggyback locomotor's suspension.
#[cfg(any(test, feature = "test-support"))]
pub trait GameEntityFixtures {
    fn install_building_up(
        &mut self,
        stage: &mut crate::sim::stage::StageClass,
        mission: &mut crate::sim::mission::MissionCom,
        entry: crate::sim::building_construction::BuildingUp,
        now: i32,
    );

    fn finish_building_construction_for_test(
        &mut self,
        stage: &mut crate::sim::stage::StageClass,
        mission: &mut crate::sim::mission::MissionCom,
    );

    fn install_teleport_state_for_test(
        &mut self,
        state: Option<vera20k_sim_world::sim::movement::teleport_state::TeleportState>,
    );
}

#[cfg(any(test, feature = "test-support"))]
impl GameEntityFixtures for GameEntity {
    fn install_building_up(
        &mut self,
        stage: &mut crate::sim::stage::StageClass,
        mission: &mut crate::sim::mission::MissionCom,
        entry: crate::sim::building_construction::BuildingUp,
        now: i32,
    ) {
        use crate::sim::building_construction::ConstructionEntry;
        let (control, mode) = entry.into_parts();
        self.bind_building_construction_control(control);
        self.begin_building_body(
            stage,
            *mission,
            crate::sim::building_construction::BuildingBodyMode::Construction,
            now,
        );
        crate::sim::mission::authority::queue_entity_mission_deferred(
            self,
            mission,
            crate::sim::mission::MissionId::from_known(
                crate::sim::mission::MissionType::Construction,
            ),
        );
        match mode {
            ConstructionEntry::Queued => {}
            ConstructionEntry::Commenced => {
                crate::sim::mission::authority::commence_entity_mission(self, mission, now as u32);
            }
            ConstructionEntry::DeployReady => self.mission_leaf.set_building_ready_latch(1),
            ConstructionEntry::WatchingReady => {
                crate::sim::mission::authority::commence_entity_mission(self, mission, now as u32);
                mission.set_handler_state(1);
                self.mission_leaf.set_building_ready_latch(1);
            }
        }
    }

    fn finish_building_construction_for_test(
        &mut self,
        stage: &mut crate::sim::stage::StageClass,
        mission: &mut crate::sim::mission::MissionCom,
    ) {
        crate::sim::mission::authority::queue_entity_mission_deferred(
            self,
            mission,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        );
        crate::sim::mission::authority::commence_entity_mission(self, mission, 0);
        self.initialize_building_idle_body(stage, 0);
        self.mission_leaf.set_building_ready_latch(0);
    }

    fn install_teleport_state_for_test(
        &mut self,
        state: Option<vera20k_sim_world::sim::movement::teleport_state::TeleportState>,
    ) {
        if self
            .locomotor
            .as_ref()
            .is_none_or(|l| !l.has_teleport_instance())
        {
            if state.is_none() {
                return;
            }
            let teleport = crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Teleport,
            );
            if let Some(active) = self.locomotor.take() {
                // Supplied Foot warp flags must not reclassify an already
                // active Walk/Drive fixture or discard its paid state. Keep
                // the effect in the same suspended-instance view used above.
                self.locomotor = Some(
                    crate::sim::movement::locomotion::piggyback::suspend_effect_for_test(
                        active, teleport,
                    ),
                );
            } else {
                self.locomotor = Some(teleport);
            }
        }
        let runtime = self
            .locomotor
            .as_mut()
            .unwrap()
            .teleport_instance_for_test_mut()
            .unwrap();
        runtime.install_state_for_test(state);

    }
}

/// [`GameEntityFixtures`] run through the store: the entity's stage and
/// mission come from its hot row.
#[cfg(any(test, feature = "test-support"))]
pub trait EntityStoreFixtures {
    fn install_building_up_for_test(
        &mut self,
        stable_id: u64,
        entry: crate::sim::building_construction::BuildingUp,
        now: i32,
    );

    fn finish_building_construction_for_test(&mut self, stable_id: u64);
}

#[cfg(any(test, feature = "test-support"))]
impl EntityStoreFixtures for crate::sim::entity_store::EntityStore {
    fn install_building_up_for_test(
        &mut self,
        stable_id: u64,
        entry: crate::sim::building_construction::BuildingUp,
        now: i32,
    ) {
        if let Some((entity, mut hot)) = self.hot_slot_mut(stable_id) {
            let (stage, mission) = hot.stage_and_mission_mut();
            entity.install_building_up(stage, mission, entry, now);
        }
    }

    fn finish_building_construction_for_test(&mut self, stable_id: u64) {
        if let Some((entity, mut hot)) = self.hot_slot_mut(stable_id) {
            let (stage, mission) = hot.stage_and_mission_mut();
            entity.finish_building_construction_for_test(stage, mission);
        }
    }
}

/// The GameEntity queries that read world state the runtime owns: the fog
/// and house alliances a disguise asks about.
pub trait GameEntityRuntime {
    /// vtable `+0xC8` `IsDisguisedTo(observer)` for a represented object: the
    /// inputs of [`is_disguised_to`](crate::sim::cloak_disguise::is_disguised_to) read from live state. `HouseClass::IsAlliedWith
    /// @ 0x004F9A90` is one-way (the asker's ally bits): the object's owner asks
    /// about the observer, then the observer about the house it wears (`+0x51C`).
    /// Unit746750/Infantry5227F0; DrawExtras6F5357 also consumes this query.
    /// Callers: `Evaluate_Candidate` (`0x006F84B1`), `ShouldRetaliate`
    /// (`0x00708899`) and `UnitClass::Should_Crush_It` (`0x00743A26`).
    fn is_disguised_to(
        &self,
        observer: InternedId,
        fog: Option<&crate::sim::vision::FogState>,
        alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool;

    /// Whether `player` sees this object disguised with no house behind it:
    /// `+0xC8` ([`Self::is_disguised_to`]) with `+0xD0(1)`
    /// ([`GameEntity::disguise_house`]) NULL, as for a Mirage worn as terrain to an
    /// enemy that cannot see through it. DrawExtras then skips the hover
    /// health bar (`0x006F5E4B..0x006F5E70`), Flash skips its write and
    /// `ObjectClass::Is_Selectable` (`+0x138`, `0x005F6C30`) refuses.
    fn disguise_hides_house_from(
        &self,
        player: InternedId,
        fog: Option<&crate::sim::vision::FogState>,
        alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool;
}

impl GameEntityRuntime for GameEntity {
    fn is_disguised_to(
        &self,
        observer: InternedId,
        fog: Option<&crate::sim::vision::FogState>,
        alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool {
        let Some(disguise) = self.active_disguise() else {
            return false;
        };
        // Building and Aircraft keep the Techno base (`0x0041C020`): the raw
        // `+0x1D8` flag, whoever asks.
        if matches!(
            self.category(),
            crate::map::entities::EntityCategory::Structure
                | crate::map::entities::EntityCategory::Aircraft
        ) {
            return disguise.disguised();
        }
        let allied = |asker: InternedId, other: InternedId| {
            crate::sim::combat::combat_weapon::is_ally_by_object(alliances, interner, asker, other)
        };
        crate::sim::cloak_disguise::is_disguised_to(
            disguise.disguised(),
            allied(self.owner(), observer),
            fog.is_some_and(|fog| {
                fog.detects_disguise_for_house(observer, self.position.rx(), self.position.ry())
            }),
            disguise
                .disguised_as_house()
                .is_some_and(|fake| allied(observer, fake)),
            disguise.disguised_as_house().is_some(),
        )
    }

    fn disguise_hides_house_from(
        &self,
        player: InternedId,
        fog: Option<&crate::sim::vision::FogState>,
        alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool {
        self.disguise_house(true, Some(player), false).is_none()
            && self.is_disguised_to(player, fog, alliances, interner)
    }
}

/// AircraftUnlimbo4143A8..4143F2, only after Foot placement succeeds.
/// GetWeapon(0) uses the same tier/slot authority as production combat.
/// Phobos `IsALoaner` supplies the whole +3D4 answer when authored.
pub(crate) fn retain_aircraft_unlimbo_control(
    entity: &mut GameEntity,
    rules: &crate::rules::ruleset::RuleSet,
    type_id: &str,
) {
    if !entity.category().is_aircraft() {
        return;
    }
    let Some(object) =
        rules.object_in_category(crate::rules::object_type::ObjectCategory::Aircraft, type_id)
    else {
        return;
    };
    // Phobos AircraftClass_UnLimbo_CargoPlane @ 0x4143A8: an authored
    // IsALoaner writes +0x3D4 and skips the stock branches below;
    // SkipGameCode 0x4143F2 resumes at the UnLimbo tail.
    if rules.phobos()
        && let Some(is_a_loaner) = object.phobos_is_a_loaner()
    {
        entity.seldom.mission_only.apply_is_a_loaner(is_a_loaner);
        return;
    }
    let camera =
        crate::sim::combat::combat_weapon::primary_for_tier(object, entity.veterancy.rank())
            .and_then(|id| rules.weapon(id))
            .is_some_and(|weapon| weapon.camera);
    if !object.selectable || !object.landable || camera {
        entity.seldom.mission_only.mark();
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    /// Ares ReloadAmount/EmptyReloadAmount (Ares.dll 10047A70, hook
    /// 0x6FB05B): Reload adds `EmptyReloadAmount` to an empty count, else
    /// `ReloadAmount`, capped by `Ammo=`; a negative amount stops at zero.
    #[test]
    fn ares_reload_adds_the_type_amounts() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n1=DRAIN\n[MTNK]\nAmmo=5\nReload=10\nReloadAmount=2\n\
             EmptyReloadAmount=4\n[DRAIN]\nAmmo=5\nReload=10\nReloadAmount=-3\n",
            ))
            .unwrap();
        let reload = |name: &str, from: i32| {
            let object = rules.object(name).unwrap();
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(5);
            ammo.set_current_for_test(from);
            entity.install_ammo_for_test(Some(ammo));
            entity.reload_techno_ammo(object, 0, rules.ares());
            entity.ammo().unwrap().current()
        };
        assert_eq!(
            (reload("MTNK", 0), reload("MTNK", 1), reload("MTNK", 4)),
            (4, 3, 5)
        );
        assert_eq!((reload("DRAIN", 4), reload("DRAIN", 2)), (1, 0));
    }

    /// StartReloading6FB080's `Reload + ReloadIncrement * q * q` with `q` the
    /// ammo count over `PipWrap=`: the overflowing pair (`i32::MIN` over -1)
    /// no longer panics, and an ordinary pair keeps IDIV's quotient.
    #[test]
    fn reload_duration_divides_by_pip_wrap_without_overflow() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=ODD\n1=WRAP\n\
                 [ODD]\nAmmo=5\nReload=10\nReloadIncrement=1\nPipWrap=-1\n\
                 [WRAP]\nAmmo=9\nReload=10\nReloadIncrement=1\nPipWrap=2\n",
            ))
            .unwrap();
        let duration = |name: &str, current: i32| {
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(5);
            ammo.set_current_for_test(current);
            entity.install_ammo_for_test(Some(ammo));
            entity.start_reloading_ammo(rules.object(name).unwrap(), 0);
            entity.ammo_reload_timer().remaining(0)
        };
        // i32::MIN wraps; MIN * MIN wraps to 0, so the clock runs Reload.
        assert_eq!(duration("ODD", i32::MIN), 10);
        // -7 / 2 truncates toward zero to -3: 10 + 9.
        assert_eq!(duration("WRAP", -7), 19);
    }

    /// Phobos `ScaleReloadDurationForVeterancy` (`Ext/Techno/Hooks.Firing.cpp:1180-1218`):
    /// the `RELOAD`/`EMPTY_RELOAD` rank abilities scale both `StartReloading`
    /// durations by the type key, falling back to the `[General]` pair and
    /// finally `VeteranReload`; rookies and the Phobos-off path are unchanged.
    #[test]
    fn veteran_reload_scales_start_reloading_for_promoted_abilities() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(
                "[General]\nPhobos=yes\nVeteranReload=0.5\nVeteranEmptyReload=2\n\
                 [VehicleTypes]\n0=TANK\n1=OVERRIDE\n\
                 [TANK]\nAmmo=2\nReload=20\nEmptyReload=40\n\
                 VeteranAbilities=RELOAD\nEliteAbilities=EMPTY_RELOAD\n\
                 [OVERRIDE]\nAmmo=2\nReload=20\nVeteranAbilities=RELOAD\n\
                 VeteranReload=0.25\n",
            ),
        )
        .unwrap();
        let duration = |name: &str, rank: u16, current: i32| {
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(2);
            ammo.set_current_for_test(current);
            entity.install_ammo_for_test(Some(ammo));
            entity.veterancy.set_rank_for_test(rank);
            entity.start_reloading_ammo_with_rules(rules.object(name).unwrap(), &rules, 0);
            entity.ammo_reload_timer().remaining(0)
        };
        // Rookie: no ability.
        assert_eq!(duration("TANK", 0, 1), 20);
        // Veteran: RELOAD applies the global 0.5 to the normal clock.
        assert_eq!(duration("TANK", 100, 1), 10);
        // Elite: EMPTY_RELOAD uses the empty arm and the global 2.0.
        assert_eq!(duration("TANK", 200, 0), 80);
        // A type key overrides the global.
        assert_eq!(duration("OVERRIDE", 100, 1), 5);
    }

    fn native_cloak_fixture() -> &'static serde_json::Value {
        crate::test_fixture::json("tools/procedural_drawing_oracle/translucent_blitter_a.json")
    }

    #[test]
    fn visual_character_matches_original_executed_transition_controls() {
        let native = native_cloak_fixture();
        let rows = native["cloak_transition"].as_array().unwrap();
        assert_eq!(rows.len(), 256);
        let entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 20);
        for row in rows {
            let mut cloak = CloakRuntime::new(0);
            cloak.set_state_for_test(row["state"].as_i64().unwrap() as i32);
            cloak.set_depth_for_test(row["depth"].as_i64().unwrap() as u32);
            let owned = row["owned"].as_bool().unwrap();
            let query = if row["force"].as_bool().unwrap() {
                crate::sim::cloak_disguise::VisualCharacterQuery::sensor(false, false, false)
            } else {
                crate::sim::cloak_disguise::VisualCharacterQuery::screen(
                    true, false, false, false, false, false,
                )
            };
            assert_eq!(
                entity.visual_character(
                    Some(&cloak),
                    row["stage"].as_i64().unwrap() as i32,
                    false,
                    owned,
                    query
                ),
                row["character"].as_u64().unwrap() as u8,
                "native control {row}"
            );
        }
    }

    #[test]
    fn live_contacts_are_per_entity_and_idempotent() {
        let mut contacted = GameEntity::test_default(1, "MTNK", "Americans", 30, 40);
        let unrelated = GameEntity::test_default(2, "MTNK", "Americans", 31, 40);

        contacted.mark_live_contact_with(100);
        contacted.mark_live_contact_with(100);

        assert_eq!(contacted.seldom.radio_contacts.len(), 1); // idempotent — one slot used
        assert!(contacted.has_live_contact_with(100));
        assert!(!unrelated.has_live_contact_with(100));

        contacted.clear_live_contact_with(100);
        assert!(!contacted.has_live_contact_with(100));
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn lifecycle_authority_state_axes_are_independent() {
        use crate::sim::world::ObjectLifecycle;

        let e = GameEntity::test_default(1, "E1", "Americans", 3, 3);
        let mut status = HotStatus::default();
        let mut order = crate::sim::world::LogicVector::new();
        assert_eq!(status.lifecycle(), ObjectLifecycle::default());
        assert!(!order.contains(e.stable_id()));
        assert!(!e.seldom.removal_facts.dirty_rect_eligible());
        assert!(!e.seldom.kill_record.is_recorded());

        // Exercise every combination without deriving one fact from another.
        for bits in 0u8..64 {
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(bits & 0b00_0001 != 0);
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(bits & 0b00_0010 != 0);
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(bits & 0b00_0100 != 0);
            order.set_order_for_test(if bits & 0b00_1000 != 0 {
                vec![e.stable_id()]
            } else {
                vec![]
            });
            status
                .death_mut_for_test()
                .set_dying_for_test(bits & 0b01_0000 != 0);
            let mut health = Health::new(0);
            health.set_for_test(if bits & 0b10_0000 != 0 { 1 } else { 0 });

            assert_eq!(status.is_object_alive(), bits & 0b00_0001 != 0);
            assert_eq!(status.in_limbo(), bits & 0b00_0010 != 0);
            assert_eq!(status.cell_marked(), bits & 0b00_0100 != 0);
            assert_eq!(order.contains(e.stable_id()), bits & 0b00_1000 != 0);
            assert_eq!(status.is_dying(), bits & 0b01_0000 != 0);
            assert_eq!(health.is_alive(), bits & 0b10_0000 != 0);
            assert_eq!(
                status.is_active(),
                status.lifecycle().object_alive() && !status.death().is_dying(),
            );
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod mission_shadow_tests {
    use super::*;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    #[test]
    fn mission_round_trips_through_serde() {
        let e = GameEntity::test_default(1, "E1", "Americans", 3, 3);
        let mut hot = crate::sim::entity_store::HotRow::constructed(0, 100);
        hot.mission_mut_for_test()
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Attack),
                suspended: MissionId::NONE,
                queued: MissionId::from_known(MissionType::Guard),
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 99,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        let wire = GameEntityWireRef::from_parts(
            &e,
            hot,
            None,
            &crate::util::sparse::Sparse::EMPTY,
            None,
            None,
            crate::sim::combat::BerserkState::CALM,
            None,
            &crate::util::sparse::Sparse::EMPTY,
            None,
            &crate::util::sparse::Sparse::EMPTY,
            None,
            None,
            &crate::sim::combat::parasite_state::FootParasite::UNLINKED,
            0,
            false,
        );
        let json = serde_json::to_string(&wire).expect("serialize entity");
        assert!(
            json.contains("mission"),
            "mission must round-trip — present in serialized form"
        );
        let restored: GameEntityWire = serde_json::from_str(&json).expect("deserialize entity");
        let (_, restored_hot, _, _, _, _, _, _, _, _, _, _, _, _, _, _) = restored.into_parts();
        assert_eq!(
            restored_hot.mission().current(),
            MissionId::from_known(MissionType::Attack)
        );
        assert_eq!(
            restored_hot.mission().queued(),
            MissionId::from_known(MissionType::Guard)
        );
        assert_eq!(restored_hot.mission().ai_counter(), 99);
    }
}
