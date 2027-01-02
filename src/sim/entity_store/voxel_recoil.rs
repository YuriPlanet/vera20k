// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The voxel recoil column: a type's turret/barrel recoil, kept in
//! `Columns.voxel_recoil` beside the records, not in `Attachments`.
//! Presence is construction-only (`Some` from an enabled type, `None`
//! otherwise) and is installed with the row by `put`; nothing here
//! creates or clears it.
//!
//! Phobos extra turret/barrel recoil lives in the neighboring
//! `Columns.voxel_recoil_extras` column. That column starts `None` (no
//! allocation for ordinary actors) and materialises on the first Phobos shot
//! that selects an extra component. Its state is presentation-only and never
//! saved or hashed.
//!
//! Reads never wake, allocate or touch the logs. Fire/Phobos arms go
//! through `prepare_actor_edit` unconditionally (the caller admitted the
//! row, as the old `get_mut` hand-out did), then gate on `has_turret` and
//! `Some`. The per-frame update evaluates `is_moving` before any hand-out,
//! so an absent, `None` or at-rest row is neither woken nor touched.
//!
//! Techno's turret/barrel recoil (+3D8/+3F8) is copied from type controls by
//! InitManagers6F4277..6F42E3, armed after successful FireAt6FF0B7, and
//! advanced before ChargeTurret by Techno AI6FA4D1..6FA4FB.
//!
//! Recoil changes drawing only: no RNG, clock timer, detach, targeting or shot
//! coordinate consumer. It is saved for visual continuity and excluded from
//! simulation hashes, as is the neighboring turret animation frame. Use f32
//! presentation arithmetic; stock 8/3 travel differs from native x87 chop by
//! at most 0.00002 model units in the pinned histories (recoil.json). State and
//! countdown transitions match exactly. No gameplay math reads these values.

use super::{EntitySlot, EntityStore};
use crate::rules::recoil::RecoilConfig;
use crate::sim::game_entity::voxel_recoil_state::{
    Recoil, VoxelRecoil, VoxelRecoilExtras, VoxelRecoilExtrasState, phobos_extra_selection,
};

