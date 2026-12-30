// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The parasite column: a Foot's [`FootParasite`] (ParasiteClass, eater
//! link, launch lock, limbo-reselect memo and paralysis clock), kept in
//! `Columns.parasite` beside the records, not in `Attachments`. It is a
//! dense value column: `FootParasite::UNLINKED` is a real value, so
//! `insert` installs it and a load transfers the wire's value by move
//! through `put`, exactly like `berserk`.
//!
//! Reads never wake, allocate or touch the logs. An absent id reads as
//! the shared `UNLINKED` record, as the old `GameEntity::parasite` read
//! through the shared empty `Attachments`.
//!
//! Writers wake first, then peek. Every production hand-out woke before
//! any `Attachments` peek, so `parasite_mut` lends unconditionally,
//! `parasite_if_stored_mut` lends only a linked row and
//! `parasite_class_mut` only a row with a class, each after one
//! `prepare_actor_edit`. Using `!is_unlinked()` for the stored peek is
//! safe: every stored-only mutator is a no-op on `UNLINKED`. This is
//! deliberately the wake-first order, not the peek-first order of the
//! `Sparse` gattling column.
//!
//! `FootParasite` is not `Copy` or `Sparse`, so reads return references
//! and no writer clones a value across a borrow boundary.

use super::{Columns, EntitySlot, EntityStore, GameEntity, HotMut};
use crate::sim::combat::parasite_state::{FootParasite, ParasiteState};
use crate::sim::timer::CdTimer;

/// The parasite facts a `&mut GameEntity`-only helper needs, captured by
/// the store-owning caller immediately before the hand-out. All
/// primitive and `Copy`, so the helper never reaches back into the
/// column.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ParasiteFacts {
    pub paralyzed: bool,
    pub eater: Option<u64>,
    pub launch_lock: u32,
    pub limbo_reselect: bool,
    pub victim: Option<u64>,
    pub has_class: bool,
}

impl ParasiteFacts {
    pub fn from_parasite(parasite: &FootParasite, frame: u32) -> Self {
        Self {
            paralyzed: parasite.is_paralyzed(frame),
            eater: parasite.eater(),
            launch_lock: parasite.launch_lock(),
            limbo_reselect: parasite.limbo_reselect(),
            victim: parasite.class().and_then(|class| class.victim()),
            has_class: parasite.class().is_some(),
        }
    }

    pub fn is_paralyzed(&self) -> bool {
        self.paralyzed
    }
}

