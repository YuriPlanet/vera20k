//! The shared Techno ammo (`+0x2FC`) owner, including an aircraft's pending
//! release (`+0x6C8`) and dock (`+0x6CC`). Building442C81..442C92,
//! Unit735592..7355A8,
//! Infantry517D69..517D7A and Aircraft414033..41404B initialize the same
//! signed count from InitialAmmo, falling back to Ammo only for exactly -1.
//! Chrono reinforcement65ED83..65EDC8 reads/decrements that count even on
//! an unlimited-ammo ground unit; it is not a separate formation counter.
//!
//! The airfield loop itself is native: the aircraft's idle mode, Mission_Guard
//! and Mission_Enter (`sim::aircraft`) find a dock through
//! [`Simulation::aircraft_find_docking_bay`] and fly to the pad its radio
//! contact slot names; the dock's own Mission_Repair reloads it
//! (`docking::airfield_reload`).
//!
//! [`Simulation::aircraft_find_docking_bay`]: crate::sim::world::Simulation::aircraft_find_docking_bay
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

pub use vera20k_sim_world::sim::ammo_state::TechnoAmmo;

impl crate::sim::world::Simulation {
    /// A Wasm module's `Ammo` write and `AddAmmo` action: object `id`'s
    /// count through its ammo owner, clamped to the type's `Ammo=`
    /// (`TechnoAmmo::set_clamped`), then StartReloading (`0x006FB080`).
    /// `Refused` for an object without ammo or a positive `Ammo=`.
    pub fn set_ammo(
        &mut self,
        id: u64,
        count: i64,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> vera20k_wasm_ext_abi::Status {
        use vera20k_wasm_ext_abi::Status;
        let Some(entity) = self.substrate.entities.get(id) else {
            return Status::Gone;
        };
        let Some(object) = crate::sim::world::entity_object_type(&self.interner, entity, rules)
        else {
            return Status::Refused;
        };
        let now = self.session.binary_frame() as i32;
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return Status::Gone;
        };
        let written = entity
            .ammo_mut()
            .is_some_and(|ammo| ammo.set_clamped(count, object.ammo));
        if !written {
            return Status::Refused;
        }
        crate::sim::transport_reloaders::start_reloading_ammo_with_shared(
            &mut self.substrate.entities,
            &self.interner,
            rules,
            id,
            now,
        );
        Status::Ok
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;

    #[test]
    fn chrono_reinforcement_signed_decrement_matches_original_dec() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/trigger_chrono_reinforcement.json",
        ))
        .unwrap();
        let rows = corpus["ammo_decrement"]["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        for row in rows {
            let before = i32::try_from(row["before"].as_i64().unwrap()).unwrap();
            let after = i32::try_from(row["after"].as_i64().unwrap()).unwrap();
            let mut ammo = TechnoAmmo::new(before);
            assert_eq!(ammo.add(-1), after, "original65EDC8 DEC from {before}");
        }
    }
}
