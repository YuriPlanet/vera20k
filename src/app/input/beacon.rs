//! The beacon placement mode and the beacon clicks.
//!
//! The PlaceBeacon key (`BeaconPlacementCommandClass::Execute 0x005370A0`)
//! and the command bar's Beacon button (`TabClass::Action 0x006D0742`) both
//! reach `Enter_Beacon_Placement_Mode 0x00731A30`, which toggles Display's
//! beacon mode (`DisplayClass::SetPlaceBeaconMode 0x004AC960`, `+0x11B4`).
//! With nothing selected DetermineAction answers 0x3C in that mode and 0x3D
//! over a beacon (`0x006927B4..0x006927C5`, `0x006929AF..0x006929B8`); the
//! release (`BandBox_LeftUp 0x004AB9B0`) places a beacon at 0x3C
//! (`0x004AC033..0x004AC0B9`) and selects one at 0x3D
//! (`0x004ABE88..0x004ABED7`). Right-click (`DisplayClass::RightUp
//! 0x004AAE47`) and the team keys (`0x00731205`, `0x007313DE`, `0x007314FD`)
//! turn the mode off. The beacons themselves belong to
//! [`crate::app::match_runtime::beacons`].
//!
//! RESIDUAL: DetermineAction answers 0x3D only when the hovered object
//! passes its owner/cloak and type `+0xC9A` gates (`0x00692677..0x006926D9`);
//! VERA answers it over any beacon. Trigger: an unselected player hovers a
//! beacon cell holding a cloaked enemy or such a type. Effect: the click
//! selects the beacon instead of nothing. Frequency: rare.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::input::dispatch::SelectionCtx;
use crate::app::match_runtime::beacons::{self, BeaconManager, BeaconTarget};
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

/// SetPlaceBeaconMode's argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeaconModeRequest {
    /// -1. Native negates RepairMode (`+0x11B0`, read at `0x004AC96B`), not
    /// the beacon byte: the button never turns the mode off.
    Toggle,
    /// 0.
    Off,
}

/// The Display mode bytes SetPlaceBeaconMode reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayModes {
    pub repair: bool,
    pub sell: bool,
    pub beacon: bool,
}

/// The session a Phobos earliest-beacon removal needs to send the deletion
/// its search makes (`DeleteBeacon(-1, -1)` broadcasts the found record).
/// Only a request that turns the mode on passes one; modes turned off never
/// reach `CanPlaceBeacon`, so they have nothing to remove.
pub struct EarliestBeaconRemoval<'a> {
    pub session: &'a mut MatchSession,
    pub mode: SessionMode,
}

/// `DisplayClass::SetPlaceBeaconMode 0x004AC960`. Nothing changes when the
/// requested state equals the beacon byte or a building placement is
/// pending (`+0x11A8`). Entry needs a free slot (`CanPlaceBeacon`,
/// `0x004AC9AD`); otherwise the mode stays off, but Sell and Repair are
/// still cleared (`0x004AC9C0..0x004AC9D5`). The caller unselects on entry.
pub fn place_beacon_mode_transition(
    request: BeaconModeRequest,
    modes: DisplayModes,
    placement_armed: bool,
    can_place: bool,
) -> Option<DisplayModes> {
    let target = match request {
        BeaconModeRequest::Toggle => !modes.repair,
        BeaconModeRequest::Off => false,
    };
    if target == modes.beacon || placement_armed {
        return None;
    }
    Some(DisplayModes {
        repair: false,
        sell: false,
        beacon: target && can_place,
    })
}

/// Whether this request spends Phobos' `AutoRemoveEarliestBeacon`. Native
/// jumps straight to the byte writes when the request turns the mode off
/// (`0x004AC99D` in `SetPlaceBeaconMode`, before `CanPlaceBeacon`), so only a
/// request that turns the mode on can remove anything, and only when the
/// House has no free slot.
fn spends_earliest_beacon_removal(
    request: BeaconModeRequest,
    modes: DisplayModes,
    placement_armed: bool,
    can_place: bool,
    enabled: bool,
) -> bool {
    enabled
        && !can_place
        && request == BeaconModeRequest::Toggle
        && !modes.repair
        && !modes.beacon
        && !placement_armed
}

