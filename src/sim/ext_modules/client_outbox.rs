pub use crate::sim::ext_state::client_outbox::*;

use super::triggers::SimExtTriggersExtra;
use super::{ModuleEvent, ModuleSource, house_ref};
use vera20k_wasm_ext::triggers::EVENT_ORDER_REFUSED;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

pub(crate) trait SimExtClientOutbox {
    fn forward_client_event(&mut self, rules: &RuleSet, event: &ModuleEvent);
}

impl SimExtClientOutbox for Simulation {
    /// Puts `event` in the outbox when forwarding is on and its kind is
    /// forwarded: for the house of its subject, or for its issuing house
    /// on a command refusal (the actor may no longer exist or be owned). Event sites call it through
    /// [`Simulation::raise_module_event`] and the `OrderRefused` raise.
    fn forward_client_event(&mut self, rules: &RuleSet, event: &ModuleEvent) {
        if !self.trigger_runtime().forwards_to_clients(event.kind) {
            return;
        }
        let owner = match (event.kind, event.subject) {
            (EVENT_ORDER_REFUSED, _) | (_, 0) => event.house,
            (_, subject) => self
                .entities()
                .get(subject)
                .and_then(|entity| self.houses().index_of(entity.owner()))
                .and_then(|index| u32::try_from(index).ok()),
        };
        let Some(owner) = owner else {
            return;
        };
        // The record as a trigger would queue it, with no trigger.
        let record = self.module_event_record(
            rules,
            ModuleSource::Mod,
            0,
            0,
            event,
            Some(event.house.unwrap_or(owner)),
        );
        self.ext_modules_mut()
            .push_client_sim_event(ClientSimEvent {
                house: house_ref(owner as usize),
                record: record.to_bytes(),
            });
    }
}
