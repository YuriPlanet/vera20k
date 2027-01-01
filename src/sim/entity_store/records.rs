//! The store's record-level edits of an actor's cloak.

use super::EntityStore;
use crate::sim::cloak_disguise_state::CloakRuntime;

impl EntityStore {
    pub fn cloak(&self, id: u64) -> Option<&CloakRuntime> {
        self.get(id)?.cloak()
    }

    /// Keep a read-only tick from waking an actor. A changed cloak goes
    /// through the same entity mutation boundary as other attachments.
    pub fn update_cloak<T>(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut CloakRuntime) -> T,
    ) -> Option<T> {
        let old = *self.cloak(id)?;
        let mut next = old;
        let result = update(&mut next);
        if next != old {
            *self.get_mut(id)?.cloak_mut()? = next;
        }
        Some(result)
    }

    pub fn install_cloak_record(&mut self, id: u64, cloak: CloakRuntime) {
        if let Some(entity) = self.get_mut(id) {
            entity.install_cloak(Some(Box::new(cloak)));
        }
    }

    pub fn install_cloak_state(&mut self, id: u64, current_frame: i32, fully_cloaked: bool) {
        let mut cloak = match self.cloak(id) {
            Some(_) if !fully_cloaked => return,
            Some(&cloak) => cloak,
            None => CloakRuntime::new(current_frame),
        };
        if fully_cloaked {
            cloak.establish_unlimbo_fully_cloaked();
        }
        self.install_cloak_record(id, cloak);
    }
}
