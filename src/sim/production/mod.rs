//! Minimal production system: credits, build queue, and unit spawning.
//!
//! This is a first playable loop implementation. Split into sub-modules:
//! - `production_types`: shared types, constants, state containers
//! - `can_build`: CanBuild, FindFactory and CheckBuildLimit, for every house
//! - `factory`: queue and per-step charging kernels
//! - `factory_lifecycle`: held-object birth, completion, cancellation and release
//! - `factory_ai`: a computer house's production at its own factory buildings
//! - `production_queue`: queue views and completed mobile delivery
//! - `production_spawn`: the ExitObject arm a mobile product leaves through
//! - `production_placement`: building placement
//! - `production_repair`: building repair and the computer's low-credit sale
//! - `production_sell`: building sale
//! - `production_tech`: the player's build options and factory matching

mod build_limit_group;
mod can_build;
mod factory_ai;
mod factory_lifecycle;
mod factory_restore;
mod factory_world;
use vera20k_sim_production::sim::production::{
    demand, live_rules, production_types, routing, scheduler,
};
mod factory {
    #[cfg(test)]
    pub(super) use super::factory_world::time_to_build_inputs;
    pub(super) use super::factory_world::{
        held_time_to_build, held_time_to_build_with_speed, object_time_to_build_with_speed,
    };
    pub use vera20k_sim_production::sim::production::factory::*;
}
mod per_factory;
mod production_placement;
mod production_queue;
mod production_refinery;
mod production_repair;
mod production_sell;
pub(crate) mod production_spawn;
mod production_tech;
mod wall_placement;

// Re-export everything so external code can still use `production::X`.
pub use self::demand::{Demand, DemandQueue};
pub use self::factory::ALL_FACTORY_KINDS;
pub(crate) use self::factory::AbandonedObject;
pub use self::factory::{
    CancelOutcome, Factory, FactoryHolder, FactoryRegistry, FactoryView, PendingObject,
    ProductionState, STEP_RATE_MAX, STEP_RATE_MIN, StepOutcome, TimeToBuildInputs, time_to_build,
    type_base_build_time, type_build_time,
};
pub use self::factory_lifecycle::ProductionCancellation;
#[cfg(any(test, feature = "test-support"))]
pub use self::factory_lifecycle::cancel_production_for_owner;
#[cfg(any(test, feature = "test-support"))]
pub use self::factory_lifecycle::enqueue_by_type;
pub(crate) use self::factory_lifecycle::enqueue_selected;
pub(crate) use self::factory_lifecycle::production_selection;
pub use self::factory_lifecycle::ready_building_entity_for_owner;
pub(crate) use self::factory_lifecycle::settle_abandoned;
pub use self::factory_lifecycle::suspend_production;
pub(crate) use self::factory_lifecycle::{finish_factory_queue_abandon, finish_house_abandon_note};
pub use self::factory_restore::FactoryRestoreError;
pub use self::factory_world::extra_factory_duration;
pub use self::live_rules::{LiveProductionRules, LiveWrite};
pub use self::per_factory::{
    cancel_demand, factories_able_to_take, next_taker, next_taker_from_available,
    player_factory_slots_for_owner, queue_demand,
};
pub(crate) use self::per_factory::{
    cancel_object_demand, deliver_completed_per_factory_mobiles, player_factory_holder_admits,
    publish_completed_per_factory_buildings, pull_waiting_demands, queue_object_demand,
    suspend_at_factory,
};
pub(crate) use self::production_placement::cycle_active_producer_for_owner_category;
pub use self::production_placement::place_production_with_overlays;
pub use self::production_placement::{
    BuildAreaProviderSnapshot, BuildAreaProviders, build_area_foundation_cells,
    build_area_origin_cells_from_providers, build_area_origin_cells_from_snapshots,
    build_area_reach_cells, is_within_build_area, placement_preview_for_cheat_with_overlays,
    placement_preview_for_owner_with_overlays,
};
pub use self::production_placement::{
    cell_in_build_area_ring, entity_provides_build_area_for_owner,
};
#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) use self::production_queue::house_for_test;
pub use self::production_queue::{
    build_options_for_owner, credits_for_owner, expected_infantry_clone, power_balance_for_owner,
    publish_production_changes, queue_view_for_owner, ready_buildings_for_owner,
};
#[cfg(any(test, feature = "test-support"))]
pub use self::production_queue::{
    dispatch_production_changes_for_tests, publish_production_changes_for_tests,
};
pub(crate) use self::production_refinery::{building_free_unit_site, try_spawn_building_free_unit};
pub use self::production_repair::{RepairControl, repair_remaining, repair_step_cost};
pub(crate) use self::production_repair::{
    RepairToggle, RepairToggleSource, RepairToggles, toggle_repair,
};
pub use self::production_repair::{
    buildings_wanting_repair, can_repair_building, player_repair_type_admits,
};
pub(crate) use self::production_repair::{engineer_repair, repair_step, update_repair_and_power};
pub(crate) use self::production_sell::begin_selling;
pub use self::production_sell::foot_can_be_sold;
pub(crate) use self::production_sell::foot_on_sold;
pub(crate) use self::production_sell::leave_sell_back;
pub use self::production_sell::sell_back;
#[cfg(any(test, feature = "test-support"))]
pub use self::production_sell::sell_building_now_for_test;
pub use self::production_sell::sell_stage_zero;
pub use self::production_sell::{
    SellOrder, can_sell_building, player_sell_type_admits, player_unit_sale_type_admits,
    prospective_refund, techno_refund,
};
pub(crate) use self::production_sell::{
    archive_less_sale_length, sell_after_owner_change, sell_complete, sell_stage_one,
    sells_useless_repair_contact, type_refund, undeploy_target,
};
pub(crate) use self::production_spawn::is_weapons_factory;
pub use self::production_tech::{
    all_build_options_for_owner, build_options_for_types, cameo_draw_state,
    construction_options_for_owner, initial_construction_options,
};
pub use self::production_tech::{
    building_base_foundation_cells, building_movement_blocking_cells,
    producer_candidates_for_owner_category,
};
pub use self::production_types::*;
pub use self::routing::category_for_object;
pub use self::scheduler::{
    ActiveFactoryEligibility, CompletedFactoryProduct, InstantBuildRequest, PendingStepCharge,
    ProductionFrameSweep, ProductionSweepSummary, PublishedCompletion, QueueUpdateCategories,
    QueueUpdateDecision, StepPayment, StripRecheckCandidate, compute_time_to_build,
};

