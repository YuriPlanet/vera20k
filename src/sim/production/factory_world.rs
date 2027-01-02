// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Thin world-side adapters bridging `vera20k-sim`'s `Simulation`, `Houses`,
//! `EntityStore`, and `PowerStates` to `vera20k-sim-production`'s vertical
//! production scheduler and build-time engine.

use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_tracking::FactorySlot;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::power_system::PowerStates;
use crate::sim::world::{Simulation, entity_object_type};
use crate::util::native_x87::NativeF32Bits;

use super::factory::HeldBuildDuration;
use super::{
    InstantBuildRequest, LiveProductionRules, LiveWrite, PendingObject, ProductionState,
    ProductionSweepSummary, StepPayment, TimeToBuildInputs, compute_time_to_build,
};

#[cfg(any(test, feature = "test-support"))]
use super::factory::CreditWalletTest;

#[cfg(any(test, feature = "test-support"))]
impl CreditWalletTest for crate::sim::economy::Economy {
    fn available_money(&self) -> i32 {
        crate::sim::economy::Economy::available_money(self)
    }

    fn spend_money(&mut self, amount: i32) {
        crate::sim::economy::Economy::spend_money(self, amount);
    }
}

impl HeldBuildDuration for Simulation {
    fn held_time_to_build(&self, rules: &RuleSet, held: &PendingObject) -> i32 {
        held_time_to_build(
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            &self.power_states,
            self.production.live_rules(),
            rules,
            held,
        )
    }
}

impl Simulation {
    /// Apply one allowlisted in-match production rule edit from a Wasm module
    /// and schedule the end-of-phase rate refresh.
    pub fn write_live_rule(
        &mut self,
        rules: &RuleSet,
        section: &str,
        key: &str,
        value: &str,
    ) -> LiveWrite {
        let written = self.production.write_live_rule(rules, section, key, value);
        if matches!(written, LiveWrite::Written) {
            self.ext_modules.note_live_rule_write();
        }
        written
    }
}

/// Drive `vera20k-sim-production`'s deterministic frame sweep against `Houses`,
/// keeping credit balances owned by `Houses` while production owns stepping,
/// charge calculation, stalling, and completion transitions.
pub(super) fn step_available_factories(
    production: &mut ProductionState,
    houses: &mut Houses,
    frame: u32,
    instant_requests: &[InstantBuildRequest],
    producers: Option<&EntityStore>,
) -> ProductionSweepSummary {
    let mut sweep = production.begin_frame_sweep(frame, instant_requests);
    while let Some(due) = sweep.next_due_step() {
        // House queues can switch producers. Individual queues stay tied to
        // their building. Suspending an AI order would make it abandon the job.
        use super::FactoryHolder::{Building, PlayerBuilding};
        if let Some(entities) = producers
            && let Building(id) | PlayerBuilding(id, _) = due.holder
            && entities
                .get(id)
                .is_some_and(|entity| entity.temporal().is_warped())
        {
            sweep.resolve_step(StepPayment::FrozenProducer);
            continue;
        }
        let payment = match houses.get_mut(&due.owner) {
            None => StepPayment::MissingHouse,
            Some(house) if house.economy().available_money() >= due.charge => {
                house.economy_mut().spend_money(due.charge);
                StepPayment::Paid
            }
            Some(_) => StepPayment::InsufficientFunds,
        };
        sweep.resolve_step(payment);
    }
    sweep.finish()
}

#[cfg(test)]
pub(super) fn step_factories_with_houses(
    production: &mut ProductionState,
    houses: &mut Houses,
    frame: u32,
    instant_requests: &[InstantBuildRequest],
) -> ProductionSweepSummary {
    step_available_factories(production, houses, frame, instant_requests, None)
}

