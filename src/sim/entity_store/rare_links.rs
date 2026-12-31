// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The rare-links column: a Techno's Ares attached-superweapon / target
//! links and its Behind-indicator Anim, kept in
//! `Columns.rare_links` beside the records, not in `Attachments`. The
//! payload is three independent options only; an absent row reads as the
//! all-`None` default. `insert` installs `Sparse::EMPTY` and a load
//! transfers the wire's reconstituted `Sparse` by move through `put`.
//!
//! Reads never wake, allocate or touch the logs. Writers wake through
//! `prepare_actor_edit` before the field peek, like the `get_mut` /
//! `get_mut_if` hand-outs they replace: `set_ares_super_weapon`,
//! `attach_ares_super_target` and `retain_behind_anim` wake
//! unconditionally and then write; `take_behind_anim` and
//! `expire_behind_anim` wake and then peek, no-oping on an unwritten or
//! non-matching row. A caller that admitted on a read (the Behind
//! indicator clear in `common_body`) keeps its hand-out count by only
//! calling `take_behind_anim` when a read already saw a stored anim.
//! Clearing the last stored field frees the row through
//! `Sparse::set_value`, so a stored all-`None` row never survives.

use super::{Columns, EntitySlot, EntityStore, GameEntity};
use crate::sim::anim_class::AnimId;
use crate::sim::game_entity_state::RareEntityLinks;
use crate::sim::hunter_seeker_state::AttachedSuper;
use crate::util::sparse::{Sparse, SparseDefault};
use std::hash::{Hash, Hasher};

impl RareEntityLinks {
    /// Folded only while a Behind anim is held, so objects without one
    /// keep their hash. Position-preserved at the former
    /// `GameEntity::hash_behind_anim` fold.
    pub fn hash_behind_anim(&self, hasher: &mut impl Hasher) {
        if let Some(anim) = self.behind_anim {
            b"behind-anim".hash(hasher);
            anim.hash(hasher);
        }
    }
}

