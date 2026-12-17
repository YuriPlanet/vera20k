//! Power mode (Display `+0x11B2`): the cursor that switches the player's own
//! buildings off and on. The unbound Toggle Power key opens it in the
//! original offline game or when Ares rules allow it. The sidebar owns it
//! ([`crate::ui::sidebar::gadget_flash::SidebarGadgetState::set_power_mode`]);
//! the switch itself is the existing On/Off Line event
//! ([`Command::SetBuildingOnLine`]).

use crate::app::input::commands::{CommandBus, PickWorld};
use crate::app::input::dispatch::SelectionCtx;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::types::PaintedAnchors;
use crate::app::ui_sound::UiSounds;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::world::Simulation;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

/// The base game's unbound shortcut needs no mod or Ares rules. A mod
/// keeps control of its own commands, including when Ares is forced off.
pub fn offers_offline_shortcut(rules: &RuleSet) -> bool {
    !rules.ares() && !rules.ares_kept_off() && crate::map::source::mod_dir().is_none()
}

fn command_allowed(rules: &RuleSet, mode: SessionMode, network: bool, replay: bool) -> bool {
    !replay
        && ((rules.ares() && rules.ares_toggle_power_allowed())
            || (!network && mode.is_single_player() && offers_offline_shortcut(rules)))
}

/// Entering the mode clears the selection. The same key leaves it.
pub fn execute_command(
    ctx: &mut SelectionCtx<'_>,
    gadgets: &mut SidebarGadgetState,
    sounds: &mut UiSounds,
) {
    let Some(runtime) = ctx.bus.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    if !ctx.bus.rules().is_some_and(|rules| {
        command_allowed(
            rules,
            sim.session().game_mode(),
            ctx.bus.live_network.is_some(),
            ctx.bus.match_diagnostics.is_replay_playback(),
        )
    }) {
        return;
    }
    let has_building =
        crate::app::match_runtime::tactical_queries::local_has_manageable_building(sim);
    let placement_armed = ctx.input.armed_building_type().is_some();
    if gadgets.set_power_mode(true, placement_armed, i32::from(has_building)) {
        super::dispatch::unselect_all(ctx, sounds);
    }
}

/// `SetTogglePowerMode(0)`, which Cancel (`0x004AADDE`), the team keys
/// (`0x007311D3`, `0x007313AC`, `0x007314CB`) and Next/Previous Object
/// (`0x00536617`, `0x00536A87`) call before their other mode clears.
pub fn disable(input: &MatchInputState, gadgets: &mut SidebarGadgetState) {
    let placement_armed = input.armed_building_type().is_some();
    gadgets.set_power_mode(false, placement_armed, 0);
}

/// DetermineAction's power arm for the object under the cursor: whether it
/// answers TogglePower (0x21) rather than NoTogglePower (0x22). The stock arm
/// (`0x00692815..0x00692893`) takes a Building (vt+0x2C) of the local player
/// (vt+0x3C, IsHumanPlayer `0x0050B6F0`) that may be selected (vt+0x138),
/// is no 1x1 undeployer (vt+0x80), and whose type has `TogglePower=` and a
/// positive drain or `Powered=` (YRpp `CanTogglePower`). Ares 3.0
/// DisplayClass_ChooseAction_TogglePower (`1005C790`, hook `0x0069281E`,
/// resuming at `0x0069289B`) also refuses one warping out (vt+0x1D4) or
/// under EMP (vt+0x37C). The owner test is the local player's, as for the
/// Repair and Sell arms.
pub fn admits(sim: &Simulation, rules: &RuleSet, stable_id: u64) -> bool {
    let control = sim.control_projection();
    let (Some(player), Some((building, status))) = (
        control.local_command_house(),
        sim.entities().get_with_status(stable_id),
    ) else {
        return false;
    };
    let Some(object) = sim.interner().object_type(building.type_ref(), rules) else {
        return false;
    };
    building.category() == EntityCategory::Structure
        && control.can_manage_from(building.owner(), player)
        && sim.object_is_selectable(stable_id, rules)
        && !object.is_1x1_with_undeploy()
        && !(rules.ares() && (status.is_warped_out() || sim.entities().is_under_emp(stable_id)))
        && object.can_toggle_power()
}

/// The building under the cursor that [`admits`] power mode's switch.
pub fn building_under_cursor(
    input: &MatchInputState,
    pick: PickWorld<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Option<u64> {
    let (world_x, world_y) =
        crate::app::input::camera::screen_point_to_world(input, input.cursor_x(), input.cursor_y());
    let id = super::commands::visible_object_under_point(pick, rules, world_x, world_y)?;
    let runtime = pick.sim_runtime.runtime()?;
    admits(&runtime.simulation, rules?, id).then_some(id)
}

/// `DisplayClass::BandBox_LeftUp @ 0x004AB9B0`'s TogglePower arm
/// (`0x004ABFB3..0x004AC006`): over a Building, an online one (`+0x660`)
/// queues the Off Line event (2), any other the On Line event (1), as the
/// player's House. NoTogglePower does nothing. With nothing selected the
/// selection dispatch before it (`0x004AE750`) has no receiver.
pub fn click(
    config: &crate::app::config::Config,
    input: &MatchInputState,
    painted_anchors: &PaintedAnchors,
    sandbox_full_visibility: bool,
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
) {
    let (entity_id, online) = {
        let pick = PickWorld {
            config,
            sim_runtime: bus.sim_runtime,
            painted_anchors,
            sandbox_full_visibility,
        };
        let Some(entity_id) = building_under_cursor(input, pick, bus.rules()) else {
            return;
        };
        let Some(online) = bus
            .sim_runtime
            .runtime()
            .and_then(|runtime| runtime.simulation.entities().get(entity_id))
            .map(crate::sim::game_entity::GameEntity::building_online)
        else {
            return;
        };
        (entity_id, online)
    };
    let Some(owner) = bus.command_owner() else {
        return;
    };
    bus.schedule(
        sounds,
        &owner,
        Command::SetBuildingOnLine {
            entity_id,
            on: !online,
        },
    );
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "power_mode_tests.rs"]
mod tests;