// Re-exports for external consumers (files outside production/ that previously
// imported private submodules directly).
pub(crate) use self::build_limit_group::{
    build_limit_group_reached, trim_build_limit_group_queues,
};
pub use self::can_build::ares_build_limit_remaining;
pub use self::can_build::can_build;
pub use self::can_build::find_factory;
pub use self::can_build::same_primary_group;
pub use self::can_build::{AresObjectFactory, ares_object_factory, can_select_factory_primary};
pub use self::can_build::{CanBuild, primary_factory_category, ready_cameo_factory};
pub(crate) use self::can_build::{
    FactoryRoster, find_factory_among, object_find_factory, player_factory_for_new_order,
    player_factory_for_new_order_among,
};
pub(crate) use self::can_build::{RequirementStatus, requirements_met};
pub use self::can_build::{buildable_by_player, owns_prerequisites, prerequisite_on_map};
pub(crate) use self::can_build::{initialize_factory_primary, toggle_factory_primary};
pub(crate) use self::factory_ai::{
    detach_all as detach_building_factory, factory_ai, npatch_ai_limit_reached,
};
#[cfg(any(test, feature = "test-support"))]
pub use self::factory_ai::{
    start_one_stock_ai_mobile_for_test, start_one_stock_ai_vehicle_for_test,
};
pub use self::factory_lifecycle::abandon_uncommanded_house_queues;
#[cfg(any(test, feature = "test-support"))]
pub use self::factory_lifecycle::complete_held_building_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) use self::factory_lifecycle::construct_active_factory_fixture;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) use self::factory_lifecycle::release_delivered_mobile;
pub use self::factory_lifecycle::step_factories;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) use self::factory_lifecycle::update_factory_queue;
pub(in crate::sim) use self::factory_lifecycle::{
    abandon_factories, abandon_house_factories, cancel_production_notes,
    delete_building_factory_at_destruction, detach_building_category_cancel,
    plan_building_production_detach, queue_factory_update, recalculate_strips,
    recheck_commander_orders, refresh_factory_rates_for_house, step_factories_for_frame,
    update_single_factory_queue,
};
pub use self::production_queue::exit_produced_object;
pub(crate) use self::production_tech::factory_category_for_building;
#[cfg(test)]
pub(crate) use self::wall_placement::wall_cell_is_base_node;
pub(crate) use self::wall_placement::{
    autofill_preview as wall_autofill_preview, autofill_walls,
    linked_overlay_id as linked_wall_overlay_id,
};
pub use crate::sim::ai_base_building::BuildingExit;

#[cfg(test)] // shared by test groups
#[path = "production_tests.rs"]
mod tests;

// Ares 3.0 10014390 (hook 0x446E9F) gives a non-harvester FreeUnit
// Area_Guard instead (`production_placement_tests`).
#[cfg(all(test, tests_sim_production))]
mod production_start_price_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "production_queue_tests.rs"]
mod queue_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "production_placement_tests.rs"]
mod placement_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "production_replay_tests.rs"]
mod replay_tests;

#[cfg(any(test, feature = "test-support"))]
mod lifecycle_fixture;

#[cfg(all(test, tests_sim_production))]
#[path = "factory_lifecycle_tests.rs"]
mod lifecycle_tests;

#[cfg(any(test, feature = "test-support"))]
pub use lifecycle_fixture::prerequisite_loss_cancellation_fixture;
pub use production_spawn::unit_in_contact_war_factory;
pub(crate) use production_spawn::unit_war_factory_contact;

#[cfg(all(test, tests_sim_production))]
mod manual_primary_tests;

#[cfg(all(test, tests_sim_production))]
mod native_event_tests;

#[cfg(all(test, tests_sim_production))]
mod typed_identity_tests;

#[cfg(all(test, tests_sim_production))]
pub(crate) mod lifecycle_events_tests;
#[cfg(all(test, tests_sim_production))]
mod phobos_initial_strength_tests;