/// `DisplayClass::SetPlaceBeaconMode 0x004AC960`'s live owner. Nothing
/// changes when the requested state equals the beacon byte or a building
/// placement is pending (`+0x11A8`). Entry needs a free slot
/// (`CanPlaceBeacon`, `0x004AC9AD`); otherwise the mode stays off, but Sell
/// and Repair are still cleared (`0x004AC9C0..0x004AC9D5`). The caller
/// unselects on entry.
///
/// Phobos `AutoRemoveEarliestBeacon` sits between those two sites
/// (`0x004AC9B2`, `src/Ext/House/Hooks.cpp`): a full House loses its oldest
/// record before the byte is written, so the entry finds the slot. It only
/// runs when `removal` carries the session a broadcast deletion needs.
pub fn set_place_beacon_mode(
    ctx: &mut SelectionCtx<'_>,
    gadgets: &mut SidebarGadgetState,
    sounds: &mut UiSounds,
    request: BeaconModeRequest,
    removal: Option<EarliestBeaconRemoval<'_>>,
) -> beacons::BeaconEffects {
    let modes = DisplayModes {
        repair: gadgets.repair_mode_on,
        sell: gadgets.sell_mode_on,
        beacon: gadgets.place_beacon_mode_on,
    };
    let placement_armed = ctx.input.armed_building_type().is_some();
    let house = beacons::local_house_index(ctx.bus.sim_runtime);
    let mut can_place = house.is_some_and(|house| ctx.beacons.can_place(house));
    let enabled = ctx
        .bus
        .rules()
        .is_some_and(|rules| rules.phobos() && rules.phobos_globals.auto_remove_earliest_beacon);
    let mut effects = beacons::BeaconEffects::default();
    if spends_earliest_beacon_removal(request, modes, placement_armed, can_place, enabled)
        && let (Some(house), Some(removal)) = (house, removal)
    {
        effects = beacons::remove_earliest_beacon(
            ctx.beacons,
            ctx.bus.sim_runtime,
            removal.session,
            removal.mode,
            house,
        );
        can_place = ctx.beacons.can_place(house);
    }
    let Some(next) = place_beacon_mode_transition(request, modes, placement_armed, can_place)
    else {
        return effects;
    };
    gadgets.repair_mode_on = next.repair;
    gadgets.sell_mode_on = next.sell;
    gadgets.place_beacon_mode_on = next.beacon;
    gadgets.power_mode_on = false;
    if next.beacon {
        crate::app::input::dispatch::unselect_all(ctx, sounds);
    }
    effects
}

/// `BeaconPlacementCommandClass::Execute 0x005370A0`: the key refuses
/// GameMode 0 and 5, unless Phobos `AllowBeaconHotKeyInSinglePlayer` plays.
pub fn execute_command(
    ctx: &mut SelectionCtx<'_>,
    gadgets: &mut SidebarGadgetState,
    session: &mut MatchSession,
    session_mode: SessionMode,
    sounds: &mut UiSounds,
) -> beacons::BeaconEffects {
    let allow_single_player = ctx.bus.rules().is_some_and(|rules| {
        rules.phobos() && rules.phobos_globals.allow_beacon_hot_key_in_single_player
    });
    if beacons::hotkey_allowed(session_mode, allow_single_player) {
        enter_placement_mode(ctx, gadgets, session, session_mode, sounds)
    } else {
        beacons::BeaconEffects::default()
    }
}

/// `Enter_Beacon_Placement_Mode 0x00731A30`, the button's whole action:
/// refused once the local player is out (`[0x00A8B538]`).
pub fn enter_placement_mode(
    ctx: &mut SelectionCtx<'_>,
    gadgets: &mut SidebarGadgetState,
    session: &mut MatchSession,
    session_mode: SessionMode,
    sounds: &mut UiSounds,
) -> beacons::BeaconEffects {
    let defeated = ctx
        .bus
        .sim_runtime
        .runtime()
        .is_none_or(|runtime| runtime.simulation.local_player_defeated());
    if defeated {
        return beacons::BeaconEffects::default();
    }
    set_place_beacon_mode(
        ctx,
        gadgets,
        sounds,
        BeaconModeRequest::Toggle,
        Some(EarliestBeaconRemoval {
            session,
            mode: session_mode,
        }),
    )
}

/// Whether DetermineAction's no-selection arm answers a beacon action.
pub fn mode_active(gadgets: &SidebarGadgetState) -> bool {
    gadgets.place_beacon_mode_on
}

/// The coordinate both clicks and DetermineAction build from the Cell: its
/// centre and level (`Level * 104`, `0x004AC05A..0x004AC09A`).
fn cell_coord(sim_runtime: &SimHost, cell: (u16, u16)) -> [i32; 3] {
    let level = sim_runtime
        .runtime()
        .and_then(|runtime| runtime.simulation.resolved_terrain())
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .map_or(0, |cell| i32::from(cell.level as i8));
    [
        i32::from(cell.0 as i16) * 256 + 128,
        i32::from(cell.1 as i16) * 256 + 128,
        level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
    ]
}

/// DetermineAction's 0x3D test (`0x00431090` at `0x006927BC`).
pub fn beacon_at_cell(beacons: &BeaconManager, sim_runtime: &SimHost, cell: (u16, u16)) -> bool {
    beacons.find_at(cell_coord(sim_runtime, cell)).is_some()
}