impl EntityStore {
    /// `stable_id`'s rare links, the shared default when it is absent or
    /// unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn rare_links(&self, id: u64) -> &RareEntityLinks {
        match self.slot(id) {
            Some(index) => &*self.cols.rare_links[index],
            None => RareEntityLinks::sparse_default(),
        }
    }

    /// The rare links at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn rare_links_at(&self, slot: EntitySlot) -> &RareEntityLinks {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.rare_links[slot.index()]
    }

    /// The `Sparse` row at a live `slot`, for the wire. Store-internal:
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `RareEntityLinks`.
    #[inline]
    pub(super) fn rare_links_sparse_at(&self, slot: EntitySlot) -> &Sparse<RareEntityLinks> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.rare_links[slot.index()]
    }

    /// Whether `stable_id`'s rare links have storage of their own.
    /// `false` when the id is absent. Never wakes or allocates.
    #[inline]
    pub fn rare_links_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.rare_links[index].is_stored())
    }

    /// Store the Ares attached superweapon for `stable_id`, waking
    /// unconditionally (as the old `get_mut` hand-out did) before the
    /// write. The other two fields are preserved. Absent ids do nothing.
    pub fn set_ares_super_weapon(&mut self, id: u64, origin: AttachedSuper) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        let mut next = (*self.cols.rare_links[slot]).clone();
        next.ares_super_weapon = Some(origin);
        self.cols.rare_links[slot].set_value(next);
    }

    /// SW_EMPulse::Activate's two stores (10071245..1007126C): store the
    /// attached superweapon and its target for `stable_id`, waking
    /// unconditionally before the write. The Behind anim is preserved.
    /// Absent ids do nothing.
    pub fn attach_ares_super_target(
        &mut self,
        id: u64,
        origin: AttachedSuper,
        target: Option<(u16, u16)>,
    ) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        let mut next = (*self.cols.rare_links[slot]).clone();
        next.ares_super_weapon = Some(origin);
        next.ares_super_target = target;
        self.cols.rare_links[slot].set_value(next);
    }

    /// UpdateBehindIndicator (`0x0070F257`) retains the constructed Anim
    /// for `stable_id`, waking unconditionally before the write. The
    /// other two fields are preserved. Absent ids do nothing.
    pub fn retain_behind_anim(&mut self, id: u64, anim: AnimId) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        let mut next = (*self.cols.rare_links[slot]).clone();
        next.behind_anim = Some(anim);
        self.cols.rare_links[slot].set_value(next);
    }

    /// The AI's removal (`0x006FA2F8..0x006FA306`) and the Techno
    /// destructor (`0x006F4667..0x006F4679`) take the Behind Anim for
    /// `stable_id`. Wakes, then peeks: an unwritten row or a row with
    /// no Behind anim writes nothing. Taking the last stored field
    /// frees the row through `Sparse::set_value`.
    pub fn take_behind_anim(&mut self, id: u64) -> Option<AnimId> {
        let Some(slot) = self.slot(id) else {
            return None;
        };
        self.prepare_actor_edit(id, slot);
        if !self.cols.rare_links[slot].is_stored()
            || self.cols.rare_links[slot].behind_anim.is_none()
        {
            return None;
        }
        let mut next = (*self.cols.rare_links[slot]).clone();
        let taken = next.behind_anim.take();
        self.cols.rare_links[slot].set_value(next);
        taken
    }

    /// `TechnoClass::Detach @ 0x00710410` (`0x00710415..0x00710421`)
    /// clears only the matching Behind Anim pointer for `stable_id`.
    /// Wakes, then peeks for a matching anim and no-ops otherwise.
    /// Clearing the last stored field frees the row through
    /// `Sparse::set_value`.
    pub fn expire_behind_anim(&mut self, id: u64, anim: AnimId) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if !self.cols.rare_links[slot].is_stored()
            || self.cols.rare_links[slot].behind_anim != Some(anim)
        {
            return;
        }
        let mut next = (*self.cols.rare_links[slot]).clone();
        next.behind_anim = None;
        self.cols.rare_links[slot].set_value(next);
    }

    /// One hand-out of `stable_id`'s actor and its rare-links row, for
    /// the Anim-pointer-expiry path: a single `prepare_actor_edit`
    /// wakes once, and the caller expires the Behind anim inside the
    /// same borrow as the actor's other retained-Anim clears. Separate
    /// `expire_behind_anim` / `get_mut` hand-outs would double-wake.
    pub fn get_mut_with_rare_links(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Sparse<RareEntityLinks>)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities, rare_links, ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut rare_links[slot]))
    }

    /// One hand-out of `stable_id`'s actor, its rare-links row and its
    /// drain row, for the Anim-pointer-expiry path: a single
    /// `prepare_actor_edit` wakes once, and the caller expires the Behind
    /// anim and the drain anim inside the same borrow as the actor's
    /// other retained-Anim clears. Separate `get_mut_with_rare_links`
    /// and `get_mut_with_drain` hand-outs would double-wake.
    pub fn get_mut_with_rare_links_and_drain(
        &mut self,
        stable_id: u64,
    ) -> Option<(
        &mut GameEntity,
        &mut Sparse<RareEntityLinks>,
        &mut Sparse<crate::sim::credit_income_state::Drain>,
    )> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            rare_links,
            drain,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut rare_links[slot], &mut drain[slot]))
    }

    /// Saved extension effects must be admitted by the game that resumes
    /// them: a game Ares plays in (`ares`). Checks every live slot in
    /// order: a delivery base override (kept on `GameEntity`) first,
    /// then the rare-links column's attached superweapon / target.
    pub fn validate_ares_compatibility(&self, ares: bool) -> Result<(), &'static str> {
        if ares {
            return Ok(());
        }
        for live in self.live_slots() {
            let Some(entity) = live.entity() else {
                continue;
            };
            if !entity.unit_delivery_provides_base_space() {
                return Err("delivery base overrides require a game Ares plays in");
            }
            let links = live.rare_links();
            if links.ares_super_weapon.is_some() || links.ares_super_target.is_some() {
                return Err("attached superweapons require a game Ares plays in");
            }
        }
        Ok(())
    }
}
