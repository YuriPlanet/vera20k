//! Build and production commands — queuing builds, placing buildings, owner management.
//!
//! Split from the presentation render path. Part of the app layer — may depend on everything.

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::map::entities::EntityCategory;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;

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

/// VERA `PerFactoryQueues=yes`: the queue category of `type_id` while the
/// match plays per-factory queues, whose orders name the selected factories
/// of that category (`presentation::per_factory_bar::command_scope`).
fn per_factory_category(
    match_state: &MatchState,
    type_id: &str,
) -> Option<crate::sim::production::ProductionCategory> {
    if !super::per_factory::scoped_orders(&match_state.sim_runtime) {
        return None;
    }
    super::per_factory::rules(&match_state.sim_runtime)
        .and_then(|rules| rules.object(type_id))
        .map(crate::sim::production::category_for_object)
}

/// Queue `repeat` builds of `type_id` as `repeat` ordinary PRODUCE events.
///
/// `repeat` comes from [`crate::app::input::sidebar_eva::shift_queue_repeat`],
/// which reads the configured `[VERA] ShiftQueueCount=`; its default lives with
/// the profile that owns the setting.
///
/// Each copy is the same deterministic command, so several of them replay and
/// hash exactly like repeated clicks. All of them carry the current tick, so
/// they execute in one frame and in issue order.
pub(crate) fn queue_build_by_type(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    type_id: &str,
    repeat: u32,
) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let type_interned = intern_in_sim(&mut match_state.sim_runtime, type_id);
    let scope = per_factory_category(match_state, type_id).map(|category| {
        super::per_factory::command_scope(&match_state.sim_runtime, &match_state.input, category)
    });
    for _ in 0..repeat.max(1) {
        let command = match &scope {
            Some(scope) => Command::QueueProductionAtFactory {
                type_id: type_interned,
                scope_buildings: scope.clone(),
                repeat: false,
            },
            None => Command::QueueProduction {
                type_id: type_interned,
            },
        };
        schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            &owner,
            command,
        );
    }
    log::info!(
        "Build command queued: owner={} type={} count={} issue_frame=current",
        owner,
        type_id,
        repeat.max(1)
    );
}

/// VERA `PerFactoryQueues=yes`: one PRODUCE of `type_id` for the factories in
/// `scope` (empty for ALL). `repeat` marks a build repeat's top-up, which the
/// simulation refuses without a sound.
pub(crate) fn queue_build_in_scope(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    type_id: &str,
    scope: Vec<u64>,
    repeat: bool,
) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let type_interned = intern_in_sim(&mut match_state.sim_runtime, type_id);
    schedule_command(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        strings,
        sounds,
        settings,
        &owner,
        Command::QueueProductionAtFactory {
            type_id: type_interned,
            scope_buildings: scope,
            repeat,
        },
    );
}

pub(crate) fn suspend_build(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    type_id: &str,
) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    if let Some(category) = per_factory_category(match_state, type_id) {
        let scope = super::per_factory::command_scope(
            &match_state.sim_runtime,
            &match_state.input,
            category,
        );
        let type_interned = intern_in_sim(&mut match_state.sim_runtime, type_id);
        schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            &owner,
            Command::SuspendProductionAtFactory {
                category,
                scope_buildings: scope,
                type_id: Some(type_interned),
            },
        );
        log::info!("Per-factory build hold command queued: owner={owner} type={type_id}");
        return;
    }
    let record = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        sim.encode_production_record(
            sim.interner().get(&owner)?,
            crate::sim::command::ProductionEvent::Suspend,
            sim.interner().get(type_id)?,
            &runtime.resources.rules,
        )
    });
    if let Some(record) = record {
        schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            &owner,
            Command::SynchronizedRecord { record },
        );
    }
    log::info!(
        "Build hold command queued: owner={} type={} issue_frame=current",
        owner,
        type_id
    );
}

pub(crate) fn cancel_build_by_type(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    type_id: &str,
    all: bool,
) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let type_interned = intern_in_sim(&mut match_state.sim_runtime, type_id);
    let command = match per_factory_category(match_state, type_id) {
        Some(category) => Command::CancelProductionAtFactory {
            type_id: type_interned,
            scope_buildings: super::per_factory::command_scope(
                &match_state.sim_runtime,
                &match_state.input,
                category,
            ),
            all,
        },
        None => Command::CancelProductionByType {
            type_id: type_interned,
            all,
        },
    };
    schedule_command(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        strings,
        sounds,
        settings,
        &owner,
        command,
    );
    log::info!(
        "Build cancel-by-type queued: owner={} type={} all={} issue_frame=current",
        owner,
        type_id,
        all
    );
}

