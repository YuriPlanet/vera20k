//! VERA experimental `PerFactoryQueues=yes` (docs/en/multi-factory-production.md):
//! the local player's factory slots and the factory scope the map selection
//! gives the sidebar's orders. The sidebar input and the bottom production
//! bar (`presentation::per_factory_bar`) read the same answers.
//!
//! ## Dependency rules
//! - Part of the app layer's in-game input.

use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::rules::ruleset::RuleSet;
use crate::sim::production::{self, PlayerFactorySlotView, ProductionCategory};
use crate::ui::per_factory::{category_scope, selected_scope};

/// The match's rules while they play per-factory queues.
pub(crate) fn rules(sim: &SimHost) -> Option<&RuleSet> {
    sim.runtime()
        .map(|runtime| &runtime.resources.rules)
        .filter(|rules| rules.general.per_factory_queues)
}

/// Whether the match plays per-factory queues.
pub(crate) fn is_enabled(sim: &SimHost) -> bool {
    rules(sim).is_some()
}

/// Whether the sidebar's orders name the factories they go to: per-factory
/// queues, offline. A network match carries only native event records, so
/// there an order goes to any factory (ALL); the simulation reads a stock
/// PRODUCE, SUSPEND or ABANDON so (`world_commands`).
pub(crate) fn scoped_orders(sim: &SimHost) -> bool {
    is_enabled(sim)
        && !sim.runtime().is_some_and(|runtime| {
            runtime
                .simulation
                .session()
                .execution_topology()
                .is_lockstep()
        })
}

/// The local player's live factory slots, in house building order: the
/// frame's capture (`SidebarSimInputs::factory_slots`), which holds while the
/// world is lent to the simulation thread, else the live world. Empty while
/// the match plays stock factories or has no local player.
pub(crate) fn factory_slots(sim: &SimHost) -> Vec<PlayerFactorySlotView> {
    let Some(rules) = rules(sim) else {
        return Vec::new();
    };
    if let Some(slots) = sim
        .frame()
        .and_then(|frame| frame.scene.ui.sidebar())
        .map(|sidebar| sidebar.factory_slots.clone())
    {
        return slots;
    }
    if sim.is_lent() {
        return Vec::new();
    }
    let Some(runtime) = sim.runtime() else {
        return Vec::new();
    };
    let world = &runtime.simulation;
    world
        .session()
        .current_house()
        .map(|owner| world.interner().resolve(owner))
        .map_or_else(Vec::new, |owner| {
            production::player_factory_slots_for_owner(world, rules, owner)
        })
}

/// The selection in its order: the live world's, or while the world is lent
/// the selection ledger filtered by the frame's live objects.
pub(crate) fn selected_ids(sim: &SimHost, input: &MatchInputState) -> Vec<u64> {
    if !sim.is_lent()
        && let Some(runtime) = sim.runtime()
    {
        return crate::app::input::dispatch::selected_stable_ids_in_order(
            Some(&runtime.simulation),
            Some(&runtime.resources.rules),
            &input.selection_order,
            input.selection_order_pending,
        );
    }
    match sim.frame() {
        Some(frame) => input
            .selection_order
            .iter()
            .copied()
            .filter(|&id| frame.object(id).is_some())
            .collect(),
        None => input.selection_order.clone(),
    }
}

/// The selected factories of every kind among `slots`, sorted; empty when
/// none is selected. The sidebar's cameos count only their products.
pub(crate) fn selected_factories(
    sim: &SimHost,
    input: &MatchInputState,
    slots: &[PlayerFactorySlotView],
) -> Vec<u64> {
    if slots.is_empty() {
        return Vec::new();
    }
    let refs: Vec<&PlayerFactorySlotView> = slots.iter().collect();
    selected_scope(&refs, &selected_ids(sim, input))
}

/// The factories an order of `category` goes to: the selected factories of
/// that category, sorted; empty for any of them (ALL).
pub(crate) fn command_scope(
    sim: &SimHost,
    input: &MatchInputState,
    category: ProductionCategory,
) -> Vec<u64> {
    let slots = factory_slots(sim);
    category_scope(&slots, &selected_factories(sim, input, &slots), category)
}
