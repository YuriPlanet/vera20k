//! The active locomotor's three motion queries over existing retained state:
//! ILocomotion+10 `Is_Moving` ([`is_moving`]), +80 `Is_Moving_Now`
//! ([`is_moving_now`]) and +A8 `Is_Really_Moving_Now`
//! ([`is_really_moving_now`]). Native callers dispatch one slot or another,
//! and `Is_Moving` and `Is_Moving_Now` answer differently in every family
//! except Teleport. Native retained-state readers are shared here; Teleport
//! reads the active complete instance's request byte.
use super::track_process::TrackFamily;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::game_entity::GameEntity;

/// ILocomotion+60, dispatched by Ares TechnoUpdate1004B49B. Hover516C70
/// uses its existing height-aware owner; the other active families use the
/// retained base power owner, rather than the object's Deactivated byte.
pub(crate) fn is_powered(
    entity: &GameEntity,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<bool> {
    let locomotor = entity.locomotor.as_ref()?;
    Some(if locomotor.active_kind() == LocomotorKind::Hover {
        super::hover::hover_is_powered(entity, on_bridge, cells)
    } else {
        locomotor.is_powered()
    })
}

/// ILocomotion+14 Destination, distinct from Head_To(+18) and the Foot's
/// NavCom. Original retail gamemd.exe: Drive4AFC90, Ship69F3A0,
/// Walk75ABA0, Hover514CB0, Fly4CCAE0, Jumpjet54AE60, Rocket661FB0,
/// Teleport7180A0 and Tunnel728A90. No state, map query, RNG or timers are changed.
pub(crate) fn destination(
    entity: &GameEntity,
    blocks_landing: bool,
) -> Option<crate::sim::components::DriveCoord> {
    use crate::sim::components::DriveCoord;
    let null = DriveCoord { x: 0, y: 0, z: 0 };
    let loco = entity.locomotor.as_ref()?;
    Some(match loco.active_kind() {
        LocomotorKind::Drive => loco.track_destination(TrackFamily::Drive).unwrap_or(null),
        LocomotorKind::Ship => loco.track_destination(TrackFamily::Ship).unwrap_or(null),
        LocomotorKind::Hover => loco.hover_runtime()?.destination().unwrap_or(null),
        LocomotorKind::Rocket => loco.rocket_runtime()?.destination(),
        LocomotorKind::Teleport if !is_moving(entity, blocks_landing)? => {
            //7180CC returns the linked object's Location when stopped.
            super::foot_coordinate::current_coordinate(entity)
        }
        LocomotorKind::Walk | LocomotorKind::Mech | LocomotorKind::Fly | LocomotorKind::Jumpjet
            if !is_moving(entity, blocks_landing)? =>
        {
            null
        }
        LocomotorKind::Walk | LocomotorKind::Mech => loco.walk_destination().unwrap_or(null),
        LocomotorKind::Fly => loco.fly_runtime()?.destination(),
        LocomotorKind::Jumpjet => loco.jumpjet_runtime()?.destination(),
        LocomotorKind::Teleport => loco.teleport_runtime()?.armed_destination().unwrap_or(null),
        //728A90: Destination while moving, else the linked Object+9C.
        LocomotorKind::Tunnel => loco
            .tunnel_runtime()?
            .destination_or(super::foot_coordinate::current_coordinate(entity)),
    })
}

/// Drive4AFB80, Ship69F290, Walk75AB30, Fly4CCA90, Jumpjet54AE50,
/// Hover514C30, Rocket661F50 and Tunnel728A50. Teleport718080 delegates to its existing
/// state owner.
/// Evidence: locomotor_moving, air_locomotor_moving, cmin_dock and
/// jumpjet_infantry_actions --default-motion native corpora; Teleport's
/// ordinary move/stop controls (infantry_teleport_destination) establish the
/// Cell setter/Stop boundaries; full Process/Chronosphere lifetime stays bounded.
#[inline]
pub fn is_moving(entity: &GameEntity, blocks_landing: bool) -> Option<bool> {
    let locomotor = entity.locomotor.as_ref()?;
    is_moving_with_loco(entity, locomotor, blocks_landing)
}

#[inline]
fn is_moving_with_loco(
    entity: &GameEntity,
    locomotor: &super::locomotor::LocomotorState,
    blocks_landing: bool,
) -> Option<bool> {
    match locomotor.active_kind() {
        LocomotorKind::Drive => Some(
            super::track_head::motion_state_with_loco(entity, Some(locomotor), TrackFamily::Drive).0,
        ),
        LocomotorKind::Ship => Some(
            super::track_head::motion_state_with_loco(entity, Some(locomotor), TrackFamily::Ship).0,
        ),
        LocomotorKind::Walk | LocomotorKind::Mech => locomotor.walk_is_moving(),
        LocomotorKind::Fly => locomotor
            .fly_runtime()
            .map(|state| state.moving() || blocks_landing),
        LocomotorKind::Jumpjet => locomotor.jumpjet_runtime().map(|state| state.moving()),
        LocomotorKind::Hover => locomotor
            .hover_runtime()
            .map(super::hover::HoverRuntime::is_moving),
        LocomotorKind::Teleport => locomotor
            .teleport_runtime()
            .map(super::teleport_movement::TeleportRuntime::is_moving),
        LocomotorKind::Rocket => locomotor
            .rocket_runtime()
            .map(super::rocket_movement::RocketRuntime::is_moving),
        LocomotorKind::Tunnel => locomotor
            .tunnel_runtime()
            .map(super::tunnel_movement::TunnelRuntime::is_moving),
    }
}

/// Fused `(is_moving, occupant_slot_a4_answers_true)` for [`BlockerFacts::of`],
/// dereferencing `entity.locomotor` once instead of three times.
#[inline]
pub(crate) fn blocker_motion_and_slot_a4(
    entity: &GameEntity,
    blocks_landing: bool,
) -> (Option<bool>, bool) {
    let Some(locomotor) = entity.locomotor.as_ref() else {
        return (None, false);
    };
    let Some(family) = TrackFamily::from_kind(locomotor.active_kind()) else {
        return (is_moving_with_loco(entity, locomotor, blocks_landing), false);
    };
    let Some(motion) = locomotor.track_motion(family) else {
        return (Some(false), false);
    };
    let (moving, _) = motion.motion_at(super::ground_pose::position_world_xy(&entity.position));
    let path_head = entity.navigation.path_replay().first_direction();
    (
        Some(moving),
        super::drive_track::occupant_can_use_track(&motion.track(), path_head),
    )
}

/// Whether a quiet ground unit's next native Process has no movement writes.
///
/// Drive `0x004B066C..0x004B0A69` and Ship `0x0069FD13..0x006A0131` then take
/// their common tail; Walk `0x0075AEC0..0x0075AF10` takes `0x0075BCE3`.
/// The caller still performs Drive/Ship's slope sample (`0x004B050B` /
/// `0x0069FC1B`). No head, destination, queue, turn latch or owed setter may
/// remain, and the idle speed/scold writes must already be settled.
pub(crate) fn ground_process_rests(
    entity: &GameEntity,
    body_facing: super::FacingClass,
    binary_frame: u32,
) -> bool {
    let Some(locomotor) = entity.locomotor.as_ref() else {
        return false;
    };
    if locomotor.piggyback().is_some()
        || entity.lift().swap_active()
        || entity.lift().may_end()
        || entity.navigation.nav_com().is_some()
        || entity.navigation.destination_setter_owed()
        || entity.navigation.path_replay().first_direction().is_some()
        || entity.foot_speed.speed_fraction_is_positive()
        || entity.navigation.path_runtime().scold_latch_raw() != 0
        || body_facing.is_rotating(binary_frame)
    {
        return false;
    }
    match locomotor.active_kind() {
        LocomotorKind::Drive | LocomotorKind::Ship => {
            let Some(family) = TrackFamily::from_kind(locomotor.active_kind()) else {
                return false;
            };
            locomotor.track_motion(family).is_some_and(|motion| {
                !motion.active()
                    && !motion.turn_latched()
                    && motion.destination().is_none()
                    && motion.head_to().is_none()
            })
        }
        LocomotorKind::Walk | LocomotorKind::Mech => {
            locomotor.step_head().is_none() && locomotor.walk_destination().is_none()
        }
        _ => false,
    }
}

/// Read motion from the active locomotor. Drive and Ship first check
/// the hull turn. A straight step needs a committed head, a live move
/// and a positive speed after the owner's integer adjustments.
pub fn is_moving_now(
    entity: &GameEntity,
    body_facing: super::FacingClass,
    rules: super::SpeedRules<'_>,
    binary_frame: u32,
) -> bool {
    let Some(loco) = entity.locomotor.as_ref() else {
        return false;
    };
    let kind = loco.active_kind();
    match kind {
        LocomotorKind::Drive | LocomotorKind::Ship => {
            if body_facing.is_rotating(binary_frame) {
                return true;
            }
            let family = TrackFamily::from_kind(kind).expect("track family");
            let (moving, head) =
                super::track_head::motion_state_with_loco(entity, Some(loco), family);
            moving && head && rules.owner_current_speed(entity) > 0
        }
        LocomotorKind::Walk => {
            loco.walk_is_moving() == Some(true)
                && entity.foot_speed.speed_fraction_is_positive()
                && loco
                    .step_head()
                    .is_some_and(|c| c.x != 0 || c.y != 0 || c.z != 0)
        }
        LocomotorKind::Mech => {
            body_facing.is_rotating(binary_frame)
                || (loco.walk_is_moving() == Some(true)
                    && loco.step_head().is_some()
                    && rules.owner_current_speed(entity) > 0)
        }
        LocomotorKind::Hover => loco.hover_runtime().is_some_and(|r| r.is_moving_now()),
        LocomotorKind::Jumpjet => loco.jumpjet_runtime().is_some_and(|r| r.is_moving_now()),
        LocomotorKind::Teleport => loco.teleport_runtime().is_some_and(|r| r.is_moving()),
        LocomotorKind::Tunnel => loco.tunnel_runtime().is_some_and(|r| r.is_moving_now()),
        LocomotorKind::Fly => loco.fly_runtime().is_some_and(|r| r.is_moving_now()),
        LocomotorKind::Rocket => loco.rocket_runtime().is_some_and(|r| r.is_moving_now()),
    }
}

/// `Is_Really_Moving_Now` (ILocomotion+0xA8) of the active locomotor: Walk
/// answers its class byte +0x36 (`0x0075CB20`); every other locomotor's slot
/// is the base `0x004B4C50`, which asks [`is_moving_now`]. Its one native
/// caller is the Infantry locomotion action tail (`0x00521161`).
pub(crate) fn is_really_moving_now(
    entity: &GameEntity,
    body_facing: super::FacingClass,
    rules: super::SpeedRules<'_>,
    binary_frame: u32,
) -> bool {
    match entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.walk_animation_moving())
    {
        Some(moving) => moving,
        None => is_moving_now(entity, body_facing, rules, binary_frame),
    }
}

#[cfg(all(test, any(tests_sim_motion, tests_sim_world_c_o)))]
#[path = "motion_query_tests.rs"]
pub(crate) mod tests;

#[cfg(all(test, tests_sim_motion))]
#[path = "ready_producer_tests.rs"]
mod readiness_tests;