/// Stable id of the visible object selected by the tactical object picker.
pub(super) fn visible_object_under_point(
    config: &crate::app::config::Config,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation)?;
    let owner = preferred_local_owner(match_state)?;
    crate::app::input::entity_pick::hover_target_at_point(
        match_state.presented_world(config, rules, sim),
        world_x,
        world_y,
        &owner,
        match_state.sandbox_full_visibility,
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
            target.category() == crate::map::entities::EntityCategory::Structure
                && crate::map::houses::is_allied_with(
                    sim.house_alliances().as_map(),
                    sim.interner().resolve(target.owner()),
                    sim.interner().resolve(viewer),
                )
        })
}

/// Reuse the ordinary visible-object picker; do not prefer a building behind
/// the object the pointer actually selects. No target or alliance is retained.
pub(crate) fn super_weapon_pointer_target_at_cursor_is_valid(
    config: &crate::app::config::Config,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    section: &str,
) -> bool {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return true;
    };
    let Some(sw) = runtime.resources.rules.super_weapon(section) else {
        return true;
    };
    if sw.kind != crate::rules::superweapon_type::SuperWeaponKind::ForceShield {
        return true;
    }
    let Some(viewer) = preferred_local_owner(match_state)
        .and_then(|owner| runtime.simulation.interner().get(&owner))
    else {
        return false;
    };
    let world = crate::app::input::camera::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    super_weapon_pointer_target_is_valid(
        &runtime.simulation,
        viewer,
        sw.kind,
        visible_object_under_point(config, match_state, rules, world.0, world.1),
    )
}

// RESIDUAL (no retail map starts with a building owned by a PlayerControl
// house other than the player's): DetermineAction's repair
// (`0x006927EE`) and sell (`0x006929E5`) tests ask `HouseClass::IsHumanPlayer @
// 0x0050B6F0`, which in a campaign also passes for a PlayerControl house; VERA
// takes only the local player's own buildings.
fn own_building_id(sim_runtime: &SimHost, stable_id: u64) -> Option<u64> {
    let sim = sim_runtime.runtime().map(|rt| &rt.simulation)?;
    let control = sim.control_projection();
    let owner = control.local_command_house()?;
    let entity = sim.entities().get(stable_id)?;
    (entity.category() == EntityCategory::Structure
        && control.can_manage_from(entity.owner(), owner))
    .then_some(stable_id)
}

/// The local player's own building under the given world point when the
/// repair cursor takes it: `DisplayClass::DetermineAction 0x006927CD..
/// 0x0069280D` needs its owner to be the local player (`IsHumanPlayer`) and
/// asks the building's `Can_Repair` (`production::can_repair_building`).
/// Shared by the repair cursor feedback (`input::cursor`) and the repair
/// click handler below so the two never disagree about the target.
pub(crate) fn own_repairable_building_under_point(
    config: &crate::app::config::Config,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_repairable_building_id(
        match_state,
        rules,
        visible_object_under_point(config, match_state, rules, world_x, world_y)?,
    )
}

fn own_repairable_building_id(
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    stable_id: u64,
) -> Option<u64> {
    let id = own_building_id(&match_state.sim_runtime, stable_id)?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    crate::sim::production::can_repair_building(sim.entities(), sim.interner(), rules?, id)
        .then_some(id)
}

/// The local player's own building under the given world point when the sell
/// cursor takes it: `DisplayClass::DetermineAction 0x006929F2` asks the
/// building's `CanSell` (`production::can_sell_building`).
pub(crate) fn own_sellable_building_under_point(
    config: &crate::app::config::Config,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_sellable_building_id(
        match_state,
        rules,
        visible_object_under_point(config, match_state, rules, world_x, world_y)?,
    )
}

fn own_sellable_building_id(
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    stable_id: u64,
) -> Option<u64> {
    let id = own_building_id(&match_state.sim_runtime, stable_id)?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    crate::sim::production::can_sell_building(sim, rules?, id).then_some(id)
}

/// The local player's own Unit or Aircraft under the given world point when
/// the sell cursor takes it: Ares 3.0 DisplayClass_ChooseAction_CanSell
/// (10057E70, hook 0x6929FC) answers SellUnit once `DetermineAction
/// 0x006929F2` found the object's owner the player and its CanBeSold
/// (`production::foot_can_be_sold`) true, while Ares plays.
pub(crate) fn own_sellable_unit_under_point(
    config: &crate::app::config::Config,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_sellable_unit_id(
        match_state,
        rules,
        visible_object_under_point(config, match_state, rules, world_x, world_y)?,
    )
}

