//! Runtime bridge between the floating offline Cheat Panel (`app::cheat_panel`)
//! and the active match sub-owners (`SimHost`, `MatchInputState`,
//! `MatchDiagnosticsState`).
//!
//! Strictly offline-only: active only in `SessionMode::Skirmish` or
//! `SessionMode::Campaign` when `[VERA] SkirmishCheats=` ("Allow cheat codes")
//! is enabled, never during network sessions (LAN/WOL), replays, or observer
//! watching. Lives at `Layer::Input` and takes explicit sub-owners so it never
//! reaches up to `AppState` or `MatchState`.

use winit::event::MouseButton;
use winit::keyboard::Key;

use crate::app::cheat_panel::{CheatPanelAction, CheatPanelSnapshot, CheatPanelState, PanelRect};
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
use crate::sim::cheats::{CheatFlags, DebugSessionContext, TrainerAction};
use crate::sim::skirmish_cheats::{CheatEffect, skirmish_spawn_type};
use crate::ui::game_screen::GameScreen;

/// Facts checked to decide whether offline cheats are admitted in this match.
#[derive(Clone, Copy)]
pub(crate) struct AdmissionFacts {
    pub session_mode: SessionMode,
    pub replay_playback: bool,
    pub watching_active: bool,
    pub frame_stopped: bool,
    pub scenario_exiting: bool,
}

/// Mutable match sub-owners that applying a cheat panel action touches.
pub(crate) struct CheatApplyContext<'a> {
    pub sim_runtime: &'a mut SimHost,
    pub match_diagnostics: &'a mut MatchDiagnosticsState,
    pub input: &'a mut MatchInputState,
    pub sandbox_full_visibility: &'a mut bool,
    pub watching_whole_map: bool,
    pub frame_stopped: bool,
    pub panel: &'a mut CheatPanelState,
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
        && !facts.replay_playback
        && !facts.watching_active
        && !facts.frame_stopped
        && !facts.scenario_exiting
}

fn session_context(mode: SessionMode, active: bool) -> DebugSessionContext {
    if !active {
        return DebugSessionContext::Disabled;
    }
    match mode {
        SessionMode::Campaign | SessionMode::Skirmish => DebugSessionContext::Offline,
        SessionMode::Lan | SessionMode::Wol | SessionMode::Other => DebugSessionContext::Network,
    }
}

