// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Mutable component access through the entity store. Each method applies
//! the wake and invalidation policy for the fields that can change.

use super::{EntitySlot, EntityStore, HotComponents, HotMut, HotStatus, MovementHotMut};
use crate::sim::animation_state::{
    Animation, BodyFrameCounter, UnitDeathCounter, UnitFiringCounter,
};
use crate::sim::combat::gattling_state::TurretAnimCounter;
use crate::sim::combat::rof::RearmTimer;
use crate::sim::combat::state::LastFireFrame;
use crate::sim::combat::{Health, TarCom};
use crate::sim::credit_income_state::ProduceCash;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::flashing_state::Flashing;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::house_threat_state::SpatialThreat;
use crate::sim::mission::MissionCom;
use crate::sim::movement::FacingClass;
use crate::sim::stage::StageClass;
use crate::sim::superweapon::airstrike_tint::AirstrikeTintState;
use crate::sim::world::move_sound_state::MoveSoundState;
use crate::sim::world::mover_facts_state::MoverFacts;
use crate::sim::world::passive_scan_state::PassiveScan;
use crate::sim::world::turret_rotate_state::TurretRotateLatch;

impl EntityStore {
    /// Mutate `stable_id`'s packed [`HotStatus`] column directly without
    /// loading the cold `GameEntity` record.
    #[inline]
    pub fn status_mut(&mut self, stable_id: u64) -> Option<&mut HotStatus> {
        let slot = self.slot(stable_id)?;
        self.note_hand_out_without_expiry(stable_id, slot);
        self.cols.rest.wake(slot);
        Some(self.cols.hot.status_mut(slot))
    }

    /// Logical-death transition: clear `object_alive` and mark the retained row
    /// dying until the pending-delete drain physically removes it. The entity
    /// stays resolvable by stable id for destructor callbacks, but system
    /// passes must use the alive/presence gates rather than treating it as a
    /// live update subject.
    #[inline]
    pub fn begin_uninit(&mut self, stable_id: u64) -> bool {
        let Some(status) = self.status_mut(stable_id) else {
            return false;
        };
        status.lifecycle_mut().clear_alive();
        status.death_mut().begin();
        true
    }

    /// Clear only the shared `object_alive` byte (Infantry destructor tail and
    /// other class-owned UnInit bodies that do not begin the terminal mark).
    #[inline]
    pub(crate) fn clear_object_alive(&mut self, stable_id: u64) -> bool {
        let Some(status) = self.status_mut(stable_id) else {
            return false;
        };
        status.lifecycle_mut().clear_alive();
        true
    }

    /// Mutate `stable_id`'s dense [`Health`] column directly without loading
    /// the cold `GameEntity` record.
    #[inline]
    pub fn health_mut(&mut self, stable_id: u64) -> Option<&mut Health> {
        let slot = self.slot(stable_id)?;
        self.note_hand_out_without_expiry(stable_id, slot);
        self.cols.rest.wake(slot);
        Some(self.cols.hot.health_mut(slot))
    }

    /// Mutate `stable_id`'s dense [`MissionCom`] column directly without
    /// loading the cold `GameEntity` record.
    #[inline]
    pub fn mission_mut(&mut self, stable_id: u64) -> Option<&mut MissionCom> {
        let slot = self.slot(stable_id)?;
        self.note_hand_out_without_expiry(stable_id, slot);
        self.cols.rest.wake(slot);
        Some(self.cols.hot.mission_mut(slot))
    }

    /// Borrow `stable_id`'s cold `GameEntity` alongside its dense [`MissionCom`]
    /// column disjointly in a single lookup.
    #[inline]
    pub fn get_mut_with_mission(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut MissionCom)> {
        self.actor_with(stable_id, HotComponents::mission_mut)
    }

    /// Borrow `stable_id`'s cold `GameEntity` alongside its dense [`Health`]
    /// column disjointly in a single lookup.
    #[inline]
    pub fn get_mut_with_health(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Health)> {
        self.actor_with(stable_id, HotComponents::health_mut)
    }

    /// Borrow both the cold `GameEntity` and its packed [`HotStatus`] column
    /// disjointly in a single lookup.
    #[inline]
    pub fn get_mut_with_status(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut HotStatus)> {
        self.actor_with(stable_id, HotComponents::status_mut)
    }