fn own_sellable_unit_id(
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    stable_id: u64,
) -> Option<u64> {
    let rules = rules.filter(|rules| rules.ares())?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    let control = sim.control_projection();
    let owner = control.local_command_house()?;
    let entity = sim.entities().get(stable_id)?;
    (control.can_manage_from(entity.owner(), owner)
        && crate::sim::production::foot_can_be_sold(
            sim.entities(),
            sim.interner(),
            sim.resolved_terrain(),
            rules,
            stable_id,
        ))
    .then_some(stable_id)
}

pub(crate) fn sell_wall_under_cursor_is_eligible(
    config: &crate::app::config::Config,
    match_state: &MatchState,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> bool {
    let (world_x, world_y) = crate::app::input::camera::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    if visible_object_under_point(config, match_state, rules, world_x, world_y).is_some() {
        return false;
    }
    let (rx, ry) = crate::app::input::camera::screen_point_to_world_cell(
        &match_state.input,
        &match_state.sim_runtime,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let Some(owner) = preferred_local_owner(match_state) else {
        return false;
    };
    match (
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        overlay_registry,
    ) {
        (Some(sim), Some(overlays)) => sell_wall_command_for_cell(
            sim,
            overlays,
            &owner,
            rx,
            ry,
            match_state.sandbox_full_visibility,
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
pub(crate) fn try_repair_sell_mode_click(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) -> bool {
    let repair = match_state
        .match_presentation
        .sidebar_gadget_state
        .repair_mode_on;
    let sell = match_state
        .match_presentation
        .sidebar_gadget_state
        .sell_mode_on;
    if !repair && !sell {
        return false;
    }
    let (world_x, world_y) = crate::app::input::camera::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let object_under_cursor = visible_object_under_point(
        config,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        world_x,
        world_y,
    );
    let building = object_under_cursor.and_then(|id| {
        if repair {
            own_repairable_building_id(
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                id,
            )
        } else {
            own_sellable_building_id(
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                id,
            )
        }
    });
    // `DisplayClass::BandBox_LeftUp @ 0x004AB9B0`'s action 0xD (SellUnit)
    // arm: a Unit or Aircraft target queues the same SELL event.
    let building = building.or_else(|| {
        object_under_cursor.filter(|_| !repair).and_then(|id| {
            own_sellable_unit_id(
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                id,
            )
        })
    });
    if let Some(entity_id) = building {
        let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
            return true;
        };
        let payload = if repair {
            Command::ToggleRepair { entity_id }
        } else {
            Command::SellBuilding { entity_id }
        };
        schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            &owner,
            payload,
        );
    } else if sell && object_under_cursor.is_none() {
        let (rx, ry) = crate::app::input::camera::screen_point_to_world_cell(
            &match_state.input,
            &match_state.sim_runtime,
            match_state.input.cursor_x,
            match_state.input.cursor_y,
        );
        let Some(owner) = preferred_local_owner(match_state) else {
            return true;
        };
        let payload = match (
            match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
            crate::app::shell_rules::active_overlays(shell_rules, match_state.sim_runtime.rules()),
        ) {
            (Some(sim), Some(overlays)) => sell_wall_command_for_cell(
                sim,
                overlays,
                &owner,
                rx,
                ry,
                match_state.sandbox_full_visibility,
                false,
            ),
            _ => None,
        };
        if let Some(payload) = payload {
            if let Some(command_owner) = preferred_command_owner(&match_state.sim_runtime) {
                schedule_command(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    sounds,
                    settings,
                    &command_owner,
                    payload,
                );
            }
        }
    }
    true
}

/// BandBox_LeftUp's placement branch (`0x004ABA16..0x004ABC67`) for the
/// clicked `cursor_cell`: the tactical click's Cell, or the radar release's
/// (`0x00653D58`).
pub(crate) fn place_ready_building_at_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    type_id: &str,
    cursor_cell: (u16, u16),
) {
    // The original producer refuses a null current product and uses the
    // issuer captured by ManualPlace, rather than choosing a House again.
    let Some(issuer) = match_state.input.building_placement_issuer() else {
        return;
    };
    let Some(owner) = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| runtime.simulation.interner().resolve(issuer).to_string())
    else {
        return;
    };
    // LeftUp4ABA16..4ABA59 uses its supplied clicked Cell and recomputes
    // proximity, rather than latching the previous draw's coordinate/result.
    let (origin, in_build_area) = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            let sim = &runtime.simulation;
            let rules = &runtime.resources.rules;
            rules.object(type_id).map(|object| {
                // LeftUp4ABA16 adds the same type-derived offset as preview,
                // using this fresh clicked Cell rather than the last draw.
                let origin = object.foundation.placement_origin_at_cursor(cursor_cell);
                // RESIDUAL (dormant, no retail type sets `PowersUpBuilding=`): LeftUp
                // `0x004ABA64..0x004ABA9D` also sets proximity when the clicked Building
                // takes this upgrade (`0x00452670`); this recompute leaves that out.
                let in_build_area =
                    sim.is_within_build_area(rules, &owner, object, origin.0, origin.1);
                (origin, in_build_area)
            })
        })
        .unwrap_or((cursor_cell, false));
    let (rx, ry) = origin;
    // Visibility1181 is latched by UpdateFoundationCenter4A94DA. LeftUp
    // checks it after the freshly recomputed proximity1180(4ABAA4/4ABAB2).
    // Over the radar the centre is the last tactical one
    // ([`crate::app::match_runtime::sim_tick::FoundationCentre::Tactical`]).
    let visible = match_state
        .input
        .building_placement_preview
        .as_ref()
        .is_none_or(|preview| preview.foundation_visible);
    if !in_build_area || !visible {
        if let Some(reason) = match_state
            .input
            .building_placement_preview
            .as_ref()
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
        match_state
            .match_audio
            .push_local_eva(crate::app::input::sidebar_eva::EVA_CANNOT_DEPLOY_HERE);
        return;
    }
    // LeftUp4ABC09 writes the release Cell before SetPendingFoundation4ABC41.
    // The queued order and pending grid share the resolved foundation origin.
    let (pending_preview, pending_category) = match_state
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
    let type_interned = intern_in_sim(&mut match_state.sim_runtime, type_id);
    schedule_command(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        strings,
        sounds,
        settings,
        &owner,
        Command::PlaceReadyBuilding {
            type_id: type_interned,
            rx,
            ry,
        },
    );
    // Clear placement mode immediately so the foundation preview stops following
    // the cursor after the order is issued.
    if let Some(product_id) = match_state
        .input
        .submit_building_placement(pending_preview, pending_category)
    {
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .clear_ready_building(product_id);
    }
    log::info!(
        "Ready building placement queued: owner={} type={} cell=({}, {}) execute_tick=current",
        owner,
        type_id,
        rx,
        ry
    );
}

