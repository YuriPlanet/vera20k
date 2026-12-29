//! Build and production commands — queuing builds, placing buildings, owner management.
//!
//! Split from the presentation render path. Part of the app layer — may depend on everything.

use crate::app::input::state::MatchInputState;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::types::PaintedAnchors;
use crate::app::ui_sound::UiSounds;
use crate::net::live_commands::LiveCommandSession;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

/// Read-only picking view over simulation, config, and painted unit anchors (`Layer::Input`).
#[derive(Clone, Copy)]
pub struct PickWorld<'a> {
    pub config: &'a crate::app::config::Config,
    pub sim_runtime: &'a SimHost,
    pub painted_anchors: &'a PaintedAnchors,
    pub sandbox_full_visibility: bool,
}

impl<'a> PickWorld<'a> {
    pub fn presented_world(
        &self,
        rules: Option<&'a crate::rules::ruleset::RuleSet>,
        sim: &'a crate::sim::world::Simulation,
    ) -> crate::app::input::entity_pick::PresentedWorld<'a> {
        crate::app::input::entity_pick::presented_for(
            self.config,
            self.sim_runtime,
            self.sandbox_full_visibility,
            Some(self.painted_anchors),
            rules,
            sim,
        )
    }
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "ground_command_native_tests.rs"]
mod ground_command_native_tests;

/// Intern a string (owner name or type id) against the live simulation's
/// interner, returning its InternedId. Returns the default ID when there is
/// no simulation yet.
fn intern_in_sim(sim_runtime: &mut SimHost, s: &str) -> InternedId {
    sim_runtime
        .write_sim(SimWrite::Command)
        .map(|rt| &mut rt.simulation)
        .map(|sim| sim.intern(s))
        .unwrap_or_default()
}

/// Keep the selected type array through the production record and any
/// per-factory scope. Name-only commands remain readable for old replays.
fn schedule_cameo(
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
    type_id: &str,
    category: crate::sim::production::ProductionCategory,
    event: crate::sim::command::ProductionEvent,
    scope: Option<Vec<u64>>,
    repeat: bool,
    copies: u32,
) {
    let Some(owner) = bus.command_owner() else {
        return;
    };
    let Some(runtime) = bus.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(id) = sim.interner().get(type_id) else {
        return;
    };
    let command = if let Some(scope_buildings) = scope {
        use crate::sim::command::ProductionEvent;
        let ordinary = sim
            .interner()
            .object_type(id, &runtime.resources.rules)
            .is_some_and(|kind| crate::sim::production::category_for_object(kind) == category);
        match event {
            ProductionEvent::Suspend => Command::SuspendProductionAtFactory {
                category,
                scope_buildings,
                type_id: Some(id),
            },
            ProductionEvent::Produce if ordinary => Command::QueueProductionAtFactory {
                type_id: id,
                scope_buildings,
                repeat,
            },
            ProductionEvent::Abandon | ProductionEvent::AbandonAll if ordinary => {
                Command::CancelProductionAtFactory {
                    type_id: id,
                    scope_buildings,
                    all: event == ProductionEvent::AbandonAll,
                }
            }
            _ => Command::CameoAtFactory {
                type_id: id,
                category,
                event,
                scope_buildings,
                repeat,
            },
        }
    } else {
        let Some(owner_id) = sim.interner().get(&owner) else {
            return;
        };
        let Some(record) = sim.encode_cameo_record(
            owner_id,
            event,
            category.build_type(id),
            &runtime.resources.rules,
        ) else {
            return;
        };
        Command::SynchronizedRecord { record }
    };
    for _ in 0..copies.max(1) {
        bus.schedule(sounds, &owner, command.clone());
    }
}

fn selected_scope(
    input: &MatchInputState,
    bus: &CommandBus<'_>,
    category: crate::sim::production::ProductionCategory,
) -> Option<Vec<u64>> {
    super::per_factory::scoped_orders(bus.sim_runtime)
        .then(|| super::per_factory::command_scope(bus.sim_runtime, input, category))
}

pub fn queue_build_by_type(
    input: &MatchInputState,
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
    type_id: &str,
    category: crate::sim::production::ProductionCategory,
    copies: u32,
) {
    let scope = selected_scope(input, bus, category);
    schedule_cameo(
        bus,
        sounds,
        type_id,
        category,
        crate::sim::command::ProductionEvent::Produce,
        scope,
        false,
        copies,
    );
}

pub fn queue_build_in_scope(
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
    type_id: &str,
    category: crate::sim::production::ProductionCategory,
    scope: Vec<u64>,
    repeat: bool,
) {
    schedule_cameo(
        bus,
        sounds,
        type_id,
        category,
        crate::sim::command::ProductionEvent::Produce,
        Some(scope),
        repeat,
        1,
    );
}

pub fn suspend_build(
    input: &MatchInputState,
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
    type_id: &str,
    category: crate::sim::production::ProductionCategory,
) {
    let scope = selected_scope(input, bus, category);
    schedule_cameo(
        bus,
        sounds,
        type_id,
        category,
        crate::sim::command::ProductionEvent::Suspend,
        scope,
        false,
        1,
    );
}

pub fn cancel_build_by_type(
    input: &MatchInputState,
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
    type_id: &str,
    category: crate::sim::production::ProductionCategory,
    all: bool,
) {
    use crate::sim::command::ProductionEvent;
    let event = if all {
        ProductionEvent::AbandonAll
    } else {
        ProductionEvent::Abandon
    };
    let scope = selected_scope(input, bus, category);
    schedule_cameo(bus, sounds, type_id, category, event, scope, false, 1);
}

/// Stable id of the visible object selected by the tactical object picker.
pub(super) fn visible_object_under_point(
    pick: PickWorld<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    let sim = pick.sim_runtime.runtime().map(|rt| &rt.simulation)?;
    let owner = pick.sim_runtime.local_player_owner()?;
    crate::app::input::entity_pick::hover_target_at_point(
        pick.presented_world(rules, sim),
        world_x,
        world_y,
        owner,
        pick.sandbox_full_visibility,
    )
    .map(|hover| hover.stable_id)
}

/// SuperWeaponType6CEF80's pointer gate, shared by the cursor and release.
/// Type10 accepts only the picked Building whose owner considers the current
/// player allied (original4F9A50, called with the target House as ECX).
/// The native launch body and non-pointer producers do not have this gate.
fn super_weapon_pointer_target_is_valid(
    sim: &crate::sim::world::Simulation,
    viewer: InternedId,
    kind: crate::rules::superweapon_type::SuperWeaponKind,
    picked: Option<u64>,
) -> bool {
    if kind != crate::rules::superweapon_type::SuperWeaponKind::ForceShield {
        return true;
    }
    picked
        .and_then(|id| sim.entities().get(id))
        .is_some_and(|target| {
            target.category().is_structure()
                && crate::map::houses::is_allied_with(
                    sim.house_alliances().as_map(),
                    sim.interner().resolve(target.owner()),
                    sim.interner().resolve(viewer),
                )
        })
}

/// Reuse the ordinary visible-object picker; do not prefer a building behind
/// the object the pointer actually selects. No target or alliance is retained.
pub fn super_weapon_pointer_target_at_cursor_is_valid(
    input: &MatchInputState,
    pick: PickWorld<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    section: &str,
) -> bool {
    let Some(runtime) = pick.sim_runtime.runtime() else {
        return true;
    };
    let Some(sw) = runtime.resources.rules.super_weapon(section) else {
        return true;
    };
    if sw.kind != crate::rules::superweapon_type::SuperWeaponKind::ForceShield {
        return true;
    }
    let Some(viewer) = pick
        .sim_runtime
        .local_player_owner()
        .and_then(|owner| runtime.simulation.interner().get(owner))
    else {
        return false;
    };
    let world = crate::app::input::camera::screen_point_to_world(input, input.cursor_x(), input.cursor_y());
    super_weapon_pointer_target_is_valid(
        &runtime.simulation,
        viewer,
        sw.kind,
        visible_object_under_point(pick, rules, world.0, world.1),
    )
}

fn own_building_id(sim_runtime: &SimHost, stable_id: u64) -> Option<u64> {
    let sim = sim_runtime.runtime().map(|rt| &rt.simulation)?;
    let control = sim.control_projection();
    let _owner = control.local_command_house()?;
    let entity = sim.entities().get(stable_id)?;
    (entity.category().is_structure() && control.can_manage(entity.owner()))
        .then_some(stable_id)
}

/// The local player's own building under the given world point when the
/// repair cursor takes it: `DisplayClass::DetermineAction 0x006927CD..
/// 0x0069280D` needs its owner to be the local player (`IsHumanPlayer`) and
/// asks the building's `Can_Repair` (`production::can_repair_building`).
/// Shared by the repair cursor feedback (`input::cursor`) and the repair
/// click handler below so the two never disagree about the target.
pub fn own_repairable_building_under_point(
    pick: PickWorld<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_repairable_building_id(
        pick.sim_runtime,
        rules,
        visible_object_under_point(pick, rules, world_x, world_y)?,
    )
}

fn own_repairable_building_id(
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    stable_id: u64,
) -> Option<u64> {
    let id = own_building_id(sim_runtime, stable_id)?;
    let sim = &sim_runtime.runtime()?.simulation;
    crate::sim::production::can_repair_building(sim.entities(), sim.interner(), rules?, id)
        .then_some(id)
}

/// The local player's own building under the given world point when the sell
/// cursor takes it: `DisplayClass::DetermineAction 0x006929F2` asks the
/// building's `CanSell` (`production::can_sell_building`).
pub fn own_sellable_building_under_point(
    pick: PickWorld<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_sellable_building_id(
        pick.sim_runtime,
        rules,
        visible_object_under_point(pick, rules, world_x, world_y)?,
    )
}

fn own_sellable_building_id(
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    stable_id: u64,
) -> Option<u64> {
    let id = own_building_id(sim_runtime, stable_id)?;
    let sim = &sim_runtime.runtime()?.simulation;
    let rules = rules?;
    let entity = sim.entities().get(id)?;
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    // Retail sell mode refuses 1x1 undeployable buildings (such as deployed
    // vehicle-like structures) with the no-sell cursor instead of selling them.
    if object.is_1x1_with_undeploy() {
        return None;
    }
    crate::sim::production::can_sell_building(sim, rules, id).then_some(id)
}