impl EntityStore {
    /// `stable_id`'s parasite record. `UNLINKED` when the id is absent.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn parasite(&self, id: u64) -> &FootParasite {
        static UNLINKED: FootParasite = FootParasite::UNLINKED;
        match self.slot(id) {
            Some(index) => &self.cols.parasite[index],
            None => &UNLINKED,
        }
    }

    /// The parasite record at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn parasite_at(&self, slot: EntitySlot) -> &FootParasite {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.parasite[slot.index()]
    }

    /// The parasite facts of `stable_id` at `frame`, captured before a
    /// `&mut GameEntity` hand-out. Never wakes.
    #[inline]
    pub fn parasite_facts(&self, id: u64, frame: u32) -> ParasiteFacts {
        ParasiteFacts::from_parasite(self.parasite(id), frame)
    }

    /// The parasite facts at a live `slot`, captured before a hand-out.
    /// Never wakes.
    #[inline]
    pub fn parasite_facts_at(&self, slot: EntitySlot, frame: u32) -> ParasiteFacts {
        ParasiteFacts::from_parasite(self.parasite_at(slot), frame)
    }

    /// Hand out `stable_id`'s parasite record for writing, waking
    /// unconditionally through `prepare_actor_edit`. `None` when the id
    /// is absent (no wake).
    #[inline]
    pub fn parasite_mut(&mut self, id: u64) -> Option<&mut FootParasite> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(&mut self.cols.parasite[slot])
    }

    /// Hand out `stable_id`'s parasite record only when it is linked,
    /// after waking unconditionally: the wake is preserved, the peek
    /// follows it. `None` when the id is absent or the row is
    /// `UNLINKED`.
    #[inline]
    pub fn parasite_if_stored_mut(&mut self, id: u64) -> Option<&mut FootParasite> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        if self.cols.parasite[slot].is_unlinked() {
            return None;
        }
        Some(&mut self.cols.parasite[slot])
    }

    /// Hand out `stable_id`'s owned `ParasiteState` only when the row
    /// has a class, after waking unconditionally. `None` when the id
    /// is absent or the row has no class.
    #[inline]
    pub fn parasite_class_mut(&mut self, id: u64) -> Option<&mut ParasiteState> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        self.cols.parasite[slot].class_mut()
    }

    /// One hand-out of `stable_id`'s actor and its parasite row, for
    /// composite writes: a single `prepare_actor_edit` wakes once.
    pub fn with_entity_and_parasite(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut FootParasite)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns { entities, parasite, .. } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut parasite[slot]))
    }

    /// One hand-out of `stable_id`'s actor, its hot SoA view and its
    /// parasite row: a single `prepare_actor_edit` wakes once.
    pub fn hot_slot_with_parasite_mut(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, HotMut<'_>, &mut FootParasite)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities, hot, parasite, ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, hot.hot_mut(slot), &mut parasite[slot]))
    }

    /// Restart the parasite timers after a load. Wakes unconditionally,
    /// then peeks: a no-op on an `UNLINKED` row.
    pub fn restart_parasite_timers_after_load(&mut self, id: u64, frame: u32) {
        if let Some(parasite) = self.parasite_if_stored_mut(id) {
            parasite.restart_timers_after_load(frame);
        }
    }

    /// Suppress the parasite class of `id` when stored. Wakes
    /// unconditionally, then peeks.
    pub fn suppress_parasite_if_stored(&mut self, id: u64, frame: u32, duration: i32) {
        if let Some(parasite) = self.parasite_if_stored_mut(id) {
            parasite.suppress_parasite(frame, duration);
        }
    }

    /// Expire the eater link of `id`, then end its paralysis when
    /// `end_paralysis` is set, in one hand-out and one wake. The
    /// stored peek follows the wake; ending paralysis is ungated, as
    /// in the old mixed hand-out.
    pub fn expire_parasite_eater(&mut self, id: u64, frame: u32, end_paralysis: bool) {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        if !self.cols.parasite[slot].is_unlinked() {
            self.cols.parasite[slot].clear_eater();
        }
        if end_paralysis {
            self.cols.parasite[slot].end_paralysis(frame);
        }
    }

    /// Begin a naval organic grapple, holding `anim` in the class.
    /// Mark, touch, wake and note names, then re-register the held
    /// anims except the parasite's (replaced by the new one). Stored
    /// only: an `UNLINKED` row answers `None`, after the wake, as the
    /// old `write_held_anim` hand-out did.
    pub fn begin_parasite_grapple(&mut self, holder: u64, anim: Option<u64>) -> Option<()> {
        let slot = self.slot(holder)?;
        self.blocker_changes.mark(slot);
        self.touched.note(holder, self.cols.slots.len());
        self.cols.rest.wake(slot);
        if let Some(entity) = self.cols.entities[slot].as_mut() {
            let _ = entity.note_names();
        }
        if self.cols.parasite[slot].is_unlinked() {
            return None;
        }
        let result = self.cols.parasite[slot].begin_grapple(
            anim,
            crate::sim::authority_tokens::AnimHolderAuthority::issue(),
        );
        if let Some(entity) = self.cols.entities[slot].as_ref() {
            self.cols
                .indexes
                .anim_holders
                .extend(entity.held_anims_except_parasite().map(|held| (held, holder)));
            if let Some(held) = self.cols.parasite[slot]
                .class()
                .and_then(|class| class.grapple_anim())
            {
                self.cols.indexes.anim_holders.insert((held, holder));
            }
        }
        result
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_eater_for_test(&mut self, id: u64, eater: Option<u64>) {
        if let Some(slot) = self.slot(id) {
            self.cols.parasite[slot].set_eater_for_test(eater);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_paralysis_for_test(&mut self, id: u64, paralysis: CdTimer) {
        if let Some(slot) = self.slot(id) {
            self.cols.parasite[slot].set_paralysis_for_test(paralysis);
        }
    }
}