/// Schedule `Command::LaunchSuperWeapon` at the current cursor cell.
///
/// `section` is the SW INI section name (e.g., "LightningStormSpecial").
///
/// Returns early when the cursor is over the sidebar or minimap — this
/// matters for the release of the arming click itself, which lands on the
/// cameo. On a real tactical-map click it schedules the command, as
/// `DisplayClass::BandBox_LeftUp @ 0x004AB9B0` queues the SPECIAL_PLACE event
/// (`0x12`), and keeps the selection: Launch's tail clears or moves it
/// (`match_runtime::super_selection`). Pointer action admission runs first;
/// the sim's ClickFire still owns instance admission. The click's action is
/// the armed type's `Action=` (`SuperWeaponTypeClass::GetAction @
/// 0x006CEF80`), which [`special_place_type`] maps to the type it names.
pub(crate) fn launch_super_weapon_at_cursor(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    section: &str,
) {
    // Guard: arming click's RELEASE lands on the cameo. Don't fire the SW
    // at a bogus off-map cell behind the sidebar panel; leave the mode
    // armed so the next real map click fires.
    if crate::app::presentation::sidebar_render::is_cursor_over_minimap(
        platform,
        renderer,
        frontend,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        settings,
    ) || crate::app::input::cursor::current_sidebar_view_hit(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        settings,
    ) {
        return;
    }

    // DetermineAction692B1D -> Type6CEF80 returns NoForceShield70 for an
    // invalid pointer target. FindFirstOfAction6CEEB0 then finds no retail
    // type, so BandBox_LeftUp4AC20C queues no SPECIAL_PLACE and keeps the
    // selected Super. Do not move this UI-only gate into the launch receiver.
    if !super_weapon_pointer_target_at_cursor_is_valid(
        config,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        section,
    ) {
        return;
    }

    let cell = crate::app::input::camera::screen_point_to_world_cell(
        &match_state.input,
        &match_state.sim_runtime,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let Some(action) =
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules())
            .and_then(|rules| rules.super_weapon(section))
            .map(|super_weapon| super_weapon.action.as_deref().unwrap_or("None").to_owned())
    else {
        return;
    };
    launch_super_weapon_at_cell(
        match_state,
        rules_source,
        shell_rules,
        section,
        PlaceAction::Stock(&action),
        cell,
    );
}