/// The local player's own Unit or Aircraft under the given world point when
/// the sell cursor takes it: Ares 3.0 DisplayClass_ChooseAction_CanSell
/// (10057E70, hook 0x6929FC) answers SellUnit once `DetermineAction
/// 0x006929F2` found the object's owner the player and its CanBeSold
/// (`production::foot_can_be_sold`) true, while Ares plays.
pub fn own_sellable_unit_under_point(
    pick: PickWorld<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_sellable_unit_id(
        pick.sim_runtime,
        rules,
        visible_object_under_point(pick, rules, world_x, world_y)?,
    )
}

fn own_sellable_unit_id(
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    stable_id: u64,
) -> Option<u64> {
    let rules = rules.filter(|rules| rules.ares())?;
    let sim = &sim_runtime.runtime()?.simulation;
    let control = sim.control_projection();
    let _owner = control.local_command_house()?;
    let entity = sim.entities().get(stable_id)?;
    (control.can_manage(entity.owner())
        && crate::sim::production::foot_can_be_sold(
            sim.entities(),
            sim.interner(),
            sim.resolved_terrain(),
            rules,
            stable_id,
        ))
    .then_some(stable_id)
}

pub fn sell_wall_under_cursor_is_eligible(
    input: &MatchInputState,
    pick: PickWorld<'_>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> bool {
    let (world_x, world_y) =
        crate::app::input::camera::screen_point_to_world(input, input.cursor_x(), input.cursor_y());
    if visible_object_under_point(pick, rules, world_x, world_y).is_some() {
        return false;
    }
    let (rx, ry) = crate::app::input::camera::screen_point_to_world_cell(
        input,
        pick.sim_runtime,
        input.cursor_x(),
        input.cursor_y(),
    );
    let Some(owner) = pick.sim_runtime.local_player_owner() else {
        return false;
    };
    match (
        pick.sim_runtime.runtime().map(|rt| &rt.simulation),
        overlay_registry,
    ) {
        (Some(sim), Some(overlays)) => sell_wall_command_for_cell(
            sim,
            overlays,
            owner,
            rx,
            ry,
            pick.sandbox_full_visibility,
            false,
        )
        .is_some(),
        _ => false,
    }
}

fn sell_wall_command_for_cell(
    sim: &crate::sim::world::Simulation,
    overlays: &crate::rules::overlay_types::OverlayTypeRegistry,
    local_owner: &str,
    rx: u16,
    ry: u16,
    ignore_visibility: bool,
    object_under_cursor: bool,
) -> Option<Command> {
    if object_under_cursor || (rx, ry) == (0, 0) {
        return None;
    }
    let local_owner_id = sim.interner().get(local_owner)?;
    if crate::app::match_runtime::tactical_queries::cell_visibility_for_local_owner(
        Some(local_owner_id),
        Some(sim.fog()),
        rx,
        ry,
        ignore_visibility,
        sim.resolved_terrain(),
    ) != crate::app::match_runtime::tactical_queries::CellVisibilityState::Visible
    {
        return None;
    }
    let grid = sim.overlay_grid()?;
    if rx >= grid.width() || ry >= grid.height() {
        return None;
    }
    let cell = grid.cell(rx, ry);
    let overlay_id = cell.overlay_id?;
    if !overlays.flags(overlay_id).is_some_and(|flags| flags.wall) {
        return None;
    }
    // The wall's owner must pass `HouseClass::IsHumanPlayer @ 0x0050B6F0`,
    // asked of the local player's client: its PlayerPtr is the current house
    // (`scenario_local_owner`).
    sim.control_projection()
        .can_manage(cell.wall_owner?)
        .then_some(Command::SellWallAtCell {
            x: rx as i16,
            y: ry as i16,
        })
}

/// Handle a tactical left-click while the sidebar Repair or Sell cursor mode is
/// active. Issues `ToggleRepair` / `SellBuilding` on the own building under the
/// cursor. The mode stays active afterwards — gamemd repair/sell modes are
/// sticky: the player keeps repairing/selling until right-click, Esc, or a
/// second click on the sidebar button clears the mode. Returns `true` when a
/// repair/sell mode was active (the click is consumed by the mode regardless of
/// whether it landed on a building), `false` when neither mode is on.
pub fn try_repair_sell_mode_click(
    config: &crate::app::config::Config,
    input: &MatchInputState,
    painted_anchors: &PaintedAnchors,
    sandbox_full_visibility: bool,
    gadgets: &SidebarGadgetState,
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
) -> bool {
    let repair = gadgets.repair_mode_on;
    let sell = gadgets.sell_mode_on;
    if !repair && !sell {
        return false;
    }
    let (world_x, world_y) =
        crate::app::input::camera::screen_point_to_world(input, input.cursor_x(), input.cursor_y());
    let (object_under_cursor, building) = {
        let rules = bus.rules();
        let pick = PickWorld {
            config,
            sim_runtime: bus.sim_runtime,
            painted_anchors,
            sandbox_full_visibility,
        };
        let object_under_cursor = visible_object_under_point(pick, rules, world_x, world_y);
        let building = object_under_cursor
            .and_then(|id| {
                if repair {
                    own_repairable_building_id(bus.sim_runtime, rules, id)
                } else {
                    own_sellable_building_id(bus.sim_runtime, rules, id)
                }
            })
            .or_else(|| {
                object_under_cursor
                    .filter(|_| !repair)
                    .and_then(|id| own_sellable_unit_id(bus.sim_runtime, rules, id))
            });
        (object_under_cursor, building)
    };
    if let Some(entity_id) = building {
        let Some(owner) = bus.command_owner() else {
            return true;
        };
        let payload = if repair {
            Command::ToggleRepair { entity_id }
        } else {
            Command::SellBuilding { entity_id }
        };
        bus.schedule(sounds, &owner, payload);
    } else if sell && object_under_cursor.is_none() {
        let (rx, ry) = crate::app::input::camera::screen_point_to_world_cell(
            input,
            bus.sim_runtime,
            input.cursor_x(),
            input.cursor_y(),
        );
        let Some(owner) = bus.local_owner() else {
            return true;
        };
        let payload = match (
            bus.sim_runtime.runtime().map(|rt| &rt.simulation),
            bus.overlays(),
        ) {
            (Some(sim), Some(overlays)) => sell_wall_command_for_cell(
                sim,
                overlays,
                &owner,
                rx,
                ry,
                sandbox_full_visibility,
                false,
            ),
            _ => None,
        };
        if let Some(payload) = payload
            && let Some(command_owner) = bus.command_owner()
        {
            bus.schedule(sounds, &command_owner, payload);
        }
    }
    true
}

/// BandBox_LeftUp's placement branch (`0x004ABA16..0x004ABC67`) for the
/// clicked `cursor_cell`: the tactical click's Cell, or the radar release's
/// (`0x00653D58`). Returns `Some(product_id)` when a placement command was
/// submitted so the caller can clear the sidebar's ready-building badge.
pub fn place_ready_building_at_cell(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    sounds: &mut UiSounds,
    type_id: &str,
    cursor_cell: (u16, u16),
) -> Option<Option<u64>> {
    if bus.sim_runtime.spatial_preview_active() {
        let product = input.building_placement_product()?;
        let origin = bus.sim_runtime.runtime().and_then(|runtime|
            runtime.resources.rules.object(type_id)
                .map(|object| object.foundation.placement_origin_at_cursor(cursor_cell)))?;
        match bus.sim_runtime.submit_spatial_held_place(type_id, product, origin) {
            Ok(()) => {
                // Only client submission, not a completed placement.
                // No local saved foundation/Factory mutation. A refusal can
                // be retried by re-arming from a new verified Ready header.
                input.clear_building_placement();
                log::info!("spatial held placement submitted: product={product} type={type_id} origin={origin:?}");
            }
            Err(error) => log::info!("spatial held placement not submitted: {error}"),
        }
        // The ordinary caller's local ready-building cleanup must not run.
        return None;
    }
    // The original producer refuses a null current product and uses the
    // issuer captured by ManualPlace, rather than choosing a House again.
    let issuer = input.building_placement_issuer()?;
    let owner = bus
        .sim_runtime
        .runtime()
        .map(|runtime| runtime.simulation.interner().resolve(issuer).to_string())?;
    // LeftUp4ABA16..4ABA59 uses its supplied clicked Cell and recomputes
    // proximity, rather than latching the previous draw's coordinate/result.
    let (origin, in_build_area) = bus
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            let sim = &runtime.simulation;
            let rules = &runtime.resources.rules;
            rules.object(type_id).map(|object| {
                // LeftUp4ABA16 adds the same type-derived offset as preview,
                // using this fresh clicked Cell rather than the last draw.
                let origin = object.foundation.placement_origin_at_cursor(cursor_cell);
                let in_build_area = sim.player_build_area_admits(
                    rules,
                    issuer,
                    object,
                    (origin.0 as i16, origin.1 as i16),
                );
                (origin, in_build_area)
            })
        })
        .unwrap_or((cursor_cell, false));
    let (rx, ry) = origin;
    // Visibility1181 is latched by UpdateFoundationCenter4A94DA. LeftUp
    // checks it after the freshly recomputed proximity1180(4ABAA4/4ABAB2).
    // Over the radar the centre is the last tactical one
    // ([`crate::app::match_runtime::sim_tick::FoundationCentre::Tactical`]).
    let visible = input
        .building_placement_preview()
        .is_none_or(|preview| preview.foundation_visible);
    if !in_build_area || !visible {
        if let Some(reason) = input
            .building_placement_preview()
            .and_then(|preview| preview.reason.as_ref())
        {
            log::warn!(
                "Ready building placement rejected locally: owner={} type={} cell=({}, {}) reason={}",
                owner,
                type_id,
                rx,
                ry,
                reason.label()
            );
        }
        // LeftUp4ABAA4/4ABAB2 checks independent proximity/visibility
        // bytes1180/1181, not the Cell draw's IsClearToBuild result. Failure
        // reaches4ABC76 local CannotDeployHere before queuing. Near red terrain
        // still emits PLACE; House4FB0E0/Unlimbo refuses it and restores the
        // saved ready product through the existing input lifecycle owner.
        // Native: cameo_order local_invalid_site_retains_then_valid_place;
        // placement_render documents the Cell draw/admission boundary.
        match_audio.push_local_eva(crate::app::input::sidebar_eva::EVA_CANNOT_DEPLOY_HERE);
        return None;
    }
    // LeftUp4ABC09 writes the release Cell before SetPendingFoundation4ABC41.
    // The queued order and pending grid share the resolved foundation origin.
    let (pending_preview, pending_category) = bus
        .sim_runtime
        .runtime()
        .map(|runtime| {
            let rules = &runtime.resources.rules;
            let preview = crate::sim::production::placement_preview_for_owner_with_overlays(
                &runtime.simulation,
                rules,
                &owner,
                type_id,
                rx,
                ry,
                Some(rules.overlay_registry()),
            );
            let category = rules
                .object(type_id)
                .map(crate::sim::production::category_for_object);
            (preview, category)
        })
        .unwrap_or((None, None));
    let type_interned = intern_in_sim(bus.sim_runtime, type_id);
    bus.schedule(
        sounds,
        &owner,
        Command::PlaceReadyBuilding {
            type_id: type_interned,
            rx,
            ry,
        },
    );
    // Clear placement mode immediately so the foundation preview stops following
    // the cursor after the order is issued.
    let cleared = input.submit_building_placement(pending_preview, pending_category);
    log::info!(
        "Ready building placement queued: owner={} type={} cell=({}, {}) execute_tick=current",
        owner,
        type_id,
        rx,
        ry
    );
    cleared
}