/// Resolve build-time inputs for `owner` building `obj` from live rules,
/// house multipliers, cached power state, and factory count.
pub(super) fn time_to_build_inputs(
    interner: &StringInterner,
    houses: &Houses,
    power_states: &PowerStates,
    live: &LiveProductionRules,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> TimeToBuildInputs {
    let country_multiplier = houses.get(&owner).map_or(NativeF32Bits::ONE, |house| {
        rules.country_build_time_mult_for_type(interner.resolve(house.house_type_id()), obj)
    });
    let (power_output, power_drain) = power_states
        .get(&owner)
        .map_or((0, 0), |power| power.effective_totals());
    let slot = FactorySlot::of(FactoryType::for_category(obj.category), obj.naval);
    let factory_count = houses.get(&owner).map_or(0, |house| {
        house.tracking().factory_count_for_multiple_factory(slot)
    });
    TimeToBuildInputs {
        cost: obj.cost,
        build_speed: live.build_speed(rules),
        country_multiplier,
        build_time_multiplier: live.build_time_multiplier(obj),
        power_output,
        power_drain,
        low_power_penalty: rules.production.low_power_penalty_modifier,
        min_low_power_speed: rules.production.min_low_power_production_speed,
        max_low_power_speed: rules.production.max_low_power_production_speed,
        factory_count,
        multiple_factory: rules.production.multiple_factory,
        wall: obj.wall_build_speed_applies(),
        wall_coefficient: rules.production.wall_build_speed_coefficient,
    }
}

/// Read-only estimate for one additional contributor to the same native
/// shared factory slot. Like the AP022 investment survey, both estimates use
/// the same current rules, power and house multipliers; only count differs.
pub fn extra_factory_duration(
    sim: &Simulation, rules: &RuleSet, owner: InternedId, obj: &ObjectType,
) -> Option<(i32, i32)> {
    if sim.uses_per_factory_commands(rules, owner) {
        return None;
    }
    let mut inputs = time_to_build_inputs(
        sim.interner(), sim.houses(), sim.power_states(),
        sim.production().live_rules(), rules, owner, obj,
    );
    if inputs.factory_count == 0 { return None; }
    let factor = sim.houses().get(&owner)?.module_build_time_factor();
    let duration = |inputs: &TimeToBuildInputs| {
        let time = compute_time_to_build(inputs, rules.ares_form(), obj.ares_production(), factor);
        i32::from(super::factory::build_step_rate(time)) * i32::from(super::PRODUCTION_STEPS)
    };
    let before = duration(&inputs);
    inputs.factory_count = inputs.factory_count.saturating_add(1);
    Some((before, duration(&inputs)))
}

/// Compute total build time in frames for `owner` building `obj`, optionally
/// forcing single-factory speed for independent per-building queues.
pub(super) fn object_time_to_build_with_speed(
    interner: &StringInterner,
    houses: &Houses,
    power_states: &PowerStates,
    live: &LiveProductionRules,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    single_factory_speed: bool,
) -> i32 {
    let mut inputs = time_to_build_inputs(interner, houses, power_states, live, rules, owner, obj);
    if single_factory_speed {
        inputs.factory_count = 1;
    }
    let factor = houses
        .get(&owner)
        .map_or(1 << 16, |house| house.module_build_time_factor());
    compute_time_to_build(&inputs, rules.ares_form(), obj.ares_production(), factor)
}

/// Compute total build time for a factory's currently held limbo entity,
/// using the entity's own owner (which may differ from the factory's owner
/// after a trigger ownership transfer).
pub(super) fn held_time_to_build(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    power_states: &PowerStates,
    live: &LiveProductionRules,
    rules: &RuleSet,
    held: &PendingObject,
) -> i32 {
    held_time_to_build_with_speed(
        entities,
        interner,
        houses,
        power_states,
        live,
        rules,
        held,
        false,
    )
}

pub(super) fn held_time_to_build_with_speed(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    power_states: &PowerStates,
    live: &LiveProductionRules,
    rules: &RuleSet,
    held: &PendingObject,
    single_factory_speed: bool,
) -> i32 {
    held.entity_id
        .and_then(|id| entities.get(id))
        .and_then(|entity| {
            entity_object_type(interner, entity, rules).map(|object| {
                object_time_to_build_with_speed(
                    interner,
                    houses,
                    power_states,
                    live,
                    rules,
                    entity.owner(),
                    object,
                    single_factory_speed,
                )
            })
        })
        .unwrap_or(0)
}

#[cfg(all(test, tests_sim_production))]
fn native_e2_head(
    reg: &super::FactoryRegistry,
    houses: &Houses,
    owner: InternedId,
    type_id: InternedId,
) -> serde_json::Value {
    let holder = super::FactoryHolder::House(owner, super::ProductionCategory::Infantry);
    let f = reg.factory(holder).unwrap();
    serde_json::json!({
        "stage": f.progress(),
        "rate": f.step_rate_frames(),
        "timer_start": f.step_timer().start_frame(),
        "timer_duration": f.step_timer().duration(),
        "balance": f.balance(),
        "on_hold": f.on_hold(),
        "suspended": f.suspended(),
        "changed": f.changed_for_test(),
        "latch": f.auto_resume_blocked_for_test(),
        "credits": houses[&owner].economy().credits(),
        "spent": houses[&owner].economy().spent_credits(),
        "held_type": f.object().map(|obj| { assert_eq!(obj.type_id, type_id); "E2" }),
        "held_id": f.object().and_then(|obj| obj.entity_id),
        "queue": f.queue().iter().map(|entry| { assert_eq!(entry.type_id, type_id); "E2" }).collect::<Vec<_>>()
    })
}

#[cfg(all(test, tests_sim_production))]
use super::{PRODUCTION_STEPS, ProductionCategory};

#[cfg(all(test, tests_sim_production))]
#[path = "factory_system_hold_tests.rs"]
mod system_hold_tests;

#[cfg(all(test, tests_sim_production))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::power_system::PowerState;
    use crate::sim::production::factory::native_time_to_build_inputs;
    use crate::sim::production::{
        FactoryHolder, FactoryRegistry, PRODUCTION_STEPS, ProductionCategory,
    };
    use crate::sim::timer::CdTimer;

    #[test]
    fn house_power_rate_rewrite_matches_native_statuses_clamps_and_armed_timer() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/house_power_consumers.json",
        ))
        .unwrap();
        let rows = corpus["rewrite_controls"].as_array().unwrap();
        assert_eq!(rows.len(), 9);
        for row in rows {
            let input = &row["input"];
            let cost = input["cost"].as_i64().unwrap() as i32;
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nBuildSpeed=.7\nMultipleFactory=.8\n\
                 LowPowerPenaltyModifier=1\nMinLowPowerProductionSpeed=.5\n\
                 MaxLowPowerProductionSpeed=.8\n[Countries]\n0=Americans\n\
                 [Americans]\nSide=GDI\n[VehicleTypes]\n0=PENDING\n\
                 [PENDING]\nCost={cost}\nStrength=100\nBuildTimeMultiplier=1\n\
                 [BuildingTypes]\n0=PRODUCER\n[PRODUCER]\nStrength=500\nFactory=UnitType\n",
            )))
            .unwrap();
            let mut sim = Simulation::with_seed(31);
            let owner = sim.interner.intern("Americans");
            let foreign = sim.interner.intern("Foreign");
            sim.houses
                .register(HouseState::new(owner, 0, Some(owner), true, 5000, 10));
            let producer_type = sim.interner.intern("PRODUCER");
            let (mut producer, producer_hot) = GameEntity::new_at_frame_zero_for_test(
                1,
                5,
                5,
                0,
                0,
                owner,
                Health::new(500),
                producer_type,
                EntityCategory::Structure,
                0,
                5,
                false,
            );
            *producer.tracking_facts_mut_for_test() = crate::sim::house_tracking::TrackingFacts::of(
                EntityCategory::Structure,
                rules.object("PRODUCER").unwrap(),
                &rules,
            );
            sim.substrate.entities.insert_pair((producer, producer_hot));
            sim.substrate
                .entities
                .status_mut_for_test(1)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(false);
            crate::sim::house_tracking::HouseTracking::register_factory(
                &mut sim.substrate,
                &mut sim.houses,
                1,
            );
            let mut power = PowerState::default();
            power.set_total_output_for_test(input["power_output"].as_i64().unwrap() as i32);
            power.set_total_drain_for_test(input["power_drain"].as_i64().unwrap() as i32);
            sim.power_states.map_mut_for_test().insert(owner, power);
            let type_id = sim.interner.intern("PENDING");
            let inputs = time_to_build_inputs(
                &sim.interner,
                &sim.houses,
                &sim.power_states,
                sim.production.live_rules(),
                &rules,
                owner,
                rules.object("PENDING").unwrap(),
            );
            let supplied = native_time_to_build_inputs(input);
            assert_eq!(inputs.cost, supplied.cost);
            assert_eq!(inputs.factory_count, supplied.factory_count);
            assert_eq!(inputs.build_speed, supplied.build_speed);
            assert_eq!(inputs.country_multiplier, supplied.country_multiplier);
            assert_eq!(inputs.build_time_multiplier, supplied.build_time_multiplier);
            assert_eq!(inputs.multiple_factory, supplied.multiple_factory);
            assert_eq!(inputs.low_power_penalty, supplied.low_power_penalty);
            assert_eq!(inputs.min_low_power_speed, supplied.min_low_power_speed);
            assert_eq!(inputs.max_low_power_speed, supplied.max_low_power_speed);

            let mut registry = FactoryRegistry::default();
            let statuses = row["statuses"].as_array().unwrap();
            assert_eq!(statuses.len(), 5);
            for (index, status) in statuses.iter().enumerate() {
                let timer_hex = row["timer_bytes_before"][index].as_str().unwrap();
                let word = |offset| {
                    let bytes: [u8; 4] = std::array::from_fn(|byte| {
                        u8::from_str_radix(&timer_hex[offset + byte * 2..offset + byte * 2 + 2], 16)
                            .unwrap()
                    });
                    i32::from_le_bytes(bytes)
                };
                assert_eq!(word(8), 0, "supplied native middle timer dword");
                let head_owner = if status == "foreign" { foreign } else { owner };
                let entity_id = (status != "null").then(|| {
                    let id = 1000 + index as u64;
                    sim.substrate
                        .entities
                        .insert_pair(GameEntity::new_at_frame_zero_for_test(
                            id,
                            0,
                            0,
                            0,
                            0,
                            head_owner,
                            Health::new(100),
                            type_id,
                            EntityCategory::Unit,
                            0,
                            5,
                            false,
                        ));
                    id
                });
                let building = 100 + index as u64;
                registry.create_building_factory_for_test(
                    building,
                    head_owner,
                    ProductionCategory::Vehicle,
                    type_id,
                    index as u64,
                    cost,
                );
                let f = registry.test_building_factory_mut(building).unwrap();
                f.set_object_for_test((status != "null").then_some(PendingObject {
                    type_id,
                    entity_id,
                    ..Default::default()
                }));
                f.set_progress_for_test(if status == "complete" {
                    PRODUCTION_STEPS
                } else {
                    12
                });
                f.set_suspended_for_test(status == "held" || status == "complete");
                f.set_on_hold_for_test(status == "held");
                f.set_balance_for_test(cost);
                f.set_step_rate_frames_for_test(77);
                f.set_step_timer_for_test(CdTimer::from_raw(word(0), word(16)));
            }
            let prior = registry.clone();
            *sim.production.factories_mut_for_test() = registry;
            super::super::factory_lifecycle::refresh_factory_rates_for_house(
                &sim.substrate.entities,
                &sim.interner,
                &mut sim.production,
                &sim.houses,
                &sim.power_states,
                &rules,
                owner,
            );
            let registry = sim.production.factories();
            for (index, actual) in registry.iter_insertion_ordered().iter().enumerate() {
                assert_eq!(
                    i64::from(actual.step_rate_frames()),
                    row["rates"][index].as_i64().unwrap(),
                    "cost{cost} output{} status{}",
                    input["power_output"],
                    statuses[index]
                );
                assert_eq!(
                    row["timer_bytes_before"][index], row["timer_bytes_after"][index],
                    "original receiver did not rearm"
                );
                let holder = FactoryHolder::Building(100 + index as u64);
                let mut expected = prior.factory(holder).unwrap().clone();
                expected.set_step_rate_frames_for_test(actual.step_rate_frames());
                assert_eq!(**actual, expected, "only the rate changes");
            }
        }
    }
}