/// The superweapon action a release hands `BandBox_LeftUp`'s SPECIAL_PLACE
/// (`0x004AC20C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlaceAction<'a> {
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
pub(crate) fn special_place_type<'a>(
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
pub(crate) fn launch_super_weapon_at_cell(
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    armed: &str,
    action: PlaceAction<'_>,
    (rx, ry): (u16, u16),
) {
    let Some(section) =
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules())
            .and_then(|rules| special_place_type(rules, armed, action))
            .map(str::to_owned)
    else {
        return;
    };
    let section = section.as_str();
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let source_building_id = match_state
        .input
        .armed_super_weapon_building
        .take_for(section);
    let sw_type_id = intern_in_sim(&mut match_state.sim_runtime, section);
    queue_super_weapon_click_from_building(
        match_state,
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
/// (`SuperWeaponPerBuilding=yes`), falling back to native `LaunchSuperWeapon`
/// whenever no building was selected or the superweapon uses a single shared
/// house timer. Paid source/final clicks use explicit extension commands; stock
/// commands and native capture payloads are unchanged.
pub(crate) fn queue_super_weapon_click_from_building(
    match_state: &mut MatchState,
    owner: &str,
    sw_type_id: InternedId,
    source_building_id: Option<u64>,
    cell: (u16, u16),
) {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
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
    try_schedule_command(match_state, owner, command);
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
        sim.super_weapons()
            .get(&owner_id)
            .and_then(|supers| supers.get(&sw_type_id))
            .is_some_and(|inst| inst.charge_owner().is_some())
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
pub(crate) fn reconcile_paid_super_weapon_cursor(match_state: &mut MatchState) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(owner_id) = sim.interner().get(&owner) else {
        return;
    };
    let selected = match_state
        .input
        .targeting_mode
        .as_ref()
        .and_then(crate::app::types::TargetingMode::as_super_weapon);
    if let Some(command) =
        paid_super_weapon_cursor_cancellation(sim, &runtime.resources.rules, owner_id, selected)
    {
        try_schedule_command(match_state, &owner, command);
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
pub(crate) fn schedule_stress_attack_moves(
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

pub(crate) fn preferred_local_owner_name(match_state: &MatchState) -> Option<String> {
    preferred_local_owner(match_state)
}

/// The local player is the live scenario's saved current House
/// ([`crate::app::match_runtime::state::scenario_local_owner`], native
/// `A83D4C`). A world without one has no local player: commands are not
/// issued and presentation draws no local-owner state. Selection, structure
/// counts and roster order never stand in for it.
pub(crate) fn preferred_local_owner(match_state: &MatchState) -> Option<String> {
    match_state.local_player_owner().map(str::to_owned)
}

/// The issuer's primary House can differ from the represented view House.
pub(crate) fn preferred_command_owner(sim_runtime: &SimHost) -> Option<String> {
    let sim = &sim_runtime.runtime()?.simulation;
    let owner = sim.control_projection().local_command_house()?;
    Some(sim.interner().resolve(owner).to_owned())
}

pub(crate) fn schedule_command_in_sim(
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
pub(crate) fn ordinary_cell_move_goal(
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

pub(crate) fn ordinary_cell_move_goal_with(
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
pub(crate) fn object_move_destination(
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

pub(crate) fn object_move_destination_with(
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
pub(crate) fn encode_ordinary_local_command(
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
#[cfg(test)]
pub(crate) fn roundtrip_ordinary_local_megamission(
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
pub(crate) struct CommandBus<'a> {
    pub(crate) sim_runtime: &'a mut SimHost,
    pub(crate) match_diagnostics: &'a crate::app::match_diagnostics::MatchDiagnosticsState,
    pub(crate) live_network: Option<&'a crate::net::live_commands::LiveCommandSession>,
    pub(crate) messages: &'a mut crate::app::input::messages::MatchMessagesState,
    pub(crate) message_env: crate::app::input::messages::MessageEnv<'a>,
}

impl<'a> CommandBus<'a> {
    pub(crate) fn rules(&self) -> Option<&crate::rules::ruleset::RuleSet> {
        self.message_env.active_rules(self.sim_runtime)
    }

    pub(crate) fn local_owner(&self) -> Option<String> {
        self.sim_runtime.local_player_owner().map(str::to_owned)
    }

    pub(crate) fn command_owner(&self) -> Option<String> {
        preferred_command_owner(self.sim_runtime)
    }

    pub(crate) fn message_ctx(&mut self) -> crate::app::input::messages::MessageCtx<'_> {
        self.message_env.ctx(self.sim_runtime, self.messages)
    }

    pub(crate) fn try_schedule(&mut self, owner: &str, payload: Command) -> Option<u64> {
        try_schedule_command_parts(
            self.sim_runtime,
            self.match_diagnostics,
            self.live_network,
            owner,
            payload,
        )
    }

    pub(crate) fn schedule(&mut self, sounds: &mut UiSounds, owner: &str, payload: Command) {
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

    pub(crate) fn has_selection_capacity(&mut self, sounds: &mut UiSounds, count: usize) -> bool {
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

/// Queue one ordinary deterministic command using narrow borrows (`Layer::Input`).
pub(crate) fn try_schedule_command_parts(
    sim_runtime: &mut SimHost,
    match_diagnostics: &crate::app::match_diagnostics::MatchDiagnosticsState,
    live_network: Option<&crate::net::live_commands::LiveCommandSession>,
    owner: &str,
    payload: Command,
) -> Option<u64> {
    if match_diagnostics.is_replay_playback() {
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

/// Queue one ordinary deterministic command and return its actual execute tick.
///
/// Tactical certification records this raw issue ordinal. Offline input does
/// not pre-delay the envelope; the next ordinary command drain admits it.
/// Network transfer overwrites the stamp with its negotiated ahead frame.
pub(crate) fn try_schedule_command(
    match_state: &mut MatchState,
    owner: &str,
    payload: Command,
) -> Option<u64> {
    try_schedule_command_parts(
        &mut match_state.sim_runtime,
        &match_state.match_diagnostics,
        match_state.live_network.as_ref(),
        owner,
        payload,
    )
}

/// Narrow-borrow form of [`command_executed_by`].
pub(crate) fn command_executed_by_parts(
    sim_runtime: &SimHost,
    live_network: Option<&crate::net::live_commands::LiveCommandSession>,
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

/// Frames past the relay's head, or past MaxAhead, that a command sent now
/// may still take to execute: its trip to the relay and back.
const EXECUTE_MARGIN: u64 = 90;

/// The frame by which a command scheduled at frame `now` has surely executed.
/// Offline it executes at the next frame. Online it joins the relay's next
/// unsealed frame (`docs/en/Networking.md`), past the relay's head this game
/// last heard of, which is far ahead while the game catches up; a direct
/// match's lockstep puts it up to MaxAhead frames past now. A VERA helper
/// that sends a toggle waits for this before it sends another.
pub(crate) fn command_executed_by(match_state: &MatchState, now: u64) -> u64 {
    command_executed_by_parts(
        &match_state.sim_runtime,
        match_state.live_network.as_ref(),
        now,
    )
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

/// Preserve the existing unit-returning command boundary for ordinary callers.
pub(crate) fn schedule_command(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    owner: &str,
    payload: Command,
) {
    if try_schedule_command(match_state, owner, payload).is_none()
        && match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.available_local_command_slots() == 0)
    {
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        super::messages::post_command_backpressure(&mut ctx, sounds);
    }
}

pub(super) fn selection_input_has_capacity(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    count: usize,
) -> bool {
    let blocked = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| count > runtime.simulation.available_local_command_slots());
    if blocked {
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        super::messages::post_command_backpressure(&mut ctx, sounds);
    }
    !blocked
}

/// AllToCheer536C00 ->730F30. The input owner retains only its admission
/// frame; the ordinary scheduler and native Event2D codec own the command.
pub(crate) fn queue_house_cheer(match_state: &mut MatchState) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    let _ = queue_house_cheer_in_sim(
        &mut runtime.simulation,
        &runtime.resources.rules,
        &mut match_state.input,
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
        let mut entity = GameEntity::new_at_frame_zero_for_test(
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
        entity.lifecycle.set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert(entity);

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
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "local_owner_tests.rs"]
mod local_owner_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "paid_superweapon_tests.rs"]
mod paid_superweapon_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "force_shield_target_tests.rs"]
mod force_shield_target_tests;
