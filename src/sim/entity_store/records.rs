//! The store's record-level edits of an actor's capture manager.

use super::EntityStore;
use crate::sim::capture_manager_state::CaptureManagerState;

impl EntityStore {
    pub fn capture_manager(&self, controller: u64) -> Option<&CaptureManagerState> {
        self.get(controller)?.capture_manager()
    }

    pub fn update_capture_manager<T>(
        &mut self,
        controller: u64,
        update: impl FnOnce(&mut CaptureManagerState) -> T,
    ) -> Option<T> {
        let actor = self.get_mut_if(controller, |actor| actor.capture_manager().is_some())?;
        actor.capture_manager_mut().map(update)
    }
}
