//! Paid Walk75BFA9..75C0CB step, between admission/completion and placement.
//!
//! RESIDUAL: the EMP term of the gate in front of it is not ported. With the
//! head still 17 leptons or more away (0x75BD70; with Phobos, farther than
//! this frame's step), an owner under EMP (vt+0x37C,
//! Techno 0x0070EFD0: +0x504 > 0) clears Walk +0x36 and Foot +0x68A and
//! returns without stepping (0x75BF85..0x75BFA6). The movement tick holds a
//! webbed walker there (Firestorm's Is_Immobilized, `docs/en/ts-webs.md`).
//! - Trigger: a walking infantryman under an EMP effect.
//! - Effect: it keeps stepping, and its Walk sequence, instead of freezing.
//! - Frequency: none with retail data: `EMEffect=` is set only on the
//!   `EMPuls` warhead and no stock weapon mounts it (`warhead_type.rs`).
//! - Risk: modded EMP warheads.
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::game_entity::GameEntity;
use crate::sim::pathfinding::PathGrid;
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO, SimFixed};

/// Walk75BCE3..75BD16/75C1EA: with no head or destination, a Process visit
/// stops a positive Foot speed and clears +68A. Refusal and Stop owners do not
/// share this tail. Native controls: foot_scold_latch.json paid_tails.
pub(super) fn finish_idle(entity: &mut GameEntity) {
    if !idle_walk(entity) {
        return;
    }
    if entity.foot_speed.speed_fraction_is_positive() {
        entity.foot_speed.set_speed_fraction(SIM_ZERO);
    }
    entity.navigation.path_runtime_mut().clear_scold_latch();
}

/// Whether [`finish_idle`] changes `entity`: an idle Walk with a positive
/// speed or a set scold latch.
pub(super) fn finish_idle_writes(entity: &GameEntity) -> bool {
    idle_walk(entity)
        && (entity.foot_speed.speed_fraction_is_positive()
            || entity.navigation.path_runtime().scold_latch_raw() != 0)
}

/// A Walk with no head and no destination, which [`finish_idle`] serves.
fn idle_walk(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|loco| {
        matches!(
            loco.active_kind(),
            crate::rules::locomotor_type::LocomotorKind::Walk
                | crate::rules::locomotor_type::LocomotorKind::Mech
        ) && loco.step_head().is_none()
            && loco.walk_destination().is_none()
    })
}

/// Pure read-only result of one paid Walk step (`Walk75BFA9..75C0CB`).
#[derive(Debug, Clone, Copy)]
pub(super) struct PureWalkStep {
    pub(super) new_pos: crate::sim::components::Position,
    pub(super) new_facing: super::facing_class::FacingClass,
    pub(super) same_cell: bool,
}

/// `FootClass::GetCurrentSpeed` as Walk reads it at `fraction` of the owner's
/// speed: the prone multiplier is part of that getter, while group pace is
/// applied only to the paid step, not to the completion threshold.
pub(super) fn walk_speed(
    entity: &GameEntity,
    fraction: crate::util::native_x87::NativeF64Bits,
    adjusted_speed: SimFixed,
    prone_crawls: Option<bool>,
    prone_multiplier: Option<f64>,
) -> i32 {
    let speed = super::foot_speed::owner_current_speed_from_native_fraction(
        adjusted_speed,
        fraction,
        entity.effect_speed_multiplier(),
    );
    prone_crawls.map_or(speed, |crawls| {
        crate::sim::infantry::apply_prone_speed(SimFixed::from_num(speed), crawls, prone_multiplier)
            .to_num::<i32>()
    })
}

/// Pure read-only evaluation of one paid Walk step for parallel movement.
pub(super) fn advance_pure(
    entity: &GameEntity,
    on_bridge: bool,
    body_facing: super::facing_class::FacingClass,
    adjusted_speed: SimFixed,
    speed_limit: i32,
    prone_crawls: Option<bool>,
    prone_multiplier: Option<f64>,
    native_frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
) -> PureWalkStep {
    let head = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.step_head())
        .expect("paid Walk requires its admitted head");
    let mut foot_speed = entity.foot_speed.clone();
    foot_speed.set_speed_fraction(SIM_ONE);
    let speed = walk_speed(
        entity,
        foot_speed.native_applied_fraction(),
        adjusted_speed,
        prone_crawls,
        prone_multiplier,
    )
    .min(speed_limit);
    let current = super::ground_pose::position_world_xy(&entity.position);
    let desired = crate::util::direction_tables::facing16_from_delta(
        head.x.wrapping_sub(current[0]),
        head.y.wrapping_sub(current[1]),
    );
    let mut new_facing = body_facing;
    new_facing.snap(desired, native_frame);
    let proposed = crate::util::native_trig::facing_step_world_xy(current, desired, speed);
    let mut new_pos = entity.position;
    new_pos.put_cell_offset(
        SimFixed::from_num(proposed[0] - i32::from(new_pos.rx()) * 256),
        SimFixed::from_num(proposed[1] - i32::from(new_pos.ry()) * 256),
    );
    let same_cell = proposed[0] / 256 == i32::from(new_pos.rx())
        && proposed[1] / 256 == i32::from(new_pos.ry());
    if same_cell {
        new_pos.set_height(on_bridge, 0, terrain, grid);
    }
    PureWalkStep {
        new_pos,
        new_facing,
        same_cell,
    }
}

/// Publish Foot speed/facing and the provisional numeric step. The caller owns
/// the ordinary completion and boundary transactions; same-cell height is paid
/// here before that continuation. No new retained movement representation.
pub(super) fn advance(
    entity: &mut GameEntity,
    on_bridge: bool,
    body_facing: &mut super::facing_class::FacingClass,
    adjusted_speed: SimFixed,
    speed_limit: i32,
    prone_crawls: Option<bool>,
    // Phobos `ProneSpeed`: the resolved multiplier, `None` for the retail
    // integer arms.
    prone_multiplier: Option<f64>,
    native_frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
) {
    let step = advance_pure(
        entity,
        on_bridge,
        *body_facing,
        adjusted_speed,
        speed_limit,
        prone_crawls,
        prone_multiplier,
        native_frame,
        terrain,
        grid,
    );
    entity.foot_speed.set_speed_fraction(SIM_ONE); // owner +578 / Foot4D3710
    entity.navigation.path_runtime_mut().clear_blockage(); //75BFD1; retain grace timer.
    *body_facing = step.new_facing;
    entity.position = step.new_pos;
    if step.same_cell {
        //75C22F follows the same-cell SetCoords/SetHeight callbacks. A
        //boundary step retains the byte until its world placement completes.
        entity.navigation.path_runtime_mut().clear_scold_latch();
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "walk_step_tests.rs"]
mod tests;
