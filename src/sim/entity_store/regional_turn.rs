//! Native post-move/turn leaves: real cold, core and auxiliary rows.
//! The coordinator retains all wake/touch order, deferred fire and sound,
//! team, Gattling, damage, RNG and recursively dispatched calls.

use super::{EntityStore, RegionalAddress, RegionalWriteEvidence, RegionKey};
use crate::sim::cell_map::RegionalBatchReport;
use crate::sim::world::unit_post_state::PureFacingWrite;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug)]
pub enum RegionalTurnEdit {
    Turret,
    Sleep,
    Infantry {
        decrement_fear: bool,
        clear_latch: bool,
        snap: Option<u8>,
        action: Option<(i32, i32)>,
        sleep: Option<(u32, u8)>,
    },
    Unit {
        clear_lift: bool,
        aim: Option<PureFacingWrite>,
        jumpjet: Option<u16>,
    },
}

impl EntityStore {
    pub fn regional_turn_write_evidence(&self) -> RegionalWriteEvidence {
        self.cols.regional_turn_writes
    }

    /// The grant covers the complete page stream, not just each individual
    /// actor. Only the separate turret clock may accompany a main turn on
    /// the same physical row. Duplicate main visits fall back to the original
    /// ordered path (in particular, the second lift clear must see the first).
    pub fn publish_regional_turn_edits(
        &mut self,
        items: &[(RegionalAddress, RegionalTurnEdit)],
        frame: u32,
        sleep: bool,
    ) -> Option<RegionalBatchReport> {
        let config = self.cols.regional_storage?;
        let mut seen_main = BTreeSet::new();
        let mut rows = BTreeMap::<RegionKey, Vec<(usize, RegionalTurnEdit)>>::new();
        for &(address, edit) in items {
            if !self.regional_address_current(address) {
                return None;
            }
            let slot = self.slot_of(address.actor())?.index();
            let (owner, local) = self.cols.entities.regional_location(slot)?;
            if owner != address.region()
                || self.cols.entities[slot].is_none()
                || !self.cols.hot.turn_location_matches(slot, owner, local)
                || (!matches!(edit, RegionalTurnEdit::Turret) && !seen_main.insert(slot))
            {
                return None;
            }
            if !matches!(edit, RegionalTurnEdit::Sleep) {
                rows.entry(owner).or_default().push((local, edit));
            }
        }

        // The same wake and hand-out calls in the same native page order.
        // No callbacks can run between these notes and the worker barrier.
        for &(address, edit) in items {
            let id = address.actor();
            let slot = self.slot_of(id).expect("preflighted turn").index();
            match edit {
                RegionalTurnEdit::Turret => self.cols.rest.wake_preserving_steady(slot),
                RegionalTurnEdit::Sleep => {
                    if sleep {
                        self.record_sleep_after_turn_at_slot(self.slot_of(id).unwrap(), id, frame, None);
                    }
                }
                RegionalTurnEdit::Infantry { decrement_fear, clear_latch, snap, action, sleep: decision } => {
                    if decrement_fear || clear_latch || snap.is_some() || action.is_some() {
                        self.note_hand_out_without_expiry(id, slot);
                        self.cols.rest.wake_preserving_steady(slot);
                    }
                    if sleep {
                        self.record_sleep_after_turn_at_slot(self.slot_of(id).unwrap(), id, frame, decision);
                    }
                }
                RegionalTurnEdit::Unit { clear_lift, aim, jumpjet } => {
                    if clear_lift && self.cols.hot.ion_blast_lift(slot) != 0 {
                        self.cols.rest.wake_preserving_steady(slot);
                    }
                    if let Some(write) = aim {
                        if write.facing_changed() {
                            self.note_hand_out_without_expiry(id, slot);
                            self.cols.rest.wake_preserving_steady(slot);
                        }
                        if write.latch_changed() {
                            self.cols.rest.wake_preserving_steady(slot);
                        }
                    }
                    // Even when the actor has no locomotor, the old get_mut
                    // enters the full expiry/blocker journals and wakes it.
                    if jumpjet.is_some() {
                        self.prepare_actor_edit(id, slot);
                    }
                }
            }
        }

        let report = self.cols.hot.publish_regional_turn_rows(
            &mut self.cols.entities, rows, frame, config.parallel, &mut self.cols.regional_cohorts,
        );
        if report.writes != 0 {
            let stats = &mut self.cols.regional_turn_writes;
            stats.phases += 1;
            stats.writes += report.writes as u64;
            stats.multi_region_phases += u64::from(report.regions > 1);
            stats.max_threads = stats.max_threads.max(report.threads);
            stats.overlap_phases += u64::from(report.overlap);
            if stats.phases == 1 || stats.phases % 120 == 0 {
                log::info!("spatial_regional_pure_turn phases={} ops={} regions={} threads={} overlap={} physical_rows=true",
                    stats.phases, stats.writes, report.regions, report.threads, report.overlap);
            }
        }
        Some(report)
    }
}