/// Schedule `Command::LaunchSuperWeapon` at the current cursor cell.
///
/// `section` is the SW INI section name (e.g., "LightningStormSpecial").
///
/// Returns early when `over_minimap_or_sidebar` is true — this
/// matters for the release of the arming click itself, which lands on the
/// cameo. On a real tactical-map click it schedules the command, as
/// `DisplayClass::BandBox_LeftUp @ 0x004AB9B0` queues the SPECIAL_PLACE event
/// (`0x12`), and keeps the selection: Launch's tail clears or moves it
/// (`match_runtime::super_selection`). Pointer action admission runs first;
/// the sim's ClickFire still owns instance admission. The click's action is
/// the armed type's `Action=` (`SuperWeaponTypeClass::GetAction @
/// 0x006CEF80`), which [`special_place_type`] maps to the type it names.
#[allow(clippy::too_many_arguments, reason = "disjoint narrow borrows for superweapon launch")]
pub fn launch_super_weapon_at_cursor(
    config: &crate::app::config::Config,
    input: &mut MatchInputState,
    painted_anchors: &PaintedAnchors,
    sandbox_full_visibility: bool,
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    over_minimap_or_sidebar: bool,
    section: &str,
) {
    // Guard: arming click's RELEASE lands on the cameo. Don't fire the SW
    // at a bogus off-map cell behind the sidebar panel; leave the mode
    // armed so the next real map click fires.
    if over_minimap_or_sidebar {
        return;
    }

    // DetermineAction692B1D -> Type6CEF80 returns NoForceShield70 for an
    // invalid pointer target. FindFirstOfAction6CEEB0 then finds no retail
    // type, so BandBox_LeftUp4AC20C queues no SPECIAL_PLACE and keeps the
    // selected Super. Do not move this UI-only gate into the launch receiver.
    let valid_target = {
        let rules =
            crate::app::shell_rules::active_rules(rules_source, shell_rules, sim_runtime.rules());
        let pick = PickWorld {
            config,
            sim_runtime,
            painted_anchors,
            sandbox_full_visibility,
        };
        super_weapon_pointer_target_at_cursor_is_valid(input, pick, rules, section)
    };
    if !valid_target {
        return;
    }

    let cell = crate::app::input::camera::screen_point_to_world_cell(
        input,
        sim_runtime,
        input.cursor_x(),
        input.cursor_y(),
    );
    // Match the tactical superweapon cursor gate: reject cells disallowed by
    // the superweapon target check without consuming the armed provider, and
    // preserve Ares custom cursor actions over stock Action= matching.
    let mut use_ares_action = false;
    if let Some(runtime) = sim_runtime.runtime()
        && let Some(owner_id) = preferred_command_owner(sim_runtime)
            .and_then(|name| runtime.simulation.interner().get(&name))
        && let Some(sw_type) = runtime.simulation.interner().get(section)
    {
        if runtime
            .simulation
            .super_weapon_target_check(&runtime.resources.rules, owner_id, sw_type, cell, false)
            .is_err()
        {
            return;
        }
        use_ares_action = runtime.resources.rules.ares_form()
            && super::ares_cursor::super_weapon_cursor(&runtime.resources.rules, section, true)
                .is_some();
    }
    let Some(action) =
        crate::app::shell_rules::active_rules(rules_source, shell_rules, sim_runtime.rules())
            .and_then(|rules| rules.super_weapon(section))
            .map(|super_weapon| super_weapon.action.as_deref().unwrap_or("None").to_owned())
    else {
        return;
    };
    let place_action = if use_ares_action {
        PlaceAction::Ares
    } else {
        PlaceAction::Stock(&action)
    };
    launch_super_weapon_at_cell(
        input,
        sim_runtime,
        match_diagnostics,
        live_network,
        rules_source,
        shell_rules,
        section,
        place_action,
        cell,
    );
}

/// The superweapon action a release hands `BandBox_LeftUp`'s SPECIAL_PLACE
/// (`0x004AC20C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceAction<'a> {
    /// A stock action, by its ActionType name (`0x007E4C50`).
    Stock(&'a str),
    /// An Ares superweapon action, above `SuperWeaponDisallowed`, which
    /// only the radar's Ares superweapon answer hands over.
    Ares,
}

/// The type `BandBox_LeftUp`'s SPECIAL_PLACE names for `action`, with
/// `armed` the armed type (`0x004AC20C..0x004AC21A`): the first
/// `[SuperWeaponTypes]` entry whose `Action=` it is
/// ([`crate::sim::superweapon::first_super_type_with_action`]), or none, and
/// none queues no event (`0x004AC294`). Ares replaces that lookup (hook
/// `0x4AC20C`, `DisplayClass_LeftMouseButtonUp` 10034BF0): an Ares action
/// above `SuperWeaponDisallowed` (0x7E) names its current type, the armed one
/// (resuming at `0x4AC21C`); a stock action names the armed type when it is
/// that type's `Action=` (`+0xBC`); anything else names none (`0x4AC294`). It
/// is superweapon code, so it follows [`RuleSet::ares_form`].
///
/// [`RuleSet::ares_form`]: crate::rules::ruleset::RuleSet::ares_form
pub fn special_place_type<'a>(
    rules: &'a crate::rules::ruleset::RuleSet,
    armed: &'a str,
    action: PlaceAction<'_>,
) -> Option<&'a str> {
    match action {
        PlaceAction::Ares => Some(armed),
        PlaceAction::Stock(action) if rules.ares_form() => rules
            .super_weapon(armed)
            .is_some_and(|sw| sw.has_action(action))
            .then_some(armed),
        PlaceAction::Stock(action) => {
            crate::sim::superweapon::first_super_type_with_action(rules, action)
        }
    }
}

/// BandBox_LeftUp's SPECIAL_PLACE (`0x004AC20C`) for `action`, with `armed`
/// the armed type, at the clicked `(rx, ry)`: the tactical click's Cell, or
/// the radar release's (`0x00653D58`), whose action names no pointer target
/// to admit.
#[allow(clippy::too_many_arguments, reason = "disjoint narrow borrows for superweapon launch")]
pub fn launch_super_weapon_at_cell(
    input: &mut MatchInputState,
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    armed: &str,
    action: PlaceAction<'_>,
    (rx, ry): (u16, u16),
) {
    let Some(section) =
        crate::app::shell_rules::active_rules(rules_source, shell_rules, sim_runtime.rules())
            .and_then(|rules| special_place_type(rules, armed, action))
            .map(str::to_owned)
    else {
        return;
    };
    let section = section.as_str();
    let Some(owner) = preferred_command_owner(sim_runtime) else {
        return;
    };
    let source_building_id = input.armed_super_weapon_building_mut().take_for(section);
    let sw_type_id = intern_in_sim(sim_runtime, section);
    queue_super_weapon_click_from_building(
        sim_runtime,
        match_diagnostics,
        live_network,
        &owner,
        sw_type_id,
        source_building_id,
        (rx, ry),
    );
    log::info!(
        "SuperWeapon launch queued: owner={} section={} building={:?} cell=({}, {}) issue_frame=current",
        owner,
        section,
        source_building_id,
        rx,
        ry
    );
}

/// Queue a superweapon click optionally scoped to a specific provider building
/// (`SuperWeaponPerBuilding=yes`). The click names its building (VERA's 0x35)
/// while the house has more than one building charging the superweapon; with
/// one, with no building selected, or with a single shared house timer it is
/// the native `LaunchSuperWeapon` (SPECIAL_PLACE, 0x12). Paid source/final
/// clicks use explicit extension commands; stock commands and native capture
/// payloads are unchanged.
pub fn queue_super_weapon_click_from_building(
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
    owner: &str,
    sw_type_id: InternedId,
    source_building_id: Option<u64>,
    cell: (u16, u16),
) {
    let Some(runtime) = sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(owner_id) = sim.interner().get(owner) else {
        return;
    };
    let Some(command) = super_weapon_click_command(
        sim,
        &runtime.resources.rules,
        owner_id,
        sw_type_id,
        source_building_id,
        cell,
    ) else {
        return;
    };
    try_schedule_command(sim_runtime, match_diagnostics, live_network, owner, command);
}