impl EntityStore {
    /// `stable_id`'s recoil fact: turret/barrel travel and whether any
    /// component (primary or Phobos extra) is moving. `([0.0; 2], false)` when
    /// the id is absent or its row is `None`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn voxel_recoil(&self, id: u64) -> ([f32; 2], bool) {
        match self.slot(id) {
            Some(index) => Self::fact_at_index(
                &self.cols.voxel_recoil[index],
                &self.cols.voxel_recoil_extras[index],
            ),
            None => ([0.0; 2], false),
        }
    }

    /// The recoil fact at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn voxel_recoil_at(&self, slot: EntitySlot) -> ([f32; 2], bool) {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        Self::fact_at_index(
            &self.cols.voxel_recoil[slot.index()],
            &self.cols.voxel_recoil_extras[slot.index()],
        )
    }

    /// Whether `stable_id` has a recoil row (`Some`). `false` when the id
    /// is absent. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn voxel_recoil_is_present(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.voxel_recoil[index].is_some())
    }

    /// Whether either part of `stable_id`'s recoil is moving, including the
    /// Phobos extra components. `false` when the id is absent or its row is
    /// `None`. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn voxel_recoil_moves(&self, id: u64) -> bool {
        self.slot(id).is_some_and(|index| {
            Self::moves_at_index(
                &self.cols.voxel_recoil[index],
                &self.cols.voxel_recoil_extras[index],
            )
        })
    }

    /// Whether either part of the recoil at a live `slot` is moving.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn voxel_recoil_moves_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        Self::moves_at_index(
            &self.cols.voxel_recoil[slot.index()],
            &self.cols.voxel_recoil_extras[slot.index()],
        )
    }

    /// The recoil row at a live `slot`, for the wire and sleep checks;
    /// `GameEntityWireRef::from_parts` takes it through `as_deref`.
    #[inline]
    pub fn voxel_recoil_slot_at(&self, slot: EntitySlot) -> &Option<Box<VoxelRecoil>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.voxel_recoil[slot.index()]
    }

    /// Frozen travels of every extra turret/barrel component for drawing.
    /// `None` when no extra component has ever been armed, so an ordinary
    /// unit allocates nothing.
    pub fn voxel_recoil_extras(&self, id: u64) -> Option<Box<VoxelRecoilExtras>> {
        let slot = self.slot(id)?;
        let extras = self.cols.voxel_recoil_extras[slot].as_ref()?;
        if extras.extra_turrets().is_empty() && extras.extra_barrels().is_empty() {
            return None;
        }
        Some(Box::new(VoxelRecoilExtras {
            turrets: extras.extra_turrets().iter().map(Recoil::travel).collect(),
            barrels: extras.extra_barrels().iter().map(Recoil::travel).collect(),
        }))
    }

    /// Extra components currently stored for `id`, for focused tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn voxel_recoil_extras_state(&self, id: u64) -> Option<&VoxelRecoilExtrasState> {
        let slot = self.slot(id)?;
        self.cols.voxel_recoil_extras[slot].as_deref()
    }

    fn fact_at_index(
        row: &Option<Box<VoxelRecoil>>,
        extras: &Option<Box<VoxelRecoilExtrasState>>,
    ) -> ([f32; 2], bool) {
        let primary = row.as_ref().map_or(([0.0; 2], false), |recoil| {
            (
                recoil.parts().each_ref().map(Recoil::travel),
                recoil.is_moving(),
            )
        });
        let extras_moving = extras.as_ref().is_some_and(|state| state.is_moving());
        (primary.0, primary.1 || extras_moving)
    }

    fn moves_at_index(
        row: &Option<Box<VoxelRecoil>>,
        extras: &Option<Box<VoxelRecoilExtrasState>>,
    ) -> bool {
        row.as_ref().is_some_and(|recoil| recoil.is_moving())
            || extras.as_ref().is_some_and(|state| state.is_moving())
    }

    /// Fire arm. `prepare_actor_edit` unconditionally (the caller
    /// admitted the row), then gate on `has_turret` and `Some`. No
    /// allocation, no presence creation. Absent ids do nothing.
    pub fn fire_voxel_recoil(&mut self, id: u64, has_turret: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if has_turret && let Some(recoil) = self.cols.voxel_recoil[slot].as_mut() {
            recoil.fire();
        }
    }

    /// Phobos arm without a burst selection: same unconditional wake, then
    /// zero and arm both native parts when `has_turret` and `Some`.
    pub fn record_phobos_voxel_recoil(&mut self, id: u64, has_turret: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if has_turret && let Some(recoil) = self.cols.voxel_recoil[slot].as_mut() {
            recoil.record_phobos();
        }
    }

    /// Phobos `UnitExt::RecordRecoilData` arm with the current burst index,
    /// `BurstPerTurret`, and the type's extra turret/barrel counts. The burst
    /// selects one turret component and one barrel component: the native
    /// primary pair (zeroed then armed) or an extra array entry.
    pub fn record_phobos_voxel_recoil_burst(
        &mut self,
        id: u64,
        has_turret: bool,
        burst_index: i32,
        burst_per_turret: i32,
        config: RecoilConfig,
        extra_turret_count: usize,
        extra_barrel_count: usize,
    ) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if !has_turret || self.cols.voxel_recoil[slot].is_none() {
            return;
        }
        if let Some(recoil) = self.cols.voxel_recoil[slot].as_mut() {
            recoil.record_phobos_selected(
                burst_index,
                burst_per_turret,
                extra_turret_count,
                extra_barrel_count,
            );
        }
        let (turret, barrel) = phobos_extra_selection(
            burst_index,
            burst_per_turret,
            extra_turret_count,
            extra_barrel_count,
        );
        if turret.is_none() && barrel.is_none() {
            return;
        }
        let expected_barrels = (extra_barrel_count + 1)
            .saturating_mul(extra_turret_count + 1)
            .saturating_sub(1);
        let matches = self.cols.voxel_recoil_extras[slot]
            .as_ref()
            .is_some_and(|state| {
                state.extra_turrets().len() == extra_turret_count
                    && state.extra_barrels().len() == expected_barrels
            });
        if !matches {
            self.cols.voxel_recoil_extras[slot] =
                VoxelRecoilExtrasState::new(config, extra_turret_count, extra_barrel_count);
        }
        if let Some(state) = self.cols.voxel_recoil_extras[slot].as_mut() {
            state.record_phobos_selected(
                burst_index,
                burst_per_turret,
                extra_turret_count,
                extra_barrel_count,
            );
        }
    }

    /// Wake an admitted row without arming recoil. The old `get_mut`
    /// hand-out in `arm_recoil`/`emp_shot_report` woke before evaluating
    /// `TurretRecoil.Suppress`, so a suppressed shot still touches/rest-wakes
    /// the firer; this preserves that while arming nothing.
    pub fn wake_voxel_recoil(&mut self, id: u64) {
        if let Some(slot) = self.slot(id) {
            self.prepare_actor_edit(id, slot);
        }
    }

    /// Advance a moving recoil by one frame and return `true`. Returns
    /// `false` (no wake, no touch) when the id is absent, its row is
    /// `None`, or every component is at rest. Mirrors the old
    /// `get_mut_if(id, voxel_recoil_moves)` gate.
    pub fn update_voxel_recoil_if_moving(&mut self, id: u64) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        let moving = Self::moves_at_index(
            &self.cols.voxel_recoil[slot],
            &self.cols.voxel_recoil_extras[slot],
        );
        if !moving {
            return false;
        }
        self.prepare_actor_edit(id, slot);
        if let Some(recoil) = self.cols.voxel_recoil[slot].as_mut() {
            recoil.update();
        }
        if let Some(extras) = self.cols.voxel_recoil_extras[slot].as_mut() {
            extras.update();
        }
        true
    }
}

#[cfg(all(test, tests_sim_world))]
#[path = "voxel_recoil_tests.rs"]
mod tests;