/// Synchronize simulation trainer admission, visibility, unit catalog, and HUD
/// snapshot once per frame (outside tick admission, so the panel responds even
/// while paused).
#[allow(clippy::too_many_arguments)]
pub(crate) fn service(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    tactical_viewport: (u32, u32, u32, u32),
    facts: AdmissionFacts,
    sim_runtime: &mut SimHost,
    input: &MatchInputState,
    sandbox_full_visibility: &mut bool,
    watching_whole_map: bool,
    panel: &mut CheatPanelState,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    extra_debug_active: bool,
    spectator_map_view: bool,
) {
    if sim_runtime.is_lent() || sim_runtime.has_pending_job_result() {
        return;
    }
    let panel_admitted = admitted(screen, facts, settings);
    let sim_active =
        panel_admitted || (extra_debug_active && *screen == GameScreen::InGame && !facts.scenario_exiting);
    let context = session_context(facts.session_mode, sim_active);

    let trainer_ready = if let Some(runtime) = sim_runtime.write_sim(SimWrite::Debug) {
        runtime.simulation.set_debug_session_context(context);
        runtime.simulation.trainer_available()
    } else {
        false
    };

    let show_panel = panel_admitted && trainer_ready;
    panel.set_admitted(show_panel);

    let Some(rt) = sim_runtime.runtime() else {
        return;
    };
    if !spectator_map_view {
        let reveal = rt.simulation.debug_reveal_map();
        *sandbox_full_visibility = reveal || watching_whole_map;
    }
    if !show_panel {
        return;
    }

    let (vx, vy, vw, vh) = tactical_viewport;
    let (zoom_scale, origin) = renderer
        .tactical_zoom(screen)
        .map_or((1.0, (0, 0)), |zoom| (zoom.scale(), zoom.origin));
    let viewport = PanelRect::new(
        origin.0 as f32 + vx as f32 * zoom_scale,
        origin.1 as f32 + vy as f32 * zoom_scale,
        vw as f32 * zoom_scale,
        vh as f32 * zoom_scale,
    );
    let window_size = [
        renderer.gpu.config().width as f32,
        renderer.gpu.config().height as f32,
    ];
    let scale = zoom_scale
        .max(platform.window.scale_factor() as f32)
        .clamp(1.0, 2.0);

    let active_spawn_prompt = input.skirmish_spawn.as_ref().map(|order| {
        format!(
            "Click battlefield to place {}x {} (Right-click/Esc cancels)",
            order.count(),
            order.type_id()
        )
    });

    let current_owner = rt.simulation.session().current_house();
    let flags = rt.simulation.cheat_flags();
    let credits = current_owner
        .and_then(|owner| rt.simulation.houses().get(&owner))
        .map_or(0, |house| house.economy().available_money());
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
    let rules_hash = rt.resources.rules.simulation_config_hash();
    if panel.needs_catalog(rules_hash) {
        let catalog =
            crate::app::cheat_panel::build_spawn_catalog(&rt.resources.rules, strings.table());
        panel.install_catalog(catalog, rules_hash);
    }
    panel.sync_snapshot(CheatPanelSnapshot {
        flags,
        credits,
        selected_units,
        active_spawn_prompt,
        viewport,
        window_size,
        scale,
    });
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
    let (wx, wy) = window_cursor(renderer, screen, input);
    panel.contains_point(wx, wy)
}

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
    mut ctx: CheatApplyContext<'_>,
    menu_open: bool,
    button: MouseButton,
    pressed: bool,
) -> bool {
    if !ctx.panel.admitted() || menu_open {
        return false;
    }
    let (wx, wy) = window_cursor(renderer, screen, ctx.input);
    let (consumed, action) = ctx.panel.pointer_button(wx, wy, button, pressed);
    if let Some(action) = action {
        apply_action(&mut ctx, action);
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
    mut ctx: CheatApplyContext<'_>,
    menu_open: bool,
    logical: &Key,
    text: Option<&str>,
    ctrl_or_meta: bool,
) -> bool {
    if !ctx.panel.is_typing() || menu_open {
        return false;
    }
    let (consumed, action) = ctx.panel.key_press(logical, text, ctrl_or_meta);
    if let Some(action) = action {
        apply_action(&mut ctx, action);
    }
    consumed
}

pub(crate) fn ime_commit(panel: &mut CheatPanelState, menu_open: bool, text: &str) -> bool {
    if !panel.is_typing() || menu_open {
        return false;
    }
    panel.insert_text(text)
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

fn close_unmodified_recording(ctx: &mut CheatApplyContext<'_>) {
    if ctx
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| !runtime.simulation.trainer_modified())
    {
        sim_tick::close_home_replay_segment_for_new_timeline(
            ctx.sim_runtime,
            ctx.match_diagnostics,
            ctx.frame_stopped,
        );
    }
}

pub(crate) fn apply_action(ctx: &mut CheatApplyContext<'_>, action: CheatPanelAction) {
    if !ctx.panel.admitted() {
        return;
    }
    match action {
        CheatPanelAction::SetFlags(flags) => {
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            if let Err(err) = rt.simulation.set_cheat_flags(flags) {
                ctx.panel.set_status(format!("Denied: {err}"));
                return;
            }
            rt.simulation.apply_debug_tools(&rt.resources.rules);
            let reveal = rt.simulation.debug_reveal_map();
            let mut next_snap = ctx.panel.snapshot().clone();
            next_snap.flags = rt.simulation.cheat_flags();
            *ctx.sandbox_full_visibility = reveal || ctx.watching_whole_map;
            ctx.panel.sync_snapshot(next_snap);
            ctx.panel.set_status(summarize_flags(flags));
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
                    ctx.panel.set_status(format!("Credits set to {balance}"));
                }
                Err(err) => {
                    ctx.panel.set_status(format!("Denied: {err}"));
                }
            }
        }
        CheatPanelAction::ArmMapSpawn { type_id, count } => {
            let valid_id = ctx
                .sim_runtime
                .runtime()
                .and_then(|rt| skirmish_spawn_type(&rt.resources.rules, &type_id, count).ok())
                .map(|obj| obj.id.clone());
            let Some(resolved) = valid_id else {
                ctx.panel.set_status(tr("VERA:CheatUnit"));
                return;
            };
            ctx.input.cancel_tactical_drag();
            ctx.input.skirmish_spawn = Some(SpawnOrder::new(resolved.clone(), count));
            ctx.panel
                .set_status(format!("Click map to place {count}x {resolved}"));
        }
        CheatPanelAction::SpawnAtBase { type_id, count } => {
            close_unmodified_recording(ctx);
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            let result = rt
                .simulation
                .trainer_spawn_units(&type_id, count, None, &rt.resources.rules);
            ctx.panel.set_status(format_spawn_result(result));
        }
        CheatPanelAction::CancelMapSpawn => {
            if ctx.input.skirmish_spawn.take().is_some() {
                ctx.input.tactical_mouse.release();
                ctx.panel.set_status(tr("VERA:CheatSpawnCancelled"));
            }
        }
        CheatPanelAction::ResetAll => {
            let Some(rt) = ctx.sim_runtime.write_sim(SimWrite::Debug) else {
                return;
            };
            let _ = rt.simulation.set_cheat_flags(CheatFlags::default());
            rt.simulation.apply_debug_tools(&rt.resources.rules);
            *ctx.sandbox_full_visibility = ctx.watching_whole_map;
            ctx.input.skirmish_spawn = None;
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

    #[test]
    fn session_context_admits_only_offline_skirmish_and_campaign() {
        for mode in [SessionMode::Skirmish, SessionMode::Campaign] {
            assert_eq!(session_context(mode, true), DebugSessionContext::Offline);
            assert_eq!(session_context(mode, false), DebugSessionContext::Disabled);
        }
        for mode in [SessionMode::Lan, SessionMode::Wol, SessionMode::Other] {
            assert_eq!(session_context(mode, true), DebugSessionContext::Network);
            assert_eq!(session_context(mode, false), DebugSessionContext::Disabled);
        }
    }

    #[test]
    fn admitted_rejects_network_replay_watching_and_disabled_setting() {
        let mut profile = RetailOptionsProfile::default();
        let base = AdmissionFacts {
            session_mode: SessionMode::Skirmish,
            replay_playback: false,
            watching_active: false,
            frame_stopped: false,
            scenario_exiting: false,
        };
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
}
