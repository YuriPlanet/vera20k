//! Drive/Ship locomotor slope cache and global-frame transition timer.
//!
//! Active `gamemd.exe` stores this state on each Drive/Ship locomotor object:
//! Drive constructor `0x004AF540`, Process `0x004B0500`, force helper
//! `0x004AFB40`, and Draw_Matrix `0x004AFF60`; Ship uses the instruction-for-
//! instruction equivalent constructor `0x0069EC50`, Process `0x0069FC10`,
//! force helper `0x0069F250`, and Draw_Matrix `0x0069F670`. The native timer
//! helpers are `CDTimerClass::Start @ 0x0046B640` and `Remaining @ 0x004B4D70`.

use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntity;

pub use vera20k_sim_world::sim::movement::slope_state::{
    SLOPE_TRANSITION_FRAMES, SlopeRenderPhase, SlopeTransitionState,
};

fn foot_equivalent(category: EntityCategory) -> bool {
    matches!(
        category,
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    )
}

/// The active Drive/Ship locomotor's slope state, as `DriveLocomotionClass::Draw_Matrix`
/// (`0x004AFF60`) and `ShipLocomotionClass::Draw_Matrix` (`0x0069F670`) read it.
pub fn state_for_entity(entity: &GameEntity) -> Option<&SlopeTransitionState> {
    foot_equivalent(entity.category())
        .then_some(())
        .and_then(|()| entity.locomotor.as_ref()?.active_slope_transition())
}

/// The shared slope phase for the model and its firing coordinates. Bridge
/// entry can happen after Process sampled the old cell this frame.
pub fn phase_for_entity(
    entity: &GameEntity,
    on_bridge: bool,
    binary_frame: u32,
) -> Option<SlopeRenderPhase> {
    state_for_entity(entity).map(|state| {
        if on_bridge {
            SlopeRenderPhase::Stable(0)
        } else {
            state.render_phase(binary_frame)
        }
    })
}

/// The same state for its writers: the Process samples (Drive `0x004B050B`, Ship
/// `0x0069FC1B`) and `FootClass::Unlimbo`'s force-slope slot (`0x004D71A9`).
fn state_for_entity_mut(entity: &mut GameEntity) -> Option<&mut SlopeTransitionState> {
    foot_equivalent(entity.category())
        .then_some(())
        .and_then(|()| entity.locomotor.as_mut()?.active_slope_transition_mut())
}

/// FootClass::Unlimbo @ `0x004D7170` dispatches the active locomotor force-
/// slope slot at `0x004D71A9` only after TechnoClass::Unlimbo succeeds.
pub(crate) fn snap_after_successful_unlimbo(
    entity: &mut GameEntity,
    on_bridge: bool,
    sampled_slope: u8,
    binary_frame: u32,
) {
    let slope = if on_bridge { 0 } else { sampled_slope };
    if let Some(state) = state_for_entity_mut(entity) {
        state.snap(slope, binary_frame);
    }
}

/// Whether [`sample_process_entry`] will change the locomotor-owned state.
pub(crate) fn process_entry_changes(
    entity: &GameEntity,
    on_bridge: bool,
    sampled_slope: u8,
) -> bool {
    state_for_entity(entity).is_some_and(|state| {
        if on_bridge {
            // Cancel an unfinished approach tilt when reaching the deck.
            state.current_slope() != 0 || state.previous_slope() != 0
        } else {
            state.current_slope() != sampled_slope
        }
    })
}

