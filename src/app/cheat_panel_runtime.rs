//! Runtime bridge between the floating offline Cheat Panel (`app::cheat_panel`)
//! and the active match sub-owners (`SimHost`, `MatchInputState`,
//! `MatchDiagnosticsState`).
//!
//! Strictly offline-only: active only in `SessionMode::Skirmish` or
//! `SessionMode::Campaign` when `[VERA] SkirmishCheats=` ("Allow cheat codes")
//! is enabled, never during network sessions (LAN/WOL), live network
//! transports, replays, or observer watching. Lives at `Layer::Input` and takes
//! explicit sub-owners so it never reaches up to `AppState` or `MatchState`.
//!
//! Single owner of [`DebugSessionContext`] and `sandbox_full_visibility`
//! updates across both default release builds and `debug-tools` builds.

use winit::event::MouseButton;
use winit::keyboard::Key;

use crate::app::cheat_panel::{
    CheatPanelAction, CheatPanelSnapshot, CheatPanelState, CheatPanelTheme, PanelRect,
    SpawnHouseEntry,
};
use crate::app::input::chat::SpawnOrder;
use crate::app::input::state::MatchInputState;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::match_runtime::sim_tick;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::i18n::{tr, tr_fill};
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseColorMap;
use crate::rules::house_colors::{NO_REMAP, house_text_rgb};
use crate::sim::cheats::{
    CheatFlags, DebugSessionContext, MAX_DAMAGE_SCALE, MAX_MONEY_TARGET, TrainerAction,
};
use crate::sim::house_state::HouseUiName;
use crate::sim::skirmish_cheats::{CheatEffect, skirmish_spawn_type};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::geom::RectPx;

/// Facts checked to decide whether offline cheats are admitted in this match.
#[derive(Clone, Copy)]
pub(crate) struct AdmissionFacts {
    pub session_mode: SessionMode,
    pub live_network_active: bool,
    pub replay_playback: bool,
    pub watching_active: bool,
    pub frame_stopped: bool,
    pub scenario_exiting: bool,
}

/// Mutable match sub-owners used while draining queued cheat actions inside
/// [`service`] once the simulation runtime is home.
struct CheatApplyContext<'a> {
    sim_runtime: &'a mut SimHost,
    match_diagnostics: &'a mut MatchDiagnosticsState,
    input: &'a mut MatchInputState,
    sandbox_full_visibility: &'a mut bool,
    watching_whole_map: bool,
    spectator_map_view: bool,
    frame_stopped: bool,
    panel: &'a mut CheatPanelState,
}

/// Whether the floating Cheat Panel is allowed in this match right now.
pub(crate) fn admitted(
    screen: &GameScreen,
    facts: AdmissionFacts,
    settings: &RetailOptionsProfile,
) -> bool {
    settings.skirmish_cheats()
        && *screen == GameScreen::InGame
        && matches!(
            facts.session_mode,
            SessionMode::Skirmish | SessionMode::Campaign
        )
        && !facts.live_network_active
        && !facts.replay_playback
        && !facts.watching_active
        && !facts.frame_stopped
        && !facts.scenario_exiting
}

