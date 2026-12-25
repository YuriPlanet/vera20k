// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Fixture access through the same component writers as simulation turns.

use super::{EntityStore, HotComponents, HotRow, HotStatus};
use crate::sim::animation_state::{
    Animation, BodyFrameCounter, UnitDeathCounter, UnitFiringCounter,
};
use crate::sim::combat::TarCom;
use crate::sim::combat::gattling_state::TurretAnimCounter;
use crate::sim::combat::rof::RearmTimer;
use crate::sim::combat::state::LastFireFrame;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::flashing_state::Flashing;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::house_threat_state::SpatialThreat;
use crate::sim::movement::FacingClass;
use crate::sim::stage::StageClass;
use crate::sim::world::move_sound_state::MoveSoundState;
use crate::sim::world::mover_facts_state::MoverFacts;
use crate::sim::world::passive_scan_state::PassiveScan;
use crate::sim::world::turret_rotate_state::TurretRotateLatch;
use crate::sim::world::unit_post_state::TurretRotationLatch;

macro_rules! fixture_access {
    ($vis:vis $test:ident, $edit:ident, $ty:ty) => {
        $vis fn $test(&mut self, stable_id: u64) -> Option<&mut $ty> {
            self.$edit(stable_id)
        }
    };
}

impl EntityStore {
    /// Observe the raw hand-outs before the expiry reader filters by changed names.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_expiry_touches_for_test(&mut self) -> super::Touched {
        self.touched.expiry.take()
    }

    pub fn get_mut_with_passive_scan_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut PassiveScan)> {
        self.get_mut_with_passive_scan(stable_id)
    }

    pub fn get_mut_with_stage_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut StageClass)> {
        self.get_mut_with_stage(stable_id)
    }

    pub fn set_native_stage_value_for_test(&mut self, stable_id: u64, value: i32) {
        self.set_native_stage_value(stable_id, value);
    }

    pub fn install_native_stage_fixture(&mut self, stable_id: u64, stage: StageClass) {
        if let Some(slot) = self.stage_mut(stable_id) {
            *slot = stage;
        }
    }

    pub fn set_foot_occupation_enabled_for_test(&mut self, stable_id: u64, enabled: bool) {
        if enabled {
            self.resume_foot_occupation(stable_id);
        } else {
            self.suspend_foot_occupation(stable_id);
        }
    }

    pub fn lift_by_ion_blast_for_test(&mut self, stable_id: u64, pixels: i8) {
        self.lift_by_ion_blast(stable_id, pixels);
    }

    /// Install object `stable_id`'s `OmniCrushResistant=` fact; false when
    /// the object is not stored.
    pub fn set_omni_crush_resistant_for_test(&mut self, stable_id: u64, value: bool) -> bool {
        self.mover_facts_mut(stable_id)
            .map(|facts| facts.set_omni_crush_resistant_for_test(value))
            .is_some()
    }

    pub fn turret_rotation_latch_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut TurretRotationLatch> {
        self.local_component(stable_id, HotComponents::turret_rotation_latch_mut)
    }

    pub fn attack_target_mut_for_test(&mut self, stable_id: u64) -> Option<&mut TarCom> {
        let (entity, target) = self.get_mut_with_attack_target(stable_id)?;
        let _ = entity.note_names();
        Some(target)
    }

    pub fn insert_with_hot_for_test(&mut self, entity: GameEntity, hot: HotRow) -> u64 {
        self.insert_with_hot(entity, hot)
    }

    pub fn set_animation_for_test(&mut self, stable_id: u64, animation: Option<Animation>) {
        if let Some(slot) = self.slot(stable_id) {
            self.note_hand_out(stable_id, slot);
            self.cols.rest.wake(slot);
            self.cols.hot.replace_sprite(slot, animation);
        }
    }

    fixture_access!(pub stage_mut_for_test, stage_mut, StageClass);
    fixture_access!(pub body_frame_counter_mut_for_test, body_frame_counter_mut, BodyFrameCounter);
    fixture_access!(pub unit_firing_counter_mut_for_test, unit_firing_counter_mut, UnitFiringCounter);
    fixture_access!(pub unit_death_counter_mut_for_test, unit_death_counter_mut, UnitDeathCounter);
    fixture_access!(pub estimated_health_mut_for_test, estimated_health_mut, EstimatedHealth);
    fixture_access!(pub last_fire_frame_mut_for_test, last_fire_frame_mut, LastFireFrame);
    fixture_access!(pub turret_anim_frame_mut_for_test, turret_anim_frame_mut, TurretAnimCounter);
    fixture_access!(pub passive_scan_mut_for_test, passive_scan_mut, PassiveScan);
    fixture_access!(pub move_sound_mut_for_test, move_sound_mut, MoveSoundState);
    fixture_access!(pub flashing_mut_for_test, flashing_mut, Flashing);
    fixture_access!(pub mover_facts_mut_for_test, mover_facts_mut, MoverFacts);
    fixture_access!(pub turret_rotate_latch_mut_for_test, turret_rotate_latch_mut, TurretRotateLatch);
    fixture_access!(pub cached_spatial_threat_mut_for_test, cached_spatial_threat_mut, SpatialThreat);
    fixture_access!(pub rearm_timer_mut_for_test, rearm_timer_mut, RearmTimer);
    fixture_access!(pub body_facing_mut_for_test, body_facing_mut, FacingClass);
    fixture_access!(pub status_mut_for_test, status_mut, HotStatus);
    fixture_access!(pub health_mut_for_test, health_mut, crate::sim::combat::Health);
    fixture_access!(pub mission_mut_for_test, mission_mut, crate::sim::mission::MissionCom);
}