/// Drive Process `0x004B050B..0x004B0557` and Ship Process
/// `0x0069FC1B..0x0069FC67` sample before any track/movement branch.
pub(crate) fn sample_process_entry(
    entity: &mut GameEntity,
    on_bridge: bool,
    sampled_slope: u8,
    binary_frame: u32,
) {
    if let Some(state) = state_for_entity_mut(entity) {
        // Compatibility for an independent high deck: the stock Cell+11C
        // sample describes the terrain below the Foot. Reset to the level
        // deck so a subsequent exit transitions from slope zero.
        if on_bridge {
            state.snap(0, binary_frame);
        } else {
            state.sample_process_entry(sampled_slope, binary_frame);
        }
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::{SlopeRenderPhase, SlopeTransitionState};
    use crate::map::entities::EntityCategory;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotion::LocomotorRuntimePayload;
    use crate::sim::movement::locomotor::LocomotorState;

    #[test]
    fn slope_timer_preserves_signed_minus_one_and_negative_phase() {
        assert_eq!(super::SLOPE_TRANSITION_FRAMES, 3);
        let mut state = SlopeTransitionState::from_fields_for_test(
            4,
            9,
            0,
            super::SLOPE_TRANSITION_FRAMES,
        );

        assert_eq!(
            state.render_phase(u32::MAX),
            SlopeRenderPhase::Transition {
                from_slope: 4,
                to_slope: 9,
                phase_num: -1,
                phase_den: super::SLOPE_TRANSITION_FRAMES,
            }
        );
        assert_eq!(state.remaining(0xffff_feff), 260);
        assert_eq!(
            state.render_phase(0xffff_feff),
            SlopeRenderPhase::Transition {
                from_slope: 4,
                to_slope: 9,
                phase_num: -257,
                phase_den: super::SLOPE_TRANSITION_FRAMES,
            }
        );

        state = SlopeTransitionState::from_fields_for_test(
            4,
            9,
            -1,
            super::SLOPE_TRANSITION_FRAMES,
        );
        assert_eq!(state.remaining(0), 3);
        assert_eq!(state.remaining(u32::MAX), 3);
    }

    #[test]
    fn slope_timer_uses_signed_wrapping_frame_subtraction() {
        let mut state = SlopeTransitionState::at_binary_frame(0x7fff_fffe);
        state.sample_process_entry(7, 0x7fff_ffff);
        assert_eq!(state.remaining(0x8000_0000), 2);
        assert_eq!(state.remaining(0x8000_0001), 1);
        assert_eq!(state.remaining(0x8000_0002), 0);
    }

    #[test]
    fn equal_process_sample_is_a_complete_no_write() {
        let mut state = SlopeTransitionState::at_binary_frame(10);
        state.sample_process_entry(6, 10);
        let before = state;
        state.sample_process_entry(6, 99);
        assert_eq!(state, before);
    }

    #[test]
    fn drive_ship_slope_three_frame_ledger_and_mid_transition_retarget_are_exact() {
        let mut state = SlopeTransitionState::at_binary_frame(8);
        state.snap(2, 8);
        state.sample_process_entry(7, 10);
        assert_eq!(
            state.render_phase(10),
            SlopeRenderPhase::Transition {
                from_slope: 2,
                to_slope: 7,
                phase_num: 0,
                phase_den: super::SLOPE_TRANSITION_FRAMES,
            }
        );
        assert_eq!(state.remaining(11), 2);
        assert_eq!(state.remaining(12), 1);
        assert_eq!(state.render_phase(13), SlopeRenderPhase::Stable(7));

        state.sample_process_entry(12, 11);
        assert_eq!(state.hash_fields(), (7, 12, 11, 3));
        assert_eq!(
            state.render_phase(11),
            SlopeRenderPhase::Transition {
                from_slope: 7,
                to_slope: 12,
                phase_num: 0,
                phase_den: super::SLOPE_TRANSITION_FRAMES,
            }
        );
    }

    fn entity_with(category: EntityCategory, kind: LocomotorKind) -> GameEntity {
        let mut entity = GameEntity::test_default(1, "SLOPE", "Americans", 2, 2);
        entity.set_category_for_test(category);
        entity.locomotor = Some(LocomotorState::for_test_kind(kind));
        entity
    }

    #[test]
    fn slope_ownership_is_foot_plus_matching_active_drive_ship_only() {
        for category in [
            EntityCategory::Unit,
            EntityCategory::Infantry,
            EntityCategory::Aircraft,
        ] {
            assert!(
                super::state_for_entity(&entity_with(category, LocomotorKind::Drive)).is_some()
            );
            assert!(super::state_for_entity(&entity_with(category, LocomotorKind::Ship)).is_some());
        }
        assert!(
            super::state_for_entity(&entity_with(
                EntityCategory::Structure,
                LocomotorKind::Drive
            ))
            .is_none()
        );
        for kind in [
            LocomotorKind::Walk,
            LocomotorKind::Hover,
            LocomotorKind::Fly,
            LocomotorKind::Jumpjet,
            LocomotorKind::Rocket,
            LocomotorKind::Teleport,
        ] {
            assert!(super::state_for_entity(&entity_with(EntityCategory::Unit, kind)).is_none());
        }

        let mut mismatched = entity_with(EntityCategory::Unit, LocomotorKind::Drive);
        mismatched
            .locomotor
            .as_mut()
            .unwrap()
            .set_runtime_payload_for_test(LocomotorRuntimePayload::Walk(Default::default()));
        assert!(super::state_for_entity(&mismatched).is_none());
    }

    #[test]
    fn active_drive_piggyback_is_eligible_while_stashed_drive_is_not_active() {
        let constructor = LocomotorState::for_test_kind_at_frame(LocomotorKind::Drive, 17);
        assert_eq!(
            constructor.active_slope_transition().unwrap().hash_fields(),
            (0, 0, 17, 0),
            "ordinary construction retains the live nonzero frame"
        );

        let mut active_drive = entity_with(EntityCategory::Unit, LocomotorKind::Teleport);
        assert!(
            active_drive
                .locomotor
                .as_mut()
                .unwrap()
                .begin_piggyback(LocomotorKind::Drive, 22)
        );
        assert!(super::state_for_entity(&active_drive).is_some());
        assert_eq!(
            super::state_for_entity(&active_drive)
                .unwrap()
                .hash_fields(),
            (0, 0, 22, 0),
            "fresh Drive replacement retains the live nonzero frame"
        );
        assert_eq!(
            active_drive.locomotor.as_ref().unwrap().effective_kind(),
            LocomotorKind::Teleport
        );

        let mut stashed_drive = entity_with(EntityCategory::Unit, LocomotorKind::Drive);
        assert!(
            stashed_drive
                .locomotor
                .as_mut()
                .unwrap()
                .begin_piggyback(LocomotorKind::Teleport, 23)
        );
        assert!(super::state_for_entity(&stashed_drive).is_none());
        assert!(matches!(
            stashed_drive
                .locomotor
                .as_ref()
                .unwrap()
                .piggyback()
                .as_deref()
                .map(|stashed| stashed.runtime_payload()),
            Some(LocomotorRuntimePayload::Drive(_))
        ));
        assert!(
            stashed_drive
                .locomotor
                .as_mut()
                .unwrap()
                .end_piggyback()
                .is_some()
        );
        assert_eq!(
            super::state_for_entity(&stashed_drive)
                .unwrap()
                .hash_fields(),
            (0, 0, 0, 0),
            "generic piggyback restore does not invent a terrain snap"
        );
    }
}
