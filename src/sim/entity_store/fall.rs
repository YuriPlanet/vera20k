// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The fall column: `ObjectFallState`, kept in `Columns.fall` beside the
//! records, not in `Attachments`. Only this closed API lends it out;
//! `ObjectFallState`'s pure logic is untouched.
//!
//! Wake discipline (D-1003 D2): every writer except `observe_falling_edge`
//! goes through `prepare_actor_edit` **before** any internal guard, exactly
//! as the `get_mut`/`get_mut_with_status` hand-out that used to serve it did.
//! A guarded write therefore wakes even when its guard reads false; only
//! the state changes are guarded, by the pure state itself.
//! `observe_falling_edge` is the sole exception: its only production
//! hand-out admitted only when `falling_edge_pending`, so it peeks first
//! and wakes only when an edge is pending. Pure reads never wake,
//! allocate or touch the logs.

use super::{EntitySlot, EntityStore};
use crate::sim::object_fall::ObjectFallState;
use crate::util::sparse::{Sparse, SparseDefault};

impl EntityStore {
    /// `stable_id`'s fall state, the shared default when it is absent or
    /// unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn fall(&self, id: u64) -> &ObjectFallState {
        match self.slot(id) {
            Some(index) => &*self.cols.fall[index],
            None => ObjectFallState::sparse_default(),
        }
    }

    /// The fall state at a live `slot`. Never wakes, allocates or touches
    /// the logs.
    #[inline]
    pub fn fall_at(&self, slot: EntitySlot) -> &ObjectFallState {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.fall[slot.index()]
    }

    /// The `Sparse` fall row at a live `slot`, for the wire. Store-internal:
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `ObjectFallState`.
    #[inline]
    pub(super) fn fall_sparse_at(&self, slot: EntitySlot) -> &Sparse<ObjectFallState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.fall[slot.index()]
    }

    /// Whether `stable_id`'s fall state has storage of its own. `false`
    /// when the id is absent. Never wakes or allocates.
    #[inline]
    pub fn fall_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.fall[index].is_stored())
    }

    /// ObjectClass `+0x8D` IsFallingDown for `stable_id`. `false` when
    /// absent. Never wakes.
    #[inline]
    pub fn is_falling_down(&self, id: u64) -> bool {
        self.fall(id).falling()
    }

    /// IsFallingDown at a live `slot`. Never wakes.
    #[inline]
    pub fn is_falling_down_at(&self, slot: EntitySlot) -> bool {
        self.fall_at(slot).falling()
    }

    /// `stable_id`'s retained FallRate. `0` when absent. Never wakes.
    #[inline]
    pub fn fall_rate(&self, id: u64) -> i32 {
        self.fall(id).rate()
    }

    /// The retained FallRate at a live `slot`. Never wakes.
    #[inline]
    pub fn fall_rate_at(&self, slot: EntitySlot) -> i32 {
        self.fall_at(slot).rate()
    }

    /// Object+84: the retained attached-Anim flag for `stable_id`.
    /// `false` when absent. Never wakes.
    #[inline]
    pub fn is_parachuted(&self, id: u64) -> bool {
        self.fall(id).parachuted()
    }

    /// The retained attached-Anim flag at a live `slot`. Never wakes.
    #[inline]
    pub fn is_parachuted_at(&self, slot: EntitySlot) -> bool {
        self.fall_at(slot).parachuted()
    }

    /// Whether `stable_id` was dropped as a bomb (+8F). `false` when absent.
    /// Never wakes.
    #[inline]
    pub fn was_dropped_as_bomb(&self, id: u64) -> bool {
        self.fall(id).dropped_as_bomb()
    }

    /// Whether the actor at a live `slot` was dropped as a bomb. Never wakes.
    #[inline]
    pub fn was_dropped_as_bomb_at(&self, slot: EntitySlot) -> bool {
        self.fall_at(slot).dropped_as_bomb()
    }

    /// Phobos `TechnoExt::OnParachuted` for `stable_id`. `false` when
    /// absent. Never wakes.
    #[inline]
    pub fn on_parachuted(&self, id: u64) -> bool {
        self.fall(id).on_parachuted()
    }

    /// `OnParachuted` at a live `slot`. Never wakes.
    #[inline]
    pub fn on_parachuted_at(&self, slot: EntitySlot) -> bool {
        self.fall_at(slot).on_parachuted()
    }

    /// Object+88, the held canopy identity for `stable_id`. `None` when
    /// absent. Never wakes.
    #[inline]
    pub fn parachute_animation(&self, id: u64) -> Option<u64> {
        self.fall(id).parachute_animation()
    }

    /// The held canopy identity at a live `slot`. Never wakes.
    #[inline]
    pub fn parachute_animation_at(&self, slot: EntitySlot) -> Option<u64> {
        self.fall_at(slot).parachute_animation()
    }

    /// Whether [`Self::observe_falling_edge`] would change the edge byte
    /// for `stable_id`. `false` when absent. Never wakes.
    #[inline]
    pub fn falling_edge_pending(&self, id: u64) -> bool {
        self.fall(id).falling_edge_pending()
    }

    /// Whether the falling edge is pending at a live `slot`. Never wakes.
    #[inline]
    pub fn falling_edge_pending_at(&self, slot: EntitySlot) -> bool {
        self.fall_at(slot).falling_edge_pending()
    }

    /// Every Anim `stable_id` holds in a field the pointer-expiry broadcast
    /// clears: the fall column's parachute identity plus the entity's
    /// other held Anims. `held_anims_at`'s id-based form, for the
    /// anim-holder index's debug check. Never wakes.
    pub fn held_anims(&self, id: u64) -> Vec<u64> {
        let Some(slot) = self.slot_of(id) else {
            return Vec::new();
        };
        self.held_anims_at(slot)
    }

    /// Every Anim held at a live `slot` (see [`Self::held_anims`]). Never
    /// wakes. Collects, because the fall identity and the entity's other
    /// held Anims come from two different columns.
    pub fn held_anims_at(&self, slot: EntitySlot) -> Vec<u64> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        let mut held: Vec<u64> = self
            .fall_at(slot)
            .parachute_animation()
            .into_iter()
            .collect();
        if let Some(entity) = self.get_slot(slot) {
            held.extend(entity.held_anims_except_parachute());
        }
        held
    }

    /// Hand out `id`'s fall row for writing, allocating on first write.
    /// Wakes and touches through `prepare_actor_edit`, like every mutable
    /// hand-out. Internal: the closed writers below are the only callers.
    fn fall_mut(&mut self, id: u64) -> Option<&mut ObjectFallState> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(&mut *self.cols.fall[slot])
    }

    /// Begin a parachute fall at world Z `z`: places the object, then
    /// raises the falling byte. `false` when `id` is absent.
    pub fn begin_parachute_fall(&mut self, id: u64, z: i32) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        if let Some(entity) = self.cols.entities[slot].as_mut() {
            entity.position.put_z(z);
        }
        self.cols.fall[slot].begin_fall();
        true
    }

    /// DropAsBomb: raise the falling and bomb bytes. No-op when absent.
    pub fn begin_bomb_fall(&mut self, id: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.begin_bomb();
        }
    }

    /// Phobos `FootExt::UpdateTypeData`: raise the falling byte alone for an
    /// in-air non-jumpjet type change. No-op when absent.
    pub fn begin_free_fall(&mut self, id: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.begin_fall();
        }
    }

    /// Free fall onto the landing cell's deck, with `OnParachuted` set: the
    /// type-conversion composite. One `prepare_actor_edit` writes the hot
    /// on-bridge fact and the fall row. No-op when absent.
    pub fn begin_free_fall_on_bridge(&mut self, id: u64, on_bridge: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.hot.status_mut(slot).on_bridge_mut().store(on_bridge);
        let fall = &mut *self.cols.fall[slot];
        fall.begin_fall();
        fall.mark_on_parachuted();
    }

    /// An `IsBomb` Foot's paradrop lands as a bomb. No-op when absent.
    pub fn mark_parachuted_bomb(&mut self, id: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.mark_bomb();
        }
    }

    /// CanMakeStuffUp drops a high paradropped infantryman as a bomb with
    /// FallRate 0. No-op when absent.
    pub fn drop_parachute_as_bomb(&mut self, id: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.drop_parachute_as_bomb();
        }
    }

    /// Phobos `TechnoExt::OnParachuted`: set the transient marker consumed
    /// by the landing hook. No-op when absent.
    pub fn mark_on_parachuted(&mut self, id: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.mark_on_parachuted();
        }
    }

    /// Read-and-clear `OnParachuted` at the top of the landing hook.
    /// Wakes even when the marker was not set (the old hand-out did).
    pub fn take_on_parachuted(&mut self, id: u64) -> bool {
        match self.fall_mut(id) {
            Some(fall) => fall.take_on_parachuted(),
            None => false,
        }
    }

    /// Clear the dropped-as-bomb byte. Wakes even when it was not set.
    pub fn clear_dropped_as_bomb(&mut self, id: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.clear_bomb();
        }
    }

    /// Object+84: the retained attached-Anim flag. Wakes even when the
    /// flag already held the value.
    pub fn set_attached_anim_flag(&mut self, id: u64, attached: bool) {
        if let Some(fall) = self.fall_mut(id) {
            fall.set_attached_anim_flag(attached);
        }
    }

    /// Paradrop without a constructed canopy leaves Object+88 empty.
    /// Wakes even when it was already empty.
    pub fn clear_parachute_animation(&mut self, id: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.set_parachute_animation(None);
        }
    }

    /// Clear the held canopy identity only when it matches `animation`.
    /// Wakes even when it did not match.
    pub fn parachute_animation_expired(&mut self, id: u64, animation: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.parachute_animation_expired(animation);
        }
    }

    /// Clear the falling byte when grounded. Wakes even when it was not
    /// falling.
    pub fn finish_fall(&mut self, id: u64) {
        if let Some(fall) = self.fall_mut(id) {
            fall.finish();
        }
    }

    /// FootClass::AI's +8D/+8E edge; true as a DropAsBomb fall starts.
    /// **Peek-gated**: when no edge is pending, returns `false` without
    /// waking, allocating or touching the logs — the only writer whose
    /// production hand-out was admission-gated.
    pub fn observe_falling_edge(&mut self, id: u64) -> bool {
        let Some(index) = self.slot(id) else {
            return false;
        };
        let Some(slot) = self.cols.slots.at(index) else {
            return false;
        };
        self.observe_falling_edge_at_slot(slot, id)
    }

    /// [`Self::observe_falling_edge`] at a slot the caller already
    /// resolved, for callers that must not take a second id lookup to
    /// read the voice facts after the edge. Still peek-gated.
    pub fn observe_falling_edge_at_slot(&mut self, slot: EntitySlot, id: u64) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        let index = slot.index();
        if !self.cols.fall[index].falling_edge_pending() {
            return false;
        }
        self.prepare_actor_edit(id, index);
        self.cols.fall[index].observe_falling_edge()
    }

    /// ObjectAI5F3FBC..3FFA rate update. When Ares plays (`ares`) and the
    /// caller resolved the object's type, steps a Techno by its type's
    /// `FallRate.*`; any other object takes the stock step or Ares' by
    /// `ares_form`. Wakes unconditionally, like the old hand-out.
    pub fn advance_fall_rate(
        &mut self,
        id: u64,
        parachute_cap: i32,
        free_fall_cap: i32,
        object: Option<&crate::rules::object_type::ObjectType>,
        ares: bool,
        ares_form: bool,
    ) {
        let Some(fall) = self.fall_mut(id) else {
            return;
        };
        if ares {
            if let Some(object) = object {
                fall.advance_techno_rate(
                    object.techno_combat().fall_rate(),
                    [parachute_cap, free_fall_cap],
                );
                return;
            }
        }
        fall.advance_rate(parachute_cap, free_fall_cap, ares_form);
    }

    /// Replace `id`'s fall row with `state` (fixtures only). Does not wake
    /// or touch the logs. `false` when the id is absent.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_fall_for_test(&mut self, id: u64, state: ObjectFallState) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.fall[slot].set_value(state);
        true
    }

    /// Put a fixture into a fall where it is, with a FallRate of 0
    /// (fixtures only; no wake). `false` when the id is absent.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_falling_for_test(&mut self, id: u64, falling: bool) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        (&mut *self.cols.fall[slot]).set_falling_for_test(falling);
        true
    }

    /// Set a fixture's retained FallRate (fixtures only; no wake).
    /// `false` when the id is absent.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_fall_rate_for_test(&mut self, id: u64, rate: i32) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        (&mut *self.cols.fall[slot]).set_rate_for_test(rate);
        true
    }
}
