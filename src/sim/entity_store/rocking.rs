// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The body-rocking column: the four native binary32 words of
//! `RockingState`, kept in `Columns.rocking` beside the records, not in
//! `Attachments`. Presence is lazy: `None` until a producer's first write
//! materialises a `Box`, and `Some(default)` is a real saved/hash state,
//! distinct from `None`. Nothing here clears presence.
//!
//! Reads never wake, allocate or touch the logs. Gated writers
//! (`apply_rocker_impulse`, `apply_ion_blast_rocking`) go through
//! `prepare_actor_edit` unconditionally, like the old `get_mut`
//! hand-out, then lend the row to the pure function, whose gates run
//! before `get_or_insert_with` — a rejected impulse/ion allocates
//! nothing. Direct writers materialise first, even when their stock
//! gate then no-ops (`tilt_after_unit_crush`). `update_rocking`
//! evaluates the `updates()` predicate on reads only, before any
//! hand-out; a sinking visit wakes and materialises.

use super::{EntitySlot, EntityStore};
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::sim::rocking::impulse::{RockerImpulse, apply_rocker_impulse};
use crate::sim::rocking::rocking_state::{RockingState, RockingUpdateInputs, advance_state};
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF32Bits;

impl EntityStore {
    /// `stable_id`'s rocking state, once a producer has created it.
    /// `None` when the id is absent or its row is unwritten. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn rocking(&self, id: u64) -> Option<&RockingState> {
        let index = self.slot(id)?;
        self.cols.rocking[index].as_deref()
    }

    /// The rocking state at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn rocking_at(&self, slot: EntitySlot) -> Option<&RockingState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.rocking[slot.index()].as_deref()
    }

    /// The rocking row at a live `slot`, for the wire.
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `RockingState`.
    #[inline]
    pub(super) fn rocking_slot_at(&self, slot: EntitySlot) -> &Option<Box<RockingState>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.rocking[slot.index()]
    }

    /// `stable_id`'s native rocking angles, `[0.0; 2]` when absent or
    /// `None`. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn rocking_angles_native(&self, id: u64) -> [f32; 2] {
        self.rocking(id).map_or([0.0; 2], RockingState::angles_native)
    }

    /// The native rocking angles at a live `slot`, `[0.0; 2]` when the
    /// row is `None`. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn rocking_angles_native_at(&self, slot: EntitySlot) -> [f32; 2] {
        self.rocking_at(slot)
            .map_or([0.0; 2], RockingState::angles_native)
    }

    /// Whether a rocking visit can change `stable_id`: it sinks, or it
    /// holds a state that crashes or is not at rest. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn rocking_updates(&self, id: u64) -> bool {
        let Some(index) = self.slot(id) else {
            return false;
        };
        Self::updates_at_index(&self.cols, index)
    }

    /// Whether a rocking visit can change the actor at a live `slot`.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn rocking_updates_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        Self::updates_at_index(&self.cols, slot.index())
    }

    fn updates_at_index(cols: &super::Columns, index: usize) -> bool {
        let Some(entity) = cols.entities[index].as_ref() else {
            return false;
        };
        entity.sinking().is_active()
            || cols
                .rocking[index]
                .as_deref()
                .is_some_and(|state| entity.crash.is_crashing() || !state.at_rest())
    }

    /// Lend `id`'s rocking row for writing, waking first. `None` when
    /// the id is absent (no wake).
    fn rocking_slot_mut(&mut self, id: u64) -> Option<&mut Option<Box<RockingState>>> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(&mut self.cols.rocking[slot])
    }

    /// Lend `id`'s rocking state for writing, materialising a zero state
    /// on first write. `None` when the id is absent (no wake).
    fn rocking_state_mut(&mut self, id: u64) -> Option<&mut RockingState> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(self.cols.rocking[slot].get_or_insert_with(Box::default))
    }

    /// Rocker impulse (70B280). `prepare_actor_edit` unconditionally,
    /// then the pure `apply_rocker_impulse` gates before any allocation.
    /// `false` when the id is absent, the loaded-voxel gate rejects,
    /// or the distance/force gate rejects. A rejected impulse wakes
    /// but preserves absence and any existing state.
    pub fn apply_rocker_impulse(&mut self, id: u64, request: RockerImpulse) -> bool {
        let Some(row) = self.rocking_slot_mut(id) else {
            return false;
        };
        apply_rocker_impulse(row, request)
    }

    /// Ion blast tilt (53CFC0). Same wake-then-gate shape as
    /// `apply_rocker_impulse`; the caller keeps its own hand-out for
    /// the `foot_speed` write. `false` when the id is absent or the
    /// distance gate rejects; a rejected blast wakes but allocates
    /// nothing.
    pub fn apply_ion_blast_rocking(
        &mut self,
        id: u64,
        origin: [i32; 3],
        position: [i32; 3],
        facing: u16,
        frame: i32,
    ) -> bool {
        let Some(row) = self.rocking_slot_mut(id) else {
            return false;
        };
        crate::sim::rocking::ion_blast::apply(row, origin, position, facing, frame)
    }

    /// Crash spin. `prepare_actor_edit`, then `spin_for_crash`, which
    /// always materialises and writes both rates. Absent ids do
    /// nothing.
    pub fn spin_for_crash(&mut self, id: u64, sideways: SimFixed, forwards: SimFixed) {
        let Some(row) = self.rocking_slot_mut(id) else {
            return;
        };
        RockingState::spin_for_crash(row, sideways, forwards);
    }

    /// One RockingUpdate70B570 visit. The `updates()` predicate runs
    /// on reads first: a refused visit wakes nothing. A sinking visit
    /// wakes and materialises the zero state, then advances. Returns
    /// `needs_damage` for the caller to commit after the borrow is
    /// released.
    pub fn update_rocking(
        &mut self,
        id: u64,
        object: &ObjectType,
        fallback: SimFixed,
        body_facing: u16,
    ) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        let Some(entity) = self.cols.entities[slot].as_ref() else {
            return false;
        };
        let sinking = entity.sinking().is_active();
        let crashing = entity.crash.is_crashing();
        let admitted = sinking
            || self
                .cols
                .rocking[slot]
                .as_deref()
                .is_some_and(|state| crashing || !state.at_rest());
        if !admitted {
            return false;
        }
        let inputs = RockingUpdateInputs {
            direct_rocker_linked: false,
            is_foot: matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            ),
            crush_slowdown: entity.foot_speed.crush_slowdown(),
            sinking,
            crashing,
            balloon_hover: object.balloon_hover,
            body_facing,
            fallback: NativeF32Bits::from_bits(fallback.to_num::<f32>().to_bits()),
        };
        self.prepare_actor_edit(id, slot);
        // Native inline fields start at zero even before the first
        // impulse; 70B5AE's sinking branch writes forwards from that
        // zero state, so sparse storage materialises it here.
        if sinking {
            let _ = self.cols.rocking[slot].get_or_insert_with(Box::default);
        }
        match self.cols.rocking[slot].as_mut() {
            Some(state) => advance_state(state, inputs),
            None => false,
        }
    }

    /// CaptureManager overload: replace the sideways rate. Materialises
    /// on first write. Absent ids do nothing.
    pub fn set_vel_sideways_native(&mut self, id: u64, velocity: NativeF32Bits) {
        if let Some(state) = self.rocking_state_mut(id) {
            state.set_vel_sideways_native(velocity);
        }
    }

    /// Mech/track crush: replace the forwards rate. Materialises on
    /// first write. Absent ids do nothing.
    pub fn set_vel_forwards_native(&mut self, id: u64, velocity: NativeF32Bits) {
        if let Some(state) = self.rocking_state_mut(id) {
            state.set_vel_forwards_native(velocity);
        }
    }

    /// Per-cell unit crush. Materialises even when the stock gate
    /// no-ops: the old `rocking_mut()` hand-out did, and the
    /// `Some(default)` is hash/wire-visible. Absent ids do nothing.
    pub fn tilt_after_unit_crush(&mut self, id: u64, rate: NativeF32Bits, force: bool) {
        if let Some(state) = self.rocking_state_mut(id) {
            state.tilt_after_unit_crush(rate, force);
        }
    }

    /// Per-cell overlay crush: add the overlay extra to the forwards
    /// rate. Materialises on first write. Absent ids do nothing.
    pub fn recoil_after_overlay_crush(&mut self, id: u64, extra: NativeF32Bits) {
        if let Some(state) = self.rocking_state_mut(id) {
            state.recoil_after_overlay_crush(extra);
        }
    }

    /// Squid grapple roll: replace the sideways angle. Materialises on
    /// first write. Absent ids do nothing.
    pub fn set_angle_sideways(&mut self, id: u64, angle: SimFixed) {
        if let Some(state) = self.rocking_state_mut(id) {
            state.set_angle_sideways(angle);
        }
    }

    /// Parasite detach: stored-only. Wakes a present row like the old
    /// `get_mut` hand-out, but writes only when the row is `Some`, so
    /// an unwritten row stays unwritten. Absent ids do nothing.
    pub fn set_angle_sideways_if_stored(&mut self, id: u64, angle: SimFixed) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if let Some(state) = self.cols.rocking[slot].as_deref_mut() {
            state.set_angle_sideways(angle);
        }
    }

    /// Replace `id`'s rocking row with `state` (fixtures only; no
    /// production analogue). `false` when the id is absent. Does not
    /// wake or touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rocking_for_test(&mut self, id: u64, state: Option<RockingState>) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.rocking[slot] = state.map(Box::new);
        true
    }
}
