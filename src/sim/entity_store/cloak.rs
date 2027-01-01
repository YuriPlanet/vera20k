//! Cloak state stored in its own slot-aligned column.
//!
//! The column is the sole gameplay owner: no entity field or separate store
//! mirrors it. Writes go through `EntityStore` so wake and touch invalidation
//! stay on the same path as the other row components.

use super::{EntitySlot, EntityStore};
use crate::sim::cloak_disguise_state::CloakRuntime;

impl EntityStore {
    pub fn cloak(&self, stable_id: u64) -> Option<&CloakRuntime> {
        let slot = self.slot(stable_id)?;
        self.cols.cloaks.get(slot)
    }

    /// The cloak state at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn cloak_at(&self, slot: EntitySlot) -> Option<&CloakRuntime> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.cloaks.get(slot.index())
    }

    /// Keep a read-only tick from waking an actor. A changed cloak goes
    /// through the same entity mutation boundary as other components.
    pub fn update_cloak<T>(
        &mut self,
        stable_id: u64,
        update: impl FnOnce(&mut CloakRuntime) -> T,
    ) -> Option<T> {
        let slot = self.slot(stable_id)?;
        let old = *self.cols.cloaks.get(slot)?;
        let mut next = old;
        let result = update(&mut next);
        if next != old {
            self.prepare_actor_edit(stable_id, slot);
            self.cols.cloaks.set(slot, Some(next));
        }
        Some(result)
    }

    /// Install a cloak runtime through the actor edit boundary. Although the
    /// runtime holds no object or animation references, the shared boundary
    /// still wakes the actor and records the same expiry touch as the old
    /// `get_mut` path.
    pub fn install_cloak_record(&mut self, stable_id: u64, cloak: CloakRuntime) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        self.prepare_actor_edit(stable_id, slot);
        self.cols.cloaks.set(slot, Some(cloak));
    }

    /// Remove and return the actor's cloak runtime, if it had one.
    pub fn remove_cloak(&mut self, stable_id: u64) -> Option<CloakRuntime> {
        let slot = self.slot(stable_id)?;
        let old = self.cols.cloaks.take(slot)?;
        self.prepare_actor_edit(stable_id, slot);
        Some(old)
    }

    pub fn install_cloak_state(&mut self, stable_id: u64, current_frame: i32, fully_cloaked: bool) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let mut cloak = match self.cols.cloaks.get(slot) {
            Some(_) if !fully_cloaked => return,
            Some(&cloak) => cloak,
            None => CloakRuntime::new(current_frame),
        };
        if fully_cloaked {
            cloak.establish_unlimbo_fully_cloaked();
        }
        self.install_cloak_record(stable_id, cloak);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cloak_for_test(&mut self, stable_id: u64, cloak: Option<CloakRuntime>) {
        match cloak {
            Some(cloak) => self.install_cloak_record(stable_id, cloak),
            None => {
                let _ = self.remove_cloak(stable_id);
            }
        }
    }
}
