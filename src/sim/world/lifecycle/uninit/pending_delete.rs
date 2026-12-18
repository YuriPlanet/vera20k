//! Pending-delete phase: queue logical deaths and drain the deferred
//! finalization queue in native order, dispatching each ticket to its owner.

use super::*;

pub(super) fn queue_uninit_delete(
    phobos_limbo_control: &mut PhobosLimboControl,
    pending_delete: &mut DeferredDeleteQueue,
    lifecycle_test_events: &mut LifecycleTestEvents,
    stable_id: u64,
    kind: ObjectKind,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::UninitAliveCleared { stable_id },
    );

    // Native append has no duplicate suppression.  The drain collapses all
    // occurrences when this dead object becomes the selected ready entry.
    pending_delete.queue_object(stable_id);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::PendingDeleteQueued { stable_id },
    );
    if kind == ObjectKind::Entity {
        phobos_tracking_end_uninit(&mut *phobos_limbo_control);
    }
}

impl Simulation {
    /// Read-only membership in the single deferred object-finalization queue.
    pub fn object_is_pending_delete(&self, stable_id: u64) -> bool {
        object_is_pending_delete(&self.substrate.pending_delete, stable_id)
    }
}

/// Read-only membership in the single deferred object-finalization queue.
pub fn object_is_pending_delete(pending_delete: &DeferredDeleteQueue, stable_id: u64) -> bool {
    pending_delete.contains_object(&stable_id)
}

impl Simulation {
    /// The pending-delete drain of test fixtures, on the rules an empty INI
    /// reads to (see [`Self::process_pending_delete_with`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_pending_delete(&mut self) {
        self.process_pending_delete_with(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut FrameEffects::default(),
            1,
            self.session.started(),
        );
    }

    /// Native-shaped pending-delete drain: preserve alive entries, collapse all
    /// duplicate ready IDs, and finalize each selected object exactly once.
    /// The frame's rules reach the destructors' slave release.
    ///
    /// gamemd-derived: active YR `DrainDeferredFinalizationQueue @ 0x00725C70`
    /// is reached from `Main_Tick` at `0x0055DE9F` after the frame commit; it
    /// preserves non-ready entries, collapses selected duplicates, and finalizes
    /// each selected ready object once.
    pub fn process_pending_delete_with(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
    ) {
        let next = self.drain_pending_delete_from(rules, effects, game_state, started, None);
        debug_assert!(next.is_none(), "a movie hold belongs to the running frame");
    }

    /// A destructor can raise a movie trigger. Its ticket was removed before
    /// the call, so the frame returns to the same live list index afterwards.
    pub(in crate::sim::world) fn drain_pending_delete_from(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
        resume: Option<usize>,
    ) -> Option<usize> {
        #[cfg(any(test, feature = "test-support"))]
        if resume.is_none() {
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::PendingDeleteDrainStarted,
            );
        }
        self.substrate.entities.set_defer_compaction(true);
        let mut index = resume.unwrap_or(0);
        while let Some(ticket) = self.substrate.pending_delete.ticket(index) {
            let ready = match ticket {
                DeferredDeleteTicket::Object(id) => self
                    .substrate
                    .object_stores(
                        &self.terrain_objects,
                        &self.projectiles,
                        &self.waves,
                        self.map.smudge_grid.as_ref(),
                    )
                    .ready_to_delete(id),
                DeferredDeleteTicket::Overlay(id) => self.load_objects.queued_overlay_is_ready(id),
                DeferredDeleteTicket::Tag(_)
                | DeferredDeleteTicket::Trigger(_)
                | DeferredDeleteTicket::DiskLaser(_) => true,
            };
            if !ready {
                index += 1;
                continue;
            }
            //725C9A..725CE1 removes every selected duplicate BEFORE virtual
            // destruction, then reexamines the same live logical index.
            self.substrate.pending_delete.remove(ticket);
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::DeferredDeleteSelected { ticket },
            );
            self.dispatch_pending_delete(ticket, rules, effects, game_state, started);
            if self.trigger_movie_waiting() {
                self.substrate.entities.set_defer_compaction(false);
                return Some(index);
            }
        }
        self.substrate.entities.set_defer_compaction(false);
        self.substrate.entities.compact_if_needed();
        finish_pending_delete_drain(
            &mut self.substrate.anims,
            &mut self.substrate.pending_delete,
            &mut self.alpha_shapes,
        );
        None
    }
}

impl Simulation {
    fn dispatch_pending_delete(
        &mut self,
        ticket: DeferredDeleteTicket,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
    ) {
        match ticket {
            DeferredDeleteTicket::Object(id) => {
                self.finalize_and_remove_common(
                    id,
                    UninitContext::new(rules).with_effects(effects),
                    game_state,
                );
            }
            DeferredDeleteTicket::Overlay(id) => self.load_objects.destroy_queued_overlay(id),
            DeferredDeleteTicket::Tag(id) => delete_live_tag(
                &mut self.substrate.pending_delete,
                &self.interner,
                &mut self.houses,
                &mut self.trigger_runtime,
                self.session.binary_frame(),
                id,
                rules,
                game_state,
                started,
            ),
            DeferredDeleteTicket::Trigger(id) => self.trigger_runtime.delete_live_trigger(id),
            DeferredDeleteTicket::DiskLaser(id) => destroy_disk_laser(&mut self.disk_lasers, id),
        }
    }
}

fn finish_pending_delete_drain(
    anims: &mut AnimStore,
    pending_delete: &mut DeferredDeleteQueue,
    alpha_shapes: &mut AlphaShapes,
) {
    pending_delete.finish_drain();
    for anim in anims.drain_local_deletes() {
        delete_anim_alpha_shape(&mut *alpha_shapes, anim);
    }
}

impl Simulation {
    /// Test compatibility only.  Production has one ordinary tail drain.
    #[cfg(any(test, feature = "test-support"))]
    pub fn flush_pending_delete(&mut self) {
        self.process_pending_delete();
    }
}