    /// Conditional dual entity + [`HotStatus`] hand-out: entities `admit`
    /// refuses stay out of the touch logs and keep their resting marks.
    #[inline]
    pub fn get_mut_if_with_status(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(&GameEntity, HotStatus) -> bool,
    ) -> Option<(&mut GameEntity, &mut HotStatus)> {
        let slot = self.slot(stable_id)?;
        let entity = self.cols.entities[slot].as_ref()?;
        let status = self.cols.hot.status(slot);
        if !admit(entity, status) {
            return None;
        }
        self.prepare_actor_edit(stable_id, slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.status_mut(slot)))
    }

    /// Borrow `stable_id`'s cold `GameEntity` alongside a disjoint [`HotMut`]
    /// view over its hot SoA columns in a single lookup.
    #[inline]
    pub fn hot_slot_mut(&mut self, stable_id: u64) -> Option<(&mut GameEntity, HotMut<'_>)> {
        self.actor_with(stable_id, HotComponents::hot_mut)
    }

    /// Begin an Ares building chronoshift: sets both the shared warp-out flag
    /// in the dense status column and the Ares building-chronoshift latch.
    #[inline]
    pub fn begin_ares_chronoshift(&mut self, stable_id: u64) {
        if let Some((entity, status)) = self.get_mut_with_status(stable_id) {
            status.enter_warp_out();
            entity.begin_ares_chronoshift_flag();
        }
    }

    /// End an Ares building chronoshift: clears both the shared warp-out flag
    /// in the dense status column and the Ares building-chronoshift latch.
    #[inline]
    pub fn end_ares_chronoshift(&mut self, stable_id: u64) {
        if let Some((entity, status)) = self.get_mut_with_status(stable_id) {
            status.exit_warp_out();
            entity.end_ares_chronoshift_flag();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn get_mut_with_status_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut HotStatus)> {
        let (entity, status) = self.get_mut_with_status(stable_id)?;
        let _ = entity.note_names();
        Some((entity, status))
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn hot_slot_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, HotMut<'_>)> {
        let (entity, hot) = self.hot_slot_mut(stable_id)?;
        let _ = entity.note_names();
        Some((entity, hot))
    }
    #[inline]
    pub fn body_frame_counter_mut(&mut self, stable_id: u64) -> Option<&mut BodyFrameCounter> {
        self.local_component(stable_id, HotComponents::body_frame_counter_mut)
    }

    #[inline]
    pub fn unit_firing_counter_mut(&mut self, stable_id: u64) -> Option<&mut UnitFiringCounter> {
        self.local_component(stable_id, HotComponents::unit_firing_counter_mut)
    }

    #[inline]
    pub fn unit_firing_counter_mut_if(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(UnitFiringCounter) -> bool,
    ) -> Option<&mut UnitFiringCounter> {
        self.local_component_if(stable_id, HotComponents::unit_firing_counter_mut, admit)
    }

    #[inline]
    pub fn unit_death_counter_mut(&mut self, stable_id: u64) -> Option<&mut UnitDeathCounter> {
        self.local_component(stable_id, HotComponents::unit_death_counter_mut)
    }

    #[inline]
    pub fn estimated_health_mut(&mut self, stable_id: u64) -> Option<&mut EstimatedHealth> {
        self.local_component(stable_id, HotComponents::estimated_health_mut)
    }

    #[inline]
    pub fn last_fire_frame_mut(&mut self, stable_id: u64) -> Option<&mut LastFireFrame> {
        self.local_component(stable_id, HotComponents::last_fire_frame_mut)
    }

    #[inline]
    pub fn turret_rotate_latch_mut(&mut self, stable_id: u64) -> Option<&mut TurretRotateLatch> {
        self.local_component(stable_id, HotComponents::turret_rotate_latch_mut)
    }

    #[inline]
    pub fn airstrike_tint_mut(&mut self, stable_id: u64) -> Option<&mut AirstrikeTintState> {
        self.local_component(stable_id, HotComponents::airstrike_tint_mut)
    }

    #[inline]
    pub fn airstrike_tint_mut_if(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(AirstrikeTintState) -> bool,
    ) -> Option<&mut AirstrikeTintState> {
        self.local_component_if(stable_id, HotComponents::airstrike_tint_mut, admit)
    }

    #[inline]
    pub fn mover_facts_mut(&mut self, stable_id: u64) -> Option<&mut MoverFacts> {
        let slot = self.slot(stable_id)?;
        self.note_entry_blocker_at(stable_id, slot);
        self.cols.rest.wake(slot);
        Some(self.cols.hot.mover_facts_mut(slot))
    }

    #[inline]
    pub fn move_sound_mut(&mut self, stable_id: u64) -> Option<&mut MoveSoundState> {
        self.local_component(stable_id, HotComponents::move_sound_mut)
    }

    #[inline]
    pub fn passive_scan_mut(&mut self, stable_id: u64) -> Option<&mut PassiveScan> {
        self.local_component(stable_id, HotComponents::passive_scan_mut)
    }

    #[inline]
    pub fn produce_cash_mut(&mut self, stable_id: u64) -> Option<&mut ProduceCash> {
        self.local_component(stable_id, HotComponents::produce_cash_mut)
    }

    #[inline]
    pub fn turret_anim_frame_mut(&mut self, stable_id: u64) -> Option<&mut TurretAnimCounter> {
        self.local_component(stable_id, HotComponents::turret_anim_frame_mut)
    }

    #[inline]
    pub fn cached_spatial_threat_mut(&mut self, stable_id: u64) -> Option<&mut SpatialThreat> {
        self.local_component(stable_id, HotComponents::cached_spatial_threat_mut)
    }

    #[inline]
    pub fn rearm_timer_mut(&mut self, stable_id: u64) -> Option<&mut RearmTimer> {
        self.local_component(stable_id, HotComponents::rearm_timer_mut)
    }

    /// Borrow both the entity and its `RearmTimer` column disjointly.
    #[inline]
    pub fn get_mut_with_rearm_timer(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut RearmTimer)> {
        self.actor_with(stable_id, HotComponents::rearm_timer_mut)
    }

    /// Borrow the entity, its `RearmTimer`, and its weapon-burst row
    /// disjointly in a single `prepare_actor_edit` hand-out, for the
    /// firer that completes a shot.
    pub fn get_mut_with_rearm_timer_and_weapon_burst(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut RearmTimer, &mut crate::sim::combat::burst::WeaponBurst)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let super::Columns {
            entities,
            hot,
            weapon_burst,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, hot.rearm_timer_mut(slot), &mut weapon_burst[slot]))
    }

    #[inline]
    pub fn body_facing_mut(&mut self, stable_id: u64) -> Option<&mut FacingClass> {
        let slot = self.slot(stable_id)?;
        self.note_hand_out_without_expiry(stable_id, slot);
        self.cols.rest.wake(slot);
        Some(self.cols.hot.body_facing_mut(slot))
    }

    /// Borrow both the entity and its `FacingClass` column disjointly.
    #[inline]
    pub fn get_mut_with_body_facing(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut FacingClass)> {
        self.actor_with(stable_id, HotComponents::body_facing_mut)
    }

    /// Borrow both the entity and its `TarCom` column disjointly, noting the
    /// hand-out in `ExpiryListeners` so pointer-expiry refreshes see new names.
    #[inline]
    pub fn get_mut_with_attack_target(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut TarCom)> {
        self.actor_with(stable_id, HotComponents::attack_target_mut)
    }

    /// Borrow the entity, `TarCom`, `PassiveScan`, and its
    /// weapon-burst row disjointly for target assignment admission.
    pub fn get_mut_with_target_and_passive_scan_and_weapon_burst(
        &mut self,
        stable_id: u64,
    ) -> Option<(
        &mut GameEntity,
        &mut TarCom,
        &mut PassiveScan,
        &mut crate::sim::combat::burst::WeaponBurst,
    )> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let super::Columns {
            entities,
            hot,
            weapon_burst,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        let (target, scan) = hot.attack_target_and_passive_scan_mut(slot);
        Some((actor, target, scan, &mut weapon_burst[slot]))
    }

    #[inline]
    pub fn flashing_mut(&mut self, stable_id: u64) -> Option<&mut Flashing> {
        self.local_component(stable_id, HotComponents::flashing_mut)
    }

    /// Borrow both the entity and its `Flashing` column disjointly.
    #[inline]
    pub fn get_mut_with_flashing(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Flashing)> {
        self.actor_with(stable_id, HotComponents::flashing_mut)
    }

    /// Borrow both the entity and its `ProduceCash` column disjointly.
    #[inline]
    pub fn get_mut_with_produce_cash(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut ProduceCash)> {
        self.actor_with(stable_id, HotComponents::produce_cash_mut)
    }

    /// Borrow both the entity and its `PassiveScan` column disjointly.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn get_mut_with_passive_scan(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut PassiveScan)> {
        self.actor_with(stable_id, HotComponents::passive_scan_mut)
    }

    #[inline]
    pub fn stage_mut(&mut self, stable_id: u64) -> Option<&mut StageClass> {
        self.local_component(stable_id, HotComponents::stage_mut)
    }

    /// Borrow both the entity and its `StageClass` column disjointly.
    #[inline]
    pub fn get_mut_with_stage(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut StageClass)> {
        self.actor_with(stable_id, HotComponents::stage_mut)
    }

    /// Conditional dual entity + `StageClass` hand-out: entities `admit`
    /// refuses stay out of the touch logs and keep their resting marks.
    #[inline]
    pub fn get_mut_if_with_stage(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(&GameEntity, StageClass) -> bool,
    ) -> Option<(&mut GameEntity, &mut StageClass)> {
        let slot = self.slot(stable_id)?;
        let entity = self.cols.entities[slot].as_ref()?;
        let stage = self.cols.hot.stage(slot);
        if !admit(entity, stage) {
            return None;
        }
        self.prepare_actor_edit(stable_id, slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.stage_mut(slot)))
    }

    /// A death sequence can advance or switch the sprite, but cannot
    /// replace it or mutate any other part of the actor.
    pub fn death_sprite_mut(
        &mut self,
        id: u64,
    ) -> Option<(&mut HotStatus, Option<&mut Animation>)> {
        let slot = self.slot(id)?;
        self.note_hand_out_without_expiry(id, slot);
        self.cols.rest.wake(slot);
        Some(self.cols.hot.death_sprite_mut(slot))
    }

    /// Movement owns the live pose and facing. A local step can retain
    /// the mission's eligibility for a steady turn. The next planner
    /// reads the current cell, height and bridge layer directly.
    #[inline]
    pub fn edit_movement<R>(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        preserve_steady: bool,
        f: impl FnOnce(&mut GameEntity, MovementHotMut<'_>) -> R,
    ) -> Option<R> {
        let idx = self.resolve_slot(Some(slot), stable_id)?.index();
        self.note_hand_out_without_expiry(stable_id, idx);
        if preserve_steady {
            self.cols.rest.wake_preserving_steady(idx);
        } else {
            self.cols.rest.wake(idx);
        }
        let entity = self.cols.entities[idx].as_mut()?;
        #[cfg(debug_assertions)]
        let was_unread = entity.names_unread();
        let out = f(entity, self.cols.hot.movement_hot_mut(idx));
        #[cfg(debug_assertions)]
        debug_assert_eq!(
            entity.names_unread(),
            was_unread,
            "edit_movement mutated pointer-expiry names on entity {stable_id}"
        );
        Some(out)
    }

    /// Run a pure movement/facing/timer mutation on the entity at `slot`
    /// (falling back to `stable_id` lookup if the slot moved) without polluting
    /// the `ExpiryListeners` touch log. Debug builds assert that `f` never
    /// notes any unread pointer-expiry names.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn with_non_expiry_mut_at_slot<R>(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        f: impl FnOnce(&mut GameEntity) -> R,
    ) -> Option<R> {
        let idx = self.resolve_slot(Some(slot), stable_id)?.index();
        self.note_hand_out_without_expiry(stable_id, idx);
        self.cols.rest.wake(idx);
        let entity = self.cols.entities[idx].as_mut()?;
        #[cfg(debug_assertions)]
        let was_unread = entity.names_unread();
        let out = f(entity);
        #[cfg(debug_assertions)]
        debug_assert_eq!(
            entity.names_unread(),
            was_unread,
            "with_non_expiry_mut_at_slot mutated pointer-expiry names on entity {stable_id}"
        );
        Some(out)
    }
}

impl EntityStore {
    /// The class destructors' tail after a Foot's expiry announcement, which
    /// the caller makes first: an infantry object (`infantry`) stops being
    /// Alive (`Infantry517E75` announces expiry while still Alive;
    /// `517F83` clears it only afterward, before delegated Foot517F89).
    /// HP/kill state survive.
    pub fn finish_foot_destructor_expiry(&mut self, stable_id: u64, infantry: bool) {
        if infantry {
            self.clear_object_alive(stable_id);
        }
    }

    /// Whether the Infantry (`Infantry517E33..517E6C`) or Aircraft
    /// (`Aircraft414110..414112`) destructor Limbos `stable_id` at this point:
    /// an infantry (`infantry`) or aircraft object, under GameState's low byte.
    /// The caller handles limbo while the unit is still present.
    #[must_use = "true owes techno_limbo_with_context"]
    pub fn infantry_aircraft_destructor_limbo_due(
        &self,
        stable_id: u64,
        game_state: i32,
        infantry: bool,
    ) -> bool {
        let aircraft = self.get(stable_id).is_some_and(|entity| {
            entity.category().is_aircraft()
        });
        (infantry || aircraft) && (game_state as u8) != 0
    }
}
