//! Native DropAsBomb/ObjectAI fall corpus checks.
//!
//! The corpus is produced by `hover_speed_altitude.py --drop-as-bomb` and its
//! native sidecar pins the retail executable. These checks exercise the shared
//! object fall state and x87 free-fall conversion without duplicating the
//! production implementation. The caller module includes this file under
//! `#[cfg(test)]`.

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::world::{FrameEffects, Simulation};

    fn vectors() -> Vec<serde_json::Value> {
        serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/drop_as_bomb.json",
        ))
        .expect("drop-as-bomb native corpus")
    }

    fn int(row: &serde_json::Value, key: &str, default: i32) -> i32 {
        row.get(key)
            .and_then(serde_json::Value::as_i64)
            .map_or(default, |value| value as i32)
    }

    // The stock free-fall gravity these executions record; Ares 3.0
    // ObjectClass_Update_MaxFallRate (10049BA0, hook 0x5F3FB2) steps by the
    // type's FallRate.* and selects by the Parachute pointer instead
    // (`object_fall::tests::ares_fall_rate_steps_by_type_and_parachute_pointer`).
    #[test]
    fn production_object_ai_free_fall_matches_native_rate_and_caps() {
        for row in vectors().into_iter().filter(|row| {
            row["input"]["kind"] == "fall"
                && matches!(
                    row["input"]["name"].as_str().unwrap(),
                    "free_rate_0"
                        | "free_rate_-1"
                        | "free_rate_-2"
                        | "free_rate_-98"
                        | "free_rate_-99"
                        | "free_rate_-100"
                        | "free_rate_2"
                        | "custom_free_cap"
                        | "unmarked"
                        | "dead_grounding"
                        | "negative_health"
                        | "parachute_landing"
                        | "not_falling_bomb"
                        | "limbo_keeps_rate"
                )
        }) {
            let input = &row["input"];
            let mut rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
            rules.general.parachute_max_fall_rate = int(input, "parachute_cap", -3);
            rules.general.no_parachute_max_fall_rate = int(input, "free_cap", -100);
            let mut sim = Simulation::new();
            sim.interner = crate::sim::intern::test_interner();
            let mut entity = GameEntity::test_default(1, "E1", "Americans", 10, 10);
            let z = int(input, "z", 416);
            if input["parachuted"].as_i64() != Some(1) {
                entity.position.set_exact_z_leptons_for_test(Some(z));
            }
            sim.substrate.entities.insert(entity);
            sim.substrate.entities.set_fall_rate_for_test(1, int(input, "rate", 0));
            if input["parachuted"].as_i64() == Some(1) {
                sim.substrate.entities.begin_parachute_fall(1, z);
                sim.substrate.entities.set_attached_anim_flag(1, true);
            } else {
                sim.substrate.entities.begin_bomb_fall(1);
            }
            if int(input, "falling", 1) == 0 {
                sim.substrate.entities.finish_fall(1);
            }
            sim.substrate
                .entities
                .health_mut_for_test(1)
                .unwrap()
                .set_for_test(int(input, "health", 100));
            sim.substrate
                .entities
                .status_mut_for_test(1)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(int(input, "limbo", 0) != 0);
            sim.object_ai_fall(1, &rules, None, &mut FrameEffects::default())
                .expect("production object falling AI");
            let entity = sim
                .substrate
                .entities
                .get(1)
                .expect("fall control retained");
            assert_eq!(
                sim.substrate.entities.fall_rate(1),
                int(&row, "rate", 0),
                "{}",
                input["name"]
            );
            assert_eq!(
                entity.position.exact_z_leptons(),
                Some(int(&row, "z", 0)),
                "{}",
                input["name"]
            );
            assert_eq!(
                sim.substrate.entities.is_falling_down(1),
                row["falling"].as_bool().unwrap(),
                "{}",
                input["name"]
            );
        }
    }

    #[test]
    fn production_drop_preserves_native_rate_z_and_lifecycle_bits() {
        let vectors = vectors();
        let row = vectors
            .iter()
            .find(|row| row["input"]["name"] == "standing_rate_kept")
            .unwrap();
        let mut sim = Simulation::new();
        let mut entity = GameEntity::test_default(1, "E1", "Americans", 10, 10);
        entity.position.set_exact_z_leptons_for_test(Some(416));
        sim.substrate.entities.insert(entity);
        sim.substrate
            .entities
            .set_fall_rate_for_test(1, int(&row["input"], "rate", 0));
        let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status.set_on_bridge_for_test(true);
        sim.drop_as_bomb(1, crate::sim::world::UninitContext::default());
        let (entity, status) = sim.substrate.entities.get_with_status(1).unwrap();
        assert_eq!(
            sim.substrate.entities.is_falling_down(1),
            row["falling"].as_bool().unwrap()
        );
        assert_eq!(
            sim.substrate.entities.was_dropped_as_bomb(1),
            row["bomb"].as_bool().unwrap()
        );
        assert_eq!(status.on_bridge(), row["bridge"].as_bool().unwrap());
        assert_eq!(entity.position.exact_z_leptons(), Some(int(row, "z", 0)));
        assert_eq!(sim.substrate.entities.fall_rate(1), int(row, "rate", 0));
        assert!(!sim.substrate.entities.is_parachuted(1));
    }

    #[test]
    fn retained_fall_rate_and_bomb_state_survive_snapshot_and_affect_hash() {
        use crate::sim::house_state::HouseState;
        use crate::sim::rng::SimRng;
        use crate::sim::snapshot::GameSnapshot;

        let mut sim = Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        sim.scenario_rng = SimRng::new(0);
        let house = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(house, 0, None, true, 0, 10));
        let id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert(GameEntity::test_default(id, "E1", "Americans", 10, 10));
        let plain = sim.state_hash();
        sim.substrate.entities.set_fall_rate_for_test(id, -17);
        let rate_only = sim.state_hash();
        assert_ne!(plain, rate_only, "retained inactive rate affects the hash");
        sim.substrate.entities.begin_bomb_fall(id);
        sim.substrate.entities.finish_fall(id);
        assert_ne!(
            rate_only,
            sim.state_hash(),
            "inactive bomb provenance affects the hash"
        );

        let bytes = GameSnapshot::save(&sim, 0, 0, "retained object fall", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert!(!restored.substrate.entities.is_falling_down(id));
        assert!(!restored.substrate.entities.is_parachuted(id));
        assert!(restored.substrate.entities.was_dropped_as_bomb(id));
        assert_eq!(restored.substrate.entities.fall_rate(id), -17);
        assert_eq!(restored.state_hash(), sim.state_hash());

        restored.substrate.entities.begin_bomb_fall(id);
        assert_eq!(
            restored.substrate.entities.fall_rate(id),
            -17,
            "a later DropAsBomb resumes the saved rate"
        );
    }
}
