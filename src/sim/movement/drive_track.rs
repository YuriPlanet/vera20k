//! Adapt body facings and path heads to the shared vehicle track geometry.

pub use vera20k_sim_tracks::sim::geometry::{
    DriveTrackSelection, RAW_TRACKS, RawTrack, TURN_TRACK_TURNS_FLAG, TURN_TRACKS, TrackPoint,
    TurnTrack, raw_track_meta, raw_track_points, turn_track_at,
};
pub(crate) use vera20k_sim_tracks::sim::geometry::{
    fresh_turn_index, raw_point, transform_track_point,
};

use crate::sim::components::TrackProgress;
use crate::util::direction::direction_from_facing;

/// Select a normal or short curve from two byte facings.
pub fn select_drive_track(
    current_facing: u8,
    next_facing: u8,
    use_short: bool,
) -> Option<DriveTrackSelection> {
    vera20k_sim_tracks::sim::geometry::select_turn(
        direction_from_facing(current_facing),
        direction_from_facing(next_facing),
        use_short,
    )
}

pub(crate) fn occupant_can_use_track(track: &TrackProgress, path_head: Option<u8>) -> bool {
    path_head.is_some_and(|head| track.can_chain_to(head))
}

#[cfg(all(test, tests_sim_world_c_o))]
pub(crate) fn occupant_slot_a4_answers_true(
    occupant: &crate::sim::game_entity::GameEntity,
) -> bool {
    let track = occupant.locomotor.as_ref().and_then(|loco| {
        loco.track_progress(super::track_process::TrackFamily::from_kind(
            loco.active_kind(),
        )?)
    });
    let Some(track) = track else {
        return false;
    };
    let path_head = occupant
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
        .copied();
    occupant_can_use_track(&track, path_head)
}

#[cfg(all(test, tests_sim_movement))]
#[path = "drive_track_tests.rs"]
mod drive_track_tests;
