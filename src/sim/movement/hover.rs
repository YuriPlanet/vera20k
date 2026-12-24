//! `HoverLocomotionClass` (CLSID `{4A582742-9839-11d1-B709-00A024DDAFD1}`):
//! its object state and the double arithmetic of `SpeedUpdate` (0x00515ED0)
//! and the altitude controller (0x00513D20). The retail users are LCRF, ROBO,
//! SAPC and YHVR.
//!
//! The ILocomotion interface sits at object +4 (vtable 0x007EACFC) and the
//! linked Foot at +0xC. The class methods that move the Foot — Process,
//! Move_To, Stop_Moving and their callees — are the child module `process`
//! (`hover_process.rs`), which is the only writer of this state besides the
//! constructor and link here.
//!
//! The four doubles keep their native bits and are computed with the
//! process's 53-bit chop x87 arithmetic under masked exceptions
//! ([`MaskedX87Chop53`]), so the ramp and the altitude spring reproduce the
//! executable's values, not an approximation, also when a Hover key is
//! infinite (ReadDouble into binary64: about `1.8e308` and up, e.g. `1e309`,
//! in the INI) and the arithmetic reaches infinity or NaN. The one integer
//! step that faults in gamemd, the bob period's `IDIV` by zero, is a
//! recorded residual in the altitude controller instead.

#[cfg(all(test, tests_sim_movement))]
use crate::rules::ruleset::RuleSet;
#[cfg(all(test, tests_sim_movement))]
use crate::sim::components::DriveCoord;
#[cfg(all(test, tests_sim_movement))]
use crate::util::native_x87::NativeF64Bits;

#[path = "hover_process.rs"]
mod process;

pub(crate) use process::{
    HoverIdlePlan, HoverMovePlan, HoverMoveTo, apply_planned_hover_idle_step,
    apply_planned_hover_step, commit_hover_move_fields, hover_is_powered, hover_move_to,
    hover_stop_moving, plan_hover_idle_step, plan_hover_move_step,
};

/// `HoverLocomotionClass::Draw_Matrix @ 0x00513F40` (vt+0x24) as the slope
/// [`ground_locomotor_matrix`] builds it at, with the same angles. Either
/// rocking angle at the gate (`0x00513F53..0x00513F7F`) takes the rocking arm,
/// keyed -1 (`0x005140A2`): `(lift * F) * frame` (`0x00514262`,
/// `0x00514270`), F being `LocomotionClass::Draw_Matrix @ 0x0055A730`, which
/// is the owner's slope-0 tilt, since its extra identity product is exact.
/// Otherwise Is_Powered (`0x00513F88`) returns F itself
/// (`0x0051407F..0x00514092`), the owner's untilted slope 0. Only an
/// unpowered Hover takes the slope of the cell under its Location
/// (`0x00513F93..0x0051405C`: Map `0x00565730`, CellClass `+0x11C`), read
/// through the caller's query. The voxel draw, GetFLH (`0x006F3B9B`) and the
/// turret pivot (`0x006F3DB7`) all ask it.
///
/// [`ground_locomotor_matrix`]: crate::map::voxel_pose::ground_locomotor_matrix
pub fn hover_draw_slope(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    angles: [f32; 2],
) -> u8 {
    if on_bridge
        || crate::map::voxel_pose::voxel_tilt_applies(angles)
        || hover_is_powered(entity, on_bridge, cells)
    {
        return 0;
    }
    let [x, y] = super::ground_pose::position_world_xy(&entity.position);
    cells.map_or(0, |cells| cells.ground_fields(cells.lookup_world(x, y)).1)
}

pub use vera20k_sim_world::sim::movement::hover_state::HoverRuntime;

#[cfg(all(test, tests_sim_movement))]
#[path = "hover_tests.rs"]
mod tests;