/// BandBox_LeftUp's action 0x3C: PlaceBeacon for PlayerPtr unless the
/// player is out, then the mode is left whatever happened. Returns the
/// minimap effects for the caller to apply.
pub fn place_at_cell(
    ctx: &mut SelectionCtx<'_>,
    gadgets: &mut SidebarGadgetState,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
    cell: (u16, u16),
) -> beacons::BeaconEffects {
    let defeated = ctx
        .bus
        .sim_runtime
        .runtime()
        .is_none_or(|runtime| runtime.simulation.local_player_defeated());
    let mut minimap_effects = beacons::BeaconEffects::default();
    if !defeated && let Some(house) = beacons::local_house_index(ctx.bus.sim_runtime) {
        let coord = cell_coord(ctx.bus.sim_runtime, cell);
        let rules = ctx.bus.rules();
        let effects = beacons::place_beacon(
            ctx.beacons,
            ctx.bus.sim_runtime,
            session,
            ctx.match_audio,
            session_mode,
            rules,
            house,
            coord,
            None,
        );
        for message in effects.hud_messages {
            let mut msg_ctx = ctx.bus.message_ctx();
            crate::app::input::messages::post_hud_message(&mut msg_ctx, strings, sounds, message);
        }
        minimap_effects = beacons::BeaconEffects {
            hud_messages: Vec::new(),
            radar_event: effects.radar_event,
            erase_minimap_coord: effects.erase_minimap_coord,
        };
    }
    set_place_beacon_mode(ctx, gadgets, sounds, BeaconModeRequest::Off, None);
    minimap_effects
}

/// BandBox_LeftUp's action 0x3D: `SelectBeacon 0x00430F70` at the Cell.
pub fn select_at_cell(ctx: &mut SelectionCtx<'_>, sounds: &mut UiSounds, cell: (u16, u16)) {
    let coord = cell_coord(ctx.bus.sim_runtime, cell);
    if let Some((house, slot)) = ctx.beacons.find_at(coord) {
        crate::app::input::dispatch::unselect_all(ctx, sounds);
        ctx.beacons.set_selected(house, slot);
    }
}

/// `DeleteCommand 0x00731A10`'s beacon arm: with no planning node to delete,
/// `DeleteBeacon(-1, -1)` (`0x00731A24`). Returns minimap effects for the
/// caller to apply.
pub fn delete_selected(
    beacons: &mut BeaconManager,
    sim_runtime: &SimHost,
    session: &mut MatchSession,
    session_mode: SessionMode,
) -> beacons::BeaconEffects {
    beacons::delete_beacon(
        beacons,
        sim_runtime,
        session,
        session_mode,
        BeaconTarget::Selected,
    )
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;
    use crate::app::match_runtime::beacons::feedback_mode;
    use crate::app::match_runtime::session::SessionMode;

    const OFF: DisplayModes = DisplayModes {
        repair: false,
        sell: false,
        beacon: false,
    };

    #[test]
    fn the_key_admits_network_modes_and_the_toggle_reads_repair_mode() {
        assert!(feedback_mode(SessionMode::Lan) && feedback_mode(SessionMode::Wol));
        assert!(!feedback_mode(SessionMode::Skirmish) && !feedback_mode(SessionMode::Campaign));
        let toggle = BeaconModeRequest::Toggle;
        let on = DisplayModes {
            beacon: true,
            ..OFF
        };
        assert_eq!(
            place_beacon_mode_transition(toggle, DisplayModes { sell: true, ..OFF }, false, true),
            Some(on),
            "entry clears Sell"
        );
        assert_eq!(
            place_beacon_mode_transition(toggle, on, false, true),
            None,
            "a second press leaves the mode on"
        );
        assert_eq!(
            place_beacon_mode_transition(
                toggle,
                DisplayModes {
                    repair: true,
                    ..OFF
                },
                false,
                true
            ),
            None,
            "with Repair on the toggle asks for off, which it already is"
        );
        assert_eq!(
            place_beacon_mode_transition(BeaconModeRequest::Off, on, false, true),
            Some(OFF)
        );
    }

    #[test]
    fn full_slots_or_a_pending_placement_keep_the_mode_off() {
        let toggle = BeaconModeRequest::Toggle;
        let sell = DisplayModes { sell: true, ..OFF };
        assert_eq!(
            place_beacon_mode_transition(toggle, sell, false, false),
            Some(OFF),
            "no free slot: off, Sell cleared anyway"
        );
        assert_eq!(place_beacon_mode_transition(toggle, sell, true, true), None);
    }

    #[test]
    fn only_a_full_entry_spends_the_earliest_removal() {
        let toggle = BeaconModeRequest::Toggle;
        assert!(spends_earliest_beacon_removal(
            toggle, OFF, false, false, true
        ));
        assert!(
            !spends_earliest_beacon_removal(toggle, OFF, false, true, true),
            "a free slot needs no removal"
        );
        assert!(
            !spends_earliest_beacon_removal(toggle, OFF, false, false, false),
            "Phobos off, or the key off"
        );
        assert!(
            !spends_earliest_beacon_removal(BeaconModeRequest::Off, OFF, false, false, true),
            "turning the mode off never reaches CanPlaceBeacon"
        );
        assert!(
            !spends_earliest_beacon_removal(toggle, OFF, true, false, true),
            "a pending placement returns first"
        );
        assert!(
            !spends_earliest_beacon_removal(
                toggle,
                DisplayModes {
                    repair: true,
                    ..OFF
                },
                false,
                false,
                true
            ),
            "Repair makes the toggle ask for off"
        );
        assert!(
            !spends_earliest_beacon_removal(
                toggle,
                DisplayModes {
                    beacon: true,
                    ..OFF
                },
                false,
                false,
                true
            ),
            "the mode is already on"
        );
    }
}