fn super_weapon_click_command(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner_id: InternedId,
    sw_type_id: InternedId,
    source_building_id: Option<u64>,
    cell: (u16, u16),
) -> Option<Command> {
    let ticket = sim
        .paid_super_weapon_selection(owner_id)
        .filter(|ticket| ticket.destination == sw_type_id);
    let command = if let Some(selection) = ticket {
        Command::CompletePaidSuperWeapon {
            selection,
            target_rx: cell.0,
            target_ry: cell.1,
        }
    } else if let Some(mut selection) =
        sim.next_paid_super_weapon_selection(rules, owner_id, sw_type_id)
    {
        if let Some(queued) = sim.pending_paid_super_weapon_sequence(owner_id, sw_type_id, rules) {
            let next = queued.checked_add(1)?;
            selection.sequence = selection.sequence.max(next);
        }
        Command::BeginPaidSuperWeapon {
            selection,
            target_rx: cell.0,
            target_ry: cell.1,
        }
    } else if let Some(building_id) = source_building_id.filter(|_| {
        // One building's shot is the stock SPECIAL_PLACE's (0x12); with more,
        // the click names its building (0x35).
        sim.super_weapons()
            .get(&owner_id)
            .and_then(|supers| supers.get(&sw_type_id))
            .is_some_and(|inst| inst.launch_names_its_building())
    }) {
        let effective_owner = if sim.session().has_custom_control_grants() {
            sim.control_projection()
                .local_command_house()
                .unwrap_or(owner_id)
        } else {
            owner_id
        };
        if let Some(record) = sim.encode_super_building_place_record(
            effective_owner,
            sw_type_id,
            building_id,
            cell,
            rules,
        ) {
            Command::SynchronizedRecord { record }
        } else {
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx: cell.0,
                target_ry: cell.1,
            }
        }
    } else {
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx: cell.0,
            target_ry: cell.1,
        }
    };
    Some(command)
}

/// Every local cursor cancellation/reselection submits a ticketed command,
/// never a direct Simulation write. Called after input and before the next
/// ordinary frame so building placement and campaign mode clears participate.
pub fn reconcile_paid_super_weapon_cursor(
    input: &MatchInputState,
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
) {
    let Some(owner) = preferred_command_owner(sim_runtime) else {
        return;
    };
    let Some(runtime) = sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(owner_id) = sim.interner().get(&owner) else {
        return;
    };
    let selected = input
        .targeting_mode()
        .and_then(crate::app::types::TargetingMode::as_super_weapon);
    if let Some(command) =
        paid_super_weapon_cursor_cancellation(sim, &runtime.resources.rules, owner_id, selected)
    {
        try_schedule_command(sim_runtime, match_diagnostics, live_network, &owner, command);
    }
}

fn paid_super_weapon_cursor_cancellation(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: InternedId,
    selected: Option<&str>,
) -> Option<Command> {
    let (selection, in_queue) = sim.projected_paid_super_weapon_selection(owner, rules)?;
    let expected = if in_queue {
        selection.source
    } else {
        selection.destination
    };
    (!selected.is_some_and(|name| name.eq_ignore_ascii_case(sim.interner().resolve(expected))))
        .then_some(Command::CancelPaidSuperWeapon { selection })
}

/// Queue one attack-move per object for a dev stress army. Every order goes
/// through the ordinary local gate, so the stress march obeys the same input
/// lock, owner interning and megamission byte round-trip as a player's click.
pub fn schedule_stress_attack_moves(
    sim: &mut crate::sim::world::Simulation,
    owner: &str,
    entity_ids: &[u64],
    (rx, ry): (u16, u16),
) -> usize {
    entity_ids
        .iter()
        .filter(|&&entity_id| {
            schedule_command_in_sim(
                sim,
                owner,
                Command::AttackMove {
                    entity_id,
                    target: None,
                    destination: Some(crate::sim::combat::TargetKind::Cell(rx, ry)),
                },
            )
            .is_some()
        })
        .count()
}

pub fn preferred_local_owner_name(sim_runtime: &SimHost) -> Option<String> {
    preferred_local_owner(sim_runtime)
}

/// The local player is the live scenario's saved current House
/// ([`crate::app::match_runtime::state::scenario_local_owner`], native
/// `A83D4C`). A world without one has no local player: commands are not
/// issued and presentation draws no local-owner state. Selection, structure
/// counts and roster order never stand in for it.
pub fn preferred_local_owner(sim_runtime: &SimHost) -> Option<String> {
    sim_runtime.local_player_owner().map(str::to_owned)
}

/// The issuer's primary House can differ from the represented view House.
pub fn preferred_command_owner(sim_runtime: &SimHost) -> Option<String> {
    let sim = &sim_runtime.runtime()?.simulation;
    let owner = sim.control_projection().local_command_house()?;
    Some(sim.interner().resolve(owner).to_owned())
}