/// Authoritative [`DebugSessionContext`] for the installed simulation, owned
/// solely by this module (used by both the offline Cheat Panel and
/// `debug-tools` telemetry).
pub(crate) fn session_context(
    screen: &GameScreen,
    facts: AdmissionFacts,
    panel_admitted: bool,
    extra_debug_active: bool,
) -> DebugSessionContext {
    if facts.replay_playback {
        return DebugSessionContext::Replay;
    }
    if facts.live_network_active
        || matches!(
            facts.session_mode,
            SessionMode::Lan | SessionMode::Wol | SessionMode::Other
        )
    {
        return DebugSessionContext::Network;
    }
    let offline_allowed = panel_admitted
        || (extra_debug_active
            && *screen == GameScreen::InGame
            && !facts.scenario_exiting
            && !facts.frame_stopped
            && !facts.watching_active);
    if offline_allowed
        && matches!(
            facts.session_mode,
            SessionMode::Skirmish | SessionMode::Campaign
        )
    {
        DebugSessionContext::Offline
    } else {
        DebugSessionContext::Disabled
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_sim_and_drain(
    screen: &GameScreen,
    facts: AdmissionFacts,
    sim_runtime: &mut SimHost,
    match_diagnostics: &mut MatchDiagnosticsState,
    input: &mut MatchInputState,
    sandbox_full_visibility: &mut bool,
    watching_whole_map: bool,
    panel: &mut CheatPanelState,
    settings: &RetailOptionsProfile,
    extra_debug_active: bool,
    spectator_map_view: bool,
) -> bool {
    if sim_runtime.is_lent() || sim_runtime.has_pending_job_result() {
        return false;
    }
    let panel_admitted = admitted(screen, facts, settings);
    let desired_context = session_context(screen, facts, panel_admitted, extra_debug_active);

    // Check read-only before mutating so steady frames never bump
    // `SimHost::world_generation()` or invalidate `PresentationFrameCache`.
    let needs_context_write = sim_runtime.runtime().is_some_and(|rt| {
        let current = rt.simulation.debug_session_context();
        current != desired_context && current != DebugSessionContext::Replay
    });
    if needs_context_write && let Some(runtime) = sim_runtime.write_sim(SimWrite::Debug) {
        runtime.simulation.set_debug_session_context(desired_context);
    }

    let trainer_ready = sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.trainer_available());
    let show_panel = panel_admitted && trainer_ready;
    panel.set_admitted(show_panel);
    if !show_panel && input.skirmish_spawn_slot_mut().take().is_some() {
        input.tactical_mouse_mut().release();
    }

    if show_panel && panel.has_pending_actions() {
        let queued = panel.take_pending_actions();
        let mut ctx = CheatApplyContext {
            sim_runtime,
            match_diagnostics,
            input,
            sandbox_full_visibility,
            watching_whole_map,
            spectator_map_view,
            frame_stopped: facts.frame_stopped,
            panel,
        };
        for action in queued {
            apply_action(&mut ctx, action);
        }
    }

    if let Some(rt) = sim_runtime.runtime()
        && !spectator_map_view
    {
        let reveal = rt.simulation.debug_reveal_map();
        *sandbox_full_visibility = reveal || watching_whole_map;
    }
    show_panel
}

/// Synchronize simulation trainer admission, queued Cheat Panel writes,
/// visibility, unit catalog, and HUD snapshot once per frame.
///
/// Runs outside tick admission so snapshots and visibility stay current even
/// while paused; interactive panel input still respects the match's pause,
/// campaign-lock, and menu gates. Never calls `SimHost::write_sim` on steady
/// frames where neither the session context nor queued actions changed, so
/// `world_generation` and `PresentationFrameCache` remain untouched.
#[allow(clippy::too_many_arguments)]
pub(crate) fn service(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    tactical_viewport: (u32, u32, u32, u32),
    facts: AdmissionFacts,
    theme: CheatPanelTheme,
    sim_runtime: &mut SimHost,
    match_diagnostics: &mut MatchDiagnosticsState,
    input: &mut MatchInputState,
    house_colors: &HouseColorMap,
    sandbox_full_visibility: &mut bool,
    watching_whole_map: bool,
    panel: &mut CheatPanelState,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    extra_debug_active: bool,
    spectator_map_view: bool,
) {
    if !sync_sim_and_drain(
        screen,
        facts,
        sim_runtime,
        match_diagnostics,
        input,
        sandbox_full_visibility,
        watching_whole_map,
        panel,
        settings,
        extra_debug_active,
        spectator_map_view,
    ) {
        return;
    }
    let Some(rt) = sim_runtime.runtime() else {
        return;
    };

    let window_size = [
        renderer.gpu.config().width as f32,
        renderer.gpu.config().height as f32,
    ];
    let (vx, vy, vw, vh) = tactical_viewport;
    let (zoom_scale, origin, frame_size) = renderer.tactical_zoom(screen).map_or(
        (
            1.0,
            (0, 0),
            (renderer.gpu.config().width, renderer.gpu.config().height),
        ),
        |zoom| (zoom.scale(), zoom.origin, zoom.frame_size()),
    );
    let viewport = PanelRect::new(
        origin.0 as f32 + vx as f32 * zoom_scale,
        origin.1 as f32 + vy as f32 * zoom_scale,
        vw as f32 * zoom_scale,
        vh as f32 * zoom_scale,
    );
    let frame_bounds = PanelRect::new(
        origin.0 as f32,
        origin.1 as f32,
        (frame_size.0 as f32).min((window_size[0] - origin.0 as f32).max(0.0)),
        (frame_size.1 as f32).min((window_size[1] - origin.1 as f32).max(0.0)),
    );
    let scale = zoom_scale
        .max(platform.window.scale_factor() as f32)
        .clamp(1.0, 2.0);

    let active_spawn_prompt = input.skirmish_spawn().map(|order| {
        if let Some(target) = order.target_label() {
            format!(
                "CLICK MAP: {}x {} -> {} (Right-click/Esc cancels)",
                order.count(),
                order.type_id(),
                target
            )
        } else {
            format!(
                "CLICK MAP: {}x {} (Right-click/Esc cancels)",
                order.count(),
                order.type_id()
            )
        }
    });

    let flags = rt.simulation.cheat_flags();
    if !panel.is_open() {
        panel.sync_collapsed_snapshot(
            theme,
            flags,
            active_spawn_prompt,
            viewport,
            frame_bounds,
            window_size,
            scale,
        );
        return;
    }

    let current_owner = rt.simulation.session().current_house();
    let credits = current_owner
        .and_then(|owner| rt.simulation.houses().get(&owner))
        .map_or(0, |house| house.economy().credits());
    let selected_units = current_owner.map_or(0, |owner| {
        rt.simulation
            .entities()
            .values()
            .filter(|e| {
                e.owner() == owner
                    && e.lifecycle.object_alive()
                    && !e.death.is_dying()
                    && e.category() != EntityCategory::Structure
                    && e.seldom.selection.is_selected()
            })
            .count()
    });
    let houses = build_spawn_houses(
        &rt.simulation,
        &rt.resources.rules,
        house_colors,
        strings,
        current_owner,
    );
    let rules_hash = rt.resources.rules.simulation_config_hash();
    if panel.needs_catalog(rules_hash) {
        let catalog =
            crate::app::cheat_panel::build_spawn_catalog(&rt.resources.rules, strings.table());
        panel.install_catalog(catalog, rules_hash);
    }
    panel.sync_snapshot(CheatPanelSnapshot {
        theme,
        flags,
        credits,
        selected_units,
        active_spawn_prompt,
        houses,
        viewport,
        frame_bounds,
        window_size,
        scale,
    });
}

fn resolve_country_label(
    rules: &crate::rules::ruleset::RuleSet,
    strings: &Strings,
    sim: &crate::sim::world::Simulation,
    country: Option<crate::sim::intern::InternedId>,
) -> Option<String> {
    let country = sim.interner().resolve(country?);
    let (ui_key, plain) = rules.country_display_name_sources(country);
    ui_key
        .and_then(|key| strings.table().and_then(|csf| csf.get(key)))
        .or(plain)
        .map(str::to_owned)
        .or_else(|| Some(country.to_owned()))
}

fn build_spawn_houses(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    house_colors: &HouseColorMap,
    strings: &Strings,
    current_owner: Option<crate::sim::intern::InternedId>,
) -> Vec<SpawnHouseEntry> {
    let mut local = Vec::new();
    let mut combatants = Vec::new();
    let mut neutrals = Vec::new();
    let mut ai_counter = 0usize;

    for house in sim.houses().in_order() {
        let id = house.name();
        if house.is_defeated() || sim.session().is_observer_house(id) {
            continue;
        }
        let key = sim.interner().resolve(id);
        if key.eq_ignore_ascii_case("Special") {
            continue;
        }
        let is_local = current_owner == Some(id);
        let is_neutral = key.eq_ignore_ascii_case("Neutral")
            || key.eq_ignore_ascii_case("Civilian")
            || key.eq_ignore_ascii_case("Passive");
        let color_idx = house_colors.get(key).copied().unwrap_or(NO_REMAP);
        let color_rgb = house_text_rgb(&rules.color_schemes, color_idx);
        let country_label = resolve_country_label(rules, strings, sim, house.country());
        let base_label = match house.ui_name() {
            HouseUiName::Handle(handle) if !handle.trim().is_empty() => handle.clone(),
            HouseUiName::Computer => {
                ai_counter += 1;
                match country_label.as_deref() {
                    Some(country) => format!("AI #{ai_counter} ({country})"),
                    None => format!("AI #{ai_counter}"),
                }
            }
            HouseUiName::Csf(csf_key) => strings
                .table()
                .and_then(|csf| csf.get(csf_key))
                .map(str::to_owned)
                .unwrap_or_else(|| key.to_owned()),
            HouseUiName::TypeName | HouseUiName::Handle(_) => {
                country_label.clone().unwrap_or_else(|| key.to_owned())
            }
        };
        let display_name = if is_local {
            match country_label.as_deref() {
                Some(country) if !base_label.eq_ignore_ascii_case(country) => {
                    format!("Me ({country})")
                }
                _ => format!("Me ({base_label})"),
            }
        } else {
            base_label
        };
        let entry = SpawnHouseEntry {
            house_key: key.to_owned(),
            display_name,
            color_rgb,
            is_local,
        };
        if is_local {
            local.push(entry);
        } else if is_neutral {
            neutrals.push(entry);
        } else {
            combatants.push(entry);
        }
    }
    local.extend(combatants);
    local.extend(neutrals);
    local
}

/// Window-pixel cursor coordinate matching the panel's draw space.
pub(crate) fn window_cursor(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> (f32, f32) {
    input.window_cursor_position(renderer.tactical_zoom(screen))
}

pub(crate) fn pointer_over_panel(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    panel: &CheatPanelState,
    menu_open: bool,
) -> bool {
    if !panel.admitted() || menu_open {
        return false;
    }
    if panel.is_dragging() {
        return true;
    }
    let (wx, wy) = window_cursor(renderer, screen, input);
    panel.contains_point(wx, wy)
}

/// Focused text box bounds in window pixels for OS/Android IME positioning.
pub(crate) fn ime_edit_rect(
    screen: &GameScreen,
    panel: &CheatPanelState,
    menu_open: bool,
    paused: bool,
    campaign_locked: bool,
) -> Option<RectPx> {
    if *screen != GameScreen::InGame || menu_open || paused || campaign_locked {
        return None;
    }
    let rect = panel.focused_field_rect()?;
    Some(RectPx::new(
        rect.x.round() as i32,
        rect.y.round() as i32,
        rect.w.round().max(1.0) as i32,
        rect.h.round().max(1.0) as i32,
    ))
}

/// Returns `true` only while actively dragging the Cheat Panel title bar.
pub(crate) fn pointer_moved(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    panel: &mut CheatPanelState,
    menu_open: bool,
) -> bool {
    if !panel.admitted() || menu_open {
        return false;
    }
    let (wx, wy) = window_cursor(renderer, screen, input);
    panel.pointer_moved(wx, wy)
}

pub(crate) fn pointer_button(
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    panel: &mut CheatPanelState,
    menu_open: bool,
    button: MouseButton,
    pressed: bool,
) -> bool {
    if !panel.admitted() || menu_open {
        return false;
    }
    let (wx, wy) = window_cursor(renderer, screen, input);
    let (consumed, action) = panel.pointer_button(wx, wy, button, pressed);
    if let Some(action) = action {
        handle_input_action(sim_runtime, input, panel, action);
    }
    consumed
}

pub(crate) fn mouse_wheel(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    panel: &mut CheatPanelState,
    menu_open: bool,
    lines: f32,
) -> bool {
    if !panel.is_open() || menu_open {
        return false;
    }
    let (wx, wy) = window_cursor(renderer, screen, input);
    panel.mouse_wheel(wx, wy, lines)
}

pub(crate) fn key_escape(panel: &mut CheatPanelState, menu_open: bool) -> bool {
    if menu_open {
        return false;
    }
    panel.key_escape()
}

pub(crate) fn key_press_while_typing(
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    panel: &mut CheatPanelState,
    menu_open: bool,
    logical: &Key,
    text: Option<&str>,
    ctrl_or_meta: bool,
) -> bool {
    if !panel.is_typing() || menu_open {
        return false;
    }
    let (consumed, action) = panel.key_press(logical, text, ctrl_or_meta);
    if let Some(action) = action {
        handle_input_action(sim_runtime, input, panel, action);
    }
    consumed
}

pub(crate) fn toggle_open(
    screen: &GameScreen,
    facts: AdmissionFacts,
    panel: &mut CheatPanelState,
    settings: &RetailOptionsProfile,
) -> bool {
    if !admitted(screen, facts, settings) || !panel.admitted() {
        return false;
    }
    panel.toggle_open();
    true
}

/// Apply pure UI/input actions immediately from winit callbacks, and queue
/// simulation-mutating actions onto `panel` so [`service`] drains them only
/// once `SimHost` is home (never blocking a lent threaded tick or racing
/// replay-segment closure).
fn handle_input_action(
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    panel: &mut CheatPanelState,
    action: CheatPanelAction,
) {
    match action {
        CheatPanelAction::ArmMapSpawn {
            type_id,
            count,
            target_house,
            target_label,
        } => {
            let valid_id = sim_runtime
                .rules()
                .and_then(|rules| skirmish_spawn_type(rules, &type_id, count).ok())
                .map(|obj| obj.id.clone());
            let Some(resolved) = valid_id else {
                panel.set_status(tr("VERA:CheatUnit"));
                return;
            };
            input.cancel_tactical_drag();
            let status = match target_label.as_deref() {
                Some(label) => format!("Click map: {count}x {resolved} -> {label}"),
                None => format!("Click map to place {count}x {resolved}"),
            };
            *input.skirmish_spawn_slot_mut() = Some(SpawnOrder::new_for_house(
                resolved,
                count,
                target_house,
                target_label,
            ));
            panel.set_status(status);
        }
        CheatPanelAction::CancelMapSpawn => {
            if input.skirmish_spawn_slot_mut().take().is_some() {
                input.tactical_mouse_mut().release();
                panel.set_status(tr("VERA:CheatSpawnCancelled"));
            }
        }
        sim_mutating => {
            panel.queue_action(sim_mutating);
        }
    }
}

fn close_unmodified_recording(ctx: &mut CheatApplyContext<'_>) {
    if ctx
        .sim_runtime
        .home_runtime()
        .is_some_and(|runtime| !runtime.simulation.trainer_modified())
    {
        sim_tick::close_home_replay_segment_for_new_timeline(
            ctx.sim_runtime,
            ctx.match_diagnostics,
            ctx.frame_stopped,
        );
    }
}

fn apply_flags(ctx: &mut CheatApplyContext<'_>, mutate: impl FnOnce(&mut CheatFlags)) {
    close_unmodified_recording(ctx);
    let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
        return;
    };
    let mut flags = rt.simulation.cheat_flags();
    mutate(&mut flags);
    if let Err(err) = rt.simulation.set_cheat_flags(flags) {
        ctx.panel.set_status(format!("Denied: {err}"));
        return;
    }
    rt.simulation.apply_debug_tools(&rt.resources.rules);
    let applied = rt.simulation.cheat_flags();
    let reveal = rt.simulation.debug_reveal_map();
    if !ctx.spectator_map_view {
        *ctx.sandbox_full_visibility = reveal || ctx.watching_whole_map;
    }
    let mut next_snap = ctx.panel.snapshot().clone();
    next_snap.flags = applied;
    ctx.panel.sync_snapshot(next_snap);
    ctx.panel.set_status(summarize_flags(applied));
}

fn apply_action(ctx: &mut CheatApplyContext<'_>, action: CheatPanelAction) {
    if !ctx.panel.admitted() {
        return;
    }
    match action {
        CheatPanelAction::ToggleFlag {
            toggle,
            money_target,
        } => {
            apply_flags(ctx, |flags| toggle.flip(flags, money_target));
        }
        CheatPanelAction::SetDamageScale(scale) => {
            let clamped = scale.clamp(1, MAX_DAMAGE_SCALE);
            apply_flags(ctx, |flags| flags.damage_scale = clamped);
        }
        CheatPanelAction::SetMoneyTarget(target) => {
            let clamped = target.clamp(0, MAX_MONEY_TARGET);
            apply_flags(ctx, |flags| flags.money_target = clamped);
        }
        CheatPanelAction::Action(trainer_action) => {
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            match rt.simulation.request_trainer_action(trainer_action) {
                Ok(()) => {
                    rt.simulation.apply_debug_tools(&rt.resources.rules);
                    let msg = match trainer_action {
                        TrainerAction::HealAll => "Healed all friendly units & buildings",
                        TrainerAction::VeteranAll => "Promoted all friendly units to Elite",
                        TrainerAction::PromoteSelected => "Promoted selected units to Elite",
                        TrainerAction::SuperweaponsReady => "Charged all superweapons to Ready",
                        TrainerAction::RevealMapOnce => "Revealed entire map",
                    };
                    ctx.panel.set_status(msg);
                }
                Err(err) => {
                    ctx.panel.set_status(format!("Denied: {err}"));
                }
            }
        }
        CheatPanelAction::AddCredits(amount) => {
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            match rt.simulation.trainer_add_credits(amount) {
                Ok(balance) => {
                    ctx.panel
                        .set_status(format!("Added {amount} credits (total: {balance})"));
                }
                Err(err) => {
                    ctx.panel.set_status(format!("Denied: {err}"));
                }
            }
        }
        CheatPanelAction::SetCredits(target) => {
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            match rt.simulation.trainer_set_credits(target) {
                Ok(balance) => {
                    let mut flags = rt.simulation.cheat_flags();
                    if flags.infinite_money {
                        flags.money_target = balance.clamp(0, MAX_MONEY_TARGET);
                        let _ = rt.simulation.set_cheat_flags(flags);
                    }
                    ctx.panel.set_status(format!("Credits set to {balance}"));
                }
                Err(err) => {
                    ctx.panel.set_status(format!("Denied: {err}"));
                }
            }
        }
        CheatPanelAction::ArmMapSpawn {
            type_id,
            count,
            target_house,
            target_label,
        } => {
            let valid_id = ctx
                .sim_runtime
                .rules()
                .and_then(|rules| skirmish_spawn_type(rules, &type_id, count).ok())
                .map(|obj| obj.id.clone());
            let Some(resolved) = valid_id else {
                ctx.panel.set_status(tr("VERA:CheatUnit"));
                return;
            };
            ctx.input.cancel_tactical_drag();
            let status = match target_label.as_deref() {
                Some(label) => format!("Click map: {count}x {resolved} -> {label}"),
                None => format!("Click map to place {count}x {resolved}"),
            };
            *ctx.input.skirmish_spawn_slot_mut() = Some(SpawnOrder::new_for_house(
                resolved,
                count,
                target_house,
                target_label,
            ));
            ctx.panel.set_status(status);
        }
        CheatPanelAction::SpawnAtBase {
            type_id,
            count,
            target_house,
            target_label,
        } => {
            // Pre-validate read-only so rejected spawns (e.g. Neutral with no
            // base) do not terminate replay recording or take a write lock.
            if let Some(rt) = ctx.sim_runtime.runtime()
                && let Err(err) = rt.simulation.can_trainer_spawn_units(
                    &type_id,
                    count,
                    None,
                    target_house.as_deref(),
                    &rt.resources.rules,
                )
            {
                ctx.panel.set_status(format_spawn_result(Err(err)));
                return;
            }
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            let result = rt.simulation.trainer_spawn_units(
                &type_id,
                count,
                None,
                target_house.as_deref(),
                &rt.resources.rules,
            );
            let status = match (&result, target_label.as_deref()) {
                (
                    Ok(CheatEffect::Spawned {
                        placed,
                        requested,
                        type_id,
                    }),
                    Some(label),
                ) => format!("Spawned {placed}/{requested} {type_id} for {label}"),
                _ => format_spawn_result(result),
            };
            ctx.panel.set_status(status);
        }
        CheatPanelAction::CancelMapSpawn => {
            if ctx.input.skirmish_spawn_slot_mut().take().is_some() {
                ctx.input.tactical_mouse_mut().release();
                ctx.panel.set_status(tr("VERA:CheatSpawnCancelled"));
            }
        }
        CheatPanelAction::ResetAll => {
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            let _ = rt.simulation.set_cheat_flags(CheatFlags::default());
            rt.simulation.apply_debug_tools(&rt.resources.rules);
            if !ctx.spectator_map_view {
                *ctx.sandbox_full_visibility = ctx.watching_whole_map;
            }
            *ctx.input.skirmish_spawn_slot_mut() = None;
            ctx.panel.set_status("All cheat toggles reset to Off");
        }
    }
}

fn summarize_flags(flags: CheatFlags) -> String {
    let mut active = Vec::new();
    if flags.infinite_money {
        active.push("InfMoney");
    }
    if flags.infinite_power {
        active.push("InfPower");
    }
    if flags.instant_build {
        active.push("InstantBuild");
    }
    if flags.build_anywhere {
        active.push("BuildAnywhere");
    }
    if flags.tech_all {
        active.push("AllTech");
    }
    if flags.tech_boost {
        active.push("MaxTech");
    }
    if flags.reveal_map {
        active.push("Reveal");
    }
    if flags.invincible {
        active.push("Godmode");
    }
    if flags.damage_scale > 1 {
        let mut msg = format!("Damage {}x", flags.damage_scale);
        if !active.is_empty() {
            msg.push_str(" | ");
            msg.push_str(&active.join(", "));
        }
        return msg;
    }
    if active.is_empty() {
        "All toggles Off".to_owned()
    } else {
        format!("Active: {}", active.join(", "))
    }
}

pub(crate) fn format_spawn_result(result: Result<CheatEffect, &'static str>) -> String {
    match result {
        Ok(CheatEffect::Spawned {
            placed,
            requested,
            type_id,
        }) => tr_fill(
            "VERA:CheatSpawn",
            &[("placed", &placed), ("count", &requested), ("unit", &type_id)],
        ),
        Ok(CheatEffect::Money(amount)) => tr_fill("VERA:CheatMoney", &[("amount", &amount)]),
        Ok(CheatEffect::SpySat) => tr("VERA:CheatSpySat"),
        Err(key) => tr(key),
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn base_facts() -> AdmissionFacts {
        AdmissionFacts {
            session_mode: SessionMode::Skirmish,
            live_network_active: false,
            replay_playback: false,
            watching_active: false,
            frame_stopped: false,
            scenario_exiting: false,
        }
    }

    #[test]
    fn session_context_admits_only_offline_skirmish_and_campaign() {
        let base = base_facts();
        for mode in [SessionMode::Skirmish, SessionMode::Campaign] {
            let facts = AdmissionFacts {
                session_mode: mode,
                ..base
            };
            assert_eq!(
                session_context(&GameScreen::InGame, facts, true, false),
                DebugSessionContext::Offline
            );
            assert_eq!(
                session_context(&GameScreen::InGame, facts, false, true),
                DebugSessionContext::Offline
            );
            assert_eq!(
                session_context(&GameScreen::InGame, facts, false, false),
                DebugSessionContext::Disabled
            );
            assert_eq!(
                session_context(
                    &GameScreen::InGame,
                    AdmissionFacts {
                        frame_stopped: true,
                        ..facts
                    },
                    false,
                    true,
                ),
                DebugSessionContext::Disabled
            );
            assert_eq!(
                session_context(
                    &GameScreen::InGame,
                    AdmissionFacts {
                        watching_active: true,
                        ..facts
                    },
                    false,
                    true,
                ),
                DebugSessionContext::Disabled
            );
            assert_eq!(
                session_context(
                    &GameScreen::InGame,
                    AdmissionFacts {
                        live_network_active: true,
                        ..facts
                    },
                    true,
                    true,
                ),
                DebugSessionContext::Network
            );
            assert_eq!(
                session_context(
                    &GameScreen::InGame,
                    AdmissionFacts {
                        replay_playback: true,
                        ..facts
                    },
                    true,
                    true,
                ),
                DebugSessionContext::Replay
            );
        }
        for mode in [SessionMode::Lan, SessionMode::Wol, SessionMode::Other] {
            let facts = AdmissionFacts {
                session_mode: mode,
                ..base
            };
            assert_eq!(
                session_context(&GameScreen::InGame, facts, true, true),
                DebugSessionContext::Network
            );
            assert_eq!(
                session_context(&GameScreen::InGame, facts, false, false),
                DebugSessionContext::Network
            );
        }
    }

    #[test]
    fn admitted_rejects_network_live_transport_replay_watching_and_disabled_setting() {
        let mut profile = RetailOptionsProfile::default();
        let base = base_facts();
        assert!(!admitted(&GameScreen::InGame, base, &profile));
        profile.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::AllowCheats,
            true,
        );
        assert!(admitted(&GameScreen::InGame, base, &profile));
        assert!(admitted(
            &GameScreen::InGame,
            AdmissionFacts {
                session_mode: SessionMode::Campaign,
                ..base
            },
            &profile
        ));
        for mode in [SessionMode::Lan, SessionMode::Wol, SessionMode::Other] {
            assert!(!admitted(
                &GameScreen::InGame,
                AdmissionFacts {
                    session_mode: mode,
                    ..base
                },
                &profile
            ));
        }
        assert!(!admitted(
            &GameScreen::InGame,
            AdmissionFacts {
                live_network_active: true,
                ..base
            },
            &profile
        ));
        assert!(!admitted(
            &GameScreen::InGame,
            AdmissionFacts {
                replay_playback: true,
                ..base
            },
            &profile
        ));
        assert!(!admitted(
            &GameScreen::InGame,
            AdmissionFacts {
                watching_active: true,
                ..base
            },
            &profile
        ));
        assert!(!admitted(&GameScreen::MainMenu, base, &profile));
    }

    fn test_host_with_human_house() -> (SimHost, crate::sim::intern::InternedId) {
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::world::Simulation;
        let mut sim = Simulation::new();
        let owner = sim.intern("Allies");
        sim.register_house(HouseState::new(owner, 0, None, true, 5_000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(sim)));
        (host, owner)
    }

    #[test]
    fn steady_frames_never_bump_world_generation_and_queued_actions_drain_cleanly() {
        use crate::app::cheat_panel::CheatToggle;
        let (mut host, owner) = test_host_with_human_house();
        let mut diag = MatchDiagnosticsState::default();
        let mut input = MatchInputState::new(Default::default());
        let mut vis = false;
        let mut panel = CheatPanelState::new();
        let mut profile = RetailOptionsProfile::default();
        let base = base_facts();

        // 1. Cheats disabled: zero world_generation bumps across repeated frames.
        let gen0 = host.world_generation();
        for _ in 0..3 {
            assert!(!sync_sim_and_drain(
                &GameScreen::InGame,
                base,
                &mut host,
                &mut diag,
                &mut input,
                &mut vis,
                false,
                &mut panel,
                &profile,
                false,
                false,
            ));
        }
        assert_eq!(host.world_generation(), gen0);

        // 2. LAN session transitions once (Disabled -> Network), then zero bumps.
        let lan = AdmissionFacts {
            session_mode: SessionMode::Lan,
            ..base
        };
        assert!(!sync_sim_and_drain(
            &GameScreen::InGame,
            lan,
            &mut host,
            &mut diag,
            &mut input,
            &mut vis,
            false,
            &mut panel,
            &profile,
            false,
            false,
        ));
        let gen_lan = host.world_generation();
        for _ in 0..3 {
            assert!(!sync_sim_and_drain(
                &GameScreen::InGame,
                lan,
                &mut host,
                &mut diag,
                &mut input,
                &mut vis,
                false,
                &mut panel,
                &profile,
                false,
                false,
            ));
        }
        assert_eq!(host.world_generation(), gen_lan);

        // 3. Offline cheats enabled transitions once (Network -> Offline), then zero bumps.
        profile.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::AllowCheats,
            true,
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut vis,
            false,
            &mut panel,
            &profile,
            false,
            false,
        ));
        let gen_offline = host.world_generation();
        for _ in 0..3 {
            assert!(sync_sim_and_drain(
                &GameScreen::InGame,
                base,
                &mut host,
                &mut diag,
                &mut input,
                &mut vis,
                false,
                &mut panel,
                &profile,
                false,
                false,
            ));
        }
        assert_eq!(host.world_generation(), gen_offline);

        // 4. Queued actions (including ToggleFlag + SetCredits(0) while InfiniteMoney is on)
        // drain in order and update money_target so the next tick does not snap credits back.
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::ToggleFlag {
                toggle: CheatToggle::InfiniteMoney,
                money_target: 50_000,
            },
        );
        handle_input_action(&host, &mut input, &mut panel, CheatPanelAction::SetCredits(0));
        assert!(panel.has_pending_actions());
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut vis,
            false,
            &mut panel,
            &profile,
            false,
            false,
        ));
        assert!(!panel.has_pending_actions());
        let rt = host.write_sim(SimWrite::Debug).unwrap();
        assert!(rt.simulation.cheat_flags().infinite_money);
        assert_eq!(rt.simulation.cheat_flags().money_target, 0);
        assert_eq!(rt.simulation.houses()[&owner].economy().credits(), 0);
        rt.simulation.apply_debug_tools(&rt.resources.rules);
        assert_eq!(rt.simulation.houses()[&owner].economy().credits(), 0);
    }

    #[test]
    fn ime_edit_rect_tracks_typing_and_blocks_pause_menu_or_lock() {
        let mut panel = CheatPanelState::new();
        panel.set_admitted(true);
        panel.set_open(true);
        assert!(ime_edit_rect(&GameScreen::InGame, &panel, false, false, false).is_none());

        let mf = panel.layout().money_field;
        panel.pointer_button(mf.x + 4.0, mf.y + 4.0, MouseButton::Left, true);
        panel.pointer_button(mf.x + 4.0, mf.y + 4.0, MouseButton::Left, false);

        assert!(ime_edit_rect(&GameScreen::InGame, &panel, false, false, false).is_some());
        assert!(ime_edit_rect(&GameScreen::MainMenu, &panel, false, false, false).is_none());
        assert!(ime_edit_rect(&GameScreen::InGame, &panel, true, false, false).is_none());
        assert!(ime_edit_rect(&GameScreen::InGame, &panel, false, true, false).is_none());
        assert!(ime_edit_rect(&GameScreen::InGame, &panel, false, false, true).is_none());
    }

    #[test]
    fn build_spawn_houses_orders_local_first_then_living_combatants_then_neutral() {
        use crate::sim::house_state::HouseState;
        use crate::sim::world::Simulation;
        let mut sim = Simulation::new();
        let neutral = sim.intern("Neutral");
        let special = sim.intern("Special");
        let enemy = sim.intern("Soviet");
        let defeated = sim.intern("Defeated");
        let me = sim.intern("Allies");
        sim.register_house(HouseState::new(neutral, 0, None, false, 0, 10));
        sim.register_house(HouseState::new(special, 1, None, false, 0, 10));
        sim.register_house(HouseState::new(enemy, 2, None, false, 1000, 10));
        let mut dead_house = HouseState::new(defeated, 3, None, false, 0, 10);
        dead_house.set_is_defeated_for_test(true);
        sim.register_house(dead_house);
        sim.register_house(HouseState::new(me, 4, None, true, 5000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(me));

        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        let colors = HouseColorMap::default();
        let strings = Strings::new(None);
        let list = build_spawn_houses(&sim, rules, &colors, &strings, Some(me));
        let keys: Vec<&str> = list.iter().map(|h| h.house_key.as_str()).collect();
        assert_eq!(keys, vec!["Allies", "Soviet", "Neutral"]);
        assert!(list[0].is_local);
        assert!(!list[1].is_local);
        assert!(!list[2].is_local);
    }

    #[test]
    fn admission_loss_clears_armed_spawn_and_rejected_base_spawn_stays_unmodified() {
        let (mut host, _owner) = test_host_with_human_house();
        let mut diag = MatchDiagnosticsState::default();
        let mut input = MatchInputState::new(Default::default());
        let mut vis = false;
        let mut panel = CheatPanelState::new();
        let mut profile = RetailOptionsProfile::default();
        profile.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::AllowCheats,
            true,
        );
        let base = base_facts();

        // Admit panel once, then queue a SpawnAtBase that fails pre-validation (no base).
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut vis,
            false,
            &mut panel,
            &profile,
            false,
            false,
        ));
        let gen_before = host.world_generation();
        handle_input_action(
            &host,
            &mut input,
            &mut panel,
            CheatPanelAction::SpawnAtBase {
                type_id: "MTNK".to_owned(),
                count: 5,
                target_house: None,
                target_label: None,
            },
        );
        assert!(sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut vis,
            false,
            &mut panel,
            &profile,
            false,
            false,
        ));
        assert_eq!(
            host.world_generation(),
            gen_before,
            "rejected SpawnAtBase must not take SimWrite::Debug or bump world_generation"
        );
        assert!(!host.runtime().unwrap().simulation.trainer_modified());

        // Arm a map spawn, then revoke AllowCheats mid-match -> armed spawn clears immediately.
        *input.skirmish_spawn_slot_mut() = Some(SpawnOrder::new("MTNK".to_owned(), 10));
        profile.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::AllowCheats,
            false,
        );
        assert!(!sync_sim_and_drain(
            &GameScreen::InGame,
            base,
            &mut host,
            &mut diag,
            &mut input,
            &mut vis,
            false,
            &mut panel,
            &profile,
            false,
            false,
        ));
        assert!(input.skirmish_spawn().is_none());
    }
}