pub fn schedule_command_in_sim(
    sim: &mut crate::sim::world::Simulation,
    owner: &str,
    payload: Command,
) -> Option<u64> {
    // The ordinary client producer is behind the native54F200/6930A0 lock
    // gates. Escape's modal remains usable: its speed/exit records have
    // their existing authoritative owners and are not tactical orders.
    if sim.session().input_locked()
        && !matches!(
            &payload,
            Command::SetGameSpeed { .. }
                | Command::LiveGameSpeed { .. }
                | Command::SetLatencyFudge { .. }
                | Command::ExitMatch
                | Command::Destruct
                | Command::RemovePlayer { .. }
                | Command::Ally { .. }
                | Command::DropshipLoadout { .. }
                | Command::DropshipDraft { .. }
        )
    {
        return None;
    }
    let execute_tick = sim.session().tick();
    let owner_id = match &payload {
        Command::SetGameSpeed { speed } => {
            if !crate::sim::game_options::is_selectable_game_speed(*speed) {
                return None;
            }
            let owner_id = sim.interner().get(owner)?;
            if !sim.houses().contains_key(&owner_id) {
                return None;
            }
            let requested_speed = sim
                .projected_in_game_options_speed()
                .map(i32::from)
                .unwrap_or(sim.session().game_options().game_speed);
            if requested_speed == i32::from(*speed) {
                return Some(execute_tick);
            }
            owner_id
        }
        _ => sim.intern(owner),
    };
    let envelope = match payload {
        Command::SetLatencyFudge { value } => {
            let record = sim.encode_latency_fudge_record(owner_id, value)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::Scatter { entity_id } => {
            let record = sim.encode_scatter_record(owner_id, entity_id)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::Cheer => {
            let record = sim.encode_cheer_record(owner_id)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::ModuleMessage { source, data } => {
            let record = sim.encode_module_message_record(owner_id, source, &data)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::DropshipLoadout { picks, base } => {
            let record = sim.encode_dropship_loadout_record(owner_id, &picks, &base)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::DropshipDraft { picks, base } => {
            let record = sim.encode_dropship_draft_record(owner_id, &picks, &base)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::ExitMatch => {
            let record = sim.encode_exit_record(owner_id)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::Destruct => {
            let record = sim.encode_destruct_record(owner_id)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::RemovePlayer { source } => {
            let record = sim.encode_remove_player_record(owner_id, source)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::Ally { house_index } => {
            let record = sim.encode_ally_record(owner_id, house_index)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::SellWallAtCell { x, y } => {
            let record = sim.encode_sell_wall_at_cell_record(owner_id, x, y)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        payload => CommandEnvelope::new(owner_id, execute_tick, payload),
    };
    let envelope = encode_ordinary_local_command(sim, envelope)?;
    // Sim-scale deviation: PlayerSend6FFDE6 ignores a full OutList's false
    // return. Every mode reports the refusal instead, so a full queue fails
    // closed and can show backpressure rather than dropping the order.
    if !sim.issue_local_command(envelope) {
        return None;
    }
    Some(execute_tick)
}

/// Move-click producer for a click on a Cell. Each receiver resolves its own
/// Cell ([`Simulation::cell_click_destination`]) before event encoding;
/// synchronized/replay/internal Move payloads are already resolved. Original
/// initialized GI and MTNK Shift0x10 still execute that resolver and emit
/// ordinary MegaMission (111-byte Event)/Move2 -> class(Cell,1); neither
/// appends a queued waypoint (Infantry51AA40, Unit741970). Native
/// input/event/true-RET controls: walk_first_path.json `gi_reissue`.
///
/// [`Simulation::cell_click_destination`]: crate::sim::world::Simulation::cell_click_destination
pub fn ordinary_cell_move_goal(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    entity_id: u64,
    clicked: (u16, u16),
    shift: bool,
) -> Option<(u16, u16)> {
    ordinary_cell_move_goal_with(
        sim,
        &sim.control_projection(),
        rules,
        viewer,
        entity_id,
        clicked,
        shift,
    )
}

pub fn ordinary_cell_move_goal_with(
    sim: &crate::sim::world::Simulation,
    control: &crate::sim::world::ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    entity_id: u64,
    clicked: (u16, u16),
    shift: bool,
) -> Option<(u16, u16)> {
    sim.cell_click_destination_with(control, viewer, entity_id, clicked, shift, rules)
        .unwrap_or_else(|cause| {
            log::warn!("Cell click input: {cause}");
            None
        })
}

/// Move-click producer for a click over an object: the object, or a Cell
/// near it ([`Simulation::object_move_click`]).
///
/// [`Simulation::object_move_click`]: crate::sim::world::Simulation::object_move_click
pub fn object_move_destination(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    entity_id: u64,
    target_id: u64,
    action: crate::sim::world::MoveAction,
    force_move_key: bool,
) -> Option<crate::sim::combat::TargetKind> {
    object_move_destination_with(
        sim,
        &sim.control_projection(),
        rules,
        viewer,
        entity_id,
        target_id,
        action,
        force_move_key,
    )
}

pub fn object_move_destination_with(
    sim: &crate::sim::world::Simulation,
    control: &crate::sim::world::ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    entity_id: u64,
    target_id: u64,
    action: crate::sim::world::MoveAction,
    force_move_key: bool,
) -> Option<crate::sim::combat::TargetKind> {
    sim.object_move_click_with(
        control,
        viewer,
        entity_id,
        target_id,
        action,
        force_move_key,
        rules,
    )
    .unwrap_or_else(|cause| {
        log::warn!("Move click over an object: {cause}");
        None
    })
}

/// Make ordinary local mission bytes authoritative at issue time.
///
/// Active YR routes a cell click through `ClickedAction` (`0x004D7D50`), and a
/// Move or Attack over an object through `0x004D74E0`, to
/// `EventClass__BuildMegaMissionEnvelope` (`0x004C6860`). ClickedMission6FFBE0
/// promotes Move/Attack to attack-move before QueueMission646E90 appends.
/// Move, Attack, attack-move, AreaGuard and self-click Unload share this codec.
/// Guard key730D60 reaches the same producer. The D key
/// constructs its distinct Event9 before reaching this boundary. Other
/// semantic commands retain their existing local/ingress ownership. Rules-indexed
/// production and superweapon records are resolved by try_schedule_command.
pub fn encode_ordinary_local_command(
    sim: &crate::sim::world::Simulation,
    envelope: CommandEnvelope,
) -> Option<CommandEnvelope> {
    let CommandEnvelope {
        owner,
        execute_tick,
        payload,
    } = envelope;
    match payload {
        Command::Move { .. }
        | Command::MoveToObject { .. }
        | Command::Attack { .. }
        | Command::ForceAttackCell { .. }
        | Command::AttackMove { .. }
        | Command::Guard { .. }
        | Command::DeployMcv { .. }
        | Command::ToggleInfantryDeploy { .. }
        | Command::UnloadPassengers { .. }
        | Command::PlantC4 { .. }
        | Command::CaptureBuilding { .. }
        | Command::MegaMission { .. } => {
            let record = sim.encode_megamission_record(owner, &payload)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::SellBuilding { .. }
        | Command::TogglePrimaryFactory { .. }
        | Command::EjectBunker { .. } => {
            let record = sim.encode_object_action_record(owner, &payload)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::CycleProducerFocus { category } => {
            let record = sim.encode_cycle_producer_record(owner, category)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::LiveGameSpeed { speed } => {
            let record = sim.encode_game_speed_record(owner, speed)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::Stop { entity_id } => {
            let record = sim.encode_stop_record(owner, entity_id)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::ToggleRepair { entity_id } => {
            let record = sim.encode_repair_record(owner, entity_id)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        payload => Some(CommandEnvelope::new(owner, execute_tick, payload)),
    }
}

/// Component tests can inspect the executable view without running a frame;
/// production retains the encoded record until the DoList admits it.
#[cfg(any(test, feature = "test-support"))]
pub fn roundtrip_ordinary_local_megamission(
    sim: &crate::sim::world::Simulation,
    envelope: CommandEnvelope,
) -> Option<CommandEnvelope> {
    let command = encode_ordinary_local_command(sim, envelope)?;
    if let Command::SynchronizedRecord { record } = &command.payload {
        sim.decode_native_command_record(record, command.execute_tick)
    } else {
        Some(command)
    }
}

/// Narrow borrowed command-scheduling bus (`Layer::Input`): owns only the
/// disjoint handles needed to submit commands into `SimHost` and post
/// backpressure feedback into `MatchMessagesState`.
pub struct CommandBus<'a> {
    pub sim_runtime: &'a mut SimHost,
    pub match_diagnostics: &'a crate::app::match_diagnostics::MatchDiagnosticsState,
    pub live_network: Option<&'a crate::net::live_commands::LiveCommandSession>,
    pub messages: &'a mut crate::app::input::messages::MatchMessagesState,
    pub message_env: crate::app::input::messages::MessageEnv<'a>,
}

impl<'a> CommandBus<'a> {
    pub fn rules(&self) -> Option<&crate::rules::ruleset::RuleSet> {
        self.message_env.active_rules(self.sim_runtime)
    }

    pub fn overlays(
        &self,
    ) -> Option<&crate::rules::overlay_types::OverlayTypeRegistry> {
        crate::app::shell_rules::active_overlays(
            self.message_env.shell_rules,
            self.sim_runtime.rules(),
        )
    }

    pub fn local_owner(&self) -> Option<String> {
        self.sim_runtime.local_player_owner().map(str::to_owned)
    }

    pub fn command_owner(&self) -> Option<String> {
        preferred_command_owner(self.sim_runtime)
    }

    pub fn executed_by(&self, now: u64) -> u64 {
        command_executed_by(self.sim_runtime, self.live_network, now)
    }

    pub fn message_ctx(&mut self) -> crate::app::input::messages::MessageCtx<'_> {
        self.message_env.ctx(self.sim_runtime, self.messages)
    }

    pub fn try_schedule(&mut self, owner: &str, payload: Command) -> Option<u64> {
        try_schedule_command(
            self.sim_runtime,
            self.match_diagnostics,
            self.live_network,
            owner,
            payload,
        )
    }

    pub fn schedule(&mut self, sounds: &mut UiSounds, owner: &str, payload: Command) {
        if self.sim_runtime.spatial_preview_active() {
            // The attached client owns presentation only. Translate its native
            // command to the bounded wire order and let the server admit it;
            // never fall through to the local simulation's command queue.
            if let Err(message) = self.sim_runtime.submit_spatial_order(&payload) {
                log::warn!("spatial order was not submitted: {message}");
                let mut ctx = self.message_ctx();
                super::messages::post_command_backpressure(&mut ctx, sounds);
            }
            return;
        }
        if self.try_schedule(owner, payload).is_none()
            && self
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.available_local_command_slots() == 0)
        {
            let mut ctx = self.message_ctx();
            super::messages::post_command_backpressure(&mut ctx, sounds);
        }
    }

    pub fn has_selection_capacity(&mut self, sounds: &mut UiSounds, count: usize) -> bool {
        let blocked = self
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| count > runtime.simulation.available_local_command_slots());
        if blocked {
            let mut ctx = self.message_ctx();
            super::messages::post_command_backpressure(&mut ctx, sounds);
        }
        !blocked
    }
}

/// Queue one ordinary deterministic command and return its actual execute tick.
///
/// Tactical certification records this raw issue ordinal. Offline input does
/// not pre-delay the envelope; the next ordinary command drain admits it.
/// Network transfer overwrites the stamp with its negotiated ahead frame.
pub fn try_schedule_command(
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
    owner: &str,
    payload: Command,
) -> Option<u64> {
    if match_diagnostics.is_replay_playback()
        || live_network.is_some_and(LiveCommandSession::is_watching)
    {
        return None;
    }
    // The relay owns a fixed match clock. Native connection/speed controls
    // cannot independently retime this negotiated command timeline.
    if live_network.is_some_and(|live| live.uses_sequenced_lockstep())
        && matches!(
            payload,
            Command::SetGameSpeed { .. }
                | Command::LiveGameSpeed { .. }
                | Command::SetLatencyFudge { .. }
                | Command::RemovePlayer { .. }
        )
    {
        return None;
    }
    let runtime = sim_runtime.write_sim(SimWrite::Command)?;
    let sim = &runtime.simulation;
    let command_owner = if sim.session().has_custom_control_grants() {
        sim.control_projection()
            .local_command_house()
            .map(|house| sim.interner().resolve(house).to_owned())
    } else {
        None
    };
    schedule_rules_command_in_sim(
        &mut runtime.simulation,
        &runtime.resources.rules,
        command_owner.as_deref().unwrap_or(owner),
        payload,
    )
}

/// Alias kept for existing narrow-borrow callers.
pub fn try_schedule_command_parts(
    sim_runtime: &mut SimHost,
    match_diagnostics: &MatchDiagnosticsState,
    live_network: Option<&LiveCommandSession>,
    owner: &str,
    payload: Command,
) -> Option<u64> {
    try_schedule_command(sim_runtime, match_diagnostics, live_network, owner, payload)
}

/// Frames past the relay's head, or past MaxAhead, that a command sent now
/// may still take to execute: its trip to the relay and back.
const EXECUTE_MARGIN: u64 = 90;

/// The frame by which a command scheduled at frame `now` has surely executed.
/// Offline it executes at the next frame. Online it joins the relay's next
/// unsealed frame (`docs/en/Networking.md`), past the relay's head this game
/// last heard of, which is far ahead while the game catches up; a direct
/// match's lockstep puts it up to MaxAhead frames past now. A VERA helper
/// that sends a toggle waits for this before it sends another.
pub fn command_executed_by(
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
    now: u64,
) -> u64 {
    executed_by(
        now,
        live_network.and_then(|live| live.relay_head_frame()),
        sim_runtime
            .runtime()
            .and_then(|runtime| runtime.simulation.session().network_max_ahead_frames()),
    )
}

/// Alias kept for existing narrow-borrow callers.
pub fn command_executed_by_parts(
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
    now: u64,
) -> u64 {
    command_executed_by(sim_runtime, live_network, now)
}

fn executed_by(now: u64, relay_head: Option<u32>, max_ahead: Option<i32>) -> u64 {
    let ahead = max_ahead.map_or(0, |frames| u64::try_from(frames).unwrap_or(0));
    now.max(relay_head.map_or(0, u64::from)) + ahead + EXECUTE_MARGIN
}

// The ordinary AppState entry and component tests share this rules-dependent
// issue boundary; the live OutList still owns the only pending command state.
pub(super) fn schedule_rules_command_in_sim(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: &str,
    payload: Command,
) -> Option<u64> {
    if !sim.can_issue_local_command(&payload, rules) {
        return None;
    }
    //6AAD00's selected cameo determines RTTI/type-array index/Naval when
    //the event is issued. The raw queue retains those bytes until execution;
    //the existing production owner resolves the then-current held object.
    let record = match &payload {
        Command::QueueProduction { type_id } => Some(sim.encode_production_record(
            sim.interner().get(owner)?,
            crate::sim::command::ProductionEvent::Produce,
            *type_id,
            rules,
        )?),
        Command::CancelProductionByType { type_id, all } => Some(sim.encode_production_record(
            sim.interner().get(owner)?,
            if *all {
                crate::sim::command::ProductionEvent::AbandonAll
            } else {
                crate::sim::command::ProductionEvent::Abandon
            },
            *type_id,
            rules,
        )?),
        Command::LaunchSuperWeapon { .. }
        | Command::BeginPaidSuperWeapon { .. }
        | Command::CompletePaidSuperWeapon { .. }
        | Command::CancelPaidSuperWeapon { .. } => {
            Some(sim.encode_superweapon_record(sim.interner().get(owner)?, &payload, rules)?)
        }
        Command::PlaceReadyBuilding { type_id, rx, ry } => Some(sim.encode_place_building_record(
            sim.interner().get(owner)?,
            *type_id,
            (*rx, *ry),
            rules,
        )?),
        _ => None,
    };
    let payload = record.map_or(payload, |record| Command::SynchronizedRecord { record });
    schedule_command_in_sim(sim, owner, payload)
}

/// AllToCheer536C00 ->730F30. The input owner retains only its admission
/// frame; the ordinary scheduler and native Event2D codec own the command.
pub fn queue_house_cheer(input: &mut MatchInputState, sim_runtime: &mut SimHost) {
    let Some(owner) = preferred_command_owner(sim_runtime) else {
        return;
    };
    let Some(runtime) = sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    let _ = queue_house_cheer_in_sim(
        &mut runtime.simulation,
        &runtime.resources.rules,
        input,
        &owner,
    );
}

pub(super) fn queue_house_cheer_in_sim(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    input: &mut crate::app::input::state::MatchInputState,
    owner: &str,
) -> Option<u64> {
    // Preserve the ordinary keyboard/bar Scenario+35A2 lock before entering
    // the producer. Original730F30's own guard is the distinct Session+300
    // defeat flag (active gamemd; tools/input_oracle/house_cheer.md).
    if sim.session().input_locked() {
        return None;
    }
    let current_frame = sim.session().binary_frame() as i32;
    let local_defeated = sim.local_player_defeated();
    input.try_issue_cheer(
        current_frame,
        rules.general.maximum_cheer_rate(),
        local_defeated,
        || schedule_command_in_sim(sim, owner, Command::Cheer),
    )
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::{EXECUTE_MARGIN, executed_by, schedule_command_in_sim};

    /// Online a command executes past the relay's head while this game
    /// catches up, or MaxAhead frames on; offline at the next frame.
    #[test]
    fn a_command_has_executed_by_the_relay_head_or_max_ahead() {
        assert_eq!(executed_by(100, None, None), 100 + EXECUTE_MARGIN);
        assert_eq!(executed_by(100, Some(40), None), 100 + EXECUTE_MARGIN);
        assert_eq!(executed_by(100, Some(1000), None), 1000 + EXECUTE_MARGIN);
        assert_eq!(executed_by(100, None, Some(260)), 360 + EXECUTE_MARGIN);
    }

    #[test]
    fn cinematic_lock_rejects_tactical_commands_but_keeps_escape_options_usable() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let kind = sim.intern("FixtureType");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.session_mut_for_test().set_input_locked_for_test(true);
        let before_hash = sim.state_hash();
        let before_names = sim.interner().len();
        for payload in [
            Command::Stop { entity_id: 11 },
            Command::SellBuilding { entity_id: 12 },
            Command::ToggleRepair { entity_id: 13 },
            Command::PlaceReadyBuilding {
                type_id: kind,
                rx: 20,
                ry: 21,
            },
            Command::LaunchSuperWeapon {
                sw_type_id: kind,
                target_rx: 22,
                target_ry: 23,
            },
        ] {
            assert_eq!(schedule_command_in_sim(&mut sim, "Unknown", payload), None);
        }
        assert!(sim.pending_command_snapshot().is_empty());
        assert_eq!(sim.interner().len(), before_names);
        assert_eq!(sim.state_hash(), before_hash);

        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::SetGameSpeed { speed: 4 }),
            Some(0)
        );
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::ExitMatch),
            Some(0)
        );
        assert_eq!(sim.pending_command_snapshot().len(), 2);
        sim.session_mut_for_test().set_input_locked_for_test(false);
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::Stop { entity_id: 11 }),
            Some(0)
        );
        assert_eq!(sim.pending_command_snapshot().len(), 3);
    }

    use crate::map::entities::EntityCategory;
    use crate::sim::combat::Health;
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::intern::InternedId;
    use crate::sim::world::Simulation;

    fn two_human_sim() -> (Simulation, InternedId, InternedId) {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let peer = sim.intern("Peer");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.houses_mut_for_test()
            .register(HouseState::new(peer, 0, None, true, 0, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test().set_binary_frame_for_test(73);
        (sim, local, peer)
    }

    fn run_due(sim: &mut Simulation) -> bool {
        let due = sim.take_due_commands();
        sim.advance_tick(&due, None, None, None, 33).frame_committed
    }

    #[test]
    fn a_remote_exit_marks_the_house_without_quitting_or_killing_it() {
        // Execute_DoList 0x0064C7E7 marks House+0x248 for every sender; only
        // the local one reaches Execute's quit byte (0x004C7917).
        let (mut sim, local, peer) = two_human_sim();
        schedule_command_in_sim(&mut sim, "Peer", Command::ExitMatch).unwrap();
        assert!(run_due(&mut sim), "a remote EXIT does not end the frame");
        assert!(!sim.quit_requested());
        assert_eq!(sim.take_executed_exit_owner(), None);
        assert_eq!(
            sim.take_departed_senders(),
            [sim.houses().index_of(peer).unwrap() as i8]
        );
        assert!(sim.houses()[&peer].left_game());
        // 0x005E2BA0: the local human is undefeated, so no Flag_To_Die.
        assert!(!sim.houses()[&peer].is_to_die());
        assert!(!sim.houses()[&local].left_game());

        // The local EXIT still quits.
        schedule_command_in_sim(&mut sim, "Local", Command::ExitMatch).unwrap();
        assert!(!run_due(&mut sim));
        assert!(sim.quit_requested());
        assert_eq!(sim.take_executed_exit_owner(), Some(local));
        assert!(sim.take_departed_senders().is_empty());
    }

    #[test]
    fn an_exit_with_no_other_undefeated_human_flags_the_sender_to_die() {
        let (mut sim, local, peer) = two_human_sim();
        sim.houses_mut_for_test()
            .get_mut(&local)
            .unwrap()
            .set_is_defeated_for_test(true);
        schedule_command_in_sim(&mut sim, "Peer", Command::ExitMatch).unwrap();
        run_due(&mut sim);
        assert!(sim.houses()[&peer].is_to_die());
    }

    #[test]
    fn remove_player_flags_only_a_human_house_to_die() {
        // EventClass::Execute 0x004C7B73: IsHumanControlled, then
        // Flag_To_Die; the payload is the House's registration index.
        let (mut sim, _, peer) = two_human_sim();
        let ai = sim.intern("Ai");
        sim.houses_mut_for_test()
            .register(HouseState::new(ai, 0, None, false, 0, 10));
        for index in [1, 2] {
            schedule_command_in_sim(&mut sim, "Local", Command::RemovePlayer { source: index })
                .unwrap();
        }
        let record = sim
            .encode_remove_player_record(sim.interner().get("Local").unwrap(), 1)
            .unwrap();
        assert_eq!(record.opcode(), crate::sim::command::REMOVE_PLAYER_OPCODE);
        assert_eq!(&record.payload()[..4], &1i32.to_le_bytes());
        run_due(&mut sim);
        assert!(sim.houses()[&peer].is_to_die());
        assert!(!sim.houses()[&ai].is_to_die());
    }

    #[test]
    fn the_ally_record_carries_the_other_house_index_through_the_queue() {
        // Ally 0x00731877..0x007318C8: EventClass(PlayerPtr, 3, index).
        let (mut sim, local, peer) = two_human_sim();
        let record = sim.encode_ally_record(local, 1).unwrap();
        assert_eq!(record.opcode(), crate::sim::command::ALLY_OPCODE);
        assert_eq!(&record.payload()[..4], &1i32.to_le_bytes());
        schedule_command_in_sim(&mut sim, "Local", Command::Ally { house_index: 1 }).unwrap();
        let due = sim.take_frame_commands_for_test();
        assert!(matches!(
            due.as_slice(),
            [envelope] if envelope.owner == local
                && envelope.payload == Command::Ally { house_index: 1 }
        ));
        let _ = peer;
    }

    /// B6 results 3/4 queue EVENT_DESTRUCT: a header-only type-8 record whose
    /// execution (0x004C7BDF) flags the header House to die with no human
    /// gate and starts no match outcome.
    #[test]
    fn destruct_queues_a_header_only_type_8_event_that_flags_the_house_to_die() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let ai = sim.intern("Ai");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.houses_mut_for_test()
            .register(HouseState::new(ai, 1, None, false, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test().set_binary_frame_for_test(73);

        let record = sim.encode_destruct_record(local).expect("record");
        assert_eq!(record.opcode(), crate::sim::command::DESTRUCT_OPCODE);
        assert_eq!(record.house_id(), 0);
        assert_eq!(record.frame_stamp(), 73);
        assert!(record.payload().iter().all(|byte| *byte == 0));

        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::Destruct),
            Some(41)
        );
        // The payload itself has no Human guard. Exercise that receiver at
        // the tail below, after the House rung's pending-death processing.
        let pending = sim.pending_command_snapshot();
        assert_eq!(pending.len(), 1);
        assert!(pending.iter().all(|c| c.payload == Command::Destruct));
        assert!(!sim.houses()[&local].is_to_die());

        let due = sim.take_due_commands();
        let result = sim.advance_tick(&due, None, None, None, 33);
        assert_eq!(result.executed_commands, 1);
        assert!(sim.apply_command("Ai", &Command::Destruct, None));
        assert!(sim.houses()[&local].is_to_die());
        assert!(sim.houses()[&ai].is_to_die());
        assert!(!sim.quit_requested());
        assert_eq!(sim.houses()[&local].outcome(), None);
    }

    #[test]
    fn leave_beside_observe_runs_destruct_before_exit_in_one_frame() {
        // 48CA34: result 3 queues DESTRUCT, then Queue_Exit; both execute in
        // the same frame in queue order.
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        schedule_command_in_sim(&mut sim, "Local", Command::Destruct).unwrap();
        schedule_command_in_sim(&mut sim, "Local", Command::ExitMatch).unwrap();
        let order: Vec<_> = sim
            .pending_command_snapshot()
            .iter()
            .map(|c| c.payload.clone())
            .collect();
        assert_eq!(order, [Command::Destruct, Command::ExitMatch]);

        let due = sim.take_due_commands();
        let result = sim.advance_tick(&due, None, None, None, 33);
        assert_eq!(result.executed_commands, 2);
        assert!(sim.houses()[&local].is_to_die());
        assert_eq!(sim.take_executed_exit_owner(), Some(local));
    }

    #[test]
    fn all_app_command_producers_use_identical_batch_ingress_order() {
        fn fixture() -> (
            Simulation,
            crate::sim::intern::InternedId,
            crate::sim::intern::InternedId,
        ) {
            let mut sim = Simulation::new();
            let local = sim.intern("Local");
            let remote = sim.intern("Remote");
            sim.session_mut_for_test().set_tick_for_test(40);
            sim.set_input_delay_ticks(9);
            (sim, local, remote)
        }

        let (mut singles, local, remote) = fixture();
        let (mut batches, batch_local, batch_remote) = fixture();
        assert_eq!((batch_local, batch_remote), (local, remote));

        let commands = vec![
            CommandEnvelope::new(remote, 40, Command::Stop { entity_id: 11 }),
            CommandEnvelope::new(local, 42, Command::Stop { entity_id: 12 }),
            CommandEnvelope::new(local, 40, Command::Stop { entity_id: 13 }),
            CommandEnvelope::new(remote, 40, Command::Stop { entity_id: 14 }),
        ];
        let single_hash_before = singles.state_hash();
        let batch_hash_before = batches.state_hash();
        let single_rng_before = singles.rng_state();
        let batch_rng_before = batches.rng_state();

        for command in commands.iter().cloned() {
            singles.queue_command(command);
        }
        batches.queue_commands(commands[..2].iter().cloned());
        batches.queue_commands(commands[2..].iter().cloned());

        assert_eq!(
            singles.pending_command_snapshot(),
            batches.pending_command_snapshot(),
            "single and context/minimap-shaped batches append identically"
        );
        assert_eq!(batches.pending_command_snapshot(), commands.as_slice());
        assert_eq!(singles.state_hash(), single_hash_before);
        assert_eq!(batches.state_hash(), batch_hash_before);
        assert_eq!(singles.rng_state(), single_rng_before);
        assert_eq!(batches.rng_state(), batch_rng_before);

        let due_from_singles = singles.take_frame_commands_for_test();
        let due_from_batches = batches.take_frame_commands_for_test();
        let expected_due = vec![
            commands[0].clone(),
            commands[2].clone(),
            commands[3].clone(),
        ];
        assert_eq!(due_from_singles, expected_due);
        assert_eq!(due_from_batches, due_from_singles);
        assert_eq!(
            singles.pending_command_snapshot(),
            std::slice::from_ref(&commands[1])
        );
        assert_eq!(
            batches.pending_command_snapshot(),
            singles.pending_command_snapshot()
        );
    }

    #[test]
    fn gsi_16_01_local_scheduler_sends_ordinary_moves_through_their_bytes() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let type_ref = sim.intern("TESTUNIT");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, false, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(123);
        sim.session_mut_for_test().set_binary_frame_for_test(77);
        let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            42,
            1,
            1,
            0,
            0,
            local,
            Health::new(100),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert_pair((entity, hot));

        // A cell the Megamission record cannot hold shows the ordinary Move
        // takes its bytes: the codec refuses it and nothing is queued.
        assert_eq!(
            schedule_command_in_sim(
                &mut sim,
                "Local",
                Command::Move {
                    entity_id: 42,
                    target_rx: u16::MAX,
                    target_ry: 12,
                },
            ),
            None
        );
        assert!(sim.pending_command_snapshot().is_empty());

        assert_eq!(
            schedule_command_in_sim(
                &mut sim,
                "Local",
                Command::Move {
                    entity_id: 42,
                    target_rx: 34,
                    target_ry: 12,
                },
            ),
            Some(123)
        );
        assert_eq!(
            sim.pending_command_snapshot()[0],
            CommandEnvelope::new(
                local,
                123,
                Command::Move {
                    entity_id: 42,
                    target_rx: 34,
                    target_ry: 12,
                }
            ),
            "an ordinary Move keeps its cell through its Megamission bytes"
        );

        schedule_command_in_sim(
            &mut sim,
            "Local",
            Command::MoveToObject {
                entity_id: 42,
                target_id: 7,
            },
        )
        .unwrap();
        assert_eq!(
            sim.pending_command_snapshot()[1].payload,
            Command::MoveToObject {
                entity_id: 42,
                target_id: 7,
            },
            "a Move onto an object keeps it through its Megamission bytes"
        );
    }

    #[test]
    fn recorded_scheduler_stamps_the_current_raw_issue_ordinal() {
        let mut sim = Simulation::new();
        let owner = sim.intern("Russians");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.set_input_delay_ticks(7);
        let command = Command::CycleProducerFocus {
            category: crate::sim::production::ProductionCategory::Building,
        };

        let execute_tick = schedule_command_in_sim(&mut sim, "Russians", command.clone()).unwrap();

        assert_eq!(execute_tick, 41);
        assert_eq!(sim.pending_command_snapshot().len(), 1);
        assert_eq!(sim.pending_command_snapshot()[0].execute_tick, execute_tick);
        assert_eq!(
            sim.interner()
                .resolve(sim.pending_command_snapshot()[0].owner),
            "Russians"
        );
        assert_eq!(sim.pending_command_snapshot()[0].payload, command);
    }

    #[test]
    fn sell_mode_rejects_1x1_undeployable_buildings() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::runtime::SimRuntime;

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n\
             [VehicleTypes]\n0=DEPV\n\
             [BuildingTypes]\n0=DEPB\n1=NORM\n\
             [DEPV]\nStrength=300\nSpeed=6\nDeploysInto=DEPB\n\
             [DEPB]\nStrength=300\nUndeploysInto=DEPV\nFirestormWall=yes\n\
             [NORM]\nStrength=500\nFirestormWall=yes\n",
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str("[DEPB]\nFoundation=1x1\n[NORM]\nFoundation=2x2\n"),
        )
        .unwrap();
        let mut sim = Simulation::with_seed(11);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let (strange, normal) = sim.with_object_placement_scope(|sim| {
            let s = sim.spawn_object("DEPB", "Americans", 10, 10, 0, &rules).unwrap();
            let n = sim.spawn_object("NORM", "Americans", 15, 10, 0, &rules).unwrap();
            (s, n)
        });
        assert!(crate::sim::production::can_sell_building(&sim, &rules, strange));
        assert!(crate::sim::production::can_sell_building(&sim, &rules, normal));

        let mut runtime = SimRuntime::from_simulation(sim);
        runtime.resources_mut().rules = rules.clone();
        let mut host = super::SimHost::without_drivers_for_test();
        host.install(Some(runtime));

        assert_eq!(super::own_sellable_building_id(&host, Some(&rules), strange), None);
        assert_eq!(
            super::own_sellable_building_id(&host, Some(&rules), normal),
            Some(normal)
        );
    }

    #[test]
    fn powers_up_building_placement_admits_host_outside_base_radius() {
        use crate::app::input::messages::MessageEnv;
        use crate::app::input::state::MatchInputState;
        use crate::app::match_audio::MatchAudioState;
        use crate::app::presentation::sidebar_surface::MessageLaneView;
        use crate::app::shell_rules::{RulesSource, ShellRules};
        use crate::app::ui_sound::UiSounds;
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::runtime::SimRuntime;

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nAdjacent=1\n\
             [Countries]\n0=Americans\n\
             [BuildingTypes]\n0=HOST\n1=UPGD\n\
             [HOST]\nStrength=500\nUpgrades=1\nBaseNormal=no\n\
             [UPGD]\nStrength=200\nPowersUpBuilding=HOST\n",
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str("[HOST]\nFoundation=2x2\n[UPGD]\nFoundation=2x2\n"),
        )
        .unwrap();
        let mut sim = Simulation::with_seed(13);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let _host_bldg = sim.spawn_object("HOST", "Americans", 12, 12, 0, &rules).unwrap();

        let mut runtime = SimRuntime::from_simulation(sim);
        runtime.resources_mut().rules = rules;
        let mut sim_host = super::SimHost::without_drivers_for_test();
        sim_host.install(Some(runtime));

        let mut input = MatchInputState::new(Default::default());
        input.begin_building_placement("UPGD", 1, owner);
        let mut bus = super::CommandBus {
            sim_runtime: &mut sim_host,
            match_diagnostics: &Default::default(),
            live_network: None,
            messages: &mut Default::default(),
            message_env: MessageEnv {
                bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
                rules_source: RulesSource::MatchThenShell,
                shell_rules: &ShellRules::new(None),
                house_colors: &Default::default(),
                now_ms: 0,
                replay_playback: false,
                lane: MessageLaneView {
                    x: 0,
                    y: 0,
                    width: 640,
                    typing: false,
                },
                detailed_eva_text: false,
                campaign_faction_colors: false,
                chat_box: None,
                chat_box_top_left: Default::default(),
            },
        };
        let mut match_audio = MatchAudioState::default();
        let mut sounds = UiSounds::default();
        let placed = super::place_ready_building_at_cell(
            &mut input,
            &mut bus,
            &mut match_audio,
            &mut sounds,
            "UPGD",
            (12, 12),
        );
        assert!(placed.is_some(), "upgrade click on compatible host must submit placement");
        assert!(
            !bus.sim_runtime
                .runtime()
                .unwrap()
                .simulation
                .pending_command_snapshot()
                .is_empty(),
            "accepted upgrade placement must queue a placement command"
        );
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn spatial_upgrade_dropship_commands_do_not_fall_back_to_local() {
        use crate::app::input::messages::MessageEnv;
        use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
        use crate::app::match_runtime::spatial_io::{Completion, SpatialIo};
        use crate::app::presentation::sidebar_surface::MessageLaneView;
        use crate::app::shell_rules::{RulesSource, ShellRules};
        use crate::app::ui_sound::UiSounds;
        use crate::sim::runtime::SimRuntime;
        use crate::util::save_codec;
        use std::sync::Arc;

        fn fresh_host() -> SimHost {
            let mut sim = Simulation::with_seed(13);
            let owner = sim.intern("Americans");
            sim.houses_mut_for_test()
                .register(HouseState::new(owner, 0, None, true, 1000, 10));
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(owner));
            let mut host = SimHost::without_drivers_for_test();
            host.install(Some(SimRuntime::from_simulation(sim)));
            host
        }

        let payloads = [
            Command::DropshipLoadout {
                picks: vec![0, 1],
                base: vec![0, 1],
            },
            Command::DropshipDraft {
                picks: vec![0, 1],
                base: vec![0, 1],
            },
        ];

        // Control: the same payloads are admitted and encoded through the
        // ordinary local scheduling path when no spatial preview is active.
        let mut local_host = fresh_host();
        for payload in &payloads {
            assert!(
                super::try_schedule_command(
                    &mut local_host,
                    &Default::default(),
                    None,
                    "Americans",
                    payload.clone(),
                )
                .is_some(),
                "ordinary local scheduling must accept this dropship payload"
            );
        }
        assert_eq!(
            local_host
                .runtime()
                .unwrap()
                .simulation
                .pending_command_snapshot()
                .len(),
            payloads.len()
        );

        // Attached and failed preview states both own presentation only. A
        // supported order goes to the server; an unsupported dropship order
        // must be refused with backpressure and never queued on the local sim.
        for attached in [true, false] {
            let mut host = fresh_host();
            if attached {
                let io = SpatialIo::spawn_for_test(
                    |_| Completion::Failed {
                        message: "fixture idle".into(),
                        uncertain_order: false,
                    },
                    Arc::new(|| {}),
                )
                .unwrap();
                host.begin_spatial_preview_for_test(Ok(io)).unwrap();
            } else {
                assert!(host.begin_spatial_preview(Err("connection lost".into())).is_err());
            }
            assert!(host.spatial_preview_active());
            let hash = host.runtime().unwrap().simulation.state_hash();
            let tick = host.runtime().unwrap().simulation.session().tick();
            let session =
                save_codec::serialize(host.runtime().unwrap().simulation.session()).unwrap();
            let generation = host.world_generation();

            let mut messages = Default::default();
            let mut sounds = UiSounds::default();
            let mut bus = super::CommandBus {
                sim_runtime: &mut host,
                match_diagnostics: &Default::default(),
                live_network: None,
                messages: &mut messages,
                message_env: MessageEnv {
                    bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
                    rules_source: RulesSource::MatchThenShell,
                    shell_rules: &ShellRules::new(None),
                    house_colors: &Default::default(),
                    now_ms: 0,
                    replay_playback: false,
                    lane: MessageLaneView {
                        x: 0,
                        y: 0,
                        width: 640,
                        typing: false,
                    },
                    detailed_eva_text: false,
                    campaign_faction_colors: false,
                    chat_box: None,
                    chat_box_top_left: Default::default(),
                },
            };
            for payload in &payloads {
                bus.schedule(&mut sounds, "Americans", payload.clone());
            }
            assert!(
                bus.sim_runtime
                    .runtime()
                    .unwrap()
                    .simulation
                    .pending_command_snapshot()
                    .is_empty(),
                "spatial preview must not queue dropship commands locally"
            );
            assert!(bus.sim_runtime.write_sim(SimWrite::Command).is_none());
            let runtime = bus.sim_runtime.runtime().unwrap();
            assert_eq!(runtime.simulation.state_hash(), hash);
            assert_eq!(runtime.simulation.session().tick(), tick);
            assert_eq!(
                save_codec::serialize(runtime.simulation.session()).unwrap(),
                session
            );
            assert_eq!(bus.sim_runtime.world_generation(), generation);
        }
    }

    #[test]
    fn super_weapon_cursor_launch_respects_target_check_without_consuming_armed_provider() {
        use crate::app::input::state::MatchInputState;
        use crate::app::shell_rules::{RulesSource, ShellRules};
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::runtime::SimRuntime;
        use crate::sim::superweapon::SuperWeaponInstance;

        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n\
             [BuildingTypes]\n0=SILO\n\
             [SILO]\nStrength=1000\nSuperWeapon=TestSW\n\
             [SuperWeaponTypes]\n0=TestSW\n\
             [TestSW]\nType=MultiMissile\nRechargeTime=1\nIsPowered=no\nSW.RequiresTarget=water\n",
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str("[SILO]\nFoundation=1x1\n"),
        )
        .unwrap();
        let mut sim = Simulation::with_seed(17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .super_weapons = true;
        let silo = sim.spawn_object("SILO", "Americans", 5, 5, 0, &rules).unwrap();
        let sw_id = sim.interner().get("TestSW").unwrap();
        let mut inst = SuperWeaponInstance::new(sw_id, owner, 0);
        inst.set_is_active_for_test(true);
        inst.set_is_ready_for_test(true);
        sim.super_weapons_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(sw_id, inst);

        let mut runtime = SimRuntime::from_simulation(sim);
        runtime.resources_mut().rules = rules;
        let mut sim_host = super::SimHost::without_drivers_for_test();
        sim_host.install(Some(runtime));

        let mut input = MatchInputState::new(Default::default());
        let (wx, wy) = crate::map::terrain::iso_to_screen(10, 10, 0);
        input.set_camera_position(0.0, 0.0);
        input.set_cursor_position(wx + 30.0, wy + 15.0);
        input.arm_super_weapon("TestSW");
        input.armed_super_weapon_building_mut().arm("TestSW", Some(silo));

        super::launch_super_weapon_at_cursor(
            &crate::app::config::Config::new(None),
            &mut input,
            &Default::default(),
            true,
            &mut sim_host,
            &Default::default(),
            None,
            RulesSource::MatchThenShell,
            &ShellRules::new(None),
            false,
            "TestSW",
        );

        assert!(
            sim_host
                .runtime()
                .unwrap()
                .simulation
                .pending_command_snapshot()
                .is_empty(),
            "disallowed SW target cell must not queue a superweapon launch"
        );
        assert_eq!(
            input.armed_super_weapon_building_mut().take_for("TestSW"),
            Some(silo),
            "rejected click must leave the armed superweapon provider intact"
        );
    }

    #[test]
    fn campaign_player_control_ally_admits_sell_and_repair_while_skirmish_and_lockstep_reject() {
        use crate::rules::ruleset::RuleSet;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::scenario_session::ScenarioGameMode;

        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=British\n2=Russians\n\
             [BuildingTypes]\n0=POWR\n\
             [POWR]\nStrength=500\nCost=800\nPower=-100\nPowered=yes\nClickRepairable=yes\n",
        ))
        .unwrap();
        rules.set_buildup_control_for_test("POWR", [0, 10, 1]);

        for (mode, expected) in [
            (ScenarioGameMode::Campaign, true),
            (ScenarioGameMode::Skirmish, false),
            (ScenarioGameMode::Wol, false),
        ] {
            let mut sim = Simulation::with_seed(17);
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
            sim.session_mut_for_test().set_game_mode(mode);
            let player = sim.intern("Americans");
            let ally = sim.intern("British");
            let enemy = sim.intern("Russians");
            sim.houses_mut_for_test()
                .register(HouseState::new(player, 0, None, true, 5000, 10));
            let mut ally_house = HouseState::new(ally, 1, None, false, 5000, 10);
            ally_house.set_player_control_for_test(true);
            sim.houses_mut_for_test().register(ally_house);
            sim.houses_mut_for_test()
                .register(HouseState::new(enemy, 2, None, false, 5000, 10));
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(player));

            let ally_bldg = sim.spawn_object("POWR", "British", 10, 10, 0, &rules).unwrap();
            let own_bldg = sim.spawn_object("POWR", "Americans", 14, 10, 0, &rules).unwrap();
            sim.entities_mut_for_test()
                .health_mut_for_test(ally_bldg)
                .unwrap()
                .set_for_test(250);

            let mut runtime = SimRuntime::from_simulation(sim);
            runtime.resources_mut().rules = rules.clone();
            let mut host = super::SimHost::without_drivers_for_test();
            host.install(Some(runtime));

            assert_eq!(
                super::own_repairable_building_id(&host, Some(&rules), ally_bldg).is_some(),
                expected,
                "repair cursor admission mismatch for mode={mode:?}"
            );
            assert_eq!(
                super::own_sellable_building_id(&host, Some(&rules), ally_bldg).is_some(),
                expected,
                "sell cursor admission mismatch for mode={mode:?}"
            );

            let mut runtime = host.take_runtime().unwrap();
            if mode == ScenarioGameMode::Campaign {
                assert!(
                    runtime.simulation.apply_command(
                        "Americans",
                        &Command::ToggleRepair {
                            entity_id: ally_bldg,
                        },
                        Some(&rules),
                    ),
                    "campaign ToggleRepair must execute on a PlayerControl=yes allied building"
                );
                assert!(
                    runtime.simulation.apply_command(
                        "Americans",
                        &Command::SetBuildingOnLine {
                            entity_id: ally_bldg,
                            on: false,
                        },
                        Some(&rules),
                    ),
                    "campaign SetBuildingOnLine must execute on a PlayerControl=yes allied building"
                );
            }
            // SellBuilding execution enforces exact owner equality (unless delegated),
            // so neither a different ally house nor an enemy house can sell another
            // house's building in any mode.
            assert!(
                !runtime.simulation.apply_command(
                    "Americans",
                    &Command::SellBuilding {
                        entity_id: ally_bldg,
                    },
                    Some(&rules),
                ),
                "SellBuilding must reject non-owner sender for mode={mode:?}"
            );
            assert!(
                !runtime.simulation.apply_command(
                    "Russians",
                    &Command::SellBuilding {
                        entity_id: own_bldg,
                    },
                    Some(&rules),
                ),
                "enemy house must never sell the player's building in mode={mode:?}"
            );
            assert!(
                runtime.simulation.apply_command(
                    "British",
                    &Command::SellBuilding {
                        entity_id: ally_bldg,
                    },
                    Some(&rules),
                ),
                "owner house must still be able to sell its own building in mode={mode:?}"
            );
        }
    }
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "paid_superweapon_tests.rs"]
mod paid_superweapon_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "force_shield_target_tests.rs"]
mod force_shield_target_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "per_building_click_tests.rs"]
mod per_building_click_tests;
